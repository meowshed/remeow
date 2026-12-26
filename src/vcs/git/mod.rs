// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Git plumbing adapter for native worktrees.

#[cfg(any(unix, windows))]
mod checkpoint;
mod create_worktree;
pub use create_worktree::WorktreePlan;
mod historical;
pub(crate) use historical::CommitChoice;
pub use historical::HistoricalSelection;
mod metadata;
mod reading;
use reading::Reading;
pub(crate) use reading::Seen;
pub(super) mod plumbing;
mod stage;
pub(crate) use stage::{
    IndexSource, apply_stage, check_stage_attributes, stage_patch, stage_source,
};
#[cfg(any(unix, windows))]
mod snapshot;
pub(super) mod worktree;
#[cfg(windows)]
mod worktree_windows;

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use tokio_util::sync::CancellationToken;

use super::{
    BackendId, Baseline, Capabilities, Change, ChangeKind, Comparison, Content, FileVersion,
    Revision, VcsBackend, Workspace, WorkspaceId, WorkspaceLocation,
};
#[cfg(any(unix, windows))]
pub(crate) use checkpoint::{observe, observe_file};
pub(crate) use metadata::{MetadataEvent, MetadataPaths};
use plumbing::{ObjectEntry, Objects, Tree, checked, invalid, line, object_id, run};
use worktree::WorkingTree;

const MAX_FILE_BYTES: u64 = 1024 * 1024;
pub(super) const MAX_COMPARISON_BYTES: usize = 96 * 1024 * 1024;

#[derive(Default)]
pub struct GitBackend;

impl VcsBackend for GitBackend {
    fn id(&self) -> BackendId {
        BackendId("git".into())
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::CompareWithIndex
    }

    fn discover(&self, directory: &Path) -> io::Result<Option<Workspace>> {
        let output = run(directory, ["rev-parse", "--show-toplevel"])?;
        if !output.status.success() && output.stderr.starts_with(b"fatal: not a git repository") {
            return Ok(None);
        }
        let root = PathBuf::from(plumbing::os_string(line(&checked(output)?))?).canonicalize()?;
        let identity = path_result(&root, ["rev-parse", "--absolute-git-dir"])?.canonicalize()?;
        Ok(Some(Workspace {
            id: WorkspaceId {
                backend: self.id(),
                identity,
            },
            root,
            script: None,
        }))
    }

    fn workspaces(&self, workspace: &Workspace) -> io::Result<Vec<WorkspaceLocation>> {
        self.verify_workspace(workspace)?;
        let bytes = checked(run(
            &workspace.root,
            ["worktree", "list", "--porcelain", "-z"],
        )?)?;
        plumbing::workspace_list(&bytes)
    }

    fn resolve_base(&self, workspace: &Workspace, selector: &str) -> io::Result<Baseline> {
        self.verify_workspace(workspace)?;
        if selector.is_empty() || selector.contains('\0') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a Git revision",
            ));
        }
        let revision = self.revision(&workspace.root, selector)?;
        Ok(Baseline {
            label: selector.into(),
            revision,
        })
    }

    fn read_revision_file(
        &self,
        workspace: &Workspace,
        revision: &Revision,
        path: &Path,
    ) -> io::Result<Option<FileVersion>> {
        self.verify_workspace(workspace)?;
        verify_revision(workspace, revision)?;
        plumbing::validate_path(path)?;
        let args = ["ls-tree", "--full-tree", "-r", "-z", &revision.id, "--"]
            .into_iter()
            .map(OsString::from)
            .chain(std::iter::once(path.as_os_str().to_owned()));
        let tree = plumbing::tree(&checked(run(&workspace.root, args)?)?)?;
        if let Some(entry) = tree.get(path) {
            return Objects::open(&workspace.root)?.read(entry).map(Some);
        }
        Ok(None)
    }

    #[cfg(any(unix, windows))]
    fn capture_snapshot(
        &self,
        workspace: &Workspace,
        request: &super::snapshot::CaptureRequest<'_>,
        cancel: &CancellationToken,
    ) -> io::Result<super::snapshot::Manifest> {
        self.capture(workspace, request, cancel, || {})
    }

    fn compare(
        &self,
        workspace: &Workspace,
        base: &Baseline,
        cancel: &CancellationToken,
    ) -> io::Result<Comparison> {
        self.compare_after(workspace, base, None, None, cancel)
            .map(|(comparison, _)| comparison)
    }
}

