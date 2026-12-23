// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    io,
    path::{Path, PathBuf},
};

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use tokio_util::sync::CancellationToken;

use super::WorkingTree;
use crate::{
    packet::RepoPath,
    vcs::{
        Unavailable, Workspace,
        checkpoint::{CaptureScope, CheckpointPolicy, Coverage, IgnoreRules, Observation},
        snapshot::{CaptureLimits, Manifest, OpaqueKind, SnapshotFile},
    },
};

const MAX_IGNORE_FILE: u64 = 64 * 1024;
const MAX_IGNORE_TOTAL: usize = 1024 * 1024;
const MAX_SCANS: usize = 3;

pub(crate) fn observe_file(
    workspace: &Workspace,
    path: &Path,
    limit: u64,
) -> io::Result<SnapshotFile> {
    if workspace.backend().discover(&workspace.root)?.as_ref() != Some(workspace) {
        return Err(io::Error::other("checkpoint worktree identity changed"));
    }
    let tree = WorkingTree::open(&workspace.root)?;
    let (entry, _) = tree.snapshot_entry(path, None, false, limit)?;
    Ok(entry)
}

pub(crate) fn observe(
    workspace: &Workspace,
    scope: &CaptureScope,
    frozen: Option<&CheckpointPolicy>,
    limits: CaptureLimits,
    cancel: &CancellationToken,
) -> io::Result<Observation> {
    observe_between_passes(workspace, scope, frozen, limits, cancel, || {})
}

fn observe_between_passes(
    workspace: &Workspace,
    scope: &CaptureScope,
    frozen: Option<&CheckpointPolicy>,
    limits: CaptureLimits,
    cancel: &CancellationToken,
    mut after_first: impl FnMut(),
) -> io::Result<Observation> {
    let includes = scope.paths(true)?;
    let excludes = scope.paths(false)?;
    for _ in 0..MAX_SCANS {
        check_cancel(cancel)?;
        let identity = workspace.backend().discover(&workspace.root)?;
        if identity.as_ref() != Some(workspace) {
            return Err(io::Error::other("checkpoint worktree identity changed"));
        }
        let tree = WorkingTree::open(&workspace.root)?;
        let identity = tree.identity()?;
        let run = || {
            Pass::new(
                &tree, workspace, scope, frozen, limits, cancel, &includes, &excludes,
            )?
            .scan()
        };
        let first = match run() {
            Ok(value) => value,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
            Err(error) => return Err(error),
        };
        after_first();
        let second = match run() {
            Ok(value) => value,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
            Err(error) => return Err(error),
        };
        if first == second && identity == WorkingTree::open(&workspace.root)?.identity()? {
            return Ok(first);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::WouldBlock,
        "files changed during checkpoint capture; retry after writes settle",
    ))
}

struct Pass<'a> {
    tree: &'a WorkingTree,
    root: &'a Path,
    workspace: &'a Workspace,
    cancel: &'a CancellationToken,
    includes: &'a [PathBuf],
    excludes: &'a [PathBuf],
    policy: CheckpointPolicy,
    parse_rules: bool,
    matchers: Vec<(PathBuf, Gitignore)>,
    limits: CaptureLimits,
    entries_left: usize,
    bytes_left: u64,
    rule_bytes: usize,
    output: Manifest,
    report: Coverage,
    unavailable: Vec<(PathBuf, Unavailable)>,
}

