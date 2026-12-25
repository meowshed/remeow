// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! The start page: what waits, the worktrees and the saved layouts.

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Position, Rect},
    style::{Modifier, Style},
    text::Line,
};

use super::{
    conversations::fit,
    icons::Icons,
    popup,
    window::{Button, CLOSE, PLAIN, enter, letter},
};
use crate::{
    app::{
        App, Hit, HitMap,
        dashboard::{Action, Panel},
    },
    config::{
        Command, ThemeRole,
        invocation::{Argument, Invocation},
    },
    vcs::display_text,
};

/// Narrower than this, the lists stand in one column.
const TWO_COLUMNS: u16 = 98;

struct Row {
    line: Line<'static>,
    item: Option<usize>,
}

pub(super) fn draw(
    frame: &mut Frame<'_>,
    app: &App,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let page = &app.dashboard;
    let title = match page.profile.as_str() {
        "" | "default" => "Start page".into(),
        profile => format!("Start page · {}", display_text(profile)),
    };
    let rect = popup::place(area, popup::LARGE, area.height);
    let inner = popup::frame(frame, app, &title, rect, hits);
    let [top, body] = Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(inner);
    let color = |role| app.settings.theme.color(role).resolve(app.truecolor);
    let query = display_text(&page.query.text);
    let mut caret = None;
    if page.editing || !query.is_empty() {
        let text = fit(
            &format!("Filter: {query}"),
            usize::from(top.width.saturating_sub(1)),
        );
        let end = u16::try_from(Line::raw(text.as_str()).width()).unwrap_or(u16::MAX);
        caret = page.editing.then(|| Position::new(top.x + end, top.y));
        frame.render_widget(text, top);
    } else if let Some(notice) = &page.notice {
        frame.render_widget(fit(&display_text(notice), usize::from(top.width)), top);
    }

    let columns = if body.width >= TWO_COLUMNS && page.panels.len() > 1 {
        2
    } else {
        1
    };
    let places = Layout::horizontal(vec![Constraint::Fill(1); columns])
        .spacing(2)
        .split(body);
    let heading = Style::new()
        .fg(color(ThemeRole::Accent))
        .add_modifier(Modifier::BOLD);
    let mut groups: Vec<Vec<Row>> = (0..columns).map(|_| Vec::new()).collect();
    for (number, panel) in page.panels.iter().enumerate() {
        let rows = &mut groups[number % columns];
        if !rows.is_empty() {
            rows.push(Row {
                line: Line::default(),
                item: None,
            });
        }
        rows.push(Row {
            line: Line::styled(display_text(&panel.title), heading),
            item: None,
        });
        rows.extend(items(
            app,
            panel,
            usize::from(places[number % columns].width),
        ));
    }
    let mut current = None;
    for (rows, place) in groups.into_iter().zip(places.iter().copied()) {
        let height = usize::from(place.height).max(1);
        let selected = rows
            .iter()
            .position(|row| row.item == Some(page.selected))
            .unwrap_or_default();
        let first = (selected + 1).saturating_sub(height);
        for (row, line) in rows.into_iter().skip(first).zip(place.rows()) {
            frame.render_widget(row.line, line);
            if let Some(item) = row.item {
                hits.insert(
                    line,
                    Hit::Action(Invocation {
                        command: Command::DashboardRow,
                        argument: Argument::Number(item + 1),
                    }),
                );
            }
        }
        current = popup::mark_current_row(frame, app, place).or(current);
    }
    popup::buttons(frame, app, rect, &buttons(app), hits);
    caret.or(current)
}

fn items(app: &App, panel: &Panel, width: usize) -> Vec<Row> {
    let page = &app.dashboard;
    let color = |role| app.settings.theme.color(role).resolve(app.truecolor);
    let note = |text: &str, role| Row {
        line: Line::styled(
            fit(&format!("  {text}"), width),
            Style::new().fg(color(role)),
        ),
        item: None,
    };
    if let Some(error) = &panel.error {
        return vec![note(&display_text(error), ThemeRole::Error)];
    }
    let rows: Vec<_> = page
        .visible()
        .filter(|(_, group, _)| std::ptr::eq(*group, panel))
        .map(|(index, _, item)| {
            let pointer = if index == page.selected { ">" } else { " " };
            let icon = if matches!(item.action, Some(Action::OpenWorkspace(..))) {
                Icons::new(app).folder()
            } else {
                ""
            };
            Row {
                line: Line::raw(fit(&format!("{pointer} {icon}{}", item.text), width)),
                item: Some(index),
            }
        })
        .collect();
    if !rows.is_empty() {
        return rows;
    }
    let text = if page.query.text.is_empty() {
        "Nothing here yet."
    } else {
        "Nothing matches."
    };
    vec![note(text, ThemeRole::Muted)]
}

fn buttons(app: &App) -> Vec<Button<'static>> {
    let page = &app.dashboard;
    let mut buttons = Vec::new();
    if page.visible().next().is_some() {
        buttons.push(enter("Open"));
    }
    if page.editing {
        buttons.push(("Esc", "Stop typing", KeyCode::Esc, PLAIN));
        return buttons;
    }
    buttons.push(letter("/", "Filter", '/'));
    if app.settings.dashboard.profiles.len() > 1 {
        buttons.push(letter("p", "Next page", 'p'));
    }
    buttons.push(("r", "Read again", KeyCode::Char('r'), KeyModifiers::NONE));
    buttons.push(CLOSE);
    buttons
}
