// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use super::{App, Modal, Update, conversations, handoff, worktree_tasks};
use crate::config::{
    Command,
    invocation::{Argument, Invocation},
};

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
                    !draft.instruction.trim().is_empty()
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
            Some(Modal::Launch(super::launch::Dialog::Start(form))) => {
                form.with_task && !form.task.trim().is_empty()
            }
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
            if command == Command::Choose {
                if let Err(error) = self.discard_retained_draft() {
                    self.composer_notice = Some(format!("Draft: {error:#}"));
                    return Some(Update::Redraw);
                }
                if matches!(self.modal, Some(Modal::Conversation(_))) {
                    self.cancel_conversation_draft();
                } else {
                    if let Some(draft) = self.modal.take() {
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
        if let Some(Modal::Handoff(handoff::Dialog::Queue { open, .. })) = &mut self.modal
            && std::mem::take(open)
        {
            return Some(Update::Redraw);
        }
        let dirty = self.dirty_draft();
        if dirty && (self.external_draft_pending() || self.draft_scope().is_none()) {
            self.modal = self
                .modal
                .take()
                .map(|previous| Modal::DiscardDraft(Box::new(previous)));
            return Some(Update::Redraw);
        }
        if dirty {
            return Some(self.keep_draft());
        }
        if self.draft_kept_before() {
            return Some(self.drop_emptied_draft());
        }
        None
    }

    /// Close an editor. Its text waits for the next time.
    fn keep_draft(&mut self) -> Update {
        if let Err(error) = self.retain_current_draft() {
            self.composer_notice = Some(format!("Cannot keep draft: {error:#}"));
            return Update::Redraw;
        }
        self.composer_notice = None;
        if matches!(self.modal, Some(Modal::Conversation(_))) {
            self.cancel_conversation_draft();
            self.chat.notice = Some("Draft kept.".into());
            return Update::Redraw;
        }
        self.chat.notice = None;
        self.directives.notice = Some("Draft kept.".into());
        if let Some(Modal::DirectiveDraft(draft)) = self.modal.take() {
            if let Some(location) = draft.reference() {
                self.directives.notice = Some(format!("Draft kept for {}.", location.place()));
            }
            self.continue_draft = Some(Invocation {
                command: Command::Directive,
                argument: draft
                    .id()
                    .map_or(Argument::None, |id| Argument::Text(id.into())),
            });
        }
        Update::Redraw
    }

    /// Without its text or its changes, a kept draft is not needed any more.
    fn drop_emptied_draft(&mut self) -> Update {
        let reply = match &self.modal {
            Some(Modal::Conversation(conversations::Dialog::Thread {
                id,
                draft: Some(draft),
                ..
            })) => draft
                .editor
                .retained
                .as_ref()
                .and_then(|retained| super::composer::saved_text(&retained.payload))
                .map(|text| (*id, text)),
            _ => None,
        };
        let kept = match &self.modal {
            Some(Modal::DirectiveDraft(draft)) => self
                .drafts
                .iter()
                .find(|kept| Some(&kept.retained) == draft.editor.retained.as_ref())
                .map(|kept| kept.draft.clone()),
            _ => None,
        };
        if let Err(error) = self.discard_retained_draft() {
            self.composer_notice = Some(format!("Draft: {error:#}"));
            return Update::Redraw;
        }
        self.composer_notice = None;
        if self.cancel_conversation_draft() {
            self.chat.notice = Some("Draft discarded.".into());
        } else {
            self.modal = None;
            self.chat.notice = None;
            self.directives.notice = Some("Draft discarded".into());
        }
        if let Some((id, text)) = reply {
            self.undo.push(super::undo::Step::Reply(id, text));
        }
        if let Some(mut draft) = kept {
            draft.editor.retained = None;
            self.undo
                .push(super::undo::Step::Discard(Box::new(Modal::DirectiveDraft(
                    Box::new(draft),
                ))));
        }
        Update::Redraw
    }
}
