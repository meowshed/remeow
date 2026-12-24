// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::mem::{Discriminant, discriminant};

use crossterm::event::{KeyCode, KeyEvent};

use super::{App, Modal, Update};
use crate::config::{Command, invocation::Invocation, keys::Stroke};

#[derive(Clone, Debug)]
pub(super) struct Focus {
    modal: Discriminant<Modal>,
    action: Invocation,
}

pub(super) struct Menu {
    modal: Discriminant<Modal>,
    actions: Vec<Invocation>,
}

impl App {
    pub(super) fn set_popup_actions(&mut self, actions: Vec<Invocation>) {
        self.popup_menu = self.modal.as_ref().map(|modal| Menu {
            modal: discriminant(modal),
            actions,
        });
    }

    pub(super) fn popup_actions(&self) -> &[Invocation] {
        self.popup_menu
            .as_ref()
            .filter(|menu| {
                self.modal
                    .as_ref()
                    .is_some_and(|modal| menu.modal == discriminant(modal))
            })
            .map_or(&[], |menu| menu.actions.as_slice())
    }

    pub(super) fn popup_action_mode(&self) -> bool {
        self.popup_focus.is_some()
            && self.popup_selection(self.popup_actions()).is_some()
            && !self.popup_default_actions()
    }

    pub(crate) fn popup_default_actions(&self) -> bool {
        matches!(self.modal, Some(Modal::AgentStatus))
    }

    pub(crate) fn popup_selection(&self, actions: &[Invocation]) -> Option<usize> {
        let modal = self.modal.as_ref()?;
        self.popup_focus
            .as_ref()
            .filter(|focus| focus.modal == discriminant(modal))
            .map(|focus| {
                actions
                    .iter()
                    .position(|action| action == &focus.action)
                    .unwrap_or(0)
            })
            .or_else(|| self.popup_default_actions().then_some(0))
    }

    fn focus_popup_action(&mut self, selected: usize) {
        if let (Some(modal), Some(action)) = (&self.modal, self.popup_actions().get(selected)) {
            self.popup_focus = Some(Focus {
                modal: discriminant(modal),
                action: action.clone(),
            });
        }
        self.chord = None;
    }

    pub(super) fn toggle_popup_actions(&mut self) -> Update {
        self.chord = None;
        if self.popup_selection(self.popup_actions()).is_some() {
            self.popup_focus = None;
        } else {
            self.focus_popup_action(0);
        }
        Update::Redraw
    }

    pub(super) fn popup_key(&mut self, key: KeyEvent, stroke: Stroke) -> Option<Update> {
        self.modal.as_ref()?;
        let direct = self
            .settings
            .keymap
            .child(0, stroke)
            .and_then(|(_, node)| self.settings.keymap.invocation(node))
            .map(|action| action.command);
        if direct == Some(Command::PopupActions) && !self.popup_actions().is_empty() {
            return Some(self.invoke(Invocation::plain(Command::PopupActions)));
        }
        if key.code == KeyCode::Tab
            && !self.popup_actions().is_empty()
            && matches!(&self.modal, Some(Modal::Worktrees(picker)) if !picker.editing)
        {
            return Some(self.toggle_popup_actions());
        }
        let selected = self.popup_selection(self.popup_actions())?;
        if key.code == KeyCode::Esc && !self.popup_default_actions() {
            self.popup_focus = None;
            self.chord = None;
            return Some(Update::Redraw);
        }
        if self.chord.is_some() {
            return None;
        }
        if self.popup_actions().is_empty() {
            return matches!(
                direct,
                Some(Command::ReviewUp | Command::ReviewDown | Command::Choose)
            )
            .then_some(Update::Redraw);
        }
        let selected = selected.min(self.popup_actions().len() - 1);
        match direct {
            Some(Command::ReviewUp | Command::ReviewDown) => {
                let delta = if direct == Some(Command::ReviewUp) {
                    -1
                } else {
                    1
                };
                self.focus_popup_action(
                    selected
                        .saturating_add_signed(delta)
                        .min(self.popup_actions().len() - 1),
                );
                Some(Update::Redraw)
            }
            Some(Command::Choose) => {
                let action = self.popup_actions()[selected].clone();
                Some(self.invoke(action))
            }
            _ => None,
        }
    }
}
