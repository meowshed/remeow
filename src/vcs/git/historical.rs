// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{collections::BTreeSet, io, path::Path};

use tokio_util::sync::CancellationToken;

use super::{
    GitBackend, MAX_COMPARISON_BYTES, exact_renames,
    plumbing::{Objects, checked, invalid, line, object_id, run},
    read_tree, read_version, version_bytes,
};
use crate::vcs::{
    Baseline, Change, ChangeKind, Comparison, Content, Provenance, Revision, VcsBackend, Workspace,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HistoricalSelection {
    Commit {
        revision: String,
        parent: usize,
    },
    Range {
        base: String,
        target: String,
        merge_base: bool,
    },
    Pinned {
        base: Baseline,
        target: Revision,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CommitChoice {
    pub id: String,
    pub parents: Vec<String>,
    pub timestamp: i64,
    pub subject: String,
}

impl GitBackend {
    pub(crate) fn recent_commits(&self, workspace: &Workspace) -> io::Result<Vec<CommitChoice>> {
        self.verify_workspace(workspace)?;
        let output = checked(run(
            &workspace.root,
            [
                "log",
                "--all",
                "-n100",
                "--format=%H%x00%P%x00%ct%x00%s",
                "-z",
            ],
        )?)?;
        if output.is_empty() {
            return Ok(Vec::new());
        }
        let fields: Vec<_> = output
            .strip_suffix(&[0])
            .unwrap_or(&output)
            .split(|byte| *byte == 0)
            .collect();
        if fields.len() % 4 != 0 {
            return Err(invalid("invalid Git commit listing"));
        }
        fields
            .as_chunks::<4>()
            .0
            .iter()
            .map(|row| {
                let id = object_id(row[0])?;
                let parents = row[1]
                    .split(|byte| *byte == b' ')
                    .filter(|parent| !parent.is_empty())
                    .map(object_id)
                    .collect::<io::Result<_>>()?;
                let timestamp = std::str::from_utf8(row[2])
                    .ok()
                    .and_then(|value| value.parse().ok())
                    .ok_or_else(|| invalid("invalid commit timestamp"))?;
                Ok(CommitChoice {
                    id,
                    parents,
                    timestamp,
                    subject: String::from_utf8_lossy(row[3]).into_owned(),
                })
            })
            .collect()
    }

    pub fn historical(
        &self,
        workspace: &Workspace,
        selection: &HistoricalSelection,
        cancel: &CancellationToken,
    ) -> io::Result<Comparison> {
        self.verify_workspace(workspace)?;
        let (base, target) = self.resolve_historical(&workspace.root, selection)?;
        if cancel.is_cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let base_tree = read_tree(&workspace.root, base.revision.as_ref())?;
        let target_tree = read_tree(&workspace.root, Some(&target))?;
        let mut objects = Objects::open(&workspace.root)?;
        let paths = base_tree
            .keys()
            .chain(target_tree.keys())
            .collect::<BTreeSet<_>>();
        let mut changes = Vec::new();
        let mut retained = 0;
        for path in paths {
            if cancel.is_cancelled() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let (left, right) = (base_tree.get(path), target_tree.get(path));
            if left == right {
                continue;
            }
            let previous = read_version(&mut objects, left)?;
            let current = read_version(&mut objects, right)?;
            let incomplete = [&previous, &current].into_iter().flatten().any(|version| {
                matches!(
                    version.content,
                    Content::Oversized { .. } | Content::Unavailable(_)
                )
            });
            let kind = match (previous.is_some(), current.is_some()) {
                (false, true) => ChangeKind::Added,
                (true, false) => ChangeKind::Deleted,
                (true, true) => ChangeKind::Modified,
                (false, false) => continue,
            };
            retained += [&previous, &current]
                .into_iter()
                .flatten()
                .map(version_bytes)
                .sum::<usize>();
            if retained > MAX_COMPARISON_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::FileTooLarge,
                    "Historical Git comparison exceeds its content budget",
                ));
            }
            changes.push(Change {
                path: path.clone(),
                renamed_from: None,
                kind,
                base: previous,
                index: None,
                working: current,
                provenance: Provenance {
                    incomplete,
                    ..Default::default()
                },
            });
        }
        exact_renames(&mut changes);
        Ok(Comparison {
            workspace: workspace.clone(),
            base,
            head: self.revision(&workspace.root, "HEAD")?,
            target: Some(target),
            changes,
            ignored: Vec::new(),
        })
    }

    fn resolve_historical(
        &self,
        root: &Path,
        selection: &HistoricalSelection,
    ) -> io::Result<(Baseline, Revision)> {
        let required = |selector: &str| {
            self.revision(root, selector)?
                .ok_or_else(|| invalid("select an existing Git commit"))
        };
        match selection {
            HistoricalSelection::Commit { revision, parent } => {
                let target = required(revision)?;
                if *parent == 0 {
                    return Err(invalid("parent numbers start at one"));
                }
                let output = checked(run(root, ["rev-list", "--parents", "-n1", &target.id])?)?;
                let parents: Vec<_> = line(&output)
                    .split(|byte| *byte == b' ')
                    .skip(1)
                    .map(object_id)
                    .collect::<io::Result<_>>()?;
                let base = if parents.is_empty() && *parent == 1 {
                    Baseline {
                        label: "Empty tree".into(),
                        revision: None,
                    }
                } else {
                    let id = parents
                        .get(*parent - 1)
                        .ok_or_else(|| invalid("select one of the commit's existing parents"))?
                        .clone();
                    Baseline {
                        label: format!("{}^{}", revision, parent),
                        revision: Some(Revision {
                            backend: self.id(),
                            id,
                        }),
                    }
                };
                Ok((base, target))
            }
            HistoricalSelection::Range {
                base,
                target,
                merge_base,
            } => {
                let left = required(base)?;
                let right = required(target)?;
                let baseline = if *merge_base {
                    let output = run(root, ["merge-base", "--all", &left.id, &right.id])?;
                    if output.status.code() == Some(1) {
                        return Err(invalid("revisions have no common ancestor"));
                    }
                    let output = checked(output)?;
                    let candidates: Vec<_> = output
                        .split(|byte| *byte == b'\n')
                        .filter(|id| !id.is_empty())
                        .map(object_id)
                        .collect::<io::Result<_>>()?;
                    let [id] = candidates.as_slice() else {
                        return Err(invalid(
                            "multiple merge bases; choose an explicit revision range",
                        ));
                    };
                    Baseline {
                        label: format!("merge-base({base}, {target})"),
                        revision: Some(Revision {
                            backend: self.id(),
                            id: id.clone(),
                        }),
                    }
                } else {
                    Baseline {
                        label: base.clone(),
                        revision: Some(left),
                    }
                };
                Ok((baseline, right))
            }
            HistoricalSelection::Pinned { base, target } => {
                let resolved = required(&target.id)?;
                if resolved != *target {
                    return Err(invalid("historical target identity changed"));
                }
                if let Some(revision) = &base.revision
                    && required(&revision.id)? != *revision
                {
                    return Err(invalid("historical base identity changed"));
                }
                Ok((base.clone(), target.clone()))
            }
        }
    }
}
