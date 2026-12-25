// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use ratatui::{
    Frame,
    layout::{Position, Rect},
    style::Style,
    text::Line,
};

use super::popup;
use crate::{
    app::{
        App, Hit, HitMap,
        menu::{Dialog, MenuRow},
    },
    config::{
        Command, ThemeRole,
        invocation::{Argument, Invocation},
    },
};

pub(super) fn draw(
    frame: &mut Frame<'_>,
    app: &App,
    dialog: &Dialog,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let width = popup::content_width(area.width, popup::SMALL);
    let wanted = dialog.rows(width, u16::MAX).len();
    // The last row explains the keys or why an action cannot run.
    let rect = popup::place(
        area,
        popup::SMALL,
        u16::try_from(wanted + 3).unwrap_or(u16::MAX),
    );
    let inner = popup::frame(frame, app, &dialog.title, rect, hits);
    if inner.height < 2 {
        return None;
    }
    let theme = &app.settings.theme;
    let color = |role| Style::new().fg(theme.color(role).resolve(app.truecolor));
    let height = usize::from(inner.height - 1);
    let grid = app.menu_width(inner.width);
    let rows = dialog.rows(grid, inner.height - 1);
    let selected = rows
        .iter()
        .position(|row| matches!(row, MenuRow::Items(items) if items.contains(&dialog.selected)))
        .unwrap_or(0);
    let first = (selected + 1).saturating_sub(height);
    let columns = u16::try_from(dialog.columns(grid)).unwrap_or(1);
    let cell = inner.width / columns;
    let mut cursor = None;
    for (offset, row) in rows.iter().skip(first).take(height).enumerate() {
        let y = inner.y + offset as u16;
        let items = match row {
            MenuRow::Section(title) => {
                frame.render_widget(
                    Line::styled(*title, color(ThemeRole::FloatTitle)),
                    Rect::new(inner.x, y, inner.width, 1),
                );
                continue;
            }
            MenuRow::Items(items) => items,
        };
        for (column, index) in items.iter().enumerate() {
            let item = &dialog.items[*index];
            let x = inner.x + cell * column as u16;
            let rect = Rect::new(x, y, cell, 1);
            let current = *index == dialog.selected;
            let pointer = match (current, theme.ascii_glyphs) {
                (false, _) => " ",
                (true, false) => "›",
                (true, true) => ">",
            };
            let text = match (dialog.line, item.reason) {
                (true, Some(reason)) => format!("{pointer} {} {} · {reason}", item.key, item.label),
                _ => format!("{pointer} {} {}", item.key, item.label),
            };
            let style = if item.reason.is_some() {
                color(ThemeRole::Disabled)
            } else {
                color(ThemeRole::FloatText)
            };
            frame.render_widget(Line::styled(text, style), rect);
            if current {
                frame
                    .buffer_mut()
                    .set_style(rect, theme.look(ThemeRole::Selection).style(app.truecolor));
                cursor = Some(Position::new(x, y));
            }
            hits.insert(
                rect,
                Hit::Action(Invocation {
                    command: Command::MenuRow,
                    argument: Argument::Number(index + 1),
                }),
            );
        }
    }
    let footer = dialog.notice.clone().unwrap_or_else(|| {
        if inner.width < 45 {
            "Enter open · Esc close".into()
        } else {
            "Enter open · arrows move · Esc close".into()
        }
    });
    frame.render_widget(
        Line::styled(footer, color(ThemeRole::Muted)),
        Rect::new(inner.x, inner.bottom() - 1, inner.width, 1),
    );
    cursor
}
