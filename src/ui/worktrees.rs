// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! The worktrees of the repository, and what can be done with the selected one.

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    text::{Line, Span},
    widgets::Paragraph,
};

use super::{conversations::fit, popup};
use crate::{
    app::{App, Hit, HitMap, worktree_navigation::Picker},
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    vcs::{ChangeKind, WorkspaceLocation, display_path, display_text},
};

pub(super) fn draw(
    frame: &mut Frame<'_>,
    app: &App,
    picker: &Picker,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let columns = popup::content_width(area.width, popup::MEDIUM);
    let actions = action_rows(app, columns);
    let count = u16::try_from(picker.rows.len().max(1)).unwrap_or(u16::MAX);
    let rest = u16::try_from(actions.len()).unwrap_or(u16::MAX) + 5;
    let rect = popup::place(area, popup::MEDIUM, count.saturating_add(rest).min(28));
    let inner = popup::frame(frame, app, "Worktrees", rect, hits);
    let main = if picker.editing {
        ("Tab", "Results", KeyCode::Tab, KeyModifiers::NONE)
    } else {
        ("/", "Filter", KeyCode::Char('/'), KeyModifiers::NONE)
    };
    popup::buttons(
        frame,
        app,
        rect,
        &[
            ("Enter", "Open", KeyCode::Enter, KeyModifiers::NONE),
            main,
            ("Esc", "Close", KeyCode::Esc, KeyModifiers::NONE),
        ],
        hits,
    );
    let Some(view) = &app.repository else {
        frame.render_widget("This folder is not in Git or Jujutsu.", inner);
        return None;
    };

    let field = Rect::new(inner.x, inner.y, inner.width, inner.height.min(1));
    let mut filter = if picker.editing {
        super::composer::lines(
            &picker.query.editor,
            &picker.query.text,
            inner.width.saturating_sub(8),
            1,
        )
        .pop()
        .unwrap_or_default()
    } else {
        Line::raw(display_text(&picker.query.text))
    };
    filter.spans.insert(0, Span::raw("Filter: "));
    frame.render_widget(Paragraph::new(filter), field);
    if !picker.editing {
        hits.insert(field, Hit::Key(KeyCode::Char('/'), KeyModifiers::NONE));
    }

    // The path and the actions stay at the bottom, the list takes the rest.
    let bottom = u16::try_from(actions.len()).unwrap_or(u16::MAX) + 1;
    let list = Rect::new(
        inner.x,
        inner.y + 1,
        inner.width,
        inner.height.saturating_sub(1 + bottom).max(1),
    )
    .intersection(inner);
    if picker.rows.is_empty() {
        frame.render_widget("No worktree matches.", list);
    }
    let first = (picker.selected + 1).saturating_sub(usize::from(list.height));
    for ((row, &index), place) in picker.rows.iter().enumerate().skip(first).zip(list.rows()) {
        let tree = &view.worktrees[index];
        let pointer = if row == picker.selected { ">" } else { " " };
        let text = format!("{pointer} {}", describe(app, tree, inner.width));
        frame.render_widget(Line::raw(fit(&text, usize::from(inner.width))), place);
        if tree.available {
            hits.insert(
                place,
                Hit::Action(Invocation {
                    command: Command::Worktree,
                    argument: Argument::Text((index + 1).to_string()),
                }),
            );
        }
    }

    let mut below = inner.rows().skip(usize::from(1 + list.height));
    if let Some(tree) = picker
        .rows
        .get(picker.selected)
        .and_then(|&index| view.worktrees.get(index))
        && let Some(place) = below.next()
    {
        let path = display_path(&tree.root);
        frame.render_widget(
            Line::raw(super::conversations::fit_place(
                &path,
                usize::from(inner.width),
            )),
            place,
        );
    }
    for (buttons, place) in actions.into_iter().zip(below) {
        let mut x = place.x;
        for (text, key) in buttons {
            let width = u16::try_from(Line::raw(text.as_str()).width()).unwrap_or(u16::MAX);
            let button = Rect::new(x, place.y, width, 1).intersection(place);
            frame.render_widget(Line::raw(text), button);
            // In the field the letters are text, so a click acts by itself.
            if let Some(command) = Picker::command(key) {
                hits.insert(button, Hit::Action(Invocation::plain(command)));
            }
            x = x.saturating_add(width + 1);
        }
    }
    let row = popup::mark_current_row(frame, app, list);
    if picker.editing { None } else { row }
}

/// The buttons under the list, in as many rows as they need.
fn action_rows(app: &App, columns: u16) -> Vec<Vec<(String, char)>> {
    let mut rows: Vec<Vec<(String, char)>> = Vec::new();
    let mut used = usize::MAX;
    for (key, label) in Picker::ACTIONS {
        let available = Picker::command(key).is_some_and(|command| app.command_available(command));
        if !available {
            continue;
        }
        let text = format!("[{key} {label}]");
        let width = text.chars().count() + 1;
        if used.saturating_add(width) > usize::from(columns) {
            rows.push(Vec::new());
            used = 0;
        }
        used += width;
        if let Some(row) = rows.last_mut() {
            row.push((text, key));
        }
    }
    rows
}

fn describe(app: &App, tree: &WorkspaceLocation, width: u16) -> String {
    let here = app
        .repository
        .as_ref()
        .is_some_and(|view| view.comparison.workspace.root == tree.root);
    let branch = tree.branch.as_deref().map_or_else(
        || "no branch".into(),
        |branch| display_text(branch.strip_prefix("refs/heads/").unwrap_or(branch)),
    );
    let folder = tree.root.file_name().map_or_else(
        || display_path(&tree.root),
        |name| display_text(&name.to_string_lossy()),
    );
    let changed = here
        && app.repository.as_ref().is_some_and(|view| {
            view.comparison.changes.iter().any(|change| {
                change.provenance.staged
                    || change.provenance.unstaged
                    || change.provenance.untracked
                    || change.kind == ChangeKind::Conflict
            })
        });
    let state = if !tree.available {
        "folder missing"
    } else if changed {
        "here, not committed"
    } else if here {
        "here"
    } else if tree.locked {
        "locked"
    } else {
        ""
    };
    let context = if here {
        app.worktree_context()
    } else {
        app.navigation
            .cached_context(&tree.root)
            .unwrap_or_default()
            .to_owned()
    };
    let columns = usize::from(width).saturating_sub(2 + 20);
    let name = (columns / 2).clamp(12, 32);
    let icons = super::icons::Icons::new(app);
    format!(
        "{}{:<name$}{}{:<name$}{state:<20}{context}",
        icons.branch(),
        fit(&branch, name - 1),
        icons.folder(),
        fit(&folder, name - 1),
    )
}
