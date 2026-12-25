// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use super::{App, Modal, Update, conversations, handoff, worktree_tasks};
use crate::config::Command;

impl App {
    pub(super) fn dirty_draft(&self) -> bool {
        if self.external_draft_pending() {
            return true;
        }
        match &self.modal {
            Some(Modal::DirectiveDraft(draft)) => {
                if let Some(id) = draft.id() {
                    self.directive_entries(None)
                        .find(|entry| entry.saved.directive.id == id)
                        .is_none_or(|entry| {
                            entry.saved.directive.kind != draft.kind
                                || entry.saved.directive.instruction != draft.instruction
                        })
                } else {
                    !draft.instruction.is_empty()
                }
            }
            Some(Modal::Handoff(handoff::Dialog::Draft(draft))) => {
                !draft.instruction.is_empty()
                    || !draft.pins
                    || !draft.directives
                    || !draft.references
            }
            Some(Modal::Conversation(conversations::Dialog::Thread {
                draft: Some(draft), ..
            })) => self.chat.effect.is_none() && !draft.is_empty(),
            Some(Modal::WorktreeTask(worktree_tasks::Dialog::Draft(form))) => form.dirty,
            _ => false,
        }
    }

    pub(super) fn discard_action(&mut self, command: Command) -> Option<Update> {
        if matches!(self.modal, Some(Modal::DiscardDraft(_))) {
            let Some(Modal::DiscardDraft(previous)) = self.modal.take() else {
                unreachable!()
            };
            self.modal = Some(*previous);
            if matches!(command, Command::Choose | Command::KeepDraft) {
                let result = if command == Command::KeepDraft {
                    self.retain_current_draft()
                } else {
                    self.discard_retained_draft()
                };
                if let Err(error) = result {
                    self.composer_notice = Some(format!("Draft: {error:#}"));
                    return Some(Update::Redraw);
                }
                if matches!(self.modal, Some(Modal::Conversation(_))) {
                    self.cancel_conversation_draft();
                } else {
                    let draft = self.modal.take();
                    if command == Command::Choose
                        && let Some(draft) = draft
                    {
                        self.undo.push(super::undo::Step::Discard(Box::new(draft)));
                        self.directives.notice = Some("Draft discarded".into());
                    }
                }
            }
            return Some(Update::Redraw);
        }
        if !matches!(command, Command::Close | Command::Cancel) {
            return None;
        }
        if let Some(Modal::Handoff(handoff::Dialog::Preview { draft, .. })) = &self.modal {
            self.modal = Some(Modal::Handoff(handoff::Dialog::Draft(draft.clone())));
            return Some(Update::Redraw);
        }
        if self.dirty_draft() {
            self.modal = self
                .modal
                .take()
                .map(|previous| Modal::DiscardDraft(Box::new(previous)));
            return Some(Update::Redraw);
        }
        None
    }
}
