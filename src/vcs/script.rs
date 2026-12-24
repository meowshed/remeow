// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{
    BackendId, Baseline, Capabilities, Change, ChangeKind, Comparison, Content, FileMode,
    FileVersion, Provenance, Revision, Unavailable, VcsBackend, Workspace, WorkspaceId,
    WorkspaceLocation,
    git::{self, worktree::WorkingTree},
};
use crate::{adapter::vcs::Provider, config::Settings};

#[derive(Debug)]
pub(crate) struct ScriptBackend(Provider);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevisionResult {
    revision: String,
    #[serde(default)]
    label: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inventory {
    entries: Vec<InventoryEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InventoryEntry {
    path: String,
    status: Status,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    base_mode: Option<Mode>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Clean,
    Modified,
    ModifiedOrAdded,
    Added,
    Removed,
    Missing,
    Untracked,
    Ignored,
    Copied,
    Renamed,
    Conflict,
    Unavailable,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Regular,
    Executable,
    Symlink,
    Unsupported,
}

impl From<Mode> for Option<FileMode> {
    fn from(mode: Mode) -> Self {
        match mode {
            Mode::Regular => Some(FileMode::Regular),
            Mode::Executable => Some(FileMode::Executable),
            Mode::Symlink => Some(FileMode::Symlink),
            Mode::Unsupported => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileInfo {
    mode: Option<Mode>,
    #[serde(default)]
    bytes: Option<u64>,
}

impl ScriptBackend {
    pub(crate) fn at(root: &Path, id: &str, settings: &Settings) -> Result<Self> {
        Ok(Self(Provider::new(id, root, settings)?))
    }

    pub(crate) fn marker(&self) -> &Path {
        &self.0.marker
    }

    fn workspace(&self) -> Workspace {
        Workspace {
            id: WorkspaceId {
                backend: self.id(),
                identity: self.0.root.join(&self.0.marker),
            },
            root: self.0.root.clone(),
            script: Some(Arc::new(Self(self.0.clone()))),
        }
    }

    pub(crate) fn doctor(
        &self,
        approve: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<Value> {
        self.0.doctor(approve, cancel)
    }

    fn verify(&self, workspace: &Workspace) -> Result<()> {
        ensure!(
            workspace == &self.workspace()
                && workspace.root.canonicalize()? == workspace.root
                && fs::symlink_metadata(&workspace.id.identity)?.is_dir(),
            "scripted workspace identity changed"
        );
        Ok(())
    }

    fn path(&self, value: &str) -> Result<PathBuf> {
        let path = PathBuf::from(value);
        git::plumbing::validate_path(&path)?;
        ensure!(
            !path
                .components()
                .any(|part| matches!(part.as_os_str().to_str(), Some(".jj"))
                    || part.as_os_str() == self.marker()),
            "provider paths cannot name repository control data"
        );
        Ok(path)
    }

    fn input(&self, revision: &Revision) -> Result<()> {
        ensure!(
            revision.backend == self.id(),
            "revision belongs to another backend"
        );
        validate_revision(&revision.id)?;
        Ok(())
    }

    fn query(&self, operation: &str, args: Value, cancel: &CancellationToken) -> Result<Value> {
        self.0
            .metadata(json!({"operation": operation, "args": args}), cancel)
    }

    fn revision(
        &self,
        selector: &str,
        operation: &str,
        cancel: &CancellationToken,
    ) -> Result<Baseline> {
        ensure!(
            !selector.is_empty()
                && selector.len() <= 1024
                && !selector.chars().any(char::is_control),
            "invalid revision selector"
        );
        let value = self.query(operation, json!({"selector": selector}), cancel)?;
        let result: RevisionResult = serde_json::from_value(value)?;
        validate_revision(&result.revision)?;
        Ok(Baseline {
            label: result.label.unwrap_or_else(|| selector.into()),
            revision: Some(Revision {
                backend: self.id(),
                id: result.revision,
            }),
        })
    }

    fn inventory(
        &self,
        base: Option<&Revision>,
        cancel: &CancellationToken,
    ) -> Result<Vec<InventoryEntry>> {
        if let Some(base) = base {
            self.input(base)?;
        }
        let value = self.query(
            "inventory",
            json!({"base": base.map(|base| &base.id)}),
            cancel,
        )?;
        let inventory: Inventory = serde_json::from_value(value)?;
        ensure!(
            inventory.entries.len() <= 100_000,
            "VCS inventory exceeds 100000 paths"
        );
        let mut paths = BTreeSet::new();
        for entry in &inventory.entries {
            ensure!(
                paths.insert(self.path(&entry.path)?),
                "duplicate path in VCS inventory"
            );
            if let Some(source) = &entry.source {
                ensure!(
                    self.path(source)? != self.path(&entry.path)?,
                    "VCS copy source equals its destination"
                );
            }
        }
        Ok(inventory.entries)
    }

    pub(super) fn source_paths(&self, workspace: &Workspace) -> io::Result<Vec<PathBuf>> {
        self.verify(workspace).map_err(io::Error::other)?;
        let entries = self
            .inventory(None, &CancellationToken::new())
            .map_err(io::Error::other)?;
        entries
            .into_iter()
            .filter(|entry| {
                !matches!(
                    entry.status,
                    Status::Removed | Status::Missing | Status::Ignored | Status::Unavailable
                )
            })
            .map(|entry| self.path(&entry.path).map_err(io::Error::other))
            .collect()
    }

    fn load_file(
        &self,
        revision: &Revision,
        path: &str,
        mode: Mode,
        cancel: &CancellationToken,
    ) -> Result<FileVersion> {
        let mode = Option::<FileMode>::from(mode);
        let Some(file_mode) = mode else {
            return Ok(unavailable());
        };
        let request = json!({"operation": "file", "args": {"revision": revision.id, "path": path}});
        let bytes = self.0.file(request, cancel)?;
        let content = match file_mode {
            FileMode::Symlink => Content::Symlink(PathBuf::from(git::plumbing::os_string(&bytes)?)),
            _ => git::file_bytes(bytes.into()),
        };
        Ok(FileVersion { mode, content })
    }

    fn review(
        &self,
        workspace: &Workspace,
        base: &Baseline,
        cancel: &CancellationToken,
    ) -> Result<Comparison> {
        self.verify(workspace)?;
        let current = self.revision("HEAD", "head", cancel)?.revision;
        let revision = base
            .revision
            .as_ref()
            .context("scripted comparison requires a revision")?;
        let entries = self.inventory(Some(revision), cancel)?;
        let moved = entries
            .iter()
            .filter(|entry| matches!(entry.status, Status::Renamed))
            .filter_map(|entry| entry.source.as_deref())
            .collect::<BTreeSet<_>>();
        let mut ignored = Vec::new();
        let working = WorkingTree::open(&workspace.root)?;
        let mut changes = Vec::new();
        let mut bytes = 0;
        for entry in &entries {
            ensure!(!cancel.is_cancelled(), "VCS comparison cancelled");
            let path = self.path(&entry.path)?;
            let previous_path = entry.source.as_deref().unwrap_or(&entry.path);
            let mut kind = match entry.status {
                Status::Clean => continue,
                Status::Ignored => {
                    ignored.push(path);
                    continue;
                }
                Status::Removed | Status::Missing if moved.contains(entry.path.as_str()) => {
                    continue;
                }
                Status::Removed | Status::Missing => ChangeKind::Deleted,
                Status::Added | Status::Untracked => ChangeKind::Added,
                Status::Copied => ChangeKind::Copied,
                Status::Renamed => ChangeKind::Renamed,
                Status::Modified | Status::ModifiedOrAdded => ChangeKind::Modified,
                Status::Conflict => ChangeKind::Conflict,
                Status::Unavailable => ChangeKind::Unavailable,
            };
            let old = match kind {
                ChangeKind::Modified
                | ChangeKind::Deleted
                | ChangeKind::Renamed
                | ChangeKind::Copied => {
                    let file = if let Some(mode) = entry.base_mode {
                        Some(self.load_file(revision, previous_path, mode, cancel)?)
                    } else {
                        self.historical(revision, previous_path, cancel)?
                    };
                    if file.is_none() && matches!(entry.status, Status::ModifiedOrAdded) {
                        kind = ChangeKind::Added;
                        None
                    } else {
                        Some(file.context("VCS inventory references a missing base file")?)
                    }
                }
                ChangeKind::Unavailable => Some(unavailable()),
                _ => None,
            };
            let live = if kind == ChangeKind::Unavailable {
                Some(unavailable())
            } else {
                working.read(
                    &path,
                    old.as_ref().and_then(|version| version.mode),
                    false,
                    true,
                )
            };
            let unavailable = (old.is_none() && live.is_none())
                || [&old, &live].into_iter().flatten().any(|version| {
                    matches!(
                        version.content,
                        Content::Unavailable(_) | Content::Oversized { .. }
                    )
                });
            bytes += [&old, &live]
                .into_iter()
                .flatten()
                .map(git::version_bytes)
                .sum::<usize>();
            ensure!(
                bytes <= git::MAX_COMPARISON_BYTES,
                "scripted VCS comparison exceeds its content budget"
            );
            changes.push(Change {
                path,
                renamed_from: if matches!(kind, ChangeKind::Renamed | ChangeKind::Copied) {
                    Some(
                        self.path(
                            entry
                                .source
                                .as_deref()
                                .context("copy or rename needs its source")?,
                        )?,
                    )
                } else {
                    None
                },
                kind: if unavailable && kind != ChangeKind::Conflict {
                    ChangeKind::Unavailable
                } else {
                    kind
                },
                base: old,
                index: None,
                working: live,
                provenance: Provenance {
                    untracked: matches!(entry.status, Status::Untracked),
                    unstaged: !matches!(entry.status, Status::Untracked),
                    incomplete: unavailable,
                    ..Provenance::default()
                },
            });
        }
        Ok(Comparison {
            workspace: workspace.clone(),
            base: base.clone(),
            head: current,
            target: None,
            changes,
            ignored,
        })
    }

    fn historical(
        &self,
        revision: &Revision,
        path: &str,
        cancel: &CancellationToken,
    ) -> Result<Option<FileVersion>> {
        self.input(revision)?;
        self.path(path)?;
        let info: FileInfo = serde_json::from_value(self.query(
            "file_info",
            json!({"path": path, "revision": revision.id}),
            cancel,
        )?)?;
        if let Some(bytes) = info
            .bytes
            .filter(|bytes| *bytes > crate::adapter::vcs::FILE_BYTES as u64)
        {
            return Ok(Some(FileVersion {
                mode: info.mode.and_then(Option::<FileMode>::from),
                content: Content::Oversized { bytes },
            }));
        }
        info.mode
            .map(|mode| self.load_file(revision, path, mode, cancel))
            .transpose()
    }
}

impl VcsBackend for ScriptBackend {
    fn id(&self) -> BackendId {
        BackendId(self.0.id.clone())
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::Compare
    }

    fn discover(&self, directory: &Path) -> io::Result<Option<Workspace>> {
        let directory = directory.canonicalize()?;
        if !directory.starts_with(&self.0.root) {
            return Ok(None);
        }
        let workspace = self.workspace();
        self.verify(&workspace).map_err(io::Error::other)?;
        Ok(Some(workspace))
    }

    fn workspaces(&self, workspace: &Workspace) -> io::Result<Vec<WorkspaceLocation>> {
        self.verify(workspace).map_err(io::Error::other)?;
        Ok(vec![WorkspaceLocation {
            root: workspace.root.clone(),
            branch: None,
            available: true,
            locked: false,
        }])
    }

    fn resolve_base(&self, workspace: &Workspace, selector: &str) -> io::Result<Baseline> {
        self.verify(workspace).map_err(io::Error::other)?;
        self.revision(selector, "resolve", &CancellationToken::new())
            .map_err(io::Error::other)
    }

    fn head_revision(&self, workspace: &Workspace) -> io::Result<Option<Revision>> {
        self.verify(workspace).map_err(io::Error::other)?;
        self.revision("HEAD", "head", &CancellationToken::new())
            .map(|result| result.revision)
            .map_err(io::Error::other)
    }

    fn read_revision_file(
        &self,
        workspace: &Workspace,
        revision: &Revision,
        path: &Path,
    ) -> io::Result<Option<FileVersion>> {
        self.verify(workspace).map_err(io::Error::other)?;
        let path = path
            .to_str()
            .ok_or_else(|| io::Error::other("scripted VCS file path must be UTF-8"))?;
        self.historical(revision, path, &CancellationToken::new())
            .map_err(io::Error::other)
    }

    fn compare(
        &self,
        workspace: &Workspace,
        base: &Baseline,
        cancel: &CancellationToken,
    ) -> io::Result<Comparison> {
        self.review(workspace, base, cancel)
            .map_err(io::Error::other)
    }

    fn capture_snapshot(
        &self,
        workspace: &Workspace,
        request: &super::snapshot::CaptureRequest<'_>,
        cancel: &CancellationToken,
    ) -> io::Result<super::snapshot::Manifest> {
        Ok(
            super::checkpoint::capture(workspace, &Default::default(), request.limits, cancel)?
                .manifest,
        )
    }
}

fn unavailable() -> FileVersion {
    FileVersion {
        mode: None,
        content: Content::Unavailable(Unavailable::Unsupported),
    }
}

fn validate_revision(id: &str) -> Result<()> {
    ensure!(
        !id.is_empty()
            && id.len() <= 256
            && id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_')),
        "invalid opaque VCS revision identifier"
    );
    Ok(())
}
