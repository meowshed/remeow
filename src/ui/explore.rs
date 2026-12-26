// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use crate::config::ThemeRole;
use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span},
};

use crate::{
    app::{App, Hit, HitMap, Pane},
    review::{LineChange, Side},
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
    let state = match app.changes_in_document() {
        Some((_, file)) => {
            let changes = file.current_changes();
            let at = changes
                .iter()
                .filter(|change| change.anchor(document.len()) <= source.line)
                .count();
            match changes.len() {
                0 => "changed".into(),
                count => format!("change {at} of {count}"),
            }
        }
        None if app.repository.as_ref().is_some_and(|view| {
            view.review
                .files
                .iter()
                .any(|file| file.path == document.path)
        }) =>
        {
            "changed".into()
        }
        None => "not changed".to_owned(),
    };
    let path = super::icons::Icons::new(app).path(&document.path);
    let cells = |text: &str| u16::try_from(Line::raw(text).width()).unwrap_or(u16::MAX);
    let free = width.saturating_sub(cells(&state) + 2);
    let title = format!("{path}{scope}");
    if cells(&title) <= free {
        (title, state)
    } else if cells(&path) <= free {
        (path, state)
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
    let changed = app.changes_in_document();
    let changes = changed.map_or_else(Vec::new, |(file, changed)| {
        let mut changes = changed.current_changes();
        // An accepted change is as good as any other code.
        changes.retain(|change| {
            let at = change.lines.start;
            let hunk = changed
                .hunks
                .iter()
                .position(|hunk| hunk.current.start <= at && at <= hunk.current.end);
            !hunk.is_some_and(|hunk| app.review.hides(file, Some(hunk)))
        });
        changes
    });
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
        let change = changes
            .iter()
            .find_map(|change| change.at(index, document.len()));
        let mut look = Look::new(app, change);
        if index == source.line {
            look.row = super::syntax::cursor_line(app, look.row);
        }
        let sign = if visual.segment == 0 { look.sign } else { ' ' };
        let row = format!("{marker}{number:>number_width$}{sign}{separator} ");
        let text = document
            .line(index)
            .strip_suffix('\n')
            .unwrap_or_else(|| document.line(index));
        let style = if !app.exact_visual()
            && range.is_some_and(|(first, last)| (first..=last).contains(&index))
        {
            look.row.add_modifier(Modifier::REVERSED)
        } else {
            look.row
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
            _ => style.patch(look.gutter),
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
                intraline: match changed {
                    Some((file, _))
                        if change == Some(LineChange::Changed)
                            && app.settings.reading.intraline =>
                    {
                        app.repository.as_ref().map_or(&[][..], |view| {
                            view.review
                                .evidence
                                .spans(file, Side::Current, index as u32)
                        })
                    }
                    _ => &[],
                },
                changed: look.word,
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
            spans.push(Span::styled(
                format!(" · {} folded", crate::vcs::counted(count, "line")),
                style,
            ));
        }
        if visual.segment + 1 == starts.len()
            && let Some(note) = app.thread_note(
                &document.path,
                crate::packet::Side::Current,
                index,
                Some(document.identity()),
            )
        {
            super::review::append_note(app, &mut spans, &note, width, look.row);
        }
        let mut line = Line::from(spans);
        let free = usize::from(width).saturating_sub(line.width());
        if look.row != Style::new() && free > 0 {
            line.push_span(Span::styled(" ".repeat(free), look.row));
        }
        lines.push(line);
    }
    lines
}

/// How a line of the open file shows what the review changed in it.
struct Look {
    sign: char,
    gutter: Style,
    row: Style,
    word: Style,
}

impl Look {
    fn new(app: &App, change: Option<LineChange>) -> Self {
        let (sign, color, looks) = match change {
            None => {
                return Self {
                    sign: ' ',
                    gutter: Style::new(),
                    row: Style::new(),
                    word: Style::new(),
                };
            }
            Some(LineChange::Added) => (
                '+',
                ThemeRole::DiffAdded,
                Some((ThemeRole::DiffAddedLine, ThemeRole::DiffAddedWord)),
            ),
            Some(LineChange::Changed) => (
                '~',
                ThemeRole::DiffChanged,
                Some((ThemeRole::DiffChangedLine, ThemeRole::DiffChangedWord)),
            ),
            Some(LineChange::Removed) => ('-', ThemeRole::DiffRemoved, None),
        };
        let theme = &app.settings.theme;
        let gutter = Style::new().fg(theme.color(color).resolve(app.truecolor));
        // Without a background the sign alone shows the change, so that the
        // text keeps the colors of its syntax.
        let (row, word) = looks
            .filter(|_| app.colors_enabled)
            .map(|(row, word)| {
                (
                    theme.look(row).style(app.truecolor),
                    theme.look(word).style(app.truecolor),
                )
            })
            .filter(|(row, _)| row.bg.is_some())
            .unwrap_or_else(|| {
                let word = if looks.is_some() {
                    Style::new().add_modifier(Modifier::UNDERLINED | Modifier::BOLD)
                } else {
                    Style::new()
                };
                (Style::new(), word)
            });
        Self {
            sign,
            gutter,
            row,
            word,
        }
    }
}
