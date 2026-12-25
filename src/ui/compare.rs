// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! What the files are compared with, and how to choose something else.

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    text::{Line, Span},
    widgets::Paragraph,
};

use super::{conversations::fit, popup};
use crate::{
    app::{
        App, Hit, HitMap,
        historical::{Dialog, Kind},
    },
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    vcs::display_text,
};

const ENTER: KeyCode = KeyCode::Enter;
const PLAIN: KeyModifiers = KeyModifiers::NONE;

/// The choices of "Compare with".
pub(super) fn draw(
    frame: &mut Frame<'_>,
    app: &App,
    selected: usize,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let options = app.comparison_options();
    let rows = u16::try_from(options.len() + 2).unwrap_or(u16::MAX);
    let rect = popup::place(area, popup::SMALL, rows.min(24));
    let inner = popup::frame(frame, app, "Compare with", rect, hits);
    let first = (selected + 1).saturating_sub(usize::from(inner.height));
    let width = usize::from(inner.width);
    for ((index, option), place) in options.iter().enumerate().skip(first).zip(inner.rows()) {
        let pointer = if index == selected { ">" } else { " " };
        let detail = if option.current {
            "now".to_owned()
        } else {
            display_text(&option.detail)
        };
        let detail = fit(&detail, width / 2);
        let label = width.saturating_sub(3 + detail.chars().count());
        frame.render_widget(
            Line::raw(format!(
                "{pointer} {:<label$} {detail}",
                fit(&display_text(&option.label), label)
            )),
            place,
        );
        if option.action.is_some() {
            hits.insert(
                place,
                Hit::Action(Invocation {
                    command: Command::Choose,
                    argument: Argument::Number(index + 1),
                }),
            );
        }
    }
    let mut buttons = vec![("Enter", "Compare", ENTER, PLAIN)];
    if app.command_available(Command::CreateCheckpoint) {
        buttons.push(("n", "New checkpoint", KeyCode::Char('n'), PLAIN));
    }
    buttons.push(("Esc", "Close", KeyCode::Esc, PLAIN));
    popup::buttons(frame, app, rect, &buttons, hits);
    popup::mark_current_row(frame, app, inner)
}

/// What is compared now. The paths and IDs are a section that starts closed.
pub(super) fn draw_info(
    frame: &mut Frame<'_>,
    app: &App,
    offset: usize,
    open: bool,
    area: Rect,
    hits: &mut HitMap,
) {
    let columns = usize::from(popup::content_width(area.width, popup::MEDIUM));
    let mut rows: Vec<String> = app
        .comparison_summary()
        .into_iter()
        .map(|(name, value)| fit(&format!("{name:<11} {value}"), columns))
        .collect();
    rows.push(String::new());
    let section = rows.len();
    let ascii = app.settings.theme.ascii_glyphs;
    let mark = match (open, ascii) {
        (true, false) => "▾",
        (false, false) => "▸",
        (true, true) => "[-]",
        (false, true) => "[+]",
    };
    rows.push(format!("{mark} Paths and IDs · i"));
    if open {
        rows.extend(app.comparison_info_rows());
    }
    let height = u16::try_from(rows.len() + 2).unwrap_or(u16::MAX);
    let rect = popup::place(area, popup::MEDIUM, height.min(24));
    let inner = popup::frame(frame, app, "Comparison", rect, hits);
    let first = offset.min(rows.len().saturating_sub(usize::from(inner.height)));
    for ((index, row), place) in rows.into_iter().enumerate().skip(first).zip(inner.rows()) {
        frame.render_widget(Line::raw(row), place);
        if index == section {
            hits.insert(place, Hit::Key(KeyCode::Char('i'), PLAIN));
        }
    }
    let mut buttons = Vec::new();
    if app.command_available(Command::Choose) {
        buttons.push(("Enter", "Change…", ENTER, PLAIN));
    }
    buttons.push(("Esc", "Close", KeyCode::Esc, PLAIN));
    popup::buttons(frame, app, rect, &buttons, hits);
}

