// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! A window made of rows, with buttons in its border.

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    text::Line,
};

use super::{conversations::fit, popup};
use crate::{
    app::{App, Hit, HitMap},
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    tracker::now,
    vcs::display_text,
};

/// The key as it is written, the label, and the key that a click presses.
pub(super) type Button<'a> = (&'a str, &'a str, KeyCode, KeyModifiers);

pub(super) const PLAIN: KeyModifiers = KeyModifiers::NONE;
pub(super) const CLOSE: Button<'static> = ("Esc", "Close", KeyCode::Esc, PLAIN);
pub(super) const BACK: Button<'static> = ("Esc", "Back", KeyCode::Esc, PLAIN);

pub(super) const fn enter(label: &str) -> Button<'_> {
    ("Enter", label, KeyCode::Enter, PLAIN)
}

pub(super) const fn letter<'a>(key: &'a str, label: &'a str, code: char) -> Button<'a> {
    (key, label, KeyCode::Char(code), PLAIN)
}

/// The most rows a window takes, with its border.
const ROWS: u16 = 24;

/// Some rows do something when they are clicked.
pub(super) struct Window<'a> {
    app: &'a App,
    title: &'a str,
    width: u16,
    pub(super) columns: u16,
    height: u16,
    pub(super) rows: Vec<Line<'static>>,
    pub(super) actions: Vec<(usize, Invocation)>,
}

impl<'a> Window<'a> {
    pub(super) fn new(app: &'a App, area: Rect, title: &'a str, width: u16) -> Self {
        Self {
            app,
            title,
            width,
            columns: popup::content_width(area.width, width),
            height: area.height.min(ROWS),
            rows: Vec::new(),
            actions: Vec::new(),
        }
    }

    pub(super) fn row(&mut self, text: &str) {
        self.rows
            .push(Line::raw(fit(text, usize::from(self.columns))));
    }

    pub(super) fn space(&mut self) {
        self.rows.push(Line::default());
    }

    pub(super) fn prose(&mut self, text: &str) {
        self.rows.extend(popup::prose(text, self.columns));
    }

    /// A message from the program, at most three rows.
    pub(super) fn notice(&mut self, notice: Option<&str>) {
        if let Some(notice) = notice {
            self.rows.extend(
                popup::prose(&display_text(notice), self.columns)
                    .into_iter()
                    .take(3),
            );
        }
    }

    pub(super) fn click(&mut self, command: Command, argument: Argument) {
        self.actions
            .push((self.rows.len(), Invocation { command, argument }));
    }

    /// The rows left for a list or a text when `more` rows follow it.
    pub(super) fn room(&self, more: usize) -> usize {
        usize::from(self.height)
            .saturating_sub(self.rows.len() + more + 2)
            .max(1)
    }

    /// Rows with a pointer. A click sends the command with the row number.
    pub(super) fn list(&mut self, rows: &[String], selected: usize, room: usize, command: Command) {
        let first = (selected + 1).saturating_sub(room);
        for (index, row) in rows.iter().enumerate().skip(first).take(room) {
            self.click(command, Argument::Number(index + 1));
            let pointer = if index == selected { ">" } else { " " };
            self.row(&format!("{pointer} {row}"));
        }
    }

    pub(super) fn draw(
        self,
        frame: &mut Frame<'_>,
        buttons: &[Button<'_>],
        area: Rect,
        hits: &mut HitMap,
    ) -> Option<Position> {
        let height = u16::try_from(self.rows.len() + 2).unwrap_or(u16::MAX);
        let rect = popup::place(area, self.width, height.min(ROWS));
        let inner = popup::frame(frame, self.app, self.title, rect, hits);
        for (row, place) in self.rows.into_iter().zip(inner.rows()) {
            frame.render_widget(row, place);
        }
        for (index, action) in self.actions {
            if let Some(place) = inner.rows().nth(index) {
                hits.insert(place, Hit::Action(action));
            }
        }
        popup::buttons(frame, self.app, rect, buttons, hits);
        popup::mark_current_row(frame, self.app, inner)
    }
}

pub(super) fn ago(fetched_at: i64) -> String {
    seconds_ago(now().saturating_sub(fetched_at).max(0) / 1000)
}

pub(crate) fn seconds_ago(seconds: i64) -> String {
    match seconds {
        ..60 => "just now".into(),
        60..3_600 => format!("{} min ago", seconds / 60),
        3_600..86_400 => format!("{} h ago", seconds / 3_600),
        _ => format!("{} d ago", seconds / 86_400),
    }
}
