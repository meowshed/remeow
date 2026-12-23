// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span},
};

use crate::{app::App, vcs::display_path};

pub(super) fn lines(app: &App, width: u16, height: usize) -> Vec<Line<'static>> {
    let source = &app.explore;
    let Some(document) = &source.document else {
        return vec![
            Line::from(display_path(&app.workspace)),
            Line::from("Explore · read-only"),
            Line::from("Leader f or :open PATH opens a source file"),
        ];
    };
    let text = document.line(source.line);
    let indent = text.len() - text.trim_start_matches([' ', '\t']).len();
    let scope = document
        .syntax
        .as_deref()
        .and_then(|syntax| syntax.markdown.as_ref())
        .and_then(|markdown| markdown.at(document.line_start(source.line) + indent))
        .map(|heading| heading.breadcrumb.as_str())
        .or_else(|| {
            document
                .scope(source.line, false)
                .map(|scope| scope.label.as_str())
        })
        .map_or_else(String::new, |label| {
            format!(" · {}", crate::vcs::display_text(label))
        });
    let mut lines = vec![
        Line::from(display_path(&document.path)),
        Line::from(format!(
            "Explore · read-only · line {}/{}{scope}",
            source.line + 1,
            document.len()
        )),
    ];
    let rows = height.saturating_sub(2);
    let range = source.selection_range();
    let number_width = document.len().to_string().len();
    for index in source.visible_lines(rows) {
        let marker = if index == source.line { "›" } else { " " };
        let separator = if app
            .diagnostic_at(&document.path, document.identity(), index)
            .is_some()
        {
            '!'
        } else {
            '│'
        };
        let row = format!("{marker}{:>number_width$} {separator} ", index + 1);
        let text = document
            .line(index)
            .strip_suffix('\n')
            .unwrap_or_else(|| document.line(index));
        let style = if index == source.line
            || range.is_some_and(|(first, last)| (first..=last).contains(&index))
        {
            Style::new().add_modifier(Modifier::REVERSED)
        } else {
            Style::new()
        };
        let mut spans = vec![Span::styled(row, style)];
        spans.extend(super::syntax::source_spans(
            app,
            text,
            document.line_start(index),
            document.syntax.as_deref(),
            style,
            width,
        ));
        if let Some(count) = source.folded_lines(index) {
            spans.push(Span::styled(format!(" · {count} lines folded"), style));
        }
        lines.push(Line::from(spans));
    }
    lines
}
