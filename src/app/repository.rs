use std::{
    io,
    path::{Path, PathBuf},
};

use tokio_util::sync::CancellationToken;

use crate::{
    domain::WorkspaceVersion,
    review::Review,
    vcs::{Baseline, Comparison, VcsBackend, WorkspaceLocation, git::GitBackend},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RepositoryRequest {
    Refresh,
    Base(String),
    Worktree(usize),
}

pub(crate) struct RepositoryView {
    pub comparison: Comparison,
    pub review: Review,
    pub worktrees: Vec<WorkspaceLocation>,
    pub refs: Vec<String>,
    pub files: Vec<PathBuf>,
}

pub(crate) struct RepositoryScan {
    directory: PathBuf,
    baseline: Selection,
}

enum Selection {
    Resolve(String),
    Pinned(Baseline),
}

impl RepositoryScan {
    pub(super) fn directory(&self) -> &Path {
        &self.directory
    }

    pub(in crate::app) fn new(
        directory: &Path,
        view: Option<&RepositoryView>,
        request: RepositoryRequest,
    ) -> io::Result<Self> {
        let current = view.map_or(directory, |view| view.comparison.workspace.root.as_path());
        let (directory, baseline) = match request {
            RepositoryRequest::Refresh => (
                current,
                view.map_or_else(
                    || Selection::Resolve("HEAD".into()),
                    |view| Selection::Pinned(view.comparison.base.clone()),
                ),
            ),
            RepositoryRequest::Base(revision) => (current, Selection::Resolve(revision)),
            RepositoryRequest::Worktree(number) => {
                let unavailable =
                    || io::Error::other("Choose an available worktree from :worktrees");
                let view = view.ok_or_else(unavailable)?;
                let selected = number
                    .checked_sub(1)
                    .and_then(|index| view.worktrees.get(index))
                    .filter(|tree| tree.available)
                    .ok_or_else(unavailable)?;
                let baseline = if selected.root == current {
                    Selection::Pinned(view.comparison.base.clone())
                } else {
                    Selection::Resolve("HEAD".into())
                };
                (&*selected.root, baseline)
            }
        };
        Ok(Self {
            directory: directory.to_owned(),
            baseline,
        })
    }

    pub(crate) fn load(
        self,
        generation: WorkspaceVersion,
        cancel: &CancellationToken,
    ) -> io::Result<Option<RepositoryView>> {
        let backend = GitBackend;
        if cancel.is_cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let Some(workspace) = backend.discover(&self.directory)? else {
            return Ok(None);
        };
        let base = match self.baseline {
            Selection::Resolve(selector) => backend.resolve_base(&workspace, &selector)?,
            Selection::Pinned(base) => base,
        };
        let comparison = backend.compare(&workspace, &base, cancel)?;
        let worktrees = backend.workspaces(&workspace)?;
        let review = Review::build(&comparison, generation, cancel)?;
        let refs = backend.completion_refs(&workspace).unwrap_or_default();
        let files = backend.source_paths(&workspace).unwrap_or_default();
        Ok(Some(RepositoryView {
            comparison,
            review,
            worktrees,
            refs,
            files,
        }))
    }
}
