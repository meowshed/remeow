use super::{binding, directives, watch::Monitor};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use tokio_util::sync::CancellationToken;

use crate::{
    domain::WorkspaceVersion,
    review::Review,
    store::AgentBinding,
    vcs::{Baseline, Comparison, VcsBackend, WorkspaceLocation, git::GitBackend},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RepositoryRequest {
    Refresh,
    Base(String),
    Worktree(usize),
}

pub(crate) struct RepositoryView {
    pub comparison: Arc<Comparison>,
    pub review: Arc<Review>,
    pub worktrees: Vec<WorkspaceLocation>,
    pub refs: Vec<String>,
    pub files: Vec<PathBuf>,
    pub watch: Option<WatchRead>,
    pub directives: Option<directives::State>,
    pub binding: Option<AgentBinding>,
}

pub(crate) struct WatchRead {
    pub monitor: Arc<Monitor>,
    pub sequence: u64,
}

pub(crate) struct RepositoryScan {
    directory: PathBuf,
    baseline: Selection,
    previous: Option<PreviousView>,
}

struct PreviousView {
    comparison: Arc<Comparison>,
    review: Arc<Review>,
    monitor: Option<Arc<Monitor>>,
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
            previous: view
                .filter(|view| view.comparison.workspace.root == directory)
                .map(|view| PreviousView {
                    comparison: Arc::clone(&view.comparison),
                    review: Arc::clone(&view.review),
                    monitor: view.watch.as_ref().map(|watch| Arc::clone(&watch.monitor)),
                }),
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
        let previous = self
            .previous
            .filter(|view| view.comparison.workspace.id == workspace.id);
        let monitor = previous
            .as_ref()
            .and_then(|view| view.monitor.as_ref().filter(|watch| watch.reusable()))
            .map_or_else(|| Arc::new(Monitor::start(&workspace)), Arc::clone);
        let sequence = monitor.sequence();
        let base = match self.baseline {
            Selection::Resolve(selector) => backend.resolve_base(&workspace, &selector)?,
            Selection::Pinned(base) => base,
        };
        let comparison = backend.compare(&workspace, &base, cancel)?;
        let worktrees = backend.workspaces(&workspace)?;
        let prior = previous
            .as_ref()
            .map(|view| (view.comparison.as_ref(), view.review.as_ref()));
        let review = Review::refresh(&comparison, generation, cancel, prior)?;
        let refs = backend.completion_refs(&workspace).unwrap_or_default();
        let files = backend.source_paths(&workspace).unwrap_or_default();
        let mut directives = directives::State::load(&comparison, cancel);
        let binding = match binding::saved_agent(&workspace) {
            Ok(binding) => binding,
            Err(error) => {
                directives
                    .notice
                    .get_or_insert_with(|| format!("Agent binding: {error:#}"));
                None
            }
        };
        Ok(Some(RepositoryView {
            comparison: Arc::new(comparison),
            review: Arc::new(review),
            worktrees,
            refs,
            files,
            watch: Some(WatchRead { monitor, sequence }),
            directives: Some(directives),
            binding,
        }))
    }
}
