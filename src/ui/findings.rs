// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Findings, protected code and pinned sections.

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    text::Line,
};

use super::{conversations::fit, popup};
use crate::{
    app::{App, Hit, HitMap, explore::BasketRow, risk::Panel},
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    review::protection::Status,
    vcs::display_text,
};

type Button<'a> = (&'a str, &'a str, KeyCode, KeyModifiers);

const PLAIN: KeyModifiers = KeyModifiers::NONE;
const CLOSE: Button<'static> = ("Esc", "Close", KeyCode::Esc, PLAIN);

const fn letter<'a>(key: &'a str, label: &'a str, code: char) -> Button<'a> {
    (key, label, KeyCode::Char(code), PLAIN)
}

/// A list under some lines that stay. A click chooses a row.
struct List<'a> {
    title: &'a str,
    width: u16,
    above: Vec<Line<'static>>,
    rows: Vec<String>,
    selected: usize,
    buttons: Vec<Button<'a>>,
}

impl List<'_> {
    fn draw(
        self,
        frame: &mut Frame<'_>,
        app: &App,
        area: Rect,
        hits: &mut HitMap,
    ) -> Option<Position> {
        let height = self.above.len() + self.rows.len() + 2;
        let height = u16::try_from(height).unwrap_or(u16::MAX).min(24);
        let rect = popup::place(area, self.width, height);
        let inner = popup::frame(frame, app, self.title, rect, hits);
        let columns = usize::from(inner.width).saturating_sub(2);
        let above = self.above.len();
        let mut places = inner.rows();
        for (line, place) in self.above.into_iter().zip(places.by_ref()) {
            frame.render_widget(line, place);
        }
        let room = usize::from(inner.height).saturating_sub(above);
        let first = (self.selected + 1).saturating_sub(room);
        for ((index, row), place) in self.rows.iter().enumerate().skip(first).zip(places) {
            let pointer = if index == self.selected { ">" } else { " " };
            frame.render_widget(Line::raw(format!("{pointer} {}", fit(row, columns))), place);
            hits.insert(
                place,
                Hit::Action(Invocation {
                    command: Command::Choose,
                    argument: Argument::Number(index + 1),
                }),
            );
        }
        popup::buttons(frame, app, rect, &self.buttons, hits);
        popup::mark_current_row(frame, app, inner)
    }
}

pub(super) fn draw_pinned(
    frame: &mut Frame<'_>,
    app: &App,
    (selected, rows): (usize, &[BasketRow]),
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let mut list = List {
        title: "Pinned sections",
        width: popup::SMALL,
        above: Vec::new(),
        rows: rows
            .iter()
            .map(|row| {
                let location = &row.pin.location;
                let range = location.range.map_or_else(String::new, |range| {
                    if range.start == range.end {
                        format!(":{}", range.start)
                    } else {
                        format!(":{}-{}", range.start, range.end)
                    }
                });
                let state = if row.active { "" } else { "  (not here now)" };
                format!(
                    "{}{range}{state}",
                    display_text(&location.path.display().to_string())
                )
            })
            .collect(),
        selected,
        buttons: Vec::new(),
    };
    if rows.is_empty() {
        let width = popup::content_width(area.width, popup::SMALL);
        list.above = vec![Line::raw("Nothing is pinned yet."), Line::default()];
        list.above.extend(popup::prose(
            "Pin code or a document section to send it as context with your next review.",
            width,
        ));
        if app.can_pin() {
            list.buttons.push(letter("p", "Pin this place", 'p'));
        }
    } else {
        list.buttons.push(("Enter", "Open", KeyCode::Enter, PLAIN));
        list.buttons.push(letter("x", "Unpin", 'x'));
    }
    list.buttons.push(CLOSE);
    list.draw(frame, app, area, hits)
}

pub(super) fn draw_findings(
    frame: &mut Frame<'_>,
    app: &App,
    panel: &Panel,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let columns = usize::from(popup::content_width(area.width, popup::MEDIUM));
    let mut above = vec![Line::raw(fit(&panel.summary, columns))];
    if panel.details {
        above.push(Line::raw(fit(&app.blast_status(), columns)));
    }
    above.push(Line::default());
    let mut buttons = Vec::new();
    if !panel.rows.is_empty() {
        buttons.push(("Enter", "Open", KeyCode::Enter, PLAIN));
    }
    buttons.push(CLOSE);
    List {
        title: if panel.details {
            "Findings here"
        } else {
            "Findings"
        },
        width: popup::MEDIUM,
        above,
        rows: panel.rows.iter().map(|row| row.label.clone()).collect(),
        selected: panel.selected,
        buttons,
    }
    .draw(frame, app, area, hits)
}

