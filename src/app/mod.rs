// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

pub(crate) mod activity;
pub(crate) mod artifacts;
pub(crate) mod auxiliary;
pub(crate) mod binding;
pub(crate) mod caret;
pub(crate) mod checkpoints;
pub(crate) mod checks;
mod chord;
mod colors;
mod commands;
pub(crate) mod composer;
pub(crate) mod conversations;
pub(crate) mod dashboard;
pub(crate) mod directives;
mod discard;
pub(crate) mod explore;
pub(crate) mod file_list;
pub(crate) mod handoff;
pub(crate) mod help;
pub(crate) mod hierarchy;
pub(crate) mod historical;
pub(crate) mod jumps;
pub(crate) mod language;
pub(crate) mod launch;
pub(crate) mod layout;
pub(crate) mod live_status;
pub(crate) mod markdown;
pub(crate) mod menu;
pub(crate) mod message;
pub(crate) mod needs;
mod pointer;
mod prompt;
mod protection;
pub(crate) mod references;
pub(crate) mod reject;
pub(crate) mod repository;
pub(crate) mod risk;
pub(crate) mod rounds;
pub mod runtime;
pub(crate) mod search;
pub(crate) mod source_search;
mod speak;
pub(crate) mod theme_picker;
pub(crate) mod tracker;
pub(crate) mod undo;
pub(crate) mod viewport;
pub(crate) mod watch;
pub mod workers;
pub(crate) mod workspace_sessions;
pub(crate) mod worktree_navigation;
pub(crate) mod worktree_tasks;

use std::{
    io,
    path::{Path, PathBuf},
};

use crossterm::event::{Event, KeyEventKind};
use tokio::time::Instant;

use crate::{
    config::Settings,
    domain::{Ticket, WorkspaceVersion},
    review::ReviewView,
};
use chord::Chord;
use explore::Explore;
pub use repository::RepositoryRequest;
use repository::{RepositoryScan, RepositoryView};

pub(crate) use pointer::{Hit, HitMap};
pub use prompt::Prompt;
pub(crate) const MIN_PAIRED_WIDTH: u16 = 72;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum Pane {
    #[default]
    Main,
    Sidebar,
    Context,
    Drawer,
}

