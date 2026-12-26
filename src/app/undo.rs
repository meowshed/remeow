// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Take back the last local decision. Sending cannot be taken back.

use super::{App, Modal, Update, conversations, directives, explore};
use crate::{
    packet::Pin,
    store::{DirectiveStatus, ThreadState},
};

/// Older decisions are still changed where they were made.
const MAX_UNDO: usize = 32;

/// What one step of Undo restores.
#[derive(Debug)]
pub(crate) enum Step {
    /// Hunks that were not accepted before.
    Accept(Vec<String>),
    /// A comment with its status before Done.
    Resolve(String, DirectiveStatus),
    /// A thread that an agent started.
    ResolveThread(i64),
    /// A pin and its place in the list.
    Unpin(Box<Pin>, usize),
    /// A discarded reply in a thread.
    Reply(i64, String),
    /// A discarded draft with its window.
    Discard(Box<Modal>),
}

#[derive(Debug, Default)]
pub(crate) struct State {
    steps: Vec<Step>,
    /// The message about the newest step still offers to take it back.
    offered: bool,
    /// The step that is being taken back, until that is saved.
    taken: Option<Step>,
}

impl State {
    pub(super) fn push(&mut self, step: Step) {
        if self.steps.len() == MAX_UNDO {
            self.steps.remove(0);
        }
        self.steps.push(step);
        self.offered = true;
        self.taken = None;
    }

    pub(super) fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    pub(super) fn offered(&self) -> bool {
        self.offered
    }

    /// The change that was accepted last.
    pub(super) fn accepted(&self) -> Option<&str> {
        self.steps.iter().rev().find_map(|step| match step {
            Step::Accept(ids) => ids.first().map(String::as_str),
            _ => None,
        })
    }

    pub(super) fn withdraw(&mut self) {
        self.offered = false;
    }

    pub(super) fn saved(&mut self) {
        self.taken = None;
    }

    fn take_back(&mut self, step: Step) {
        self.offered = false;
        self.taken = Some(step);
    }

    /// The newest decision was not saved, so there is nothing to take back. A step
    /// that could not be taken back stays the newest one.
    pub(super) fn failed(&mut self) {
        if let Some(step) = self.taken.take() {
            self.steps.push(step);
        } else if std::mem::take(&mut self.offered) {
            self.steps.pop();
        }
    }
}

impl App {
    pub(super) fn undo(&mut self) -> Update {
        self.chat.notice = None;
        while let Some(step) = self.undo.steps.pop() {
            match step {
                Step::Accept(ids) => {
                    self.undo.take_back(Step::Accept(ids.clone()));
                    return Update::Directive(directives::Request::Mark {
                        ids,
                        accept: false,
                        skipped: 0,
                    });
                }
                Step::Resolve(id, status) => {
                    // Someone may have reopened it meanwhile.
                    if let Some(entry) = self
                        .directives
                        .entries
                        .iter()
                        .find(|entry| entry.saved.directive.id == id && !entry.actionable())
                    {
                        let version = entry.saved.delivery_version;
                        self.undo.take_back(Step::Resolve(id.clone(), status));
                        return Update::Directive(directives::Request::Resolution {
                            version,
                            id,
                            status,
                        });
                    }
                }
                Step::ResolveThread(id) => {
                    if let Some(view) = &self.repository {
                        self.undo.take_back(Step::ResolveThread(id));
                        return Update::Conversation(Box::new(
                            conversations::Request::Resolution {
                                workspace: view.comparison.workspace.clone(),
                                id,
                                expected: ThreadState::Resolved,
                                resolve: false,
                            },
                        ));
                    }
                }
                Step::Unpin(pin, index) => {
                    self.undo.take_back(Step::Unpin(pin.clone(), index));
                    return Update::Explore(explore::Request::RestorePin(pin, index));
                }
                Step::Reply(id, body) => {
                    let update = self.open_conversation(id);
                    self.write_reply(body);
                    return update;
                }
                Step::Discard(modal) => {
                    self.modal = Some(*modal);
                    return Update::Redraw;
                }
            }
        }
        self.key_notice = Some("Nothing to undo.".into());
        Update::Redraw
    }

    /// Take back what this resolves, but not what it reopens.
    pub(super) fn resolve_directive(&mut self, id: &str) -> Option<Update> {
        let entry = self
            .directives
            .entries
            .iter()
            .find(|entry| entry.saved.directive.id == id)?;
        let (version, before) = (entry.saved.delivery_version, entry.saved.status);
        let status = if entry.actionable() {
            self.undo.push(Step::Resolve(id.to_owned(), before));
            DirectiveStatus::Resolved
        } else {
            DirectiveStatus::Open
        };
        Some(Update::Directive(directives::Request::Resolution {
            id: id.to_owned(),
            version,
            status,
        }))
    }
}
