// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::Line,
};

use crate::{
    app::{App, activity::Dialog, layout::wrap_cells},
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    vcs::display_text,
};

pub(super) fn lines(
    app: &App,
    dialog: &Dialog,
    area: Rect,
    actions: &mut Vec<(usize, Invocation)>,
) -> (&'static str, Vec<Line<'static>>) {
    let items = app.activity_items();
    let width = super::popup::content_width(area.width, super::popup::MEDIUM);
    let available = usize::from(area.height.saturating_sub(2));
    let footer_rows = if width < 60 { 2 } else { 1 };
    let list_rows = (available.saturating_sub(footer_rows) / 2).max(1);
    let selected = dialog.selected.min(items.len().saturating_sub(1));
    let start = selected.saturating_sub(list_rows.saturating_sub(1));
    let mut lines = Vec::new();
    for (index, item) in items.iter().enumerate().skip(start).take(list_rows) {
        let marker = if index == selected { '›' } else { ' ' };
        let mut line = Line::raw(format!("{marker} {}", display_text(&item.title)));
        if index == selected {
            line = line.style(Style::new().add_modifier(Modifier::REVERSED));
        }
        actions.push((
            lines.len(),
            Invocation {
                command: Command::ActivitySelect,
                argument: Argument::Number(index + 1),
            },
        ));
        lines.push(line);
    }
    if let Some(item) = items.get(selected) {
        let detail = item
            .detail
            .lines()
            .map(display_text)
            .collect::<Vec<_>>()
            .join("\n");
        let rows = wrap_cells(&detail, width);
        let capacity = crate::app::activity::detail_capacity(area.height, width, items.len());
        let offset = dialog
            .detail_offset
            .min(rows.len().saturating_sub(capacity));
        lines.extend(rows.into_iter().skip(offset).take(capacity).map(Line::raw));
    }
    if items.is_empty() {
        lines.push(Line::raw("No workspace or recent notices"));
    }
    let action = items
        .get(selected)
        .and_then(|item| item.command)
        .map(|command| format!("Enter {}", command.label()));
    let ack = items
        .get(selected)
        .is_some_and(|item| item.notice.is_some());
    if footer_rows == 2 {
        lines.push(Line::raw(action.unwrap_or_else(|| {
            if ack {
                "Alt-z acknowledge".into()
            } else {
                "j/k select".into()
            }
        })));
        lines.push(Line::raw(if ack {
            "Alt-z ack · Ctrl-u/d · Esc"
        } else {
            "j/k · Ctrl-u/d details · Esc"
        }));
    } else {
        let action = action.map_or_else(String::new, |action| format!("{action} · "));
        let ack = if ack { "Alt-z ack · " } else { "" };
        lines.push(Line::raw(format!("{action}{ack}Ctrl-u/d details · Esc")));
    }
    ("Workspace activity", lines)
}
