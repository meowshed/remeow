// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use super::{binding, directives, watch::Monitor};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

use crate::{
    config::Settings,
    domain::WorkspaceVersion,
    review::{Review, protection},
    store::{AgentBinding, CheckpointMetadata, DEFAULT_SESSION, Store, last_listing, save_listing},
    vcs::{
        BackendChoice, Baseline, ChangeKind, Comparison, VcsBackend, Workspace, WorkspaceId,
        WorkspaceLocation,
        checkpoint::Coverage,
        directory::DirectoryBackend,
        git::{CommitChoice, GitBackend, HistoricalSelection, Seen},
    },
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RepositoryRequest {
    Refresh,
    Base(String),
    Worktree(usize),
    OpenWorktree(PathBuf),
    ResumeWorkspace(Box<Workspace>),
    CreatedWorktree(Box<Workspace>),
    OpenFolder(PathBuf),
    Checkpoint(i64),
    Git,
    Historical(HistoricalSelection),
}

pub(crate) struct RepositoryView {
    pub comparison: Arc<Comparison>,
    pub review: Arc<Review>,
    pub worktrees: Vec<WorkspaceLocation>,
    pub project: Option<PathBuf>,
    pub refs: Vec<String>,
    pub commits: Vec<CommitChoice>,
    pub files: Arc<[PathBuf]>,
    pub watch: Option<WatchRead>,
    pub directives: Option<directives::State>,
    pub protections: Vec<protection::Entry>,
    pub binding: Option<AgentBinding>,
    pub linked_task: Option<crate::tracker::LinkedTask>,
    pub git_base: Baseline,
    /// What the comparison read, for the next one.
    pub seen: Arc<Seen>,
    pub checkpoint: Option<CheckpointView>,
    pub checkpoints: Vec<CheckpointChoice>,
    pub previous_handoff: Option<i64>,
    pub latest_delivery: Option<crate::store::QueueReceipt>,
    pub latest_round: Option<(i64, crate::store::RoundOutcome)>,
    pub pending_launch: Option<crate::store::PendingLaunch>,
    pub notice: Option<String>,
}

pub(crate) struct CheckpointView {
    pub id: i64,
    pub metadata: Option<CheckpointMetadata>,
    pub coverage: Coverage,
    pub unavailable: usize,
}

pub(crate) struct CheckpointChoice {
    pub id: i64,
    pub label: String,
}

pub(crate) struct WatchRead {
    pub monitor: Arc<Monitor>,
    pub sequence: u64,
}

pub(crate) struct RepositoryScan {
    directory: PathBuf,
    baseline: Selection,
    checkpoint: Option<i64>,
    historical: Option<HistoricalSelection>,
    previous: Option<PreviousView>,
    expected_workspace: Option<WorkspaceId>,
    require_workspace: bool,
    directory_mode: bool,
    backend_choice: BackendChoice,
    retained: Vec<super::worktree_navigation::Bookmark>,
    found: Option<UnboundedSender<Found>>,
    early: Option<super::watch::Early>,
}

/// The changed files before anything is read from them. Nobody can accept or send
/// one, because it is only a list.
pub(crate) struct Found {
    pub version: WorkspaceVersion,
    pub root: PathBuf,
    /// Otherwise it is the list of the last run.
    pub checked: bool,
    pub files: Vec<(PathBuf, ChangeKind)>,
}

struct PreviousView {
    comparison: Arc<Comparison>,
    review: Arc<Review>,
    monitor: Option<Arc<Monitor>>,
    seen: Arc<Seen>,
}

enum Selection {
    Resolve(String),
    Pinned(Baseline),
}

impl RepositoryScan {
    pub(super) fn directory(&self) -> &Path {
        &self.directory
    }

    pub(super) fn directory_mode(&self) -> bool {
        self.directory_mode
    }

    pub(in crate::app) fn new(
        directory: &Path,
        view: Option<&RepositoryView>,
        request: RepositoryRequest,
    ) -> io::Result<Self> {
        let current = view.map_or(directory, |view| view.comparison.workspace.root.as_path());
        let current_base = || {
            view.map_or_else(
                || Selection::Resolve("HEAD".into()),
                |view| Selection::Pinned(view.git_base.clone()),
            )
        };
        let directory_mode = view.is_some_and(|view| view.comparison.workspace.is_directory());
        let historical = match &request {
            RepositoryRequest::Historical(selection) => Some(selection.clone()),
            RepositoryRequest::Refresh => view.and_then(|view| {
                view.comparison
                    .target
                    .as_ref()
                    .map(|target| HistoricalSelection::Pinned {
                        base: view.comparison.base.clone(),
                        target: target.clone(),
                    })
            }),
            _ => None,
        };
        let (directory, baseline, checkpoint) = match request {
            RepositoryRequest::Refresh => (
                current,
                current_base(),
                view.and_then(|view| view.checkpoint.as_ref().map(|checkpoint| checkpoint.id)),
            ),
            RepositoryRequest::Base(revision) => (current, Selection::Resolve(revision), None),
            RepositoryRequest::Checkpoint(id) => (current, current_base(), Some(id)),
            RepositoryRequest::Git | RepositoryRequest::Historical(_) => {
                (current, current_base(), None)
            }
            RepositoryRequest::CreatedWorktree(workspace)
            | RepositoryRequest::ResumeWorkspace(workspace) => {
                return Ok(Self {
                    directory: workspace.root,
                    baseline: Selection::Resolve("HEAD".into()),
                    checkpoint: None,
                    historical: None,
                    previous: None,
                    expected_workspace: Some(workspace.id),
                    require_workspace: true,
                    directory_mode: false,
                    backend_choice: BackendChoice::Auto,
                    retained: Vec::new(),
                    found: None,
                    early: None,
                });
            }
            RepositoryRequest::OpenWorktree(path) => {
                return Ok(Self {
                    directory: current.join(path).canonicalize()?,
                    baseline: Selection::Resolve("HEAD".into()),
                    checkpoint: None,
                    historical: None,
                    previous: None,
                    expected_workspace: None,
                    require_workspace: true,
                    directory_mode: false,
                    backend_choice: BackendChoice::Auto,
                    retained: Vec::new(),
                    found: None,
                    early: None,
                });
            }
            RepositoryRequest::OpenFolder(path) => {
                return Ok(Self {
                    directory: current.join(path).canonicalize()?,
                    baseline: Selection::Resolve("directory".into()),
                    checkpoint: None,
                    historical: None,
                    expected_workspace: None,
                    previous: None,
                    require_workspace: false,
                    directory_mode: true,
                    backend_choice: BackendChoice::Auto,
                    retained: Vec::new(),
                    found: None,
                    early: None,
                });
            }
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
                    Selection::Pinned(view.git_base.clone())
                } else {
                    Selection::Resolve("HEAD".into())
                };
                (&*selected.root, baseline, None)
            }
        };
        Ok(Self {
            directory: directory.to_owned(),
            baseline,
            checkpoint,
            historical,
            expected_workspace: None,
            require_workspace: false,
            directory_mode,
            backend_choice: BackendChoice::Auto,
            retained: Vec::new(),
            found: None,
            early: None,
            previous: view
                .filter(|view| view.comparison.workspace.root == directory)
                .map(|view| PreviousView {
                    comparison: Arc::clone(&view.comparison),
                    review: Arc::clone(&view.review),
                    monitor: view.watch.as_ref().map(|watch| Arc::clone(&watch.monitor)),
                    seen: Arc::clone(&view.seen),
                }),
        })
    }

    /// Say what changed as soon as it is known.
    pub(super) fn watched_by(&mut self, early: super::watch::Early) {
        self.early = Some(early);
    }

    pub(super) fn report(&mut self, found: UnboundedSender<Found>) {
        self.found = Some(found);
    }

    pub(super) fn choose_backend(&mut self, choice: BackendChoice) {
        self.backend_choice = match self
            .expected_workspace
            .as_ref()
            .map(|id| id.backend.0.as_str())
        {
            Some("git") => BackendChoice::Git,
            Some("jj") => BackendChoice::Jj,
            Some("directory") => choice,
            Some(id) => BackendChoice::Script(id.into()),
            _ => choice,
        };
    }

    pub(super) fn restore(&mut self, views: Vec<super::worktree_navigation::Bookmark>) {
        self.retained = views;
    }

    pub(crate) fn load(
        mut self,
        generation: WorkspaceVersion,
        settings: &Settings,
        cancel: &CancellationToken,
    ) -> io::Result<Option<RepositoryView>> {
        if cancel.is_cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let workspace = if self.directory_mode {
            DirectoryBackend.discover(&self.directory)?
        } else {
            crate::vcs::configured_repository(&self.directory, self.backend_choice, settings)
                .map_err(io::Error::other)?
        };
        let Some(workspace) = workspace else {
            if self.require_workspace {
                return Err(io::Error::other("selected worktree is no longer available"));
            }
            return Ok(None);
        };
        let backend = workspace.backend();
        let storage = &settings.storage;
        if self
            .expected_workspace
            .as_ref()
            .is_some_and(|expected| expected != &workspace.id)
        {
            return Err(io::Error::other(
                "created worktree identity changed before it could be opened",
            ));
        }
        let report = |checked, files| {
            if let Some(found) = &self.found {
                // Without a receiver the program is about to end.
                let _ = found.send(Found {
                    version: generation,
                    root: workspace.root.clone(),
                    checked,
                    files,
                });
            }
        };
        // Only a comparison of the working tree is the same the next time.
        let lists = workspace.is_git() && self.historical.is_none() && self.checkpoint.is_none();
        if lists
            && self.found.is_some()
            && let Some(files) = last_listing(&workspace)
            && !files.is_empty()
        {
            report(false, files);
        }
        let mut saved_checkpoint = None;
        if let Some(saved) = std::mem::take(&mut self.retained)
            .into_iter()
            .find(|view| view.matches(&workspace))
        {
            let base_available = saved
                .base
                .revision
                .as_ref()
                .is_none_or(|base| backend.resolve_base(&workspace, &base.id).is_ok());
            if base_available {
                self.baseline = Selection::Pinned(saved.base);
                saved_checkpoint = saved.checkpoint;
            }
        }
        let previous = self
            .previous
            .filter(|view| view.comparison.workspace.id == workspace.id);
        let monitor = previous
            .as_ref()
            .and_then(|view| view.monitor.as_ref().filter(|watch| watch.reusable()))
            .cloned()
            .or_else(|| {
                self.early
                    .and_then(|early| early.take(&workspace))
                    .map(Arc::new)
            })
            .unwrap_or_else(|| Arc::new(Monitor::start(&workspace)));
        let sequence = monitor.sequence();
        let base = match self.baseline {
            Selection::Resolve(selector) => backend.resolve_base(&workspace, &selector)?,
            Selection::Pinned(base) => base,
        };
        let store = match Store::existing(&workspace) {
            Ok(store) => store,
            Err(error) if self.checkpoint.is_some() => return Err(io::Error::other(error)),
            Err(_) => None,
        };
        let mut restored = if let (Some(store), Some(id)) = (&store, saved_checkpoint) {
            store
                .checkpoint_snapshots(DEFAULT_SESSION)
                .ok()
                .filter(|items| items.iter().any(|item| item.id == id))
                .map(|_| id)
        } else {
            None
        };
        if self.directory_mode
            && self.checkpoint.is_none()
            && let Some(store) = &store
        {
            for snapshot in store
                .checkpoint_snapshots(DEFAULT_SESSION)
                .map_err(io::Error::other)?
                .into_iter()
                .rev()
            {
                if store
                    .checkpoint_metadata(DEFAULT_SESSION, snapshot.id)
                    .map_err(io::Error::other)?
                    .is_some()
                {
                    restored = Some(snapshot.id);
                    break;
                }
            }
        }
        // The workspace answers all of these at the same time.
        let (compared, around) = std::thread::scope(|scope| {
            let around = scope.spawn(|| Around::read(&workspace));
            let compared = (|| -> io::Result<_> {
                Ok(if let Some(selection) = self.historical {
                    if !workspace.is_git() {
                        return Err(io::Error::other(
                            "Historical revision comparisons currently require Git",
                        ));
                    }
                    (
                        GitBackend.historical(&workspace, &selection, cancel)?,
                        None,
                        Seen::default(),
                    )
                } else if let Some(id) = self.checkpoint.or(restored) {
                    let store = store
                        .as_ref()
                        .ok_or_else(|| io::Error::other("No checkpoints saved in this worktree"))?;
                    let observed = store
                        .compare_checkpoint(
                            DEFAULT_SESSION,
                            id,
                            &storage.scope,
                            storage.capture,
                            cancel,
                        )
                        .map_err(io::Error::other)?;
                    (
                        observed.comparison,
                        Some(CheckpointView {
                            id,
                            metadata: observed.metadata,
                            coverage: observed.coverage,
                            unavailable: observed.unavailable,
                        }),
                        Seen::default(),
                    )
                } else {
                    let seen = previous.as_ref().map(|view| view.seen.as_ref());
                    let report = |files| report(true, files);
                    let (comparison, seen) = if workspace.is_git() {
                        GitBackend.compare_after(&workspace, &base, seen, Some(&report), cancel)?
                    } else {
                        (backend.compare(&workspace, &base, cancel)?, Seen::default())
                    };
                    (comparison, None, seen)
                })
            })();
            (compared, around.join())
        });
        let around = around.unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        let (comparison, checkpoint, seen) = compared?;
        let mut checkpoints = Vec::new();
        let mut previous_handoff = None;
        let mut latest_delivery = None;
        let mut latest_round = None;
        let mut pending_launch = None;
        if let Some(store) = &store {
            latest_delivery = store
                .queued_handoffs(DEFAULT_SESSION)
                .map_err(io::Error::other)?
                .pop();
            pending_launch = store.pending_launch().map_err(io::Error::other)?;
            latest_round = store
                .latest_round(DEFAULT_SESSION)
                .map_err(io::Error::other)?;
            previous_handoff = store
                .previous_iteration(DEFAULT_SESSION)
                .map_err(io::Error::other)?
                // A review counts from the moment it was sent. The agent may
                // not have confirmed it yet.
                .max(latest_delivery.as_ref().map(|sent| sent.snapshot_id));
            for snapshot in store
                .checkpoint_snapshots(DEFAULT_SESSION)
                .map_err(io::Error::other)?
                .into_iter()
                .rev()
            {
                let metadata = store
                    .checkpoint_metadata(DEFAULT_SESSION, snapshot.id)
                    .map_err(io::Error::other)?;
                checkpoints.push(CheckpointChoice {
                    id: snapshot.id,
                    label: metadata.map_or_else(
                        || format!("Snapshot {}", snapshot.id),
                        |metadata| metadata.label,
                    ),
                });
            }
        }
        let worktrees = around.worktrees?;
        let mut notice = (workspace.id.backend.0 == "jj")
            .then(|| {
                crate::vcs::jujutsu::JujutsuBackend
                    .checkout_notice(&workspace, comparison.head.as_ref())
            })
            .flatten();
        let prior = previous
            .as_ref()
            .map(|view| (view.comparison.as_ref(), view.review.as_ref()));
        let review = Review::refresh(&comparison, generation, cancel, prior)?;
        let files = match around.files {
            Ok(files) => files.into(),
            Err(error) => {
                if workspace.script.is_some() {
                    notice = Some(format!("Workspace inventory unavailable: {error}"));
                }
                Arc::from([])
            }
        };
        let mut directives = directives::State::load(&comparison, cancel);
        let protections = if comparison.historical() {
            Vec::new()
        } else {
            match protection::load(&workspace, cancel) {
                Ok(entries) => entries,
                Err(error) => {
                    directives
                        .notice
                        .get_or_insert_with(|| format!("Protected code: {error:#}"));
                    Vec::new()
                }
            }
        };
        let binding = match binding::saved_agent(&workspace) {
            Ok(binding) => binding,
            Err(error) => {
                directives
                    .notice
                    .get_or_insert_with(|| format!("Agent: {error:#}"));
                None
            }
        };
        let linked_task = match store.as_ref().map(Store::linked_task).transpose() {
            Ok(task) => task.flatten(),
            Err(error) => {
                directives
                    .notice
                    .get_or_insert_with(|| format!("Linked issue: {error:#}"));
                None
            }
        };
        if lists && checkpoint.is_none() {
            let listing = |comparison: &Comparison| -> Vec<_> {
                let changes = comparison.changes.iter();
                changes
                    .map(|change| (change.path.clone(), change.kind))
                    .collect()
            };
            let files = listing(&comparison);
            if previous
                .as_ref()
                .is_none_or(|view| listing(&view.comparison) != files)
            {
                // The next start is only slower without it.
                let _ = save_listing(&workspace, &files);
            }
        }
        Ok(Some(RepositoryView {
            comparison: Arc::new(comparison),
            review: Arc::new(review),
            worktrees,
            project: around.project,
            refs: around.refs,
            commits: around.commits,
            files,
            watch: Some(WatchRead { monitor, sequence }),
            directives: Some(directives),
            protections,
            binding,
            linked_task,
            git_base: base,
            seen: Arc::new(seen),
            checkpoint,
            checkpoints,
            previous_handoff,
            latest_delivery,
            latest_round,
            pending_launch,
            notice,
        }))
    }
}

