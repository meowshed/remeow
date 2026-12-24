// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::packet::RepoPath;

use super::{
    BackendId, Baseline, Change, ChangeKind, Comparison, Content, FileMode, FileVersion,
    Provenance, Revision, Unavailable, Workspace,
    snapshot::{CaptureLimits, Manifest, SnapshotChange, SnapshotFile, delta},
};

pub const CHECKPOINT_BACKEND: &str = "checkpoint";

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct CaptureScope {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct CheckpointPolicy {
    pub scope: CaptureScope,
    pub(crate) rules: Vec<IgnoreRules>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub(crate) struct IgnoreRules {
    pub directory: Option<RepoPath>,
    pub patterns: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct Coverage {
    pub included: usize,
    pub excluded: usize,
    pub examples: Vec<RepoPath>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Observation {
    pub manifest: Manifest,
    pub policy: CheckpointPolicy,
    pub coverage: Coverage,
    pub unavailable: Vec<(PathBuf, Unavailable)>,
}

impl CaptureScope {
    pub(crate) fn paths(&self, include: bool) -> io::Result<Vec<PathBuf>> {
        let paths = if include {
            &self.include
        } else {
            &self.exclude
        };
        if paths.len() > 256 {
            return Err(io::Error::other(
                "checkpoint scope exceeds 256 paths per rule list",
            ));
        }
        paths
            .iter()
            .map(|path| {
                let path = PathBuf::from(path);
                RepoPath::from_relative(&path).map_err(io::Error::other)?;
                if path
                    .components()
                    .any(|part| super::is_repository_control_name(part.as_os_str()))
                {
                    return Err(io::Error::other(
                        "checkpoint cannot include repository control data",
                    ));
                }
                Ok(path)
            })
            .collect()
    }

    pub(crate) fn validate(&self) -> io::Result<()> {
        self.paths(true)?;
        self.paths(false)?;
        Ok(())
    }
}

pub fn capture(
    workspace: &Workspace,
    scope: &CaptureScope,
    limits: CaptureLimits,
    cancel: &CancellationToken,
) -> io::Result<Observation> {
    observe(workspace, scope, None, limits, cancel)
}

pub fn current(
    workspace: &Workspace,
    policy: &CheckpointPolicy,
    limits: CaptureLimits,
    cancel: &CancellationToken,
) -> io::Result<Observation> {
    observe(workspace, &policy.scope, Some(policy), limits, cancel)
}

pub(crate) fn observe_file(
    workspace: &Workspace,
    path: &Path,
    limit: u64,
) -> io::Result<SnapshotFile> {
    RepoPath::from_relative(path).map_err(io::Error::other)?;
    if path
        .components()
        .any(|part| workspace.is_control_name(part.as_os_str()))
    {
        return Err(io::Error::other(
            "checkpoint cannot include repository control data",
        ));
    }
    #[cfg(any(unix, windows))]
    return super::git::observe_file(workspace, path, limit);
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (workspace, limit);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "checkpoint capture is unavailable on this platform",
        ))
    }
}

pub fn compare(
    workspace: &Workspace,
    id: i64,
    label: &str,
    head: Option<Revision>,
    before: &Manifest,
    now: &Observation,
) -> Comparison {
    let unavailable: HashSet<_> = now
        .unavailable
        .iter()
        .map(|(entry, _)| entry.as_path())
        .collect();
    let mut changes = delta(before, &now.manifest)
        .into_iter()
        .filter(|(path, _)| {
            !path
                .ancestors()
                .any(|ancestor| unavailable.contains(ancestor))
        })
        .map(|(path, change)| Change {
            path: path.to_owned(),
            renamed_from: None,
            kind: match change {
                SnapshotChange::Added => ChangeKind::Added,
                SnapshotChange::Deleted => ChangeKind::Deleted,
                SnapshotChange::Modified => ChangeKind::Modified,
            },
            base: before.get(path).and_then(file_version),
            index: None,
            working: now.manifest.get(path).and_then(file_version),
            provenance: Provenance::default(),
        })
        .collect::<Vec<_>>();
    recognize_renames(&mut changes, before, &now.manifest);
    for (path, reason) in &now.unavailable {
        changes.push(Change {
            path: path.clone(),
            renamed_from: None,
            kind: ChangeKind::Unavailable,
            base: before.get(path).and_then(file_version),
            index: None,
            working: Some(FileVersion {
                mode: None,
                content: Content::Unavailable(*reason),
            }),
            provenance: Provenance {
                incomplete: true,
                ..Provenance::default()
            },
        });
    }
    changes.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Comparison {
        workspace: workspace.clone(),
        base: Baseline {
            label: label.to_owned(),
            revision: Some(Revision {
                backend: BackendId(CHECKPOINT_BACKEND.into()),
                id: format!("checkpoint-{id}"),
            }),
        },
        head,
        target: None,
        changes,
        ignored: Vec::new(),
    }
}

fn recognize_renames(changes: &mut Vec<Change>, before: &Manifest, after: &Manifest) {
    let mut deleted = HashMap::<_, Vec<usize>>::new();
    let mut added = HashMap::<_, Vec<usize>>::new();
    for (index, change) in changes.iter().enumerate() {
        let (map, file) = match change.kind {
            ChangeKind::Deleted => (&mut deleted, before.get(&change.path)),
            ChangeKind::Added => (&mut added, after.get(&change.path)),
            _ => continue,
        };
        if let Some(file @ (SnapshotFile::Regular { .. } | SnapshotFile::Symlink { .. })) = file {
            map.entry(file).or_default().push(index);
        }
    }

    let mut paired = HashSet::new();
    for (file, left) in deleted {
        let [source] = left.as_slice() else {
            continue;
        };
        let Some([destination]) = added.get(file).map(Vec::as_slice) else {
            continue;
        };
        let previous_path = changes[*source].path.clone();
        let previous_content = changes[*source].base.take();
        let target = &mut changes[*destination];
        target.kind = ChangeKind::Renamed;
        target.renamed_from = Some(previous_path);
        target.base = previous_content;
        paired.insert(*source);
    }
    let mut index = 0;
    changes.retain(|_| {
        let keep = !paired.contains(&index);
        index += 1;
        keep
    });
}

fn file_version(file: &SnapshotFile) -> Option<FileVersion> {
    let (mode, content) = match file {
        SnapshotFile::Absent => return None,
        SnapshotFile::Regular { permissions, bytes } => {
            let mode = if permissions & 0o111 != 0 {
                FileMode::Executable
            } else {
                FileMode::Regular
            };
            let content = if bytes.contains(&0) || std::str::from_utf8(bytes).is_err() {
                Content::Binary(bytes.clone())
            } else {
                Content::Text(bytes.clone())
            };
            (mode, content)
        }
        SnapshotFile::Symlink { target } => (FileMode::Symlink, Content::Symlink(target.clone())),
        SnapshotFile::Opaque { revision, .. } => (
            FileMode::Gitlink,
            Content::Gitlink {
                object_id: revision.clone(),
            },
        ),
    };
    Some(FileVersion {
        mode: Some(mode),
        content,
    })
}

fn observe(
    workspace: &Workspace,
    scope: &CaptureScope,
    policy: Option<&CheckpointPolicy>,
    limits: CaptureLimits,
    cancel: &CancellationToken,
) -> io::Result<Observation> {
    #[cfg(any(unix, windows))]
    return super::git::observe(workspace, scope, policy, limits, cancel);
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (workspace, scope, policy, limits, cancel);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "checkpoint capture is unavailable on this platform",
        ))
    }
}
