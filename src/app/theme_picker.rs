// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{App, Modal, Update};
use crate::config::{
    Command, Theme,
    invocation::{Argument, Invocation},
};

#[derive(Debug, Eq, PartialEq)]
pub struct Picker {
    original: Theme,
    all: Vec<String>,
    pub(crate) rows: Vec<String>,
    pub(crate) selected: usize,
    pub(crate) query: String,
    used: String,
}

impl Picker {
    pub(crate) fn total(&self) -> usize {
        self.all.len()
    }

    /// The scheme that Escape brings back.
    pub(crate) fn used(&self) -> &str {
        &self.used
    }
}

impl App {
    pub(super) fn theme_available(&self, command: Command) -> Option<bool> {
        if matches!(self.modal, Some(Modal::Themes(_))) {
            return Some(matches!(
                command,
                Command::Close
                    | Command::Cancel
                    | Command::Choose
                    | Command::ThemeRow
                    | Command::Quit
                    | Command::Help
            ));
        }
        match command {
            Command::Themes | Command::ThemeSelect => {
                Some(self.modal.is_none() || matches!(self.modal, Some(Modal::Prompt(_))))
            }
            Command::ThemeRow => Some(false),
            _ => None,
        }
    }

    fn refresh_theme(&mut self) {
        self.colors_enabled = self
            .settings
            .theme
            .colors_enabled(self.terminal_no_color, self.terminal_dumb);
        self.invalidate_rendered_context();
    }

    /// The scheme is in use now. Keep it unless the configuration has its own.
    fn keep_theme(&mut self, id: &str) -> Update {
        if self.settings.scheme_is_configured() {
            self.choice_for_this_run(&format!("Color scheme {id}"));
            Update::Redraw
        } else {
            Update::RememberScheme(id.to_owned())
        }
    }

    fn preview_theme(&mut self, picker: &Picker) {
        if let Some(id) = picker.rows.get(picker.selected) {
            let _ = self.settings.select_theme(id);
            self.refresh_theme();
        }
    }

    pub(super) fn theme_action(&mut self, action: &Invocation) -> Option<Update> {
        match action.command {
            Command::Themes => {
                let mut all = [
                    "adaptive",
                    "dark",
                    "light",
                    "high_contrast",
                    "high_contrast_light",
                    "monochrome",
                ]
                .map(str::to_owned)
                .to_vec();
                all.extend(self.settings.themes.keys().cloned());
                let original = self.settings.theme.clone();
                let active = original.scheme.clone().unwrap_or_else(|| {
                    serde_json::to_value(original.preset)
                        .expect("preset serializes")
                        .as_str()
                        .expect("preset name")
                        .to_owned()
                });
                let selected = all.iter().position(|id| id == &active).unwrap_or(0);
                self.modal = Some(Modal::Themes(Box::new(Picker {
                    original,
                    rows: all.clone(),
                    all,
                    selected,
                    query: String::new(),
                    used: active,
                })));
            }
            Command::ThemeSelect => {
                let Argument::Text(id) = &action.argument else {
                    return Some(Update::Unchanged);
                };
                match self.settings.select_theme(id) {
                    Ok(()) => {
                        self.modal = None;
                        self.refresh_theme();
                        return Some(self.keep_theme(id));
                    }
                    Err(error) => {
                        self.modal = Some(Modal::ConfigError {
                            message: error.to_string(),
                        });
                    }
                }
            }
            Command::Close | Command::Cancel | Command::Choose | Command::ThemeRow
                if matches!(self.modal, Some(Modal::Themes(_))) =>
            {
                let Some(Modal::Themes(mut picker)) = self.modal.take() else {
                    unreachable!()
                };
                match action.command {
                    Command::Close | Command::Cancel => {
                        self.settings.theme = picker.original;
                        self.refresh_theme();
                    }
                    Command::Choose if !picker.rows.is_empty() => {
                        self.preview_theme(&picker);
                        return Some(self.keep_theme(&picker.rows[picker.selected]));
                    }
                    Command::ThemeRow => {
                        if let Argument::Number(row) = action.argument
                            && let Some(index) = row.checked_sub(1)
                            && index < picker.rows.len()
                        {
                            picker.selected = index;
                            self.preview_theme(&picker);
                        }
                        self.modal = Some(Modal::Themes(picker));
                    }
                    _ => self.modal = Some(Modal::Themes(picker)),
                }
            }
            _ => return None,
        }
        Some(Update::Redraw)
    }

    pub(super) fn theme_key(&mut self, key: KeyEvent) -> Option<Update> {
        if !matches!(self.modal, Some(Modal::Themes(_))) {
            return None;
        }
        let command = match key.code {
            KeyCode::Esc => Some(Command::Cancel),
            KeyCode::Enter => Some(Command::Choose),
            _ => None,
        };
        if let Some(command) = command {
            return Some(self.invoke(Invocation::plain(command)));
        }
        let Some(Modal::Themes(mut picker)) = self.modal.take() else {
            unreachable!()
        };
        let changed = match (key.code, key.modifiers) {
            (KeyCode::Up, _) | (KeyCode::Char('k'), KeyModifiers::CONTROL) => {
                picker.selected = picker.selected.saturating_sub(1);
                false
            }
            (KeyCode::Down, _) | (KeyCode::Char('j'), KeyModifiers::CONTROL) => {
                picker.selected = (picker.selected + 1).min(picker.rows.len().saturating_sub(1));
                false
            }
            (KeyCode::Backspace, _) => {
                picker.query.pop();
                true
            }
            (KeyCode::Char(ch), KeyModifiers::NONE | KeyModifiers::SHIFT)
                if picker.query.len() < 128 =>
            {
                picker.query.push(ch);
                true
            }
            _ => {
                self.modal = Some(Modal::Themes(picker));
                return Some(Update::Unchanged);
            }
        };
        if changed {
            let query = picker.query.to_ascii_lowercase();
            picker.rows = picker
                .all
                .iter()
                .filter(|id| id.to_ascii_lowercase().contains(&query))
                .cloned()
                .collect();
            picker.selected = 0;
        }
        self.preview_theme(&picker);
        self.modal = Some(Modal::Themes(picker));
        Some(Update::Redraw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_cancel_and_commit_preserve_terminal_preferences() {
        let mut app = App::new("workspace", 80, 24);
        app.settings.theme.nerd_fonts = true;
        app.settings.theme.color_mode = crate::config::ColorMode::Never;
        let original = app.settings.theme.clone();
        app.theme_action(&Invocation::plain(Command::Themes));
        app.theme_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(app.settings.theme.preset, crate::config::ThemePreset::Dark);
        assert!(app.settings.theme.nerd_fonts);
        assert!(!app.colors_enabled);
        app.theme_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(app.settings.theme, original);
        assert!(app.modal.is_none());
        app.theme_action(&Invocation::plain(Command::Themes));
        app.theme_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        app.theme_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(app.settings.theme.preset, crate::config::ThemePreset::Dark);
        assert!(app.modal.is_none());
    }
}