/// Choose commits to look at.
pub(super) fn draw_history(
    frame: &mut Frame<'_>,
    app: &App,
    dialog: &Dialog,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let error = dialog.error.as_deref().map(display_text);
    let extra = u16::from(error.is_some());
    if dialog.kind != Kind::Commit {
        let title = if dialog.kind == Kind::MergeBase {
            "Compare with › Where a branch began"
        } else {
            "Compare with › Two revisions"
        };
        let rect = popup::place(area, popup::SMALL, 4 + extra);
        let inner = popup::frame(frame, app, title, rect, hits);
        let mut rows = inner.rows();
        for (index, (label, input)) in [("From", &dialog.base), ("To", &dialog.target)]
            .into_iter()
            .enumerate()
        {
            let place = rows.next()?;
            field(
                frame,
                &format!("{label:<6}"),
                input,
                index == dialog.field,
                place,
            );
            hits.insert(
                place,
                Hit::Action(Invocation {
                    command: Command::HistoryField,
                    argument: Argument::Number(index + 1),
                }),
            );
        }
        if let (Some(error), Some(place)) = (error, rows.next()) {
            frame.render_widget(fit(&error, usize::from(inner.width)), place);
        }
        popup::buttons(
            frame,
            app,
            rect,
            &[
                ("Enter", "Compare", ENTER, PLAIN),
                ("Tab", "Next", KeyCode::Tab, PLAIN),
                ("Esc", "Close", KeyCode::Esc, PLAIN),
            ],
            hits,
        );
        return None;
    }

    let choices = app
        .repository
        .as_ref()
        .map_or_else(Vec::new, |view| dialog.choices(&view.commits));
    let count = u16::try_from(choices.len().max(1)).unwrap_or(u16::MAX);
    let rect = popup::place(area, popup::MEDIUM, count.saturating_add(3 + extra).min(24));
    let inner = popup::frame(frame, app, "Compare with › A commit", rect, hits);
    let mut rows = inner.rows();
    field(frame, "Search: ", &dialog.query, true, rows.next()?);
    if let Some(error) = error {
        frame.render_widget(fit(&error, usize::from(inner.width)), rows.next()?);
    }
    let parents = choices
        .get(dialog.selected)
        .map_or(0, |commit| commit.parents.len());
    let list = Rect::new(
        inner.x,
        inner.y + 1 + extra,
        inner.width,
        inner.height.saturating_sub(1 + extra),
    );
    if choices.is_empty() {
        frame.render_widget(
            "No commit in the list matches. Enter tries it as a revision.",
            list,
        );
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64);
    let first = (dialog.selected + 1).saturating_sub(usize::from(list.height));
    let subject = usize::from(inner.width).saturating_sub(2 + 14 + 6);
    for ((index, commit), place) in choices.iter().enumerate().skip(first).zip(list.rows()) {
        let pointer = if index == dialog.selected { ">" } else { " " };
        let days = now.saturating_sub(commit.timestamp).max(0) / 86_400;
        frame.render_widget(
            Line::raw(format!(
                "{pointer} {:<14}{:<subject$}{:>6}",
                &commit.id[..12.min(commit.id.len())],
                fit(&display_text(&commit.subject), subject),
                format!("{days}d"),
            )),
            place,
        );
        hits.insert(
            place,
            Hit::Action(Invocation {
                command: Command::HistoryRow,
                argument: Argument::Number(index + 1),
            }),
        );
    }
    let parent = format!("Parent {} of {parents}", dialog.parent);
    let mut buttons = vec![("Enter", "Compare", ENTER, PLAIN)];
    if parents > 1 {
        buttons.push(("Tab", parent.as_str(), KeyCode::Tab, PLAIN));
    }
    buttons.push(("Esc", "Close", KeyCode::Esc, PLAIN));
    popup::buttons(frame, app, rect, &buttons, hits);
    popup::mark_current_row(frame, app, list);
    None
}

/// A field in one row. Only the one with the keys shows a caret.
fn field(
    frame: &mut Frame<'_>,
    label: &str,
    input: &crate::app::Prompt,
    focused: bool,
    place: Rect,
) {
    let used = u16::try_from(label.chars().count()).unwrap_or(u16::MAX);
    let mut line = if focused {
        super::composer::lines(
            &input.editor,
            &input.text,
            place.width.saturating_sub(used),
            1,
        )
        .pop()
        .unwrap_or_default()
    } else {
        Line::raw(display_text(&input.text))
    };
    line.spans.insert(0, Span::raw(label.to_owned()));
    frame.render_widget(Paragraph::new(line), place);
}
