// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! The comment editor: the code it is about, the text and the type.

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
};

use super::{composer, popup};
use crate::{
    app::{App, Hit, HitMap, directives::Draft},
    config::{
        Command, ThemeRole,
        invocation::{Argument, Invocation},
    },
    packet::DirectiveKind,
    vcs::display_text,
};

/// Source lines above the text. More of them would push the text away.
const EXCERPT: usize = 3;
/// The text grows with what is written, up to this many rows.
const TEXT: usize = 10;

pub(super) fn draw(
    frame: &mut Frame<'_>,
    app: &App,
    draft: &Draft,
    area: Rect,
    line: Option<Position>,
    hits: &mut HitMap,
) -> Option<Position> {
    let theme = &app.settings.theme;
    let color = |role| Style::new().fg(theme.color(role).resolve(app.truecolor));
    let width = popup::content_width(area.width, popup::SMALL);
    let mut head = excerpt(draft, theme.ascii_glyphs || app.settings.screen_reader)
        .into_iter()
        .map(|text| Line::styled(text, color(ThemeRole::Muted)))
        .collect::<Vec<_>>();
    let notice = app
        .composer_notice
        .as_ref()
        .map(|text| Line::styled(display_text(text), color(ThemeRole::Warning)));

    let written = composer::lines(&draft.editor, &draft.instruction, width, usize::MAX).len();
    let wanted = written.clamp(3, TEXT);
    // Two borders, the label, the type and two empty rows.
    let rows = head.len() + usize::from(notice.is_some()) + wanted + 6;
    let rect = popup::place_at(
        area,
        popup::SMALL,
        u16::try_from(rows).unwrap_or(u16::MAX),
        line.map(|line| line.y),
    );
    let title = draft.reference().map_or_else(
        || "Comment".into(),
        |location| format!("Comment · {}", location.place()),
    );
    let inner = popup::frame(frame, app, &title, rect, hits);
    let leave = if draft.instruction.trim().is_empty() {
        "Close"
    } else {
        "Keep draft"
    };
    popup::buttons(
        frame,
        app,
        rect,
        &[
            ("Enter", "Save", KeyCode::Enter, KeyModifiers::NONE),
            ("Tab", "Type", KeyCode::Tab, KeyModifiers::NONE),
            (
                "Ctrl-j",
                "New line",
                KeyCode::Char('j'),
                KeyModifiers::CONTROL,
            ),
            ("Esc", leave, KeyCode::Esc, KeyModifiers::NONE),
        ],
        hits,
    );

    // The text and the type stay when the screen is low.
    let height = usize::from(inner.height);
    let fixed = 1 + usize::from(notice.is_some());
    let roomy = height >= head.len() + fixed + wanted + 3;
    if !roomy {
        head.truncate(height.saturating_sub(fixed + 2));
    }
    let mut lines = head;
    if roomy {
        lines.push(Line::raw(""));
    }
    if height > lines.len() + fixed + 1 {
        lines.push(Line::raw("Your comment, saved but not sent:"));
    }
    let count = height
        .saturating_sub(lines.len() + fixed + usize::from(roomy))
        .max(1);
    let text = composer::lines(&draft.editor, &draft.instruction, width, count);
    let end = lines.len() + count;
    lines.extend(text.into_iter().map(|line| {
        if draft.choosing {
            // The cursor is at the type.
            Line::from(
                line.spans
                    .into_iter()
                    .map(|span| Span::raw(span.content))
                    .collect::<Vec<_>>(),
            )
        } else {
            line
        }
    }));
    lines.resize_with(end + usize::from(roomy), Line::default);
    let kind_row = lines.len();
    lines.push(Line::default());
    lines.extend(notice);
    for (row, line) in inner.rows().zip(lines) {
        frame.render_widget(line, row);
    }
    let y = inner.y + u16::try_from(kind_row).ok()?;
    if y >= inner.bottom() {
        return None;
    }
    let row = Rect::new(inner.x, y, inner.width, 1);
    draw_kinds(frame, app, draft, row, hits)
}

/// The first lines of the code, with their numbers.
fn excerpt(draft: &Draft, ascii: bool) -> Vec<String> {
    let Some(location) = draft.reference() else {
        return Vec::new();
    };
    let bar = if ascii { '|' } else { '│' };
    let mut rows = Vec::new();
    if let (Some(range), Some(text)) = (location.range, &location.excerpt) {
        let total = text.lines().count().max(1);
        let shown = if total > EXCERPT { EXCERPT - 1 } else { total };
        for (offset, line) in (0..shown).zip(text.lines().chain(std::iter::once(""))) {
            let text = if line.trim().is_empty() {
                "(blank line)".into()
            } else {
                display_text(line)
            };
            rows.push(format!("{:>5} {bar} {text}", range.start as usize + offset));
        }
        if total > shown {
            rows.push(format!("      {bar} and {} more lines", total - shown));
        }
    }
    if let Some(end) = draft.asked_end() {
        rows.push(format!("Shortened to 16 KiB, selected up to line {end}"));
    }
    rows
}

fn draw_kinds(
    frame: &mut Frame<'_>,
    app: &App,
    draft: &Draft,
    row: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let ascii = app.settings.theme.ascii_glyphs;
    let choice = |kind: DirectiveKind| {
        let mark = match (kind == draft.kind, ascii) {
            (false, _) => " ",
            (true, false) => "•",
            (true, true) => "o",
        };
        format!("({mark}) {}", kind.label())
    };
    let all: usize = DirectiveKind::ALL
        .iter()
        .map(|kind| choice(*kind).chars().count() + 2)
        .sum();
    // A narrow popup shows only the current type. A click takes the next one.
    let narrow = all + 4 > usize::from(row.width);
    frame.render_widget("Type", Rect { width: 4, ..row }.intersection(row));
    let mut x = row.x + 6;
    let mut cursor = None;
    for (index, kind) in DirectiveKind::ALL.into_iter().enumerate() {
        let current = kind == draft.kind;
        if narrow && !current {
            continue;
        }
        let text = choice(kind);
        let cells = u16::try_from(text.chars().count()).unwrap_or(u16::MAX);
        let rect = Rect::new(x, row.y, cells, 1).intersection(row);
        let mut style = Style::new();
        if current && draft.choosing {
            style = style.add_modifier(Modifier::UNDERLINED | Modifier::BOLD);
            cursor = Some(Position::new(x + 1, row.y));
        }
        frame.render_widget(Line::styled(text, style), rect);
        hits.insert(
            rect,
            Hit::Action(Invocation {
                command: Command::DirectiveKindNext,
                argument: if narrow {
                    Argument::None
                } else {
                    Argument::Number(index + 1)
                },
            }),
        );
        x += cells + 2;
    }
    cursor
}