impl<'a> Pass<'a> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        tree: &'a WorkingTree,
        workspace: &'a Workspace,
        scope: &CaptureScope,
        frozen: Option<&CheckpointPolicy>,
        limits: CaptureLimits,
        cancel: &'a CancellationToken,
        includes: &'a [PathBuf],
        excludes: &'a [PathBuf],
    ) -> io::Result<Self> {
        let root = &workspace.root;
        let policy = frozen.cloned().unwrap_or_else(|| CheckpointPolicy {
            scope: scope.clone(),
            rules: Vec::new(),
        });
        let matchers = policy
            .rules
            .iter()
            .map(|rules| parse_rules(root, rules))
            .collect::<io::Result<_>>()?;
        Ok(Self {
            tree,
            root,
            workspace,
            cancel,
            includes,
            excludes,
            policy,
            parse_rules: frozen.is_none(),
            matchers,
            limits,
            entries_left: limits.paths,
            bytes_left: limits.total_bytes,
            rule_bytes: 0,
            output: Manifest::new(),
            report: Coverage::default(),
            unavailable: Vec::new(),
        })
    }

    fn scan(mut self) -> io::Result<Observation> {
        let mut directories = vec![PathBuf::new()];
        while let Some(directory) = directories.pop() {
            check_cancel(self.cancel)?;
            let entries = match self.tree.entries(&directory, self.entries_left) {
                Ok(entries) => entries,
                Err(error)
                    if !directory.as_os_str().is_empty()
                        && error.kind() == io::ErrorKind::PermissionDenied =>
                {
                    self.unavailable.push((directory, Unavailable::Unreadable));
                    continue;
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Err(io::ErrorKind::WouldBlock.into());
                }
                Err(error) => return Err(error),
            };
            self.entries_left -= entries.len();
            if !directory.as_os_str().is_empty()
                && entries
                    .iter()
                    .any(|(name, _)| self.workspace.is_control_name(name))
            {
                self.output.insert(
                    directory,
                    SnapshotFile::Opaque {
                        kind: OpaqueKind::NestedRepository,
                        revision: None,
                    },
                );
                continue;
            }
            if self.parse_rules && entries.iter().any(|(name, _)| name == ".gitignore") {
                self.add_rules(&directory)?;
            }
            for (name, is_dir) in entries {
                check_cancel(self.cancel)?;
                let path = directory.join(name);
                if path
                    .file_name()
                    .is_some_and(|name| self.workspace.is_control_name(name))
                    || !self.in_scope(&path, is_dir)
                {
                    self.report.excluded += 1;
                    if self.report.examples.len() < 24 {
                        self.report
                            .examples
                            .push(RepoPath::from_relative(&path).map_err(io::Error::other)?);
                    }
                } else if is_dir {
                    directories.push(path);
                } else {
                    self.read_path(path)?;
                }
            }
        }
        self.report.included = self.output.len();
        Ok(Observation {
            manifest: self.output,
            policy: self.policy,
            coverage: self.report,
            unavailable: self.unavailable,
        })
    }

    fn add_rules(&mut self, directory: &Path) -> io::Result<()> {
        let path = directory.join(".gitignore");
        let (entry, _) = self
            .tree
            .snapshot_entry(&path, None, false, MAX_IGNORE_FILE)?;
        let SnapshotFile::Regular { bytes, .. } = entry else {
            return Ok(());
        };
        let text = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
        self.rule_bytes += text.len();
        if self.rule_bytes > MAX_IGNORE_TOTAL {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                "checkpoint ignore rules exceed their budget",
            ));
        }
        let directory = if directory.as_os_str().is_empty() {
            None
        } else {
            Some(RepoPath::from_relative(directory).map_err(io::Error::other)?)
        };
        let rule = IgnoreRules {
            directory,
            patterns: text.into(),
        };
        self.matchers.push(parse_rules(self.root, &rule)?);
        self.policy.rules.push(rule);
        Ok(())
    }

    fn in_scope(&self, path: &Path, is_dir: bool) -> bool {
        if self.excludes.iter().any(|prefix| path.starts_with(prefix)) {
            return false;
        }
        if self
            .includes
            .iter()
            .any(|prefix| path.starts_with(prefix) || (is_dir && prefix.starts_with(path)))
        {
            return true;
        }
        let absolute = self.root.join(path);
        self.matchers
            .iter()
            .rev()
            .filter(|(directory, _)| path.starts_with(directory))
            .find_map(
                |(_, matcher)| match matcher.matched_path_or_any_parents(&absolute, is_dir) {
                    ignore::Match::Ignore(_) => Some(false),
                    ignore::Match::Whitelist(_) => Some(true),
                    ignore::Match::None => None,
                },
            )
            .unwrap_or(true)
    }

    fn read_path(&mut self, path: PathBuf) -> io::Result<()> {
        let entry = self.tree.snapshot_entry(
            &path,
            None,
            false,
            self.bytes_left.min(self.limits.file_bytes),
        );
        match entry {
            Ok((SnapshotFile::Absent, _)) => Err(io::ErrorKind::WouldBlock.into()),
            Ok((entry, _)) => {
                self.bytes_left = self
                    .bytes_left
                    .checked_sub(entry.retained_bytes())
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::FileTooLarge,
                            "checkpoint exceeds its capture byte budget",
                        )
                    })?;
                self.output.insert(path, entry);
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Err(error),
            Err(error) => {
                let reason = match error.kind() {
                    io::ErrorKind::FileTooLarge => Unavailable::OverBudget,
                    io::ErrorKind::Unsupported => Unavailable::Unsupported,
                    _ => Unavailable::Unreadable,
                };
                self.unavailable.push((path, reason));
                Ok(())
            }
        }
    }
}

fn parse_rules(root: &Path, rules: &IgnoreRules) -> io::Result<(PathBuf, Gitignore)> {
    let directory = rules
        .directory
        .as_ref()
        .map(RepoPath::to_native)
        .transpose()
        .map_err(io::Error::other)?
        .unwrap_or_default();
    let mut builder = GitignoreBuilder::new(root.join(&directory));
    for line in rules.patterns.lines() {
        builder.add_line(None, line).map_err(io::Error::other)?;
    }
    Ok((directory, builder.build().map_err(io::Error::other)?))
}

fn check_cancel(cancel: &CancellationToken) -> io::Result<()> {
    if cancel.is_cancelled() {
        Err(io::ErrorKind::Interrupted.into())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, process::Command};

    use super::*;
    use crate::vcs::{VcsBackend, git::GitBackend};

    #[test]
    fn changing_worktree_requires_a_new_observation() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        assert!(
            Command::new("git")
                .args(["init", "--quiet"])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        let workspace = GitBackend.discover(root).unwrap().unwrap();
        let path = workspace.root.join("source");
        fs::write(&path, "original").unwrap();
        let mut writes = 0;
        let result = observe_between_passes(
            &workspace,
            &CaptureScope::default(),
            None,
            CaptureLimits::default(),
            &CancellationToken::new(),
            || {
                writes += 1;
                fs::write(&path, format!("change {writes}")).unwrap();
            },
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::WouldBlock);
        assert_eq!(writes, MAX_SCANS);
    }
}
