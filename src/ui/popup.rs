// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! The one frame that every popup uses: size, place, colors, the close control
//! and the current row.

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Position, Rect},
    style::{Modifier, Style},
    text::Line,
    widgets::{Block, Borders, Clear},
};

use crate::{
    app::{App, Hit, HitMap},
    config::ThemeRole,
};

/// Forms, confirmations and short messages.
pub(crate) const SMALL: u16 = 62;
/// Lists, conversations and details.
pub(crate) const MEDIUM: u16 = 86;
/// Pickers with a preview.
pub(super) const LARGE: u16 = 120;

/// Columns that must stay free beside a popup. Without them it fills the screen.
const MARGIN: u16 = 4;
/// A lower screen gives a popup all of its rows.
const MIN_ROWS: u16 = 20;

/// Marks the drawn caret of a text field or source line until the end of the
/// frame, when the terminal cursor moves there. The terminal never sees it.
pub(super) const CARET: Modifier = Modifier::SLOW_BLINK;

/// The columns a popup of this kind has for its content.
pub(crate) fn content_width(screen: u16, width: u16) -> u16 {
    outer_width(screen, width).saturating_sub(2)
}

fn outer_width(screen: u16, width: u16) -> u16 {
    if width.saturating_add(MARGIN) > screen {
        screen
    } else {
        width
    }
}

/// Center a popup, or fill the screen when it would not fit with a margin.
pub(super) fn place(area: Rect, width: u16, rows: u16) -> Rect {
    let fills = width.saturating_add(MARGIN) > area.width || area.height < MIN_ROWS;
    if fills {
        return area;
    }
    let height = rows.min(area.height);
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

/// Put a popup under the row it refers to, or above it, or in the center when
/// neither side has the space.
pub(super) fn place_at(area: Rect, width: u16, rows: u16, line: Option<u16>) -> Rect {
    let mut rect = place(area, width, rows);
    // The message line and the action bar stay readable.
    let bottom = area.bottom().saturating_sub(2);
    if let Some(line) = line
        && rect != area
    {
        if line + 1 + rect.height <= bottom {
            rect.y = line + 1;
        } else if area.y + rect.height <= line {
            rect.y = line - rect.height;
        }
    }
    rect
}

/// Buttons in the bottom border: the main one first and Escape last. When they
/// do not fit, the ones between go first.
pub(super) fn buttons(
    frame: &mut Frame<'_>,
    app: &App,
    rect: Rect,
    buttons: &[(&str, &str, KeyCode, KeyModifiers)],
    hits: &mut HitMap,
) {
    let rect = surface(frame, app, rect);
    let mut shown: Vec<_> = buttons
        .iter()
        .map(|(key, label, code, modifiers)| (format!("[{key} {label}]"), *code, *modifiers))
        .collect();
    let cells = |text: &str| u16::try_from(Line::raw(text).width()).unwrap_or(u16::MAX);
    while shown.len() > 1
        && shown.iter().map(|(text, ..)| cells(text) + 1).sum::<u16>() + 3 > rect.width
    {
        let last = shown.len() - 1;
        shown.remove(last.saturating_sub(1));
    }
    if rect.height < 2 {
        return;
    }
    let plain = app.settings.screen_reader;
    let style = Style::new().fg(app
        .settings
        .theme
        .color(ThemeRole::FloatTitle)
        .resolve(app.truecolor));
    let row = if plain {
        Rect::new(rect.x, rect.bottom() - 1, rect.width, 1)
    } else {
        Rect::new(
            rect.x + 1,
            rect.bottom() - 1,
            rect.width.saturating_sub(2),
            1,
        )
    };
    let mut x = if plain { row.x } else { row.x + 1 };
    for (text, code, modifiers) in shown {
        let button = Rect::new(x, row.y, cells(&text), 1).intersection(row);
        x += cells(&text) + 1;
        // A space on both sides separates the buttons from the border line.
        let padded =
            Rect::new(button.x.saturating_sub(1), row.y, button.width + 2, 1).intersection(row);
        frame.render_widget(Line::raw(" ".repeat(usize::from(padded.width))), padded);
        frame.render_widget(Line::styled(text, style), button);
        hits.insert(button, Hit::Key(code, modifiers));
    }
}

/// Break sentences between words. Only a word longer than a row is cut.
pub(crate) fn prose(text: &str, width: u16) -> Vec<Line<'static>> {
    let width = usize::from(width).max(1);
    let mut rows = vec![String::new()];
    for word in text.split_whitespace() {
        let row = rows.last_mut().unwrap();
        let joined = Line::raw(row.as_str()).width() + Line::raw(word).width() + 1;
        if row.is_empty() {
            row.push_str(word);
        } else if joined <= width {
            row.push(' ');
            row.push_str(word);
        } else {
            rows.push(word.to_owned());
        }
    }
    rows.iter()
        .flat_map(|row| super::conversations::wrap(row, u16::try_from(width).unwrap_or(u16::MAX)))
        .collect()
}

/// A screen reader gets every popup as a whole screen without borders.
fn surface(frame: &Frame<'_>, app: &App, rect: Rect) -> Rect {
    if app.settings.screen_reader {
        frame.area()
    } else {
        rect
    }
}

