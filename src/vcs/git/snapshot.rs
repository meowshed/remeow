// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

use tokio_util::sync::CancellationToken;

use super::{
    GitBackend, WorkingTree, checked, plumbing, read_tree, run, verify_revision, worktree::Stamp,
};
use crate::vcs::{
    FileMode, Revision, Workspace, display_path,
    snapshot::{CaptureRequest, Manifest, OpaqueKind, SnapshotFile},
};

const MAX_PASSES: usize = 3;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct Candidate {
    sparse: bool,
    untracked: bool,
    gitlink: Option<String>,
}

#[derive(Debug, Eq, PartialEq)]
struct Inventory {
    head: Option<Revision>,
    paths: BTreeMap<PathBuf, Candidate>,
}

impl GitBackend {
    pub(super) fn capture(
        &self,
        workspace: &Workspace,
        request: &CaptureRequest<'_>,
        cancel: &CancellationToken,
        mut between_passes: impl FnMut(),
    ) -> io::Result<Manifest> {
        check_cancel(cancel)?;
        self.verify_workspace(workspace)?;
        let base = request.baseline;
        if let Some(revision) = base {
            verify_revision(workspace, revision)?;
        }
        let base_tree = read_tree(&workspace.root, base)?;

        for _ in 0..MAX_PASSES {
            check_cancel(cancel)?;
            self.verify_workspace(workspace)?;
            let tree = WorkingTree::open(&workspace.root)?;
            let identity = tree.identity()?;
            let first = self.inventory(&workspace.root)?;
            let observed = observe(&tree, &first, &base_tree, request, cancel, None);
            let (manifest, stamps) = match observed {
                Ok(observed) => observed,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
                Err(error) => return Err(error),
            };
            between_passes();
            let second = self.inventory(&workspace.root)?;
            if first != second {
                continue;
            }
            match observe(
                &tree,
                &second,
                &base_tree,
                request,
                cancel,
                Some((&manifest, &stamps)),
            ) {
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
                Err(error) => return Err(error),
            }
            self.verify_workspace(workspace)?;
            if second == self.inventory(&workspace.root)?
                && identity == WorkingTree::open(&workspace.root)?.identity()?
            {
                return Ok(manifest);
            }
        }
        Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "worktree changed during snapshot capture; retry when edits settle",
        ))
    }

    fn inventory(&self, root: &Path) -> io::Result<Inventory> {
        let head = self.revision(root, "HEAD")?;
        let head_tree = read_tree(root, head.as_ref())?;
        let index = plumbing::index(&checked(run(root, ["ls-files", "-v", "--stage", "-z"])?)?)?;
        let others = plumbing::paths(&checked(run(
            root,
            ["ls-files", "--others", "--exclude-standard", "-z"],
        )?)?)?;
        let mut paths = BTreeMap::<_, Candidate>::new();
        for (path, entry) in head_tree {
            let candidate = paths.entry(normalize(&path)).or_default();
            if entry.mode == FileMode::Gitlink {
                candidate.gitlink = Some(entry.oid);
            }
        }
        for (path, entry) in index {
            let candidate = paths.entry(normalize(&path)).or_default();
            candidate.sparse = entry.sparse;
            if let Some(object) = entry.object {
                candidate.gitlink = (object.mode == FileMode::Gitlink).then_some(object.oid);
            }
        }
        for path in others {
            paths.entry(normalize(&path)).or_default().untracked = true;
        }
        Ok(Inventory { head, paths })
    }
}

type Stamps = BTreeMap<PathBuf, Option<Stamp>>;

fn observe(
    tree: &WorkingTree,
    inventory: &Inventory,
    baseline: &plumbing::Tree,
    request: &CaptureRequest<'_>,
    cancel: &CancellationToken,
    expected: Option<(&Manifest, &Stamps)>,
) -> io::Result<(Manifest, Stamps)> {
    let mut paths = inventory
        .paths
        .keys()
        .chain(baseline.keys())
        .chain(request.retained_paths)
        .collect::<Vec<_>>();
    paths.sort_unstable();
    paths.dedup();
    if paths.len() > request.limits.paths {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "snapshot exceeds its path budget",
        ));
    }
    let mut manifest = Manifest::new();
    let mut stamps = Stamps::new();
    let mut remaining = request.limits.total_bytes;
    for path in paths {
        check_cancel(cancel)?;
        plumbing::validate_path(path)?;
        let (file, stamp) = if inventory.paths.contains_key(path) || baseline.contains_key(path) {
            let candidate = inventory.paths.get(path).cloned().unwrap_or_default();
            let gitlink = candidate.gitlink.or_else(|| {
                baseline
                    .get(path)
                    .filter(|entry| entry.mode == FileMode::Gitlink)
                    .map(|entry| entry.oid.clone())
            });
            let opaque = match gitlink {
                Some(oid) => Some((OpaqueKind::Gitlink, Some(oid))),
                None if candidate.untracked => Some((OpaqueKind::NestedRepository, None)),
                None => None,
            };
            tree.snapshot_entry(
                path,
                opaque,
                candidate.sparse,
                remaining.min(request.limits.file_bytes),
            )
            .map_err(|error| {
                io::Error::new(error.kind(), format!("{}: {error}", display_path(path)))
            })?
        } else {
            (SnapshotFile::Absent, None)
        };
        let bytes = file.retained_bytes();
        if bytes > request.limits.file_bytes {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                "snapshot file exceeds its content budget",
            ));
        }
        remaining = remaining.checked_sub(bytes).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::FileTooLarge,
                "snapshot exceeds its content budget",
            )
        })?;
        if let Some((before, identities)) = expected {
            if before.get(path) != Some(&file) || identities.get(path) != Some(&stamp) {
                return Err(io::ErrorKind::WouldBlock.into());
            }
        } else {
            manifest.insert(path.clone(), file);
            stamps.insert(path.clone(), stamp);
        }
    }
    Ok((manifest, stamps))
}

fn normalize(path: &Path) -> PathBuf {
    path.components().collect()
}

fn check_cancel(cancel: &CancellationToken) -> io::Result<()> {
    if cancel.is_cancelled() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, fs};

    use super::*;
    use crate::vcs::{VcsBackend, snapshot::CaptureLimits};

    #[test]
    fn retries_an_interleaved_edit_and_refuses_continuous_changes() {
        let directory = tempfile::tempdir().unwrap();
        checked(run(directory.path(), ["init"]).unwrap()).unwrap();
        let backend = GitBackend;
        let workspace = backend.discover(directory.path()).unwrap().unwrap();
        let path = workspace.root.join("file");
        fs::write(&path, "original").unwrap();
        let request = CaptureRequest {
            baseline: None,
            retained_paths: &BTreeSet::new(),
            limits: CaptureLimits::default(),
        };
        let cancel = CancellationToken::new();
        let mut writes = 0;
        let captured = backend
            .capture(&workspace, &request, &cancel, || {
                if writes == 0 {
                    fs::write(&path, "stabilized").unwrap();
                    fs::write(workspace.root.join("new"), "arrived").unwrap();
                }
                writes += 1;
            })
            .unwrap();
        assert_eq!(writes, 2);
        assert!(captured.contains_key(Path::new("new")));
        assert!(
            matches!(&captured[Path::new("file")], SnapshotFile::Regular { bytes, .. } if bytes.as_ref() == b"stabilized")
        );
        let error = backend
            .capture(&workspace, &request, &cancel, || {
                fs::write(&path, writes.to_string()).unwrap();
                writes += 1;
            })
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    }
}
