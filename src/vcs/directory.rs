// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    io,
    path::{Path, PathBuf},
};

use tokio_util::sync::CancellationToken;

use super::{
    BackendId, Baseline, Capabilities, Comparison, FileVersion, Revision, VcsBackend, Workspace,
    WorkspaceId, WorkspaceLocation,
    checkpoint::{self, CaptureScope},
    snapshot::{CaptureRequest, Manifest},
};

pub(crate) const ID: &str = "directory";

pub struct DirectoryBackend;

impl VcsBackend for DirectoryBackend {
    fn id(&self) -> BackendId {
        BackendId(ID.into())
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::Compare
    }

    fn discover(&self, directory: &Path) -> io::Result<Option<Workspace>> {
        let root = directory.canonicalize()?;
        if !root.is_dir() {
            return Err(io::Error::other("choose a directory for filesystem review"));
        }
        Ok(Some(Workspace {
            id: WorkspaceId {
                backend: self.id(),
                identity: root.clone(),
            },
            root,
            script: None,
        }))
    }

    fn workspaces(&self, _workspace: &Workspace) -> io::Result<Vec<WorkspaceLocation>> {
        Ok(Vec::new())
    }

    fn resolve_base(&self, workspace: &Workspace, selector: &str) -> io::Result<Baseline> {
        self.verify(workspace)?;
        if !matches!(selector, "HEAD" | "directory") {
            return Err(io::Error::other(
                "choose a filesystem checkpoint to compare this directory",
            ));
        }
        Ok(Baseline {
            label: "Directory".into(),
            revision: None,
        })
    }

    fn read_revision_file(
        &self,
        _: &Workspace,
        _: &Revision,
        _: &Path,
    ) -> io::Result<Option<FileVersion>> {
        Err(io::Error::other(
            "filesystem directories use checkpoint files",
        ))
    }

    fn capture_snapshot(
        &self,
        workspace: &Workspace,
        request: &CaptureRequest<'_>,
        cancel: &CancellationToken,
    ) -> io::Result<Manifest> {
        Ok(
            checkpoint::capture(workspace, &CaptureScope::default(), request.limits, cancel)?
                .manifest,
        )
    }

    fn compare(
        &self,
        workspace: &Workspace,
        base: &Baseline,
        cancel: &CancellationToken,
    ) -> io::Result<Comparison> {
        self.verify(workspace)?;
        if cancel.is_cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Ok(Comparison {
            workspace: workspace.clone(),
            base: base.clone(),
            head: None,
            target: None,
            changes: Vec::new(),
            ignored: Vec::new(),
        })
    }
}

impl DirectoryBackend {
    fn verify(&self, workspace: &Workspace) -> io::Result<()> {
        if self.discover(&workspace.root)?.as_ref() != Some(workspace) {
            return Err(io::Error::other("directory workspace identity changed"));
        }
        Ok(())
    }

    pub(crate) fn source_paths(&self, workspace: &Workspace) -> io::Result<Vec<PathBuf>> {
        self.verify(workspace)?;
        const MAX_PATHS: usize = 100_000;
        let mut files = Vec::new();
        let walker = ignore::WalkBuilder::new(&workspace.root)
            .require_git(false)
            .git_exclude(false)
            .git_global(false)
            .hidden(false)
            .follow_links(false)
            .max_depth(Some(64))
            .filter_entry(|entry| {
                ![".git", ".jj", ".sl", ".hg", ".svn"]
                    .iter()
                    .any(|control| entry.file_name() == *control)
            })
            .build();
        for entry in walker.take(MAX_PATHS).filter_map(Result::ok) {
            if entry.file_type().is_some_and(|kind| kind.is_file())
                && let Ok(path) = entry.path().strip_prefix(&workspace.root)
            {
                files.push(path.to_owned());
            }
        }
        files.sort_unstable();
        Ok(files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_files_belong_to_a_plain_folder_and_control_folders_do_not() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        for path in [".hidden", ".github/check.yml", ".hg/store", "plain"] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "text\n").unwrap();
        }
        let workspace = DirectoryBackend.discover(&root).unwrap().unwrap();
        let mut paths = DirectoryBackend.source_paths(&workspace).unwrap();
        paths.sort();
        assert_eq!(
            paths,
            [".github/check.yml", ".hidden", "plain"].map(PathBuf::from)
        );
    }
}