/// Draw the empty frame and return the area for the content.
pub(super) fn frame(
    frame: &mut Frame<'_>,
    app: &App,
    title: &str,
    rect: Rect,
    hits: &mut HitMap,
) -> Rect {
    let inner = open_frame(frame, app, title, rect, hits);
    if app.settings.screen_reader {
        // The buttons in the last row have Escape.
        return inner;
    }
    let close = if app.settings.theme.ascii_glyphs {
        "[x]"
    } else {
        "[×]"
    };
    let title_width = u16::try_from(Line::raw(title).width()).unwrap_or(u16::MAX);
    if rect.width >= title_width.saturating_add(8) {
        let control = Rect::new(rect.right() - 4, rect.y, 3, 1);
        let style = Style::new().fg(app
            .settings
            .theme
            .color(ThemeRole::FloatTitle)
            .resolve(app.truecolor));
        frame.render_widget(Line::styled(close, style), control);
        hits.insert(control, Hit::Dismiss);
    }
    inner
}

/// The frame without a close control, for a question that Escape answers.
pub(super) fn open_frame(
    frame: &mut Frame<'_>,
    app: &App,
    title: &str,
    rect: Rect,
    hits: &mut HitMap,
) -> Rect {
    let theme = &app.settings.theme;
    let color = |role| theme.color(role).resolve(app.truecolor);
    if app.settings.screen_reader {
        let rect = frame.area();
        hits.insert(rect, Hit::Occluded);
        frame.render_widget(Clear, rect);
        let style = Style::new()
            .fg(color(ThemeRole::FloatText))
            .bg(color(ThemeRole::FloatBackground));
        frame.render_widget(Block::default().style(style), rect);
        let [top, inner, _] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .areas(rect);
        frame.render_widget(Line::raw(title.trim().to_owned()), top);
        return inner;
    }
    let block = Block::default()
        .border_set(theme.border_style.symbols())
        .title(title)
        .borders(Borders::ALL)
        .border_style(Style::new().fg(color(ThemeRole::FloatBorder)))
        .title_style(Style::new().fg(color(ThemeRole::FloatTitle)))
        .style(
            Style::new()
                .fg(color(ThemeRole::FloatText))
                .bg(color(ThemeRole::FloatBackground)),
        );
    hits.insert(rect, Hit::Occluded);
    let inner = block.inner(rect);
    frame.render_widget(Clear, rect);
    frame.render_widget(block, rect);
    inner
}

/// Give the row that starts with a pointer the selection look, and report
/// where it is.
pub(super) fn mark_current_row(frame: &mut Frame<'_>, app: &App, inner: Rect) -> Option<Position> {
    let ascii = app.settings.theme.ascii_glyphs;
    let style = app
        .settings
        .theme
        .look(ThemeRole::Selection)
        .style(app.truecolor);
    let buffer = frame.buffer_mut();
    let y = inner
        .rows()
        .map(|row| row.y)
        .find(|y| pointer(buffer, inner, *y))?;
    if !ascii {
        buffer[(inner.x, y)].set_symbol("›");
    }
    buffer.set_style(Rect::new(inner.x, y, inner.width, 1), style);
    Some(Position::new(inner.x, y))
}

/// Find the pointer in the first column of a pane.
pub(super) fn current_row(frame: &mut Frame<'_>, area: Rect) -> Option<Position> {
    let buffer = frame.buffer_mut();
    area.rows()
        .map(|row| row.y)
        .find(|y| pointer(buffer, area, *y))
        .map(|y| Position::new(area.x, y))
}

fn pointer(buffer: &ratatui::buffer::Buffer, area: Rect, y: u16) -> bool {
    area.width > 0 && matches!(buffer[(area.x, y)].symbol(), "›" | ">")
}

/// Remove the caret marks and return the first marked place.
pub(super) fn take_caret(frame: &mut Frame<'_>) -> Option<Position> {
    let buffer = frame.buffer_mut();
    let mut found = None;
    for index in 0..buffer.content.len() {
        if buffer.content[index].modifier.contains(CARET) {
            buffer.content[index].modifier.remove(CARET);
            found = found.or_else(|| Some(Position::from(buffer.pos_of(index))));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prose_breaks_between_words_and_cuts_only_long_ones() {
        let rows = |text| -> Vec<String> {
            super::prose(text, 10)
                .iter()
                .map(ToString::to_string)
                .collect()
        };
        assert_eq!(rows("one two three four"), ["one two", "three four"]);
        assert_eq!(rows("a abcdefghijkl"), ["a", "abcdefghij", "kl"]);
        assert_eq!(rows(""), [""]);
    }

    #[test]
    fn popups_keep_a_margin_or_fill_the_screen() {
        for (width, height, kind) in [
            (120, 36, SMALL),
            (80, 24, SMALL),
            (80, 24, MEDIUM),
            (79, 24, LARGE),
            (60, 18, SMALL),
            (50, 16, SMALL),
            (20, 8, MEDIUM),
        ] {
            let area = Rect::new(0, 0, width, height);
            let rect = place(area, kind, 10);
            assert_eq!(area.intersection(rect), rect, "{width}x{height} {kind}");
            assert!(
                rect == area || rect.width + MARGIN <= width,
                "{width}x{height} {kind} {rect:?}"
            );
            assert_eq!(content_width(width, kind), rect.width - 2);
        }
    }
}
