// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use tokio::time::Instant;

use super::{App, Modal, Update};
use crate::config::{
    Command, KeySet,
    invocation::{Argument, Invocation},
    keys::Stroke,
};

pub(super) struct Chord {
    node: usize,
    label: String,
    hint_at: Instant,
    execute_at: Option<Instant>,
    visible: bool,
}

impl Chord {
    /// A chord whose first keys are already pressed.
    pub(super) fn after(node: usize, label: String, now: Instant) -> Self {
        Self {
            node,
            label,
            hint_at: now,
            execute_at: None,
            visible: true,
        }
    }
}

impl App {
    pub(super) fn key(&mut self, key: KeyEvent, now: Instant) -> Update {
        let Some(stroke) = Stroke::new(key) else {
            return Update::Unchanged;
        };
        let small =
            self.width < super::layout::MIN_WIDTH || self.height < super::layout::MIN_HEIGHT;
        let had_notice = self.key_notice.take().is_some();
        if stroke.interrupt() {
            return if small {
                self.invoke(Invocation::plain(Command::Quit))
            } else {
                self.interrupt_key(now)
            };
        }
        self.interrupt_at = None;
        if small {
            return Update::Unchanged;
        }
        match self.dispatch_key(key, stroke, now) {
            Update::Unchanged if had_notice => Update::Redraw,
            update => update,
        }
    }

    fn dispatch_key(&mut self, key: KeyEvent, stroke: Stroke, now: Instant) -> Update {
        if let Some(update) = self.menu_key(key, stroke, now) {
            return update;
        }
        if let Some(update) = self.help_key(key) {
            return update;
        }
        if let Some(update) = self.hierarchy_key(key) {
            return update;
        }
        if let Some(update) = self.theme_key(key) {
            return update;
        }
        if let Some(update) = self.caret_key(key) {
            return update;
        }
        if let Some(update) = self.dashboard_text(key) {
            return update;
        }
        if let Some(update) = self.findings_key(key) {
            return update;
        }
        if let Some(update) = self.stage_key(key) {
            return update;
        }
        if let Some(update) = self.comparison_key(key) {
            return update;
        }
        if let Some(update) = self.worktree_picker_text(key) {
            return update;
        }
        if key.code == KeyCode::Esc {
            return self.invoke(Invocation::plain(Command::Cancel));
        }
        if matches!(self.modal, Some(Modal::Prompt(_))) {
            if matches!(key.code, KeyCode::F(_))
                && let Some((_, node)) = self.settings.keymap.child(0, stroke)
                && self.settings.keymap.children(node).next().is_none()
                && let Some(action) = self
                    .settings
                    .keymap
                    .invocation(node)
                    .filter(|action| action.command == Command::Help)
                    .cloned()
            {
                return self.invoke(action);
            }
            return self.prompt_input(key);
        }
        if let Some(update) = self.composer_key(key) {
            return update;
        }
        if let Some(update) = self.history_key(key) {
            return update;
        }
        if let Some(update) = self.worktree_task_text(key) {
            return update;
        }
        if let Some(update) = self.tracker_text(key) {
            return update;
        }
        if let Some(update) = self.conversation_text(key) {
            return update;
        }
        if let Some(update) = self.directive_text(key) {
            return update;
        }
        if let Some(update) = self.launch_text(key) {
            return update;
        }
        if let Some(update) = self.binding_text(key) {
            return update;
        }
        if let Some(update) = self.handoff_text(key) {
            return update;
        }
        if let Some(update) = self.round_key(key) {
            return update;
        }
        if let Some(update) = self.checkpoint_text(key) {
            return update;
        }
        if let Some(update) = self.picker_key(key) {
            return update;
        }
        if let Some(update) = self.explore_text(key) {
            return update;
        }
        self.keymap_key(key, stroke, now)
    }

