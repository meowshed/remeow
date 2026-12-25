// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! The worktrees and what each of them waits for.

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    style::{Modifier, Style},
    text::Line,
};

use super::{conversations::fit, popup};
use crate::{
    app::{App, Hit, HitMap},
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    vcs::display_text,
};

pub(super) fn draw(
    frame: &mut Frame<'_>,
    app: &App,
    selected: usize,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let entries = app.needs_rows();
    let rows = u16::try_from(entries.len().max(1) + 3).unwrap_or(u16::MAX);
    let rect = popup::place(area, popup::MEDIUM, rows.min(24));
    let inner = popup::frame(frame, app, "Needs you", rect, hits);
    let close = ("Esc", "Close", KeyCode::Esc, KeyModifiers::NONE);
    if entries.is_empty() {
        frame.render_widget("Looking at the worktrees…", inner);
        popup::buttons(frame, app, rect, &[close], hits);
        return None;
    }
    let width = usize::from(inner.width);
    // State and numbers stay. The names share the rest.
    let names = width.saturating_sub(2 + 10 + 5 + 9).max(12);
    let (place, agent) = (names * 3 / 5, names - names * 3 / 5);
    let line = |pointer: &str, cells: [String; 5]| {
        let [name, who, state, new, unsent] = cells;
        fit(
            &format!(
                "{pointer} {:<place$}{:<agent$}{state:<10}{new:>4} {unsent:>9}",
                fit(&name, place - 1),
                fit(&who, agent - 1),
            ),
            width,
        )
    };
    let header = ["Worktree", "Agent", "State", "New", "Not sent"].map(str::to_owned);
    let mut lines = inner.rows();
    frame.render_widget(
        Line::styled(line(" ", header), Style::new().add_modifier(Modifier::BOLD)),
        lines.next()?,
    );
    let capacity = usize::from(inner.height.saturating_sub(1)).max(1);
    let selected = selected.min(entries.len() - 1);
    let first = (selected + 1).saturating_sub(capacity);
    for ((index, entry), row) in entries.iter().enumerate().skip(first).zip(lines) {
        let root = &entry.workspace.root;
        let mut name = root.file_name().map_or_else(
            || crate::vcs::display_path(root),
            |name| display_text(&name.to_string_lossy()),
        );
        if *root == app.workspace {
            name.push_str(" (here)");
        }
        let overview = &entry.overview;
        let pointer = if index == selected { ">" } else { " " };
        let text = line(
            pointer,
            [
                name,
                overview
                    .agent
                    .as_ref()
                    .map_or_else(|| "none".into(), super::short_agent_name),
                entry.need().label().into(),
                overview.inbox.unread.to_string(),
                overview.unsent.to_string(),
            ],
        );
        frame.render_widget(Line::raw(text), row);
        hits.insert(
            row,
            Hit::Action(Invocation {
                command: Command::Choose,
                argument: Argument::Number(index + 1),
            }),
        );
    }
    popup::buttons(
        frame,
        app,
        rect,
        &[("Enter", "Open", KeyCode::Enter, KeyModifiers::NONE), close],
        hits,
    );
    popup::mark_current_row(frame, app, inner)
}