impl Pane {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Main => "Main",
            Self::Sidebar => "Sidebar",
            Self::Context => "Context",
            Self::Drawer => "Drawer",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Normal,
    Visual,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Modal {
    Menu(Box<menu::Dialog>),
    Hierarchy,
    Themes(Box<theme_picker::Picker>),
    Help(help::Dialog),
    DiscardDraft(Box<Modal>),
    Prompt(Prompt),
    Activity(activity::Dialog),
    ReviewInfo {
        offset: usize,
        /// The paths and IDs are shown.
        open: bool,
    },
    Worktrees(worktree_navigation::Picker),
    WorkspaceSession(workspace_sessions::Dialog),
    Dashboard,
    Round(Box<rounds::Dialog>),
    Checks,
    References,
    Artifacts(artifacts::Dialog),
    AgentTarget {
        selected: Option<PathBuf>,
        path: String,
    },
    AgentStatus {
        selected: usize,
    },
    /// The worktrees that wait for the reviewer.
    Needs {
        selected: usize,
    },
    Launch(launch::Dialog),
    WorktreeTask(worktree_tasks::Dialog),
    Tracker(Box<tracker::Dialog>),
    Integrations {
        offset: usize,
    },
    AgentPending,
    AgentPreview(Box<binding::Preview>),
    Handoff(handoff::Dialog),
    Conversation(conversations::Dialog),
    CompareAgainst {
        selected: usize,
    },
    Historical(Box<historical::Dialog>),
    CheckpointName(String),
    Reject(reject::Dialog),
    Protections {
        selected: usize,
    },
    ProtectionEvidence {
        selected: usize,
        offset: usize,
    },
    Picker,
    Risk(risk::Panel),
    Markdown(markdown::Picker),
    LanguageLoading,
    LanguagePreview {
        offset: u16,
    },
    LanguageHover {
        text: String,
        offset: usize,
    },
    SourceSearch(Box<source_search::Dialog>),
    Basket {
        selected: usize,
        rows: Vec<explore::BasketRow>,
    },
    DirectiveDraft(Box<directives::Draft>),
    Directives {
        selected: usize,
        matching: Option<Box<directives::Capture>>,
    },
    DirectiveHistoryLoading(String),
    DirectiveHistory {
        history: Box<directives::History>,
        offset: usize,
        candidate: usize,
    },
    AcceptSection {
        ids: Vec<String>,
        skipped: usize,
        generation: WorkspaceVersion,
        path: PathBuf,
        section: markdown::Acceptance,
    },
    ConfigError {
        message: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Update {
    Unchanged,
    Redraw,
    Quit,
    Repository(RepositoryRequest),
    ReloadConfig,
    MouseCapture(bool),
    /// Turn the screen reader mode on or off.
    ScreenReader(bool),
    /// Save the color scheme for the next start.
    RememberScheme(String),
    RememberKeys(crate::config::KeySet),
    Explore(explore::Request),
    Search(search::Work),
    Language(language::Work),
    Editor(explore::EditorRequest),
    Directive(directives::Request),
    Agent(Box<binding::Request>),
    Handoff(Box<handoff::Request>),
    Checkpoint(Box<checkpoints::Request>),
    Round(Box<rounds::Request>),
    Reject(Box<reject::Request>),
    Conversation(Box<conversations::Request>),
    ConversationRefresh,
    DashboardRefresh,
    Checks,
    OpenLink(String),
    Yank(String),
    InspectArtifact(i64),
    OpenArtifact(crate::vcs::Workspace, i64),
    References,
    Launch(Box<launch::Request>),
    WorktreeTask(Box<worktree_tasks::Request>),
    WorkspaceSession(Box<workspace_sessions::Work>),
    Tracker(Box<tracker::Request>),
}

pub struct App {
    pub(crate) carets: caret::State,
    pub(crate) reading_view: viewport::State,
    pub(crate) workspace: PathBuf,
    pub(crate) backend_choice: crate::vcs::BackendChoice,
    pub(crate) repository: Option<RepositoryView>,
    pub(crate) review: ReviewView,
    pub(crate) paired_requested: bool,
    pub(crate) auxiliary: auxiliary::Auxiliary,
    pub(crate) explore: Explore,
    pub(crate) search: search::State,
    pub(crate) jumps: jumps::History,
    pub(crate) pending_jump: Option<(jumps::Record, bool)>,
    pub(crate) language: language::State,
    pub(crate) hierarchy: hierarchy::State,
    pub(crate) risk: risk::State,
    pub(crate) directives: directives::State,
    pub(crate) binding_ticket: Option<Ticket>,
    pub(crate) launch_ticket: Option<Ticket>,
    pub(crate) editor_ticket: Option<Ticket>,
    pub(crate) live_view: Option<historical::LiveView>,
    pub(crate) external_draft: Option<composer::ExternalDraft>,
    pub(crate) composer_notice: Option<String>,
    pub(crate) worktree_task_ticket: Option<Ticket>,
    pub(crate) worktree_task_notice: Option<String>,
    pub(crate) pending_task: Option<worktree_tasks::PendingTask>,
    pub(crate) tracker: tracker::State,
    pub(crate) launch_notice: Option<String>,
    /// The kept task of an agent that is starting.
    pub(crate) start_draft: Option<composer::RetainedDraft>,
    pub(crate) binding_notice: Option<String>,
    pub(crate) chat: conversations::State,
    pub(crate) handoff_ticket: Option<Ticket>,
    pub(crate) handoff_check: Option<Ticket>,
    /// Connecting an agent began in the window that sends a review.
    /// Holds the agent that was connected before, or zero.
    pub(crate) send_after_agent: Option<i64>,
    pub(crate) handoff_notice: Option<String>,
    pub(crate) checkpoint_ticket: Option<Ticket>,
    pub(crate) round_ticket: Option<Ticket>,
    pub(crate) round_notice: Option<String>,
    /// Open the end of the review again when everything is accepted.
    finish_after_accept: bool,
    pub(crate) checkpoint_notice: Option<String>,
    pub(crate) reject_ticket: Option<Ticket>,
    pub(crate) reject_preview: Option<std::sync::Arc<crate::review::reject::Plan>>,
    reattach_directive: Option<(String, u64)>,
    draft_retry: Option<Box<directives::Draft>>,
    pub(crate) undo: undo::State,
    /// Comments that were closed before they were saved.
    pub(crate) drafts: Vec<directives::Kept>,
    /// What the message about a kept draft opens.
    pub(crate) continue_draft: Option<crate::config::invocation::Invocation>,
    pub(crate) repository_notice: Option<String>,
    /// The first review is on its way.
    pub(crate) first_read: bool,
    /// The list that is shown until the first review is there.
    pub(crate) found: Option<repository::Found>,
    /// Where a scan sends this list.
    pub(crate) found_sender: Option<tokio::sync::mpsc::UnboundedSender<repository::Found>>,
    pub(crate) early_monitor: Option<watch::Early>,
    /// The last read of the workspace failed and the notice says why.
    pub(crate) repository_failed: bool,
    pub(crate) navigation: worktree_navigation::History,
    pub(crate) sessions: workspace_sessions::State,
    pub(crate) dashboard: dashboard::Dashboard,
    pub(crate) checks: checks::Checks,
    pub(crate) references: references::References,
    pub(crate) artifacts: artifacts::Artifacts,
    pub(crate) live_status: live_status::LiveStatus,
    /// The worktree whose need is opened as soon as it is there.
    pub(crate) needs_next: Option<std::path::PathBuf>,
    pub(crate) activity: activity::Log,
    colors: colors::Colors,
    repository_version: WorkspaceVersion,
    pub(crate) focus: Pane,
    pub(crate) mode: Mode,
    pub(crate) modal: Option<Modal>,
    pub(crate) zoom: bool,
    chord: Option<Chord>,
    /// What the last key could not do. The next key clears it.
    pub(crate) key_notice: Option<String>,
    /// The event that waited for the user at the last input.
    pub(crate) attention_seen: Option<message::Attention>,
    /// The result in the previous frame.
    pub(crate) result_seen: Option<String>,
    interrupt_at: Option<Instant>,
    pub(crate) hits: HitMap,
    drag: Option<pointer::Drag>,
    sidebar_size: Option<u16>,
    context_size: Option<u16>,
    drawer_size: Option<u16>,
    /// The part of the base column side by side, in 1/10000.
    column_share: Option<u32>,
    pub(crate) settings: Settings,
    pub(crate) truecolor: bool,
    pub(crate) colors_enabled: bool,
    terminal_no_color: bool,
    terminal_dumb: bool,
    pub(crate) indexed_colors: bool,
    pub(crate) config_notice: Option<String>,
    sidebar: bool,
    context: bool,
    drawer: bool,
    width: u16,
    height: u16,
}

impl App {
    pub fn new(workspace: impl AsRef<Path>, width: u16, height: u16) -> Self {
        Self {
            backend_choice: crate::vcs::BackendChoice::Auto,
            workspace: workspace.as_ref().to_owned(),
            repository: None,
            review: ReviewView::default(),
            paired_requested: false,
            auxiliary: auxiliary::Auxiliary::default(),
            explore: Explore::default(),
            carets: caret::State::default(),
            key_notice: None,
            attention_seen: None,
            result_seen: None,
            interrupt_at: None,
            reading_view: viewport::State::default(),
            search: search::State::default(),
            jumps: jumps::History::default(),
            pending_jump: None,
            language: language::State::default(),
            hierarchy: hierarchy::State::default(),
            risk: risk::State::default(),
            directives: directives::State::default(),
            binding_ticket: None,
            launch_ticket: None,
            editor_ticket: None,
            live_view: None,
            external_draft: None,
            composer_notice: None,
            worktree_task_ticket: None,
            worktree_task_notice: None,
            tracker: tracker::State::default(),
            pending_task: None,
            launch_notice: None,
            start_draft: None,
            binding_notice: None,
            handoff_ticket: None,
            handoff_check: None,
            send_after_agent: None,
            chat: conversations::State::default(),
            handoff_notice: None,
            checkpoint_ticket: None,
            round_ticket: None,
            round_notice: None,
            finish_after_accept: false,
            checkpoint_notice: None,
            reject_ticket: None,
            reject_preview: None,
            reattach_directive: None,
            draft_retry: None,
            undo: undo::State::default(),
            drafts: Vec::new(),
            continue_draft: None,
            repository_notice: None,
            repository_failed: false,
            first_read: false,
            found: None,
            found_sender: None,
            early_monitor: None,
            navigation: worktree_navigation::History::default(),
            sessions: workspace_sessions::State::default(),
            dashboard: dashboard::Dashboard::default(),
            checks: checks::Checks::default(),
            references: references::References::default(),
            artifacts: artifacts::Artifacts::default(),
            live_status: live_status::LiveStatus::default(),
            needs_next: None,
            activity: activity::Log::default(),
            colors: colors::Colors::default(),
            repository_version: WorkspaceVersion::default(),
            focus: Pane::Main,
            mode: Mode::Normal,
            modal: None,
            zoom: false,
            chord: None,
            hits: HitMap::default(),
            drag: None,
            sidebar_size: None,
            context_size: None,
            drawer_size: None,
            column_share: None,
            settings: Settings::default(),
            truecolor: false,
            colors_enabled: true,
            terminal_no_color: false,
            terminal_dumb: false,
            indexed_colors: false,
            config_notice: None,
            sidebar: false,
            context: false,
            drawer: false,
            width,
            height,
        }
    }

    pub fn configure(&mut self, settings: Settings, truecolor: bool) {
        self.configure_terminal(settings, truecolor, truecolor, false, false);
    }

    pub(crate) fn configure_terminal(
        &mut self,
        settings: Settings,
        truecolor: bool,
        indexed: bool,
        no_color: bool,
        dumb: bool,
    ) {
        if self.settings.keymap != settings.keymap {
            self.chord = None;
        }
        self.settings = settings;
        if matches!(self.modal, Some(Modal::Themes(_))) {
            self.modal = None;
        }
        self.terminal_no_color = no_color;
        self.terminal_dumb = dumb;
        use crate::config::ColorDepth;
        let depth = self.settings.theme.color_depth;
        self.truecolor = match depth {
            ColorDepth::Auto => truecolor,
            ColorDepth::Truecolor => true,
            _ => false,
        };
        self.indexed_colors = self.truecolor
            || depth == ColorDepth::Ansi256
            || (depth == ColorDepth::Auto && indexed);
        self.colors_enabled = self.settings.theme.colors_enabled(no_color, dumb);
        self.language.notice = None;
        self.refresh_risk_filter();
        self.invalidate_rendered_context();
    }

    pub(crate) fn scan(
        &mut self,
        request: RepositoryRequest,
    ) -> io::Result<(RepositoryScan, WorkspaceVersion)> {
        let refreshing = matches!(&request, RepositoryRequest::Refresh);
        let resuming = matches!(&request, RepositoryRequest::ResumeWorkspace(_));
        self.sessions.attaching = self.sessions.detached
            && matches!(
                &request,
                RepositoryRequest::OpenWorktree(_)
                    | RepositoryRequest::Worktree(_)
                    | RepositoryRequest::CreatedWorktree(_)
            );
        if !resuming {
            self.sessions.pending = None;
        }
        let mut scan = RepositoryScan::new(&self.workspace, self.repository.as_ref(), request)?;
        scan.choose_backend(self.backend_choice.clone());
        if self.repository.is_none()
            && let Some(sender) = &self.found_sender
        {
            scan.report(sender.clone());
        }
        if let Some(early) = self.early_monitor.take() {
            scan.watched_by(early);
        }
        if let Some(retained) = self.sessions.retained() {
            scan.restore(retained);
        } else if self
            .repository
            .as_ref()
            .is_none_or(|view| view.comparison.workspace.root != scan.directory())
            && !scan.directory_mode()
        {
            scan.restore(self.navigation.retained_views(self.repository.is_none()));
        }
        if resuming
            || scan.directory() != self.workspace
            || self.repository.as_ref().is_some_and(|view| {
                view.comparison.workspace.is_directory() != scan.directory_mode()
            })
        {
            self.repository_version.session += 1;
            self.tracker.ticket = None;
            if matches!(self.modal, Some(Modal::Tracker(_))) {
                self.modal = None;
            }
        }
        self.reject_preview = None;
        self.close_picker();
        self.repository_version.generation += 1;
        self.explore.read = None;
        if !refreshing {
            self.chord = None;
        }
        self.invalidate_rendered_context();
        self.repository_failed = false;
        self.first_read = self.repository.is_none();
        self.repository_notice = Some(if self.repository.is_some() {
            "Refreshing workspace…".into()
        } else {
            "Reading workspace…".into()
        });
        Ok((scan, self.repository_version))
    }

    pub(crate) fn scanned(&mut self, result: io::Result<Option<RepositoryView>>) {
        let outdated = matches!(&result, Ok(Some(view))
            if view.review.generation != self.repository_version);
        if !outdated {
            self.first_read = false;
            self.found = None;
        }
        self.handoff_outdated();
        self.invalidate_rendered_context();
        match result {
            Ok(Some(mut view)) => {
                if outdated {
                    return;
                }
                let resumed = self.install_workspace_session(&view.comparison.workspace);
                let attaching = std::mem::take(&mut self.sessions.attaching);
                let same_workspace = !resumed
                    && !attaching
                    && self.repository.as_ref().is_some_and(|old| {
                        old.comparison.workspace.id == view.comparison.workspace.id
                    });
                let historical = view.comparison.historical();
                let previous_historical = self.historical();
                if same_workspace && historical && !previous_historical {
                    self.save_live_view();
                }
                let live_model = if same_workspace && !historical && previous_historical {
                    self.restore_live_view(&view.comparison.workspace.id)
                } else {
                    None
                };
                if !same_workspace {
                    self.live_view = None;
                }
                if !same_workspace
                    || self.repository.as_ref().is_some_and(|old| {
                        old.comparison.base != view.comparison.base
                            || old.checkpoint.as_ref().map(|checkpoint| checkpoint.id)
                                != view.checkpoint.as_ref().map(|checkpoint| checkpoint.id)
                    })
                {
                    self.chord = None;
                }
                if !same_workspace {
                    if !resumed && !attaching && !previous_historical {
                        self.remember_worktree();
                    }
                    self.activity.clear_workspace();
                    self.explore = Explore::default();
                    self.jumps = jumps::History::default();
                    self.pending_jump = None;
                    self.carets = caret::State::default();
                    self.zoom = false;
                    let files = std::mem::take(&mut self.auxiliary.files);
                    self.auxiliary = auxiliary::Auxiliary::default();
                    self.auxiliary.files = files.moved(
                        self.repository
                            .as_ref()
                            .map_or(&self.workspace, |old| &old.comparison.workspace.root),
                        &view.comparison.workspace.root,
                    );
                    self.search.quickfix = None;
                    self.directives = directives::State::default();
                    self.reattach_directive = None;
                    self.draft_retry = None;
                    self.undo = undo::State::default();
                    self.drafts.clear();
                    self.handoff_notice = None;
                    self.chat = conversations::State::default();
                    if matches!(self.modal, Some(Modal::Conversation(_))) {
                        self.modal = None;
                    }
                    self.checkpoint_notice = None;
                    self.mode = Mode::Normal;
                } else if self.explore.mode == explore::MajorMode::Review
                    && let Some(error) = self.explore.editor_error.take()
                {
                    self.explore.notice = Some(error);
                }
                self.carets.flash = None;
                self.carets.remote = None;
                if self.exact_visual() {
                    self.clear_exact_selection();
                }
                let old = live_model.as_deref().or_else(|| {
                    self.repository
                        .as_ref()
                        .filter(|old| {
                            old.comparison.workspace.id == view.comparison.workspace.id
                                && old.comparison.historical() == historical
                        })
                        .map(|old| old.review.as_ref())
                });
                let height = self.review_height();
                let filtered = self.review.risk_filter().is_some();
                self.review.update(old, &view.review, height);
                if let Some(state) = view.directives.take() {
                    self.install_directives(state, &view.review);
                }
                if let Some(watch) = &view.watch {
                    watch.monitor.scanned(watch.sequence);
                }
                self.workspace.clone_from(&view.comparison.workspace.root);
                self.repository_notice = view.notice.take();
                self.repository = Some(view);
                if attaching {
                    self.sessions.detached = false;
                    self.sessions.notice = None;
                }
                if !same_workspace {
                    self.restore_worktree();
                    self.remember_worktree();
                    if resumed {
                        self.restore_workspace_tree();
                    }
                }
                self.refresh_worktree_picker();
                self.risk_scanned(same_workspace, filtered);
                self.fit_review();
            }
            Ok(None) => {
                self.chord = None;
                self.sessions.pending = None;
                self.sessions.attaching = false;
                self.repository = None;
                self.auxiliary = auxiliary::Auxiliary::default();
                self.search.quickfix = None;
                self.review = ReviewView::default();
                self.explore = Explore::default();
                self.directives = directives::State::default();
                self.reattach_directive = None;
                self.draft_retry = None;
                self.undo = undo::State::default();
                self.drafts.clear();
                self.activity.clear_workspace();
                self.repository_notice = Some("No Git or Jujutsu worktree found".into());
            }
            Err(error) => {
                self.pending_jump = None;
                self.needs_next = None;
                self.sessions.pending = None;
                self.sessions.attaching = false;
                self.repository_failed = true;
                self.repository_notice = Some(
                    error
                        .to_string()
                        .lines()
                        .map(str::trim)
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            }
        }
    }

    pub(crate) fn watch_status(&self) -> Option<watch::Status> {
        self.repository
            .as_ref()?
            .watch
            .as_ref()
            .map(|watch| watch.monitor.status())
    }

    pub(crate) async fn wait_worktree_change(&self) {
        if let Some(watch) = self
            .repository
            .as_ref()
            .and_then(|view| view.watch.as_ref())
        {
            watch.monitor.changed().await;
        } else {
            std::future::pending::<()>().await;
        }
    }

    fn review_height(&self) -> usize {
        let layout = self.layout();
        let height = if layout.main.is_empty() {
            layout.body.height.saturating_sub(1)
        } else {
            layout.content(Pane::Main).height
        };
        usize::from(height)
    }

    fn fit_review(&mut self) {
        let main = self.layout().content(Pane::Main);
        if !main.is_empty()
            && let Some(view) = &self.repository
        {
            let paired = self.paired_requested && main.width >= MIN_PAIRED_WIDTH;
            self.review
                .set_paired(&view.review, paired, self.review_height());
        }
    }

    /// Use the default keys of a set, without a configuration.
    pub fn use_keys(&mut self, keys: crate::config::KeySet) {
        self.settings.keymap = crate::config::Keymap::for_set(keys);
    }

    pub(crate) fn pane_visible(&self, pane: Pane) -> bool {
        self.layout().visible(pane)
    }

    pub fn handle(&mut self, event: Event) -> Update {
        self.handle_at(event, Instant::now())
    }

    fn handle_at(&mut self, event: Event, now: Instant) -> Update {
        if matches!(event, Event::Mouse(mouse) if matches!(mouse.kind, crossterm::event::MouseEventKind::ScrollUp | crossterm::event::MouseEventKind::ScrollDown))
        {
            self.reading_view.manual_vertical = true;
        }
        let answers = matches!(event, Event::Key(_) | Event::Mouse(_) | Event::Paste(_));
        let update = self.reduce_event(event, now);
        if answers {
            self.see_attention();
        }
        self.sync_source_viewports();
        update
    }

    fn reduce_event(&mut self, event: Event, now: Instant) -> Update {
        match event {
            Event::Resize(width, height) => {
                self.width = width;
                self.height = height;
                self.chord = None;
                self.invalidate_geometry();
                self.fit_review();
                self.fit_explore();
                Update::Redraw
            }
            Event::Key(key) if key.kind != KeyEventKind::Release => self.key(key, now),
            Event::Paste(value) => {
                if self.width < layout::MIN_WIDTH || self.height < layout::MIN_HEIGHT {
                    return Update::Unchanged;
                }
                if self.help_paste(&value) {
                    return Update::Redraw;
                }
                if let Some(update) = self.dashboard_paste(&value) {
                    return update;
                }
                if let Some(update) = self.worktree_picker_paste(&value) {
                    return update;
                }
                if let Some(update) = self.picker_paste(&value) {
                    return update;
                }
                if self.history_paste(&value) {
                    return Update::Redraw;
                }
                if self.worktree_task_paste(&value) {
                    return Update::Redraw;
                }
                if self.tracker_paste(&value) {
                    return Update::Redraw;
                }
                if self.conversation_paste(&value) {
                    return Update::Redraw;
                }
                if let Some(Modal::Round(dialog)) = &mut self.modal {
                    if self.round_ticket.is_none() {
                        dialog.summary.paste(&value);
                    }
                    return Update::Redraw;
                }
                if let Some(Modal::CheckpointName(name)) = &mut self.modal {
                    checkpoints::append_name(name, &value);
                    return Update::Redraw;
                }
                if let Some(Modal::Handoff(handoff::Dialog::Draft(draft))) = &mut self.modal {
                    handoff::paste(draft, &value);
                    return Update::Redraw;
                }
                if let Some(Modal::Prompt(prompt)) = &mut self.modal {
                    prompt.paste(&value);
                    return Update::Redraw;
                }
                if let Some(Modal::DirectiveDraft(draft)) = &mut self.modal {
                    draft.paste(&value);
                    return Update::Redraw;
                }
                if let Some(Modal::Launch(launch::Dialog::Start(form))) = &mut self.modal {
                    if form.with_task {
                        form.field = launch::StartField::Task;
                        form.editor.paste(&mut form.task, &value);
                    }
                    return Update::Redraw;
                }
                if let Some(Modal::AgentTarget { path, .. }) = &mut self.modal {
                    for ch in value.chars().filter(|ch| !ch.is_control()) {
                        if path.len() + ch.len_utf8() > 4096 {
                            break;
                        }
                        path.push(ch);
                    }
                    return Update::Redraw;
                }
                if let Some(update) = self.hierarchy_paste(&value) {
                    return update;
                }
                if let Some(update) = self.source_search_paste(&value) {
                    return update;
                }
                Update::Unchanged
            }
            Event::Mouse(mouse) if self.settings.mouse.capture => self.pointer(mouse),
            Event::FocusLost => {
                self.invalidate_context();
                Update::Redraw
            }
            _ => Update::Unchanged,
        }
    }

    pub(crate) fn accept_editor_result(&mut self, ticket: Ticket) -> bool {
        self.editor_ticket.take() == Some(ticket)
            && ticket.workspace.session == self.repository_version.session
    }

    fn invalidate_context(&mut self) {
        self.chord = None;
        self.invalidate_rendered_context();
    }

    fn invalidate_rendered_context(&mut self) {
        self.invalidate_geometry();
    }

    fn invalidate_geometry(&mut self) {
        self.drag = None;
        self.hits = HitMap::default();
        if let Some(Modal::Prompt(prompt)) = &mut self.modal {
            prompt.completion = None;
        }
    }
}

#[cfg(test)]
mod tests;
