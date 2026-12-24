// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{
    App, Modal, Pane, Prompt, RepositoryRequest, Update, auxiliary, caret, explore, search,
    viewport,
};
use crate::{
    config::{
        Command,
        invocation::{Argument, Invocation, words},
    },
    review::{Review, ReviewView},
    vcs::{
        WorkspaceId,
        git::{CommitChoice, HistoricalSelection},
    },
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Kind {
    Commit,
    Range,
    MergeBase,
}

impl Kind {
    pub(crate) fn command(self) -> Command {
        match self {
            Self::Commit => Command::HistoryCommit,
            Self::Range => Command::HistoryRange,
            Self::MergeBase => Command::HistoryMergeBase,
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct Dialog {
    pub(crate) kind: Kind,
    pub(crate) query: Prompt,
    pub(crate) base: Prompt,
    pub(crate) target: Prompt,
    pub(crate) field: usize,
    pub(crate) selected: usize,
    pub(crate) parent: usize,
    pub(crate) error: Option<String>,
}

impl Dialog {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            query: Prompt::default(),
            base: Prompt {
                text: "main".into(),
                ..Prompt::default()
            },
            target: Prompt {
                text: "HEAD".into(),
                ..Prompt::default()
            },
            field: 0,
            selected: 0,
            parent: 1,
            error: None,
        }
    }

    pub(crate) fn choices<'a>(&self, commits: &'a [CommitChoice]) -> Vec<&'a CommitChoice> {
        let query = self.query.text.trim().to_lowercase();
        commits
            .iter()
            .filter(|commit| {
                query.is_empty()
                    || super::search::fuzzy_score(
                        &format!("{} {}", commit.id, commit.subject.to_lowercase()),
                        &query,
                    )
                    .is_some()
            })
            .collect()
    }

    fn selection(&self, commits: &[CommitChoice]) -> Option<HistoricalSelection> {
        match self.kind {
            Kind::Commit => Some(HistoricalSelection::Commit {
                revision: self.choices(commits).get(self.selected).map_or_else(
                    || self.query.text.trim().to_owned(),
                    |commit| commit.id.clone(),
                ),
                parent: self.parent,
            }),
            Kind::Range | Kind::MergeBase
                if !self.base.text.trim().is_empty() && !self.target.text.trim().is_empty() =>
            {
                Some(HistoricalSelection::Range {
                    base: self.base.text.trim().into(),
                    target: self.target.text.trim().into(),
                    merge_base: self.kind == Kind::MergeBase,
                })
            }
            _ => None,
        }
    }
}

pub(crate) struct LiveView {
    workspace: WorkspaceId,
    model: Arc<Review>,
    review: ReviewView,
    carets: caret::State,
    reading: viewport::State,
    explore: explore::Explore,
    auxiliary: auxiliary::Auxiliary,
    quickfix: Option<Vec<search::Hit>>,
    focus: Pane,
    sidebar: bool,
    context: bool,
    drawer: bool,
    paired: bool,
    zoom: bool,
    checkpoint: Option<i64>,
}

impl App {
    pub(crate) fn historical(&self) -> bool {
        self.repository
            .as_ref()
            .is_some_and(|view| view.comparison.historical())
    }

    pub(super) fn save_live_view(&mut self) {
        if self.live_view.is_some() {
            return;
        }
        self.remember_worktree();
        let Some(view) = &self.repository else { return };
        self.live_view = Some(LiveView {
            workspace: view.comparison.workspace.id.clone(),
            model: Arc::clone(&view.review),
            review: std::mem::take(&mut self.review),
            carets: std::mem::take(&mut self.carets),
            reading: std::mem::take(&mut self.reading_view),
            explore: std::mem::take(&mut self.explore),
            auxiliary: std::mem::take(&mut self.auxiliary),
            quickfix: self.search.quickfix.take(),
            focus: self.focus,
            sidebar: self.sidebar,
            context: self.context,
            drawer: self.drawer,
            paired: self.paired_requested,
            zoom: self.zoom,
            checkpoint: view.checkpoint.as_ref().map(|checkpoint| checkpoint.id),
        });
        self.context = false;
        self.drawer = false;
        self.focus = Pane::Main;
        self.zoom = false;
        self.mode = super::Mode::Normal;
    }

