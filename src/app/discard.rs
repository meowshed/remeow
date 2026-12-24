// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use super::{App, Modal, Update, conversations, handoff, worktree_tasks};
use crate::config::Command;

impl App {
    fn dirty_draft(&self) -> bool {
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
            if command == Command::Choose {
                if matches!(*previous, Modal::Conversation(_)) {
                    self.modal = Some(*previous);
                    self.cancel_conversation_draft();
                }
            } else {
                self.modal = Some(*previous);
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