/// Takes the list of files before they are read.
pub(crate) type Report<'a> = &'a (dyn Fn(Vec<(PathBuf, ChangeKind)>) + Send + Sync);

impl GitBackend {
    /// Compare, and take what cannot have changed since an earlier comparison from
    /// there instead of reading it again. `found` gets the files that will be read,
    /// before the first one is. A few of them may turn out to be unchanged.
    pub(crate) fn compare_after(
        &self,
        workspace: &Workspace,
        base: &Baseline,
        seen: Option<&Seen>,
        found: Option<Report<'_>>,
        cancel: &CancellationToken,
    ) -> io::Result<(Comparison, Seen)> {
        let started = std::time::SystemTime::now();
        self.verify_workspace(workspace)?;
        if cancel.is_cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if let Some(revision) = &base.revision {
            verify_revision(workspace, revision)?;
        }
        let root = &workspace.root;
        // Before the entries, so that a later write only makes the check stricter.
        let index_written = index_written(workspace);
        let list = |args: &[&str]| checked(run(root, args)?);
        // Git answers these questions independently, so none waits for another.
        let (head, base_tree, index, untracked, ignored, file_mode) = std::thread::scope(|scope| {
            let head = scope.spawn(|| self.revision(root, "HEAD"));
            let tree = scope.spawn(|| read_tree_with_sizes(root, base.revision.as_ref()));
            let index = scope.spawn(|| {
                plumbing::index_with_stats(&list(&["ls-files", "-v", "--stage", "--debug", "-z"])?)
            });
            let untracked = scope.spawn(|| {
                plumbing::paths(&list(&[
                    "ls-files",
                    "--others",
                    "--exclude-standard",
                    "-z",
                ])?)
            });
            let ignored = scope.spawn(|| {
                plumbing::paths(&list(&[
                    "ls-files",
                    "--others",
                    "--ignored",
                    "--exclude-standard",
                    "--directory",
                    "--no-empty-directory",
                    "-z",
                ])?)
            });
            let file_mode = run(root, ["config", "--type=bool", "--get", "core.filemode"]);
            (
                joined(head),
                joined(tree),
                joined(index),
                joined(untracked),
                joined(ignored),
                file_mode,
            )
        });
        let (head, (base_tree, sizes), index) = (head?, base_tree?, index?);
        let (ignored, file_mode) = (ignored?, file_mode?);
        let untracked = untracked?.into_iter().collect::<BTreeSet<_>>();
        let other_head = (head != base.revision)
            .then(|| read_tree(root, head.as_ref()))
            .transpose()?;
        let head_tree = other_head.as_ref().unwrap_or(&base_tree);
        let trust_executable_bit =
            file_mode.status.code() == Some(1) || line(&checked(file_mode)?) == b"true";
        let working = WorkingTree::open(root)?;
        let paths = base_tree
            .keys()
            .chain(head_tree.keys())
            .chain(index.keys())
            .chain(untracked.iter())
            .collect::<BTreeSet<_>>();
        let is_unchanged = |path: &PathBuf| -> Option<bool> {
            let entry = index.get(path)?;
            let object = entry.object.as_ref()?;
            Some(
                !entry.conflicted
                    && base_tree.get(path) == Some(object)
                    && head_tree.get(path) == Some(object)
                    && working.matches(
                        path,
                        object.mode,
                        entry.stat.as_ref()?,
                        *sizes.get(&object.oid)?,
                        index_written?,
                        trust_executable_bit,
                    ),
            )
        };
        let unchanged: Vec<_> = paths
            .iter()
            .copied()
            .filter(|path| is_unchanged(path) == Some(true))
            .collect();
        let converted = plumbing::converted_paths(root, &unchanged)?;
        let unchanged: HashSet<_> = unchanged
            .into_iter()
            .filter(|path| !converted.contains(*path))
            .collect();
        let paths: Vec<_> = paths
            .into_iter()
            .filter(|path| !unchanged.contains(path))
            .collect();
        if let Some(found) = found {
            let kind = |path: &PathBuf| {
                if index.get(path).is_some_and(|entry| entry.conflicted) {
                    ChangeKind::Conflict
                } else if !base_tree.contains_key(path) {
                    ChangeKind::Added
                } else if root.join(path).symlink_metadata().is_err() {
                    ChangeKind::Deleted
                } else {
                    ChangeKind::Modified
                }
            };
            found(
                paths
                    .iter()
                    .map(|path| ((*path).clone(), kind(path)))
                    .collect(),
            );
        }
        let reading = Reading {
            root,
            base: &base_tree,
            head: head_tree,
            index: &index,
            untracked: &untracked,
            working: &working,
            trust_executable_bit,
            seen: seen.filter(|seen| seen.trust_executable_bit == trust_executable_bit),
            started,
        };
        let (mut changes, files) = reading.run(&paths, cancel)?;
        exact_renames(&mut changes);
        let seen = Seen {
            files,
            trust_executable_bit,
        };
        let comparison = Comparison {
            workspace: workspace.clone(),
            base: base.clone(),
            head,
            target: None,
            changes,
            ignored,
        };
        Ok((comparison, seen))
    }
}