    pub(super) fn restore_live_view(&mut self, workspace: &WorkspaceId) -> Option<Arc<Review>> {
        let saved = self
            .live_view
            .take()
            .filter(|saved| &saved.workspace == workspace)?;
        self.review = saved.review;
        self.carets = saved.carets;
        self.reading_view = saved.reading;
        self.explore = saved.explore;
        self.auxiliary = saved.auxiliary;
        self.search.quickfix = saved.quickfix;
        self.focus = saved.focus;
        self.sidebar = saved.sidebar;
        self.context = saved.context;
        self.drawer = saved.drawer;
        self.paired_requested = saved.paired;
        self.zoom = saved.zoom;
        Some(saved.model)
    }

    pub(super) fn live_request(&self) -> RepositoryRequest {
        self.live_view
            .as_ref()
            .and_then(|saved| saved.checkpoint)
            .map_or(RepositoryRequest::Git, RepositoryRequest::Checkpoint)
    }

    pub(super) fn open_history(&mut self, kind: Kind) -> Update {
        self.modal = Some(Modal::Historical(Box::new(Dialog::new(kind))));
        Update::Redraw
    }

    pub(super) fn history_available(&self, command: Command) -> Option<bool> {
        if matches!(
            command,
            Command::HistoryCommit | Command::HistoryRange | Command::HistoryMergeBase
        ) {
            return Some(
                matches!(
                    self.modal,
                    None | Some(
                        Modal::Prompt(_) | Modal::CompareAgainst { .. } | Modal::Historical(_)
                    )
                ) && self
                    .repository
                    .as_ref()
                    .is_some_and(|view| view.comparison.workspace.is_git()),
            );
        }
        if command == Command::HistoryReturn {
            return Some(
                self.historical()
                    && matches!(
                        self.modal,
                        None | Some(
                            Modal::Prompt(_) | Modal::CompareAgainst { .. } | Modal::Historical(_)
                        )
                    ),
            );
        }
        if matches!(self.modal, Some(Modal::Historical(_))) {
            return Some(matches!(
                command,
                Command::Choose
                    | Command::HistoryRow
                    | Command::HistoryField
                    | Command::HistoryParent
                    | Command::Help
                    | Command::Quit
                    | Command::Cancel
                    | Command::ReviewUp
                    | Command::ReviewDown
                    | Command::Close
            ));
        }
        None
    }

