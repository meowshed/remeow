// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Which worktrees of the repository wait for the reviewer.

use std::path::PathBuf;

use super::{App, Modal, Update};
use crate::{
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    store::{Activity, DEFAULT_SESSION, Store, WorktreeOverview},
    vcs::Workspace,
};

/// More worktrees than this are not looked at.
const LIMIT: usize = 40;

/// What a worktree waits for, the most urgent first.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Need {
    /// The saved state cannot be read, so nothing else is known.
    Unreadable,
    Failed,
    Replied,
    Asks,
    Working,
    Idle,
    Unknown,
    NoAgent,
}

impl Need {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Unreadable => "Not readable",
            Self::Failed => "Failed",
            Self::Replied => "Replied",
            Self::Asks => "Asks you",
            Self::Working => "Working",
            Self::Idle => "Idle",
            Self::Unknown => "Unknown",
            Self::NoAgent => "No agent",
        }
    }

    pub(crate) fn waits(self) -> bool {
        self <= Self::Asks
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Worktree {
    pub(crate) workspace: Workspace,
    pub(crate) overview: WorktreeOverview,
    pub(crate) unreadable: bool,
}

impl Worktree {
    pub(crate) fn need(&self) -> Need {
        if self.unreadable {
            return Need::Unreadable;
        }
        let inbox = &self.overview.inbox;
        if inbox.failed > 0 {
            return Need::Failed;
        }
        if inbox.unread > 0 {
            return Need::Replied;
        }
        if inbox.binding.is_none() {
            return Need::NoAgent;
        }
        match inbox.activity.as_ref().filter(|activity| !activity.stale) {
            Some(activity) => match activity.state {
                Activity::NeedsAttention => Need::Asks,
                Activity::Working => Need::Working,
                Activity::Idle => Need::Idle,
                Activity::Unknown | Activity::Offline => Need::Unknown,
            },
            None => Need::Unknown,
        }
    }
}

/// Read the worktrees again. Known ones are not discovered a second time.
pub(super) fn read(roots: Vec<PathBuf>, active: &Workspace, known: &[Worktree]) -> Vec<Worktree> {
    roots
        .into_iter()
        .take(LIMIT)
        .filter_map(|root| {
            let workspace = known
                .iter()
                .map(|entry| &entry.workspace)
                .chain(std::iter::once(active))
                .find(|workspace| workspace.root == root)
                .cloned()
                .or_else(|| active.backend().discover(&root).ok().flatten())?;
            let overview = Store::existing(&workspace).and_then(|store| {
                store.map_or_else(
                    || Ok(WorktreeOverview::default()),
                    |store| store.worktree_overview(DEFAULT_SESSION),
                )
            });
            Some(Worktree {
                workspace,
                unreadable: overview.is_err(),
                overview: overview.unwrap_or_default(),
            })
        })
        .collect()
}

impl App {
    pub(crate) fn needs_rows(&self) -> Vec<&Worktree> {
        let mut rows: Vec<_> = self.live_status.worktrees.iter().collect();
        rows.sort_by_key(|entry| entry.need());
        rows
    }

    /// Worktrees that wait for the reviewer, this one included.
    pub(crate) fn needs_count(&self) -> usize {
        self.live_status
            .worktrees
            .iter()
            .filter(|entry| entry.need().waits())
            .count()
    }

    pub(super) fn needs_available(&self, command: Command) -> Option<bool> {
        if let Some(Modal::Needs { .. }) = &self.modal {
            return Some(matches!(
                command,
                Command::Close | Command::Choose | Command::ReviewUp | Command::ReviewDown
            ));
        }
        (command == Command::NeedsYou).then(|| self.repository.is_some())
    }

    pub(super) fn needs_action(&mut self, action: &Invocation) -> Option<Update> {
        if action.command == Command::NeedsYou {
            self.live_status.look_at_worktrees();
            self.modal = Some(Modal::Needs { selected: 0 });
            return Some(Update::Redraw);
        }
        let Some(Modal::Needs { selected }) = &self.modal else {
            return None;
        };
        let rows = self.needs_rows();
        let last = rows.len().saturating_sub(1);
        let selected = (*selected).min(last);
        let selected = match action.command {
            Command::ReviewUp => selected.saturating_sub(1),
            Command::ReviewDown => (selected + 1).min(last),
            Command::Choose => {
                let index = match action.argument {
                    Argument::Number(row) => row.checked_sub(1)?,
                    _ => selected,
                };
                let root = rows.get(index)?.workspace.root.clone();
                return Some(self.open_need(root));
            }
            _ => return None,
        };
        self.modal = Some(Modal::Needs { selected });
        Some(Update::Redraw)
    }

    pub(super) fn open_need(&mut self, root: PathBuf) -> Update {
        self.modal = None;
        let here = self
            .repository
            .as_ref()
            .is_some_and(|view| view.comparison.workspace.root == root);
        self.needs_next = Some(root.clone());
        if here {
            return self.continue_need().unwrap_or(Update::Redraw);
        }
        self.invoke(Invocation {
            command: Command::Worktree,
            argument: Argument::Text(root.to_string_lossy().into_owned()),
        })
    }

    /// After the worktree is open, go to what it waits for.
    pub(crate) fn continue_need(&mut self) -> Option<Update> {
        let root = &self.repository.as_ref()?.comparison.workspace.root;
        if self.modal.is_some() || self.needs_next.as_ref() != Some(root) {
            return None;
        }
        self.needs_next = None;
        let entry = self
            .live_status
            .worktrees
            .iter()
            .find(|entry| &entry.workspace.root == root)?;
        let review = entry.overview.review_failed;
        let command = match entry.need() {
            Need::Failed if review => Command::Handoffs,
            // A message that did not arrive is in a thread that needs nobody.
            need @ (Need::Failed | Need::Replied) => {
                return Some(self.show_waiting_threads(need == Need::Replied));
            }
            Need::Asks => Command::AgentStatus,
            _ if self.review.awaits_review(self.review.cursor().file) => return None,
            _ => Command::ReviewNextUnreviewedFile,
        };
        Some(self.invoke(Invocation::plain(command)))
    }
}