fn verify_revision(workspace: &Workspace, revision: &Revision) -> io::Result<()> {
    if revision.backend != workspace.id.backend {
        return Err(invalid("revision belongs to a different backend"));
    }
    object_id(revision.id.as_bytes()).map(|_| ())
}

pub(crate) fn read_snapshot_entry(
    workspace: &Workspace,
    path: &Path,
    limit: u64,
) -> io::Result<super::snapshot::SnapshotFile> {
    #[cfg(any(unix, windows))]
    {
        let view = worktree::WorkingTree::open(&workspace.root)?;
        view.snapshot_entry(path, None, false, limit)
            .map(|(entry, _)| entry)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (workspace, path, limit);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "artifact file access is unavailable on this platform",
        ))
    }
}

pub(super) fn read_worktree_text(workspace: &Workspace, path: &Path) -> io::Result<Arc<[u8]>> {
    TextReader::open(workspace)?.read(path)
}

pub(crate) struct TextReader(WorkingTree);

impl TextReader {
    pub(crate) fn open(workspace: &Workspace) -> io::Result<Self> {
        WorkingTree::open(&workspace.root).map(Self)
    }

    pub(crate) fn read(&self, path: &Path) -> io::Result<Arc<[u8]>> {
        plumbing::validate_path(path)?;
        let file = self
            .0
            .read(path, None, false, true)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "source file is missing"))?;
        match file.content {
            Content::Text(bytes) => Ok(bytes),
            Content::Oversized { .. } => Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                "source exceeds the 1 MiB reader limit",
            )),
            Content::Binary(_) => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "source is binary or is not UTF-8",
            )),
            _ => Err(io::Error::other(
                "source is unavailable or is not a regular file",
            )),
        }
    }
}

impl GitBackend {
    pub(crate) fn github_project(&self, workspace: &Workspace) -> io::Result<Option<String>> {
        self.verify_workspace(workspace)?;
        let output = run(&workspace.root, ["config", "--get", "remote.origin.url"])?;
        if output.status.code() == Some(1) {
            return Ok(None);
        }
        let url = checked(output)?;
        Ok(std::str::from_utf8(&url)
            .ok()
            .and_then(crate::tracker::github_remote))
    }

    /// What Git has recorded and a review shows: the branch, its commit and the
    /// index. A changed time stamp in the index does not count.
    pub(crate) fn records(&self, workspace: &Workspace) -> io::Result<blake3::Hash> {
        let root = &workspace.root;
        let (branch, commit, index) = std::thread::scope(|scope| {
            // Both have no answer before the first commit.
            let branch = scope.spawn(|| run(root, ["symbolic-ref", "-q", "HEAD"]));
            let commit = scope.spawn(|| run(root, ["rev-parse", "-q", "--verify", "HEAD"]));
            let index = run(root, ["ls-files", "-v", "--stage", "-z"]);
            (joined(branch), joined(commit), index)
        });
        let mut hash = blake3::Hasher::new();
        for part in [branch?.stdout, commit?.stdout, checked(index?)?] {
            hash.update(&part.len().to_le_bytes());
            hash.update(&part);
        }
        Ok(hash.finalize())
    }