    pub(super) fn history_action(&mut self, action: &Invocation) -> Option<Update> {
        let kind = match action.command {
            Command::HistoryCommit => Some(Kind::Commit),
            Command::HistoryRange => Some(Kind::Range),
            Command::HistoryMergeBase => Some(Kind::MergeBase),
            _ => None,
        };
        if let Some(kind) = kind {
            if let Argument::Text(value) = &action.argument {
                let parsed = words(value, false).ok()?;
                let args: Vec<_> = parsed.into_iter().map(|word| word.value).collect();
                let selection = match (kind, args.as_slice()) {
                    (Kind::Commit, [revision]) => Some(HistoricalSelection::Commit {
                        revision: revision.clone(),
                        parent: 1,
                    }),
                    (Kind::Commit, [revision, parent]) => {
                        parent
                            .parse::<usize>()
                            .ok()
                            .map(|parent| HistoricalSelection::Commit {
                                revision: revision.clone(),
                                parent,
                            })
                    }
                    (Kind::Range | Kind::MergeBase, [base, target]) => {
                        Some(HistoricalSelection::Range {
                            base: base.clone(),
                            target: target.clone(),
                            merge_base: kind == Kind::MergeBase,
                        })
                    }
                    _ => None,
                };
                if let Some(selection) = selection {
                    self.modal = None;
                    return Some(Update::Repository(RepositoryRequest::Historical(selection)));
                }
                self.open_history(kind);
                if let Some(Modal::Historical(dialog)) = &mut self.modal {
                    dialog.error =
                        Some("Provide a commit and optional parent, or two revision names".into());
                }
                return Some(Update::Redraw);
            }
            return Some(self.open_history(kind));
        }
        if action.command == Command::HistoryReturn {
            self.modal = None;
            return Some(Update::Repository(self.live_request()));
        }
        let Some(Modal::Historical(dialog)) = &mut self.modal else {
            return None;
        };
        let commits = &self.repository.as_ref()?.commits;
        match action.command {
            Command::HistoryRow | Command::ReviewUp | Command::ReviewDown
                if dialog.kind == Kind::Commit =>
            {
                let count = dialog.choices(commits).len();
                let index = match action.argument {
                    Argument::Number(index) => index.saturating_sub(1),
                    _ if action.command == Command::ReviewUp => dialog.selected.saturating_sub(1),
                    _ => dialog.selected + 1,
                };
                dialog.selected = index.min(count.saturating_sub(1));
                dialog.parent = 1;
            }
            Command::HistoryField if dialog.kind != Kind::Commit => {
                let Argument::Number(field) = action.argument else {
                    return Some(Update::Unchanged);
                };
                dialog.field = field.saturating_sub(1).min(1);
            }
            Command::HistoryParent if dialog.kind == Kind::Commit => {
                let count = dialog
                    .choices(commits)
                    .get(dialog.selected)
                    .map_or(1, |commit| commit.parents.len().max(1));
                dialog.parent = dialog.parent % count + 1;
            }
            Command::Choose => {
                if let Some(selection) = dialog.selection(commits) {
                    self.modal = None;
                    return Some(Update::Repository(RepositoryRequest::Historical(selection)));
                }
                dialog.error = Some("Select both revision endpoints".into());
            }
            _ => return None,
        }
        Some(Update::Redraw)
    }

    pub(super) fn history_key(&mut self, key: KeyEvent) -> Option<Update> {
        let Some(Modal::Historical(dialog)) = &mut self.modal else {
            return None;
        };
        match key.code {
            KeyCode::Tab if dialog.kind == Kind::Commit => {
                return Some(self.invoke(Invocation::plain(Command::HistoryParent)));
            }
            KeyCode::Tab | KeyCode::BackTab => dialog.field = 1 - dialog.field,
            KeyCode::Up if dialog.kind == Kind::Commit => {
                return Some(self.invoke(Invocation::plain(Command::ReviewUp)));
            }
            KeyCode::Down if dialog.kind == Kind::Commit => {
                return Some(self.invoke(Invocation::plain(Command::ReviewDown)));
            }
            KeyCode::Enter => return Some(self.invoke(Invocation::plain(Command::Choose))),
            KeyCode::Char('s') if key.modifiers == KeyModifiers::CONTROL => {
                return Some(self.invoke(Invocation::plain(Command::Choose)));
            }
            _ => {
                let input = match (dialog.kind, dialog.field) {
                    (Kind::Commit, _) => &mut dialog.query,
                    (_, 0) => &mut dialog.base,
                    _ => &mut dialog.target,
                };
                if !input.edit(key) {
                    return None;
                }
                dialog.selected = 0;
                dialog.parent = 1;
                dialog.error = None;
            }
        }
        Some(Update::Redraw)
    }

    pub(super) fn history_paste(&mut self, text: &str) -> bool {
        let Some(Modal::Historical(dialog)) = &mut self.modal else {
            return false;
        };
        let input = match (dialog.kind, dialog.field) {
            (Kind::Commit, _) => &mut dialog.query,
            (_, 0) => &mut dialog.base,
            _ => &mut dialog.target,
        };
        input.paste(text);
        dialog.selected = 0;
        dialog.parent = 1;
        true
    }
}