/// What a view shows besides the comparison.
struct Around {
    worktrees: io::Result<Vec<WorkspaceLocation>>,
    project: Option<PathBuf>,
    refs: Vec<String>,
    commits: Vec<CommitChoice>,
    files: io::Result<Vec<PathBuf>>,
}

impl Around {
    fn read(workspace: &Workspace) -> Self {
        std::thread::scope(|scope| {
            let worktrees = scope.spawn(|| workspace.backend().workspaces(workspace));
            let project = scope.spawn(|| match workspace.id.backend.0.as_str() {
                "git" => GitBackend.common_dir(workspace).ok(),
                "jj" => crate::vcs::jujutsu::JujutsuBackend
                    .project_root(workspace)
                    .ok(),
                _ => None,
            });
            let refs = scope.spawn(|| match workspace.id.backend.0.as_str() {
                "git" => GitBackend.completion_refs(workspace).unwrap_or_default(),
                "jj" => crate::vcs::jujutsu::JujutsuBackend
                    .completion_revisions(workspace)
                    .unwrap_or_default(),
                _ => Vec::new(),
            });
            let commits = scope.spawn(|| {
                if workspace.is_git() {
                    GitBackend.recent_commits(workspace).unwrap_or_default()
                } else {
                    Vec::new()
                }
            });
            let files = workspace.source_paths();
            Self {
                worktrees: done(worktrees),
                project: done(project),
                refs: done(refs),
                commits: done(commits),
                files,
            }
        })
    }
}

fn done<T>(task: std::thread::ScopedJoinHandle<'_, T>) -> T {
    task.join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}
