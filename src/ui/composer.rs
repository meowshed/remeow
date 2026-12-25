// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::{app::composer::Composer, vcs::display_text};

pub(super) fn lines(
    editor: &Composer,
    body: &str,
    width: u16,
    height: usize,
) -> Vec<Line<'static>> {
    let width = usize::from(width.max(1));
    let cursor = editor.cursor(body);
    let selection = editor.selection(body);
    let mut rows = vec![Vec::new()];
    let mut column = 0;
    let mut caret_row = 0;
    for (index, grapheme) in body
        .grapheme_indices(true)
        .chain(std::iter::once((body.len(), "")))
    {
        let newline = grapheme == "\n";
        let at_caret = index == cursor;
        let selected = selection
            .as_ref()
            .is_some_and(|range| range.contains(&index));
        let text = if newline || grapheme.is_empty() {
            " ".to_owned()
        } else {
            display_text(grapheme)
        };
        let cells = text.width().max(1);
        if column > 0 && column + cells > width {
            rows.push(Vec::new());
            column = 0;
        }
        if at_caret {
            caret_row = rows.len() - 1;
        }
        let style = if at_caret {
            Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD | super::popup::CARET)
        } else if selected {
            Style::new().add_modifier(Modifier::REVERSED)
        } else {
            Style::default()
        };
        if !newline || at_caret || selected {
            rows.last_mut().unwrap().push(Span::styled(text, style));
            column += cells;
        }
        if newline {
            rows.push(Vec::new());
            column = 0;
        }
    }
    let height = height.max(1);
    let first = caret_row.saturating_sub(height.saturating_sub(1));
    rows.into_iter()
        .skip(first)
        .take(height)
        .map(Line::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    #[test]
    fn narrow_projection_scrolls_to_caret_and_keeps_selection() {
        let mut editor = Composer::default();
        let mut body = String::from(
            "abc🙂
last",
        );
        let rows = lines(&editor, &body, 4, 1);
        assert!(
            rows[0]
                .spans
                .iter()
                .any(|span| span.style.add_modifier.contains(Modifier::REVERSED))
        );
        editor.edit(
            &mut body,
            KeyEvent::new(KeyCode::Home, KeyModifiers::CONTROL),
        );
        editor.edit(
            &mut body,
            KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT),
        );
        let rows = lines(&editor, &body, 4, 2);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].spans[0].content, "a");
        assert!(
            rows[0].spans[0]
                .style
                .add_modifier
                .contains(Modifier::REVERSED)
        );
    }
}
