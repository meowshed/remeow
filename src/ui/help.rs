// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use crate::config::ThemeRole;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::Line,
    widgets::{Block, Borders, Clear, Paragraph},
};
use unicode_width::UnicodeWidthStr;

use crate::{
    app::{App, Hit, HitMap, help::Dialog, layout::wrap_cells},
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    vcs::display_text,
};

pub(super) fn draw(
    frame: &mut Frame<'_>,
    app: &App,
    dialog: &Dialog,
    area: Rect,
    hits: &mut HitMap,
) {
    let width = area.width.min(90);
    let height = area.height.min(23);
    let rect = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, rect);
    let theme = &app.settings.theme;
    let text_style = Style::new().fg(theme.color(ThemeRole::Text).resolve(app.truecolor));
    let block = Block::default()
        .border_set(app.settings.theme.border_style.symbols())
        .title("Keys · actions")
        .borders(Borders::ALL)
        .border_style(Style::new().fg(theme.color(ThemeRole::FloatBorder).resolve(app.truecolor)))
        .title_style(Style::new().fg(theme.color(ThemeRole::FloatTitle).resolve(app.truecolor)));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let query_label = if dialog.editing { "? " } else { "/ " };
    let input = format!("{query_label}{}", dialog.query.text);
    let cursor =
        u16::try_from(query_label.width() + dialog.query.text[..dialog.query.cursor()].width())
            .unwrap_or(u16::MAX);
    let left = cursor.saturating_sub(inner.width.saturating_sub(1));
    frame.render_widget(
        Paragraph::new(input).scroll((0, left)).style(text_style),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );
    if dialog.editing {
        frame.set_cursor_position((inner.x + cursor.saturating_sub(left), inner.y));
    }
    let detail_rows = if inner.height >= 8 { 2 } else { 1 };
    let footer_rows = if inner.width < 55 { 2 } else { 1 };
    let capacity = usize::from(inner.height.saturating_sub(1 + detail_rows + footer_rows));
    let start = dialog.selected.saturating_sub(capacity.saturating_sub(1));
    let mut list = Vec::new();
    for (row, index) in dialog.results.iter().enumerate().skip(start).take(capacity) {
        let entry = &dialog.entries[*index];
        let marker = if row == dialog.selected { '›' } else { ' ' };
        let state = if entry.reason.is_some() {
            "[unavailable] "
        } else {
            ""
        };
        let keys = if entry.keys.is_empty() {
            format!(":{}", entry.action.command.name())
        } else {
            entry.keys.join(" / ")
        };
        let label = if inner.width >= 60 {
            format!("{marker}{state}{:<35} {keys}", entry.label)
        } else {
            format!("{marker}{state}{} · {keys}", entry.label)
        };
        let mut line = Line::raw(display_text(&label));
        let row_style = if entry.reason.is_some() {
            text_style.fg(theme.color(ThemeRole::Disabled).resolve(app.truecolor))
        } else {
            text_style
        };
        line = line.style(if row == dialog.selected {
            row_style.add_modifier(Modifier::REVERSED)
        } else {
            row_style
        });
        hits.insert(
            Rect::new(inner.x, inner.y + 1 + list.len() as u16, inner.width, 1),
            Hit::Action(Invocation {
                command: Command::HelpSelect,
                argument: Argument::Number(row + 1),
            }),
        );
        list.push(line);
    }
    if list.is_empty() {
        list.push(Line::raw("No matching actions"));
    }
    frame.render_widget(
        Paragraph::new(list).style(text_style),
        Rect::new(inner.x, inner.y + 1, inner.width, capacity as u16),
    );
    let selected = dialog
        .results
        .get(dialog.selected)
        .map(|index| &dialog.entries[*index]);
    let detail = if let Some(error) = &dialog.error {
        error.clone()
    } else if let Some(entry) = selected {
        if let Some(reason) = entry.reason {
            reason.into()
        } else {
            format!(
                ":{}{}",
                entry.action.command.usage(),
                if entry.keys.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", entry.keys.join(" / "))
                }
            )
        }
    } else {
        "Search by action, command or configured key".into()
    };
    let detail_area = Rect::new(
        inner.x,
        inner.bottom() - detail_rows - footer_rows,
        inner.width,
        detail_rows,
    );
    frame.render_widget(
        Paragraph::new(
            wrap_cells(&display_text(&detail), inner.width)
                .into_iter()
                .take(usize::from(detail_rows))
                .map(Line::raw)
                .collect::<Vec<_>>(),
        )
        .style(text_style),
        detail_area,
    );
    let action = if selected.is_some_and(|entry| entry.needs_argument) {
        "[Enter arguments]"
    } else {
        "[Enter run]"
    };
    let footer = if footer_rows == 2 {
        vec![
            Line::raw(action),
            Line::raw(if dialog.editing {
                "↑/↓ select · Esc finish"
            } else {
                "j/k · / search · Esc back"
            }),
        ]
    } else {
        vec![Line::raw(format!(
            "{action} · {}",
            if dialog.editing {
                "↑/↓ select · Esc finish search"
            } else {
                "j/k select · / search · Esc back"
            }
        ))]
    };
    let footer_area = Rect::new(
        inner.x,
        inner.bottom() - footer_rows,
        inner.width,
        footer_rows,
    );
    frame.render_widget(Paragraph::new(footer).style(text_style), footer_area);
    hits.insert(
        Rect::new(
            footer_area.x,
            footer_area.y,
            (action.width() as u16).min(footer_area.width),
            1,
        ),
        Hit::Action(Invocation::plain(Command::Choose)),
    );
}