    pub(super) fn keymap_key(&mut self, key: KeyEvent, stroke: Stroke, now: Instant) -> Update {
        if key.kind == KeyEventKind::Repeat && self.chord.is_some() {
            return Update::Unchanged;
        }
        // With Vim keys Leader only waits for the next key. The hints come later.
        if (self.settings.keymap.keys == KeySet::Classic || self.settings.screen_reader)
            && self.modal.is_none()
            && self.chord.is_none()
            && let Some((_, node)) = self.settings.keymap.child(0, stroke)
            && self.settings.keymap.leader_node() == Some(node)
        {
            return self.open_menu();
        }
        // Older windows switch their filter or endpoint with Tab.
        if key.code == crossterm::event::KeyCode::Tab
            && self.modal.is_some()
            && self.chord.is_none()
            && self.command_available(Command::Compare)
        {
            return self.invoke(Invocation::plain(Command::Compare));
        }
        let prior = self.chord.take();
        // An invalid continuation may still be a valid independent stroke.
        let advanced = prior.as_ref().and_then(|chord| {
            self.settings
                .keymap
                .child(chord.node, stroke)
                .filter(|(_, node)| self.reachable(*node))
                .map(|(label, node)| (label.to_owned(), node))
        });
        if advanced.is_none()
            && prior.as_ref().map(|chord| chord.node) == self.settings.keymap.leader_node()
            && prior.is_some()
            && let Some(update) = self.unknown_leader_key(key)
        {
            return update;
        }
        let (key_label, node) = if let Some((key_label, node)) = advanced {
            (
                format!(
                    "{} {key_label}",
                    prior.as_ref().expect("continuation has a prefix").label
                ),
                node,
            )
        } else if let Some((key_label, node)) = self.settings.keymap.child(0, stroke)
            && self.reachable(node)
        {
            (key_label.to_owned(), node)
        } else {
            return if prior.is_some() {
                Update::Redraw
            } else {
                self.unknown_key(key)
            };
        };
        let direct = self
            .settings
            .keymap
            .invocation(node)
            .filter(|action| self.action_available(action))
            .cloned();
        if self
            .settings
            .keymap
            .children(node)
            .any(|(_, child)| self.reachable(child))
        {
            if key.kind == KeyEventKind::Repeat {
                return Update::Unchanged;
            }
            let delay = self.settings.keymap.hint_delay_ms;
            // In a selection the first key of a text object never accepts.
            let execute_at = direct
                .filter(|action| {
                    self.mode == super::Mode::Normal || action.command != Command::ReviewAcceptHunk
                })
                .and(self.settings.keymap.chord_timeout_ms)
                .map(|ms| now + Duration::from_millis(u64::from(ms)));
            self.chord = Some(Chord {
                node,
                label: key_label,
                hint_at: now + Duration::from_millis(u64::from(delay)),
                execute_at,
                visible: delay == 0,
            });
            Update::Redraw
        } else {
            direct.map_or(Update::Redraw, |action| self.invoke(action))
        }
    }

    fn reachable(&self, node: usize) -> bool {
        self.settings
            .keymap
            .invocation(node)
            .is_some_and(|action| self.action_available(action))
            || self
                .settings
                .keymap
                .children(node)
                .any(|(_, child)| self.reachable(child))
    }

    pub(crate) fn chord_label(&self) -> Option<&str> {
        self.chord.as_ref().map(|chord| chord.label.as_str())
    }

    pub(crate) fn chord_hints(&self) -> Vec<(&str, String, Option<Invocation>)> {
        let Some(chord) = self.chord.as_ref().filter(|chord| chord.visible) else {
            return Vec::new();
        };
        // The keys after Leader have the order and the words of the menu.
        let menu = if self.settings.keymap.leader_node() == Some(chord.node) {
            self.leader_items()
        } else {
            Vec::new()
        };
        let place = |label: &str| menu.iter().position(|item| item.key == label);
        let mut hints: Vec<_> = self
            .settings
            .keymap
            .children(chord.node)
            .filter_map(|(label, child)| {
                if !self.reachable(child) {
                    return None;
                }
                let action = self
                    .settings
                    .keymap
                    .invocation(child)
                    .filter(|action| self.action_available(action));
                let more = self
                    .settings
                    .keymap
                    .children(child)
                    .any(|(_, node)| self.reachable(node));
                let text = if let Some(action) = action {
                    if let Some(item) = place(label) {
                        menu[item].label.clone()
                    } else if action.argument == Argument::None {
                        action.command.label().into()
                    } else {
                        action.to_string()
                    }
                } else {
                    "More keys".into()
                };
                Some((
                    label,
                    if more && action.is_some() {
                        format!("{text} …")
                    } else {
                        text
                    },
                    if more { None } else { action.cloned() },
                ))
            })
            .collect();
        hints.sort_by_key(|(label, _, _)| place(label).unwrap_or(usize::MAX));
        hints
    }

    pub(crate) fn input_deadline(&self) -> Option<Instant> {
        let chord = self.chord.as_ref()?;
        match (chord.visible, chord.execute_at) {
            (true, deadline) => deadline,
            (false, deadline) => {
                Some(deadline.map_or(chord.hint_at, |deadline| deadline.min(chord.hint_at)))
            }
        }
    }

    pub(crate) fn input_tick(&mut self, now: Instant) -> Update {
        let Some(chord) = &mut self.chord else {
            return Update::Unchanged;
        };
        if chord.execute_at.is_some_and(|deadline| now >= deadline) {
            let node = chord.node;
            self.chord = None;
            let action = self.settings.keymap.invocation(node).cloned();
            return action.map_or(Update::Redraw, |action| self.invoke(action));
        }
        if !chord.visible && now >= chord.hint_at {
            chord.visible = true;
            return Update::Redraw;
        }
        Update::Unchanged
    }
}