const fn state(status: &Status) -> &'static str {
    match status {
        Status::Verified(_) => "Unchanged",
        Status::Changed(_) => "Changed",
        Status::Removed => "File is gone",
        Status::Ambiguous => "Found twice",
        Status::Unavailable => "Not readable",
    }
}

pub(super) fn draw_protections(
    frame: &mut Frame<'_>,
    app: &App,
    selected: usize,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let entries = app.protection_entries();
    let mut list = List {
        title: "Protected code",
        width: popup::SMALL,
        above: Vec::new(),
        rows: entries
            .iter()
            .map(|entry| {
                let location = &entry.saved.region.location;
                let range = location.range.map_or_else(String::new, |range| {
                    format!(":{}-{}", range.start, range.end)
                });
                format!(
                    "{:<13} {}{range}",
                    state(&entry.status),
                    display_text(&location.path.display().to_string())
                )
            })
            .collect(),
        selected,
        buttons: Vec::new(),
    };
    if entries.is_empty() {
        let width = popup::content_width(area.width, popup::SMALL);
        list.above = vec![Line::raw("Nothing is protected yet."), Line::default()];
        list.above.extend(popup::prose(
            "The agent is told to leave protected code alone, and ReMeow says when it changes. \
             Protect the change at the cursor with :protect",
            width,
        ));
    } else {
        list.buttons = vec![
            ("Enter", "Details", KeyCode::Enter, PLAIN),
            letter("o", "Show the code", 'o'),
            letter("x", "Stop protecting", 'x'),
        ];
    }
    list.buttons.push(CLOSE);
    list.draw(frame, app, area, hits)
}

/// The protected text and what stands there now.
pub(super) fn draw_protection(
    frame: &mut Frame<'_>,
    app: &App,
    selected: usize,
    offset: usize,
    area: Rect,
    hits: &mut HitMap,
) {
    let columns = usize::from(popup::content_width(area.width, popup::MEDIUM));
    let Some(entry) = app.protection_entries().get(selected) else {
        let rect = popup::place(area, popup::SMALL, 3);
        let inner = popup::frame(frame, app, "Protected code", rect, hits);
        frame.render_widget("It is not protected any more.", inner);
        popup::buttons(frame, app, rect, &[CLOSE], hits);
        return;
    };
    let region = &entry.saved.region;
    let mut rows = vec![
        format!("File    {}", region.location.path.display()),
        format!("State   {}", state(&entry.status)),
        format!("ID      {}", display_text(&region.id)),
        String::new(),
        "Protected text".into(),
    ];
    let text = |text: &str| {
        text.split_terminator('\n')
            .map(|line| format!("  {}", display_text(line)))
            .collect::<Vec<_>>()
    };
    if let Some(excerpt) = &region.location.excerpt {
        rows.extend(text(excerpt));
    }
    let now = match &entry.status {
        Status::Verified(_) => None,
        Status::Changed(Some(span)) if span.observed.is_empty() => Some(vec!["  Nothing".into()]),
        Status::Changed(Some(span)) => Some(text(&span.observed)),
        Status::Changed(None) => Some(vec![
            "  The text is gone and its place is not clear.".into(),
        ]),
        Status::Removed => Some(vec!["  The file is gone.".into()]),
        Status::Ambiguous => Some(vec!["  The text is there more than once.".into()]),
        Status::Unavailable => Some(vec!["  The file cannot be read.".into()]),
    };
    if let Some(now) = now {
        rows.push("Now".into());
        rows.extend(now);
    }
    let height = u16::try_from(rows.len() + 2).unwrap_or(u16::MAX);
    let rect = popup::place(area, popup::MEDIUM, height.min(24));
    let inner = popup::frame(frame, app, "Protected code", rect, hits);
    let first = offset.min(rows.len().saturating_sub(usize::from(inner.height)));
    for (row, place) in rows.iter().skip(first).zip(inner.rows()) {
        frame.render_widget(Line::raw(fit(row, columns)), place);
    }
    let mut buttons = vec![letter("o", "Show the code", 'o')];
    if matches!(entry.status, Status::Changed(Some(_))) {
        buttons.push(letter("r", "Patch to restore", 'r'));
    }
    buttons.push(letter("x", "Stop protecting", 'x'));
    buttons.push(CLOSE);
    popup::buttons(frame, app, rect, &buttons, hits);
}
