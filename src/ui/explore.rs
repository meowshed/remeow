// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use crate::config::ThemeRole;
use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span},
};

use crate::{
    app::{App, Hit, HitMap, Pane},
    vcs::display_path,
};

/// The open file with its section, and whether it is part of the review.
pub(super) fn title(app: &App, width: u16) -> (String, String) {
    let source = &app.explore;
    let Some(document) = &source.document else {
        return (
            super::suffix(&display_path(&app.workspace), width),
            String::new(),
        );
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
    let changed = app.repository.as_ref().is_some_and(|view| {
        view.review
            .files
            .iter()
            .any(|file| file.path == document.path)
    });
    let state = if changed { "changed" } else { "not changed" };
    let path = super::icons::Icons::new(app).path(&document.path);
    let cells = |text: &str| u16::try_from(Line::raw(text).width()).unwrap_or(u16::MAX);
    let free = width.saturating_sub(cells(state) + 2);
    let title = format!("{path}{scope}");
    if cells(&title) <= free {
        (title, state.into())
    } else if cells(&path) <= free {
        (path, state.into())
    } else {
        (super::suffix(&path, width), String::new())
    }
}

pub(super) fn lines(
    app: &App,
    width: u16,
    height: usize,
    area: ratatui::layout::Rect,
    hits: &mut HitMap,
) -> Vec<Line<'static>> {
    let source = &app.explore;
    let Some(document) = &source.document else {
        let mut lines = vec![Line::from(format!(
            "{} or :open PATH opens a file",
            app.key_hint(crate::config::Command::FindFiles)
        ))];
        for (offset, (action, label)) in app
            .starter_actions()
            .into_iter()
            .take(height.saturating_sub(lines.len()))
            .enumerate()
        {
            hits.insert(
                ratatui::layout::Rect::new(area.x, area.y + 1 + offset as u16, width, 1),
                Hit::Action(action),
            );
            lines.push(Line::raw(label));
        }
        return lines;
    };
    let mut lines = Vec::new();
    let rows = height;
    let range = source.selection_range();
    let number_width = document.len().to_string().len();
    let code_width = width.saturating_sub(number_width as u16 + 4);
    use crate::app::viewport::{Segment, segment_at, segments, visual_rows};
    let groups = source.visible_lines(rows).map(|index| {
        let count = if app.settings.reading.wrap {
            segments(document.line(index), code_width)
        } else {
            vec![Segment::default()]
        };
        let selected = (index == source.line).then(|| {
            segment_at(
                &count,
                app.caret_for(Pane::Main)
                    .actual_column(document.line(index)),
            )
        });
        let len = count.len();
        (
            (index, std::sync::Arc::<[Segment]>::from(count)),
            len,
            selected,
        )
    });
    for (row_index, visual) in visual_rows(groups, rows).into_iter().enumerate() {
        let (index, starts) = &visual.source;
        let index = *index;
        let segment = app.settings.reading.wrap.then(|| starts[visual.segment]);
        let left = segment.map_or_else(
            || app.source_left(Pane::Main, crate::review::Side::Current),
            |segment| segment.column,
        );
        let code_start = area.x + number_width as u16 + 4;
        hits.insert(
            ratatui::layout::Rect::new(code_start, area.y + row_index as u16, code_width, 1),
            Hit::Source {
                row: crate::app::caret::SourceRow::Explore(index),
                side: None,
                left,
                code_start,
            },
        );
        let marker = if visual.selected {
            "›"
        } else if visual.segment > 0 {
            "↪"
        } else {
            " "
        };
        let separator = if let Some(marker) = app.thread_marker_on(
            &document.path,
            crate::packet::Side::Current,
            index,
            Some(document.identity()),
        ) {
            marker
        } else if app
            .diagnostic_at(&document.path, document.identity(), index)
            .is_some()
        {
            '!'
        } else {
            if app.settings.theme.ascii_glyphs {
                '|'
            } else {
                '│'
            }
        };
        let number = if visual.segment > 0 {
            String::new()
        } else {
            app.source_number(index, source.line)
        };
        let row = format!("{marker}{number:>number_width$} {separator} ");
        let text = document
            .line(index)
            .strip_suffix('\n')
            .unwrap_or_else(|| document.line(index));
        let style = if !app.exact_visual()
            && range.is_some_and(|(first, last)| (first..=last).contains(&index))
        {
            Style::new().add_modifier(Modifier::REVERSED)
        } else {
            Style::new()
        };
        let marker_style = match separator {
            '●' | '*' => style
                .fg(app
                    .settings
                    .theme
                    .color(ThemeRole::Info)
                    .resolve(app.truecolor))
                .add_modifier(Modifier::BOLD),
            '!' => style
                .fg(app
                    .settings
                    .theme
                    .color(ThemeRole::Warning)
                    .resolve(app.truecolor))
                .add_modifier(Modifier::BOLD),
            _ => style,
        };
        let mut spans = vec![Span::styled(row, marker_style)];
        spans.extend(super::syntax::caret_spans(
            app,
            text,
            document.line_start(index),
            document.syntax.as_deref(),
            style,
            super::syntax::SourceViewport {
                identity: Some(document.identity()),
                intraline: &[],
                changed: Style::new(),
                width: code_width,
                left,
                start_byte: segment.map(|segment| segment.byte),
                caret: (visual.selected && app.focus == Pane::Main && app.modal.is_none())
                    .then(|| app.caret_byte(Pane::Main)),
                key: crate::app::caret::LineKey {
                    pane: Pane::Main,
                    path: document.path.clone(),
                    side: crate::review::Side::Current,
                    line: index,
                },
            },
        ));
        if visual.segment == 0
            && let Some(count) = source.folded_lines(index)
        {
            spans.push(Span::styled(format!(" · {count} lines folded"), style));
        }
        lines.push(Line::from(spans));
    }
    lines
}