    pub(crate) fn metadata_paths(&self, workspace: &Workspace) -> io::Result<MetadataPaths> {
        let common = path_result(
            &workspace.root,
            ["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?
        .canonicalize()?;
        Ok(MetadataPaths::new(workspace.id.identity.clone(), common))
    }

    pub(crate) fn source_paths(&self, workspace: &Workspace) -> io::Result<Vec<PathBuf>> {
        let bytes = checked(run(
            &workspace.root,
            [
                "ls-files",
                "--cached",
                "--others",
                "--exclude-standard",
                "-z",
            ],
        )?)?;
        let mut paths = plumbing::paths(&bytes)?;
        paths.retain(|path| !path.as_os_str().as_encoded_bytes().ends_with(b"/"));
        paths.sort_unstable();
        paths.dedup();
        Ok(paths)
    }

    pub(crate) fn tracked_source_paths(&self, workspace: &Workspace) -> io::Result<Vec<PathBuf>> {
        let bytes = checked(run(&workspace.root, ["ls-files", "--cached", "-z"])?)?;
        let mut paths = plumbing::paths(&bytes)?;
        paths.sort_unstable();
        paths.dedup();
        Ok(paths)
    }

    pub(crate) fn common_dir(&self, workspace: &Workspace) -> io::Result<PathBuf> {
        path_result(
            &workspace.root,
            ["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?
        .canonicalize()
    }

    pub(crate) fn completion_refs(&self, workspace: &Workspace) -> io::Result<Vec<String>> {
        let output = checked(run(
            &workspace.root,
            ["for-each-ref", "--count=512", "--format=%(refname:short)"],
        )?)?;
        Ok(output
            .split(|byte| *byte == b'\n')
            .filter_map(|line| std::str::from_utf8(line).ok())
            .filter(|name| !name.is_empty() && !name.chars().any(char::is_control))
            .map(str::to_owned)
            .collect())
    }

    fn verify_workspace(&self, workspace: &Workspace) -> io::Result<()> {
        if workspace.id.backend != self.id()
            || self.discover(&workspace.root)?.as_ref() != Some(workspace)
        {
            return Err(invalid("Git worktree identity changed or is unavailable"));
        }
        Ok(())
    }

    fn revision(&self, root: &Path, selector: &str) -> io::Result<Option<Revision>> {
        let commit = format!("{selector}^{{commit}}");
        let result = run(root, ["rev-parse", "--verify", "--end-of-options", &commit])?;
        if !result.status.success() && selector == "HEAD" {
            let reference = run(root, ["symbolic-ref", "--quiet", "HEAD"])?;
            if reference.status.success() {
                let name = plumbing::os_string(line(&reference.stdout))?;
                let args = [
                    OsString::from("show-ref"),
                    OsString::from("--verify"),
                    OsString::from("--quiet"),
                    name,
                ];
                if run(root, args)?.status.code() == Some(1) {
                    return Ok(None);
                }
            }
        }
        let id = object_id(line(&checked(result)?))?;
        Ok(Some(Revision {
            backend: self.id(),
            id,
        }))
    }
}

fn path_result<const N: usize>(root: &Path, args: [&str; N]) -> io::Result<PathBuf> {
    Ok(PathBuf::from(plumbing::os_string(line(&checked(run(
        root, args,
    )?)?))?))
}

fn joined<T>(task: std::thread::ScopedJoinHandle<'_, io::Result<T>>) -> io::Result<T> {
    task.join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// When Git last wrote the index. A file changed since then can have the times
/// that the index has.
fn index_written(workspace: &Workspace) -> Option<std::time::SystemTime> {
    workspace
        .id
        .identity
        .join("index")
        .symlink_metadata()
        .and_then(|metadata| metadata.modified())
        .ok()
}

fn read_tree_with_sizes(
    root: &Path,
    revision: Option<&Revision>,
) -> io::Result<(Tree, HashMap<String, u64>)> {
    let Some(revision) = revision else {
        return Ok((Tree::new(), HashMap::new()));
    };
    plumbing::tree_with_sizes(&checked(run(
        root,
        ["ls-tree", "--full-tree", "-r", "-z", "--long", &revision.id],
    )?)?)
}

fn read_tree(root: &Path, revision: Option<&Revision>) -> io::Result<Tree> {
    if let Some(revision) = revision {
        let bytes = checked(run(
            root,
            ["ls-tree", "--full-tree", "-r", "-z", &revision.id],
        )?)?;
        plumbing::tree(&bytes)
    } else {
        Ok(Tree::new())
    }
}

fn read_version(
    objects: &mut Objects,
    entry: Option<&ObjectEntry>,
) -> io::Result<Option<FileVersion>> {
    entry.map(|entry| objects.read(entry)).transpose()
}

pub(super) fn differs(left: Option<&FileVersion>, right: Option<&FileVersion>) -> Option<bool> {
    if [left, right]
        .into_iter()
        .flatten()
        .any(|side| matches!(side.content, Content::Unavailable(_)))
    {
        return None;
    }
    match (left, right) {
        (Some(left), Some(right)) if left.mode != right.mode => Some(true),
        (Some(left), Some(right)) => match (&left.content, &right.content) {
            (Content::Oversized { bytes: left }, Content::Oversized { bytes: right })
                if left == right =>
            {
                None
            }
            (Content::Gitlink { .. }, Content::Gitlink { .. }) => None,
            _ => Some(left != right),
        },
        _ => Some(left != right),
    }
}

pub(super) fn file_bytes(bytes: Arc<[u8]>) -> Content {
    if bytes.contains(&0) || std::str::from_utf8(&bytes).is_err() {
        Content::Binary(bytes)
    } else {
        Content::Text(bytes)
    }
}

pub(super) fn version_bytes(version: &FileVersion) -> usize {
    match &version.content {
        Content::Text(bytes) | Content::Binary(bytes) => bytes.len(),
        Content::Symlink(path) => path.as_os_str().len(),
        _ => 0,
    }
}

fn raw_bytes(version: Option<&FileVersion>) -> Option<&[u8]> {
    match &version?.content {
        Content::Text(bytes) | Content::Binary(bytes) => Some(bytes),
        _ => None,
    }
}

fn unique_paths<'a>(
    entries: impl Iterator<Item = (usize, &'a [u8])>,
) -> HashMap<&'a [u8], Option<usize>> {
    let mut result = HashMap::new();
    for (index, bytes) in entries {
        result
            .entry(bytes)
            .and_modify(|candidate| *candidate = None)
            .or_insert(Some(index));
    }
    result
}

pub(super) fn exact_renames(changes: &mut Vec<Change>) {
    let added = unique_paths(
        changes
            .iter()
            .enumerate()
            .filter(|(_, file)| file.kind == ChangeKind::Added)
            .filter_map(|(index, file)| {
                raw_bytes(file.working.as_ref()).map(|bytes| (index, bytes))
            }),
    );
    let deleted = unique_paths(
        changes
            .iter()
            .enumerate()
            .filter(|(_, file)| file.kind == ChangeKind::Deleted)
            .filter_map(|(index, file)| raw_bytes(file.base.as_ref()).map(|bytes| (index, bytes))),
    );
    let pairs = added
        .into_iter()
        .filter_map(|(bytes, next)| Some((next?, (*deleted.get(bytes)?)?)))
        .collect::<Vec<_>>();
    let mut removed = BTreeSet::new();
    for (next, old) in pairs {
        let path = changes[old].path.clone();
        let base = changes[old].base.take();
        let provenance = changes[old].provenance;
        let entry = &mut changes[next];
        entry.renamed_from = Some(path);
        entry.base = base;
        entry.kind = ChangeKind::Renamed;
        entry.provenance.staged |= provenance.staged;
        entry.provenance.unstaged |= provenance.unstaged;
        entry.provenance.incomplete |= provenance.incomplete;
        removed.insert(old);
    }
    let mut index = 0;
    changes.retain(|_| {
        let keep = !removed.contains(&index);
        index += 1;
        keep
    });
}
