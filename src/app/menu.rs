// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! The menu that Leader opens and the menu for the current line.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio::time::Instant;

use super::{App, Modal, Mode, Pane, Update, chord::Chord, explore::MajorMode};
use crate::{
    config::{
        Command, KeySet,
        invocation::{Argument, Invocation},
        keys::{Stroke, menu_entries},
    },
    review::{Row, Side},
    ui::popup,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Item {
    pub section: &'static str,
    pub key: String,
    pub label: String,
    pub action: Invocation,
    /// Why the action cannot run now.
    pub reason: Option<&'static str>,
}

/// A grid of actions. The menu for a line has one column.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Dialog {
    pub(crate) title: String,
    pub(crate) items: Vec<Item>,
    pub(crate) selected: usize,
    pub(crate) line: bool,
    pub(crate) notice: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum MenuRow {
    Section(&'static str),
    Items(Vec<usize>),
}

impl Dialog {
    pub(crate) fn columns(&self, width: u16) -> usize {
        match width {
            _ if self.line => 1,
            57.. => 3,
            38.. => 2,
            _ => 1,
        }
    }

    /// The visual rows, without section titles when these do not fit.
    pub(crate) fn rows(&self, width: u16, height: u16) -> Vec<MenuRow> {
        let columns = self.columns(width);
        let mut sections: Vec<(&'static str, Vec<usize>)> = Vec::new();
        for (index, item) in self.items.iter().enumerate() {
            match sections.last_mut() {
                Some((section, items)) if *section == item.section => items.push(index),
                _ => sections.push((item.section, vec![index])),
            }
        }
        let rows = |titles: bool| {
            let mut rows = Vec::new();
            for (section, items) in &sections {
                if titles && !section.is_empty() {
                    rows.push(MenuRow::Section(section));
                }
                rows.extend(
                    items
                        .chunks(columns)
                        .map(|chunk| MenuRow::Items(chunk.to_vec())),
                );
            }
            rows
        };
        let full = rows(true);
        if full.len() > usize::from(height) {
            rows(false)
        } else {
            full
        }
    }

    fn move_row(&mut self, width: u16, down: bool) {
        let rows: Vec<Vec<usize>> = self
            .rows(width, u16::MAX)
            .into_iter()
            .filter_map(|row| match row {
                MenuRow::Items(items) => Some(items),
                MenuRow::Section(_) => None,
            })
            .collect();
        let Some(row) = rows.iter().position(|row| row.contains(&self.selected)) else {
            return;
        };
        let column = rows[row]
            .iter()
            .position(|item| *item == self.selected)
            .unwrap_or(0);
        let next = if down {
            (row + 1).min(rows.len() - 1)
        } else {
            row.saturating_sub(1)
        };
        self.selected = rows[next][column.min(rows[next].len() - 1)];
    }
}

impl App {
    pub(super) fn menu_available(&self, command: Command) -> Option<bool> {
        if matches!(self.modal, Some(Modal::Menu(_))) {
            return Some(matches!(
                command,
                Command::Choose
                    | Command::Close
                    | Command::Cancel
                    | Command::Quit
                    | Command::Help
                    | Command::MenuRow
                    | Command::ReviewUp
                    | Command::ReviewDown
            ));
        }
        let idle = matches!(self.modal, None | Some(Modal::Prompt(_)));
        match command {
            Command::Menu => Some(idle),
            Command::MenuRow => Some(false),
            Command::LineMenu => Some(idle && self.line_menu_possible()),
            Command::Choose if idle && matches!(self.focus, Pane::Main | Pane::Context) => {
                Some(self.line_menu_possible())
            }
            Command::FocusNext
            | Command::FocusPrevious
            | Command::FocusLeft
            | Command::FocusDown
            | Command::FocusUp
            | Command::FocusRight
            | Command::PanesReset
            | Command::MessageAction => Some(idle),
            Command::PaneWider
            | Command::PaneNarrower
            | Command::PaneTaller
            | Command::PaneShorter => Some(idle && !self.zoom),
            _ => None,
        }
    }

    fn line_menu_possible(&self) -> bool {
        match self.focus {
            Pane::Context => self.auxiliary.context.is_some(),
            Pane::Main if self.explore.mode == MajorMode::Explore => {
                self.explore.document.is_some()
            }
            Pane::Main => self.repository.is_some() && !self.review.is_empty(),
            _ => false,
        }
    }

    /// What the keys after Leader do, in the order of the menu.
    pub(super) fn leader_items(&self) -> Vec<Item> {
        let Some(leader) = self.settings.keymap.leader_node() else {
            return Vec::new();
        };
        let bound: Vec<(String, Invocation)> = self
            .settings
            .keymap
            .children(leader)
            .filter_map(|(key, node)| {
                self.settings
                    .keymap
                    .invocation(node)
                    .map(|action| (key.to_owned(), action.clone()))
            })
            .collect();
        let mut own = Vec::new();
        for (key, action) in bound {
            let entry = menu_entries()
                .enumerate()
                .find(|(_, entry)| entry.key == key && Invocation::plain(entry.command) == action);
            let (order, section, label) = match entry {
                Some((order, entry)) => (
                    order,
                    entry.section,
                    self.menu_label(entry.command, entry.label),
                ),
                None => (
                    usize::MAX,
                    "Your keys",
                    if action.argument == Argument::None {
                        action.command.label().to_owned()
                    } else {
                        action.to_string()
                    },
                ),
            };
            let reason = self.menu_reason(&action);
            own.push((
                order,
                Item {
                    section,
                    key,
                    label,
                    action,
                    reason,
                },
            ));
        }
        own.sort_by_key(|(order, _)| *order);
        own.into_iter().map(|(_, item)| item).collect()
    }

    pub(super) fn open_menu(&mut self) -> Update {
        let items = self.leader_items();
        if items.is_empty() {
            return Update::Unchanged;
        }
        let selected = items
            .iter()
            .position(|item| item.reason.is_none())
            .unwrap_or(0);
        self.modal = Some(Modal::Menu(Box::new(Dialog {
            title: "Menu".into(),
            items,
            selected,
            line: false,
            notice: None,
        })));
        Update::Redraw
    }

    /// The same key goes both ways, so its label says where it leads.
    fn menu_label(&self, command: Command, label: &str) -> String {
        match command {
            Command::SwitchMode if self.explore.mode == MajorMode::Explore => {
                "Back to review".into()
            }
            Command::ReviewProjection if self.paired_requested => "One column".into(),
            Command::ShowAccepted if self.review.shows_accepted() => "Hide accepted".into(),
            Command::AllFiles if self.auxiliary.files.all => "Changed files".into(),
            Command::AllWorktrees if self.auxiliary.files.worktrees => "This worktree".into(),
            Command::FileTree if !self.auxiliary.files.flat => "Files as a list".into(),
            _ => label.into(),
        }
    }

    fn menu_reason(&self, action: &Invocation) -> Option<&'static str> {
        self.action_reason(action.command)
            .or_else(|| (!self.action_available(action)).then_some("Not available here"))
    }

    /// Enter on the main screen: show or hide unchanged lines, fold a header, or list the
    /// actions for a line.
    pub(super) fn choose_line(&mut self) -> Update {
        if self.focus == Pane::Main && self.explore.mode == MajorMode::Review {
            match self.review.cursor().row {
                Row::Gap(_) => {
                    let open = self.repository.as_ref().is_some_and(|view| {
                        let cursor = self.review.cursor();
                        let file = &view.review.files[cursor.file];
                        self.review.gap_hidden(cursor, file) == Some(0)
                    });
                    return self.invoke_once(Invocation::plain(if open {
                        Command::ReviewGapCollapse
                    } else {
                        Command::ReviewGapExpand
                    }));
                }
                Row::File | Row::Hunk(_) if self.mode == Mode::Normal => {
                    return self.invoke_once(Invocation::plain(Command::ReviewToggleFold));
                }
                _ => {}
            }
        }
        self.open_line_menu()
    }

    pub(super) fn open_line_menu(&mut self) -> Update {
        let review = self.focus == Pane::Main && self.explore.mode == MajorMode::Review;
        let selecting = self.mode == Mode::Visual;
        let mut items = Vec::new();
        for (command, key, label) in [
            (Command::Directive, "c", "Comment…"),
            (Command::ReviewAcceptHunk, "a", "Accept change"),
            (Command::AskRevert, "x", "Ask to revert…"),
            (Command::Reject, "r", "Show reverse patch…"),
            (Command::Visual, "l", "Select lines"),
            (Command::VisualYank, "y", "Copy selection"),
            (Command::CopyLine, "y", "Copy line"),
            (Command::Pin, "p", "Pin"),
            (Command::SourceThreads, "t", "Threads here…"),
            (Command::LanguageDefinition, "d", "Go to definition"),
            (Command::LanguageReferences, "f", "Find references"),
            (Command::OpenEditor, "o", "Open in editor"),
        ] {
            let skip = match command {
                Command::ReviewAcceptHunk => !review && self.changes_in_document().is_none(),
                Command::AskRevert | Command::Reject => !review,
                Command::Visual | Command::CopyLine => selecting,
                Command::VisualYank => !self.exact_visual(),
                _ => false,
            };
            if skip {
                continue;
            }
            let action = Invocation::plain(command);
            let reason = self.menu_reason(&action);
            items.push(Item {
                section: "",
                key: key.into(),
                label: label.into(),
                action,
                reason,
            });
        }
        let title = self
            .source_position()
            .map_or_else(|| "This line".into(), |position| format!("Line {position}"));
        self.modal = Some(Modal::Menu(Box::new(Dialog {
            title: if selecting {
                "Selected lines".into()
            } else {
                title
            },
            selected: items
                .iter()
                .position(|item| item.reason.is_none())
                .unwrap_or(0),
            items,
            line: true,
            notice: None,
        })));
        Update::Redraw
    }

    /// Ask once how the person wants to work. A key set from the configuration,
    /// the command line or an earlier answer leaves nothing to ask.
    pub(crate) fn ask_keys(&mut self) {
        let open = self
            .settings
            .provenance
            .get("keymap.keys")
            .is_some_and(|origin| origin.layer == "built-in");
        if !open || self.modal.is_some() {
            return;
        }
        let item = |key: &str, label: &str, keys: KeySet| Item {
            section: "",
            key: key.into(),
            label: label.into(),
            action: Invocation {
                command: Command::UseKeys,
                argument: Argument::Text(keys.name().into()),
            },
            reason: None,
        };
        self.modal = Some(Modal::Menu(Box::new(Dialog {
            title: "How do you want to work?".into(),
            items: vec![
                item("v", "Vim keys, arrows work too", KeySet::Vim),
                item("c", "Classic: arrows, Ctrl and F keys", KeySet::Classic),
            ],
            selected: 0,
            line: true,
            notice: Some("Enter choose · Esc Vim keys, ask next time".into()),
        })));
    }

    pub(crate) fn keys_remembered(&mut self, keys: KeySet, saved: anyhow::Result<()>) {
        let name = match keys {
            KeySet::Classic => "Classic keys",
            KeySet::Vim => "Vim keys",
        };
        let fixed = self.settings.is_configured("keymap.keys");
        self.key_notice = Some(match saved {
            Ok(()) if fixed => {
                format!("{name}: saved, but the configuration or --keys selects another set.")
            }
            Ok(()) => format!(
                "{name}. {} shows the menu, {} lists all actions.",
                self.settings.keymap.leader,
                self.key_hint(Command::Help)
            ),
            Err(error) => format!("{name} until you quit. The choice was not saved: {error}"),
        });
    }

    /// Say how long a scheme or the mouse setting stays.
    pub(crate) fn choice_remembered(&mut self, name: &str, saved: anyhow::Result<()>) {
        self.key_notice = Some(match saved {
            Ok(()) => format!("{name}. Saved for the next start."),
            Err(error) => format!("{name} until you quit. The choice was not saved: {error}"),
        });
    }

    pub(crate) fn choice_for_this_run(&mut self, name: &str) {
        self.key_notice = Some(format!(
            "{name} until you quit. The configuration sets another value."
        ));
    }

    /// The width that decides on the columns. A screen reader gets one.
    pub(crate) fn menu_width(&self, width: u16) -> u16 {
        if self.settings.screen_reader {
            1
        } else {
            width
        }
    }

    pub(super) fn menu_action(&mut self, action: &Invocation) -> Option<Update> {
        let width = self.menu_width(popup::content_width(self.width, popup::SMALL));
        let Some(Modal::Menu(dialog)) = &mut self.modal else {
            return None;
        };
        dialog.notice = None;
        match action.command {
            Command::ReviewUp | Command::ReviewDown => {
                dialog.move_row(width, action.command == Command::ReviewDown);
            }
            Command::Choose => return Some(self.run_menu_item()),
            Command::MenuRow => {
                if let Argument::Number(row) = action.argument {
                    dialog.selected = row
                        .saturating_sub(1)
                        .min(dialog.items.len().saturating_sub(1));
                    return Some(self.run_menu_item());
                }
            }
            Command::Close | Command::Cancel => self.modal = None,
            _ => return None,
        }
        Some(Update::Redraw)
    }

    fn run_menu_item(&mut self) -> Update {
        let Some(Modal::Menu(dialog)) = &mut self.modal else {
            return Update::Unchanged;
        };
        let Some(item) = dialog.items.get(dialog.selected) else {
            return Update::Unchanged;
        };
        if let Some(reason) = item.reason {
            dialog.notice = Some(format!("{}: {reason}", item.label.trim_end_matches('…')));
            return Update::Redraw;
        }
        let action = item.action.clone();
        self.modal = None;
        match self.invoke(action) {
            Update::Unchanged => Update::Redraw,
            update => update,
        }
    }

    pub(super) fn menu_key(
        &mut self,
        key: KeyEvent,
        stroke: Stroke,
        now: Instant,
    ) -> Option<Update> {
        let Some(Modal::Menu(dialog)) = &mut self.modal else {
            return None;
        };
        dialog.notice = None;
        let last = dialog.items.len().saturating_sub(1);
        match (key.code, key.modifiers) {
            (KeyCode::Esc, _) => return Some(self.invoke(Invocation::plain(Command::Cancel))),
            (KeyCode::Enter, _) => return Some(self.run_menu_item()),
            (KeyCode::Up, _) => return Some(self.invoke(Invocation::plain(Command::ReviewUp))),
            (KeyCode::Down, _) => return Some(self.invoke(Invocation::plain(Command::ReviewDown))),
            (KeyCode::Left | KeyCode::BackTab, _) => {
                dialog.selected = dialog.selected.saturating_sub(1);
                return Some(Update::Redraw);
            }
            (KeyCode::Right | KeyCode::Tab, _) => {
                dialog.selected = (dialog.selected + 1).min(last);
                return Some(Update::Redraw);
            }
            (KeyCode::Home, _) => {
                dialog.selected = 0;
                return Some(Update::Redraw);
            }
            (KeyCode::End, _) => {
                dialog.selected = last;
                return Some(Update::Redraw);
            }
            _ => {}
        }
        let KeyCode::Char(ch) = key.code else {
            return Some(Update::Unchanged);
        };
        let plain = !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        if dialog.line {
            if plain
                && let Some(row) = dialog
                    .items
                    .iter()
                    .position(|item| item.key == ch.to_string())
            {
                dialog.selected = row;
                return Some(self.run_menu_item());
            }
            dialog.notice = Some(format!("{ch} is not in this menu"));
            return Some(Update::Redraw);
        }
        // Keys after Leader run at once, including longer ones from the config.
        let leader = self.settings.keymap.leader_node()?;
        let next = self
            .settings
            .keymap
            .child(leader, stroke)
            .map(|(label, node)| (label.to_owned(), node));
        let Some((label, node)) = next else {
            dialog.notice = Some(format!("{ch} is not in this menu"));
            return Some(Update::Redraw);
        };
        if self.settings.keymap.children(node).next().is_some() {
            self.modal = None;
            self.chord = Some(Chord::after(
                leader,
                self.settings.keymap.leader.clone(),
                now,
            ));
            return Some(self.keymap_key(key, stroke, now));
        }
        let Some(row) = dialog.items.iter().position(|item| item.key == label) else {
            return Some(Update::Unchanged);
        };
        dialog.selected = row;
        Some(self.run_menu_item())
    }

    /// Move the focus to the side, as between windows in Vim. The columns of a
    /// side by side review count as windows.
    pub(super) fn focus_side(&mut self, command: Command) -> Update {
        let columns = self.focus == Pane::Main
            && self.explore.mode == MajorMode::Review
            && self.review.paired();
        let column = match (command, self.review.column()) {
            (Command::FocusLeft, Side::Current) if columns => Some(Command::ReviewBaseColumn),
            (Command::FocusRight, Side::Base) if columns => Some(Command::ReviewCurrentColumn),
            _ => None,
        };
        if let Some(column) = column {
            return self.invoke(Invocation::plain(column));
        }
        let (next, side) = match (command, self.focus) {
            (Command::FocusLeft, Pane::Main) => (Some(Pane::Sidebar), "on the left"),
            (Command::FocusLeft, Pane::Context) => (Some(Pane::Main), "on the left"),
            (Command::FocusLeft, _) => (None, "on the left"),
            (Command::FocusRight, Pane::Main) => (Some(Pane::Context), "on the right"),
            (Command::FocusRight, Pane::Sidebar) => (Some(Pane::Main), "on the right"),
            (Command::FocusRight, _) => (None, "on the right"),
            (Command::FocusDown, Pane::Drawer) => (None, "below"),
            (Command::FocusDown, _) => (Some(Pane::Drawer), "below"),
            (_, Pane::Drawer) => (Some(Pane::Main), "above"),
            _ => (None, "above"),
        };
        let Some(next) = next.filter(|pane| self.pane_requested(*pane)) else {
            self.key_notice = Some(format!("No pane {side}."));
            return Update::Redraw;
        };
        self.focus_pane(next)
    }

    pub(super) fn focus_pane(&mut self, pane: Pane) -> Update {
        if pane == Pane::Sidebar {
            self.select_current_file();
        }
        self.zoom = false;
        self.focus = pane;
        self.hits = Default::default();
        self.fit_review();
        self.fit_explore();
        Update::Redraw
    }

    pub(super) fn focus_step(&mut self, forward: bool) -> Update {
        let panes: Vec<Pane> = [Pane::Main, Pane::Context, Pane::Drawer, Pane::Sidebar]
            .into_iter()
            .filter(|pane| *pane == Pane::Main || self.pane_requested(*pane))
            .collect();
        if panes.len() == 1 {
            self.key_notice = Some(format!(
                "No other pane is open. {} opens the file list.",
                self.key_hint(Command::ToggleSidebar)
            ));
            return Update::Redraw;
        }
        let index = panes
            .iter()
            .position(|pane| *pane == self.focus)
            .unwrap_or(0);
        let next = if forward {
            (index + 1) % panes.len()
        } else {
            (index + panes.len() - 1) % panes.len()
        };
        self.focus_pane(panes[next])
    }

    /// A letter after Leader that runs nothing. It must not act on its own,
    /// because the person meant a key of the menu.
    pub(super) fn unknown_leader_key(&mut self, key: KeyEvent) -> Option<Update> {
        let KeyCode::Char(ch) = key.code else {
            return None;
        };
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return None;
        }
        let leader = &self.settings.keymap.leader;
        let reason = Stroke::new(key)
            .zip(self.settings.keymap.leader_node())
            .and_then(|(stroke, node)| self.settings.keymap.child(node, stroke))
            .and_then(|(_, node)| self.settings.keymap.invocation(node))
            .map(|action| self.menu_reason(action).unwrap_or("Not available here"));
        let ch = if ch == ' ' {
            "Space".into()
        } else {
            ch.to_string()
        };
        self.key_notice = Some(match reason {
            Some(reason) => format!("{leader} {ch}: {reason}."),
            None => format!("{leader} {ch} is not assigned."),
        });
        Some(Update::Redraw)
    }

    /// Say what an unassigned key would need instead of ignoring it.
    pub(super) fn unknown_key(&mut self, key: KeyEvent) -> Update {
        let KeyCode::Char(ch) = key.code else {
            return Update::Unchanged;
        };
        if self.modal.is_some() {
            return Update::Unchanged;
        }
        let prefix = if key.modifiers.contains(KeyModifiers::CONTROL) {
            "Ctrl-"
        } else if key.modifiers.contains(KeyModifiers::ALT) {
            "Alt-"
        } else {
            ""
        };
        // A key with an action that does not apply here says why.
        let reason = Stroke::new(key)
            .and_then(|stroke| self.settings.keymap.child(0, stroke))
            .and_then(|(_, node)| self.settings.keymap.invocation(node))
            .and_then(|action| self.action_reason(action.command));
        self.key_notice = Some(reason.map_or_else(
            || {
                format!(
                    "{prefix}{ch} does nothing here. Press {} for all actions.",
                    self.key_hint(Command::Help)
                )
            },
            |reason| format!("{prefix}{ch}: {reason}."),
        ));
        Update::Redraw
    }

    /// Ctrl-c copies a selection. Without one, the second press quits.
    pub(super) fn interrupt_key(&mut self, now: Instant) -> Update {
        if self.modal.is_none() && self.exact_visual() {
            self.interrupt_at = None;
            return self.invoke(Invocation::plain(Command::VisualYank));
        }
        let quits = self.interrupt_at.take().is_some_and(|first| {
            now.saturating_duration_since(first) <= std::time::Duration::from_secs(2)
        });
        if quits {
            return self.invoke(Invocation::plain(Command::Quit));
        }
        self.interrupt_at = Some(now);
        self.key_notice = Some("Press Ctrl-c again to quit.".into());
        Update::Redraw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dialog(count: usize) -> Dialog {
        Dialog {
            title: String::new(),
            items: (0..count)
                .map(|index| Item {
                    section: if index < 4 { "One" } else { "Two" },
                    key: index.to_string(),
                    label: String::new(),
                    action: Invocation::plain(Command::Help),
                    reason: None,
                })
                .collect(),
            selected: 0,
            line: false,
            notice: None,
        }
    }

    #[test]
    fn titles_give_way_to_items_on_a_low_screen() {
        let menu = dialog(6);
        assert_eq!(menu.rows(60, 5).len(), 5);
        assert!(
            menu.rows(60, 4)
                .iter()
                .all(|row| matches!(row, MenuRow::Items(_)))
        );
    }

    #[test]
    fn arrows_keep_the_column_and_stop_at_the_ends() {
        let mut menu = dialog(6);
        menu.selected = 1;
        menu.move_row(60, true);
        assert_eq!(menu.selected, 3, "the short row has one item");
        menu.move_row(60, true);
        assert_eq!(menu.selected, 4);
        menu.move_row(60, true);
        assert_eq!(menu.selected, 4);
    }
}
