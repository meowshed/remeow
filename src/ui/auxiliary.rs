// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use crate::config::ThemeRole;
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
};

use crate::{
    app::{App, Hit, HitMap, Pane, auxiliary::list_top, file_list::Mark},
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    review::{Cursor, Row},
    vcs::{ChangeKind, display_text},
};

pub(super) fn lines(app: &App, pane: Pane, area: Rect, hits: &mut HitMap) -> Vec<Line<'static>> {
    match pane {
        Pane::Sidebar => sidebar(app, area, hits),
        Pane::Context => context(app, area, hits),
        Pane::Drawer => drawer(app, area, hits),
        Pane::Main => Vec::new(),
    }
}

fn sidebar(app: &App, area: Rect, hits: &mut HitMap) -> Vec<Line<'static>> {
    if app.repository.is_none() && app.found.is_none() {
        return Vec::new();
    }
    let height = usize::from(area.height);
    let visible = height.saturating_sub(1);
    let rows = app.file_rows();
    let selected = app.sidebar_row();
    let first = list_top(
        app.auxiliary.sidebar_scroll,
        selected.unwrap_or(0),
        rows.len(),
        visible,
    );
    let icons = super::icons::Icons::new(app);
    let color = |role: ThemeRole| app.settings.theme.color(role).resolve(app.truecolor);
    let mut lines = Vec::new();
    for (index, row) in rows.iter().enumerate().skip(first).take(visible) {
        let current = selected == Some(index);
        let pointer = match (current, app.settings.theme.ascii_glyphs) {
            (false, _) => ' ',
            (true, false) => '›',
            (true, true) => '>',
        };
        let indent = "  ".repeat(row.depth);
        let mut style = selected_style(app, Pane::Sidebar, current);
        let mut status = ' ';
        let mut tag = None;
        let mark = |kind| match kind {
            ChangeKind::Deleted => ('-', ThemeRole::DiffRemoved),
            ChangeKind::Added => ('+', ThemeRole::DiffAdded),
            _ => ('~', ThemeRole::DiffChanged),
        };
        if let Some(Mark::Other(kind)) = row.mark {
            let (mark, role) = mark(kind);
            status = mark;
            style = style.fg(color(role));
        } else if let Some(Mark::Review(number)) = row.mark
            && let Some(view) = &app.repository
        {
            let file = &view.review.files[number];
            let cursor = Cursor {
                file: number,
                row: Row::File,
            };
            let (mark, role) = mark(file.kind);
            status = if app.needs_fix(cursor) {
                '!'
            } else if app.review.accepted(cursor) {
                '✓'
            } else {
                mark
            };
            style = style.fg(color(role));
            tag = app.risk_labels(file, Row::File).first().copied();
        } else if row.root {
            style = style.fg(color(ThemeRole::Accent));
        } else if row.changed > 0 && app.auxiliary.files.all {
            style = style.fg(color(ThemeRole::DiffChanged));
        }
        let status = icons.review(status);
        let name = match row.open {
            Some(open) => format!("{} {}", icons.fold(!open), row.label),
            // A message in the place of files.
            None if row.note => format!("  {}", row.label),
            // A file has its name below the name of its folder.
            None if app.auxiliary.files.flat => format!("{}{}", icons.file(&row.path), row.label),
            None => format!("  {}{}", icons.file(&row.path), row.label),
        };
        if current {
            style = style.add_modifier(Modifier::BOLD);
        }
        row_hit(
            hits,
            area,
            lines.len(),
            Command::FileListRow,
            Argument::Number(index + 1),
        );
        let mut line = format!("{pointer}{status} {indent}{name}");
        // A cut word says nothing, so a narrow list has a shorter one or none.
        if let Some(tag) = tag {
            let room = usize::from(area.width).saturating_sub(Line::raw(line.as_str()).width());
            let words = [tag, crate::review::risk::Rule::short(tag)];
            if let Some(tag) = words.into_iter().find(|tag| tag.len() + 3 <= room) {
                line.push_str(&format!(" [{tag}]"));
            }
        }
        lines.push(Line::raw(line).style(style));
    }
    if visible != 0 && lines.is_empty() {
        lines.push(Line::raw(if app.review.all_accepted() {
            "Everything is accepted"
        } else {
            "No changed files"
        }));
    }
    row_hit(hits, area, lines.len(), Command::Basket, Argument::None);
    lines.push(Line::raw("[Pinned]"));
    lines
}

fn context(app: &App, area: Rect, hits: &mut HitMap) -> Vec<Line<'static>> {
    let Some(source) = &app.auxiliary.context else {
        return vec![Line::raw("Open source with :context_file PATH")];
    };
    let selected = app
        .auxiliary
        .context_line
        .min(source.len().saturating_sub(1));
    let (syntax, start) = source.syntax_site(selected);
    let crumb = syntax
        .as_ref()
        .and_then(|syntax| syntax.markdown.as_ref())
        .and_then(|markdown| markdown.at(start))
        .map_or_else(String::new, |heading| {
            format!(" :: {}", display_text(&heading.breadcrumb))
        });
    let mut lines = vec![
        Line::raw(format!(
            "{}{crumb}",
            super::icons::Icons::new(app).path(source.path())
        )),
        Line::raw(
            if app.context_packet_side(source.side()) == crate::packet::Side::Revision {
                "Historical target source"
            } else {
                source.label()
            },
        ),
    ];
    let height = usize::from(area.height.saturating_sub(2));
    let code_width = area.width.saturating_sub(6);
    use crate::app::viewport::{Segment, segment_at, segments, visual_rows};
    let first = app.context_top();
    let groups = (first..source.len().min(first + height)).filter_map(|index| {
        let text = source.line(index)?;
        let starts = if app.settings.reading.wrap {
            segments(text, code_width)
        } else {
            vec![Segment::default()]
        };
        let active = (index == selected)
            .then(|| segment_at(&starts, app.caret_for(Pane::Context).actual_column(text)));
        let len = starts.len();
        Some((
            (index, std::sync::Arc::<[Segment]>::from(starts)),
            len,
            active,
        ))
    });
    for (row_index, visual) in visual_rows(groups, height).into_iter().enumerate() {
        let (index, starts) = &visual.source;
        let index = *index;
        if let Some(text) = source.line(index) {
            let segment = app.settings.reading.wrap.then(|| starts[visual.segment]);
            let left = segment.map_or_else(
                || app.source_left(Pane::Context, source.side()),
                |segment| segment.column,
            );
            let code_start = area.x + 6;
            hits.insert(
                Rect::new(code_start, area.y + 2 + row_index as u16, code_width, 1),
                Hit::Source {
                    row: crate::app::caret::SourceRow::Context(index),
                    side: None,
                    left,
                    code_start,
                },
            );
            let marker = if let Some(marker) = app.thread_marker_on(
                source.path(),
                app.context_packet_side(source.side()),
                index,
                source.identity(),
            ) {
                marker
            } else if source
                .current_identity()
                .is_some_and(|identity| app.diagnostic_at(source.path(), identity, index).is_some())
            {
                '!'
            } else {
                ' '
            };
            let number = if visual.segment > 0 {
                String::new()
            } else {
                app.source_number(index, selected)
            };
            let pointer = if visual.selected {
                '›'
            } else if visual.segment > 0 {
                '↪'
            } else {
                ' '
            };
            let line = format!("{pointer}{number:>4}{marker}");
            let text = text.strip_suffix('\n').unwrap_or(text);
            let (syntax, start) = source.syntax_site(index);
            let style = if selected == index {
                super::syntax::cursor_line(app, Style::new())
            } else {
                Style::new()
            };
            let marker_style = match marker {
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
            let mut spans = vec![Span::styled(line, marker_style)];
            spans.extend(super::syntax::caret_spans(
                app,
                text,
                start,
                syntax.as_deref(),
                style,
                super::syntax::SourceViewport {
                    identity: source.current_identity(),
                    intraline: &[],
                    changed: Style::new(),
                    width: code_width,
                    left,
                    start_byte: segment.map(|segment| segment.byte),
                    caret: (visual.selected && app.focus == Pane::Context && app.modal.is_none())
                        .then(|| app.caret_byte(Pane::Context)),
                    key: crate::app::caret::LineKey {
                        pane: Pane::Context,
                        path: source.path().to_owned(),
                        side: source.side(),
                        line: index,
                    },
                },
            ));
            if style != Style::new() {
                spans = super::syntax::fit(spans, area.width, style);
            }
            lines.push(Line::from(spans));
        }
    }
    lines
}

fn drawer(app: &App, area: Rect, hits: &mut HitMap) -> Vec<Line<'static>> {
    let visible = usize::from(area.height);
    if let Some(rows) = &app.search.quickfix {
        let visible = visible.saturating_sub(1);
        let selected = app.auxiliary.drawer.min(rows.len().saturating_sub(1));
        let first = list_top(app.auxiliary.drawer_scroll, selected, rows.len(), visible);
        let mut lines = vec![Line::raw(format!(
            "Quickfix · {} results · [q / ]q",
            rows.len()
        ))];
        for (index, hit) in rows.iter().enumerate().skip(first).take(visible) {
            row_hit(
                hits,
                area,
                lines.len(),
                Command::DrawerItem,
                Argument::Number(index + 1),
            );
            lines.push(
                Line::raw(format!(
                    "{}{}  {}",
                    super::icons::Icons::new(app).file(hit.location.path()),
                    hit.location.label(),
                    display_text(&hit.snippet)
                ))
                .style(selected_style(app, Pane::Drawer, index == selected)),
            );
        }
        return lines;
    }
    let count = app.drawer_entries().count();
    let selected = app.auxiliary.drawer.min(count.saturating_sub(1));
    let first = list_top(app.auxiliary.drawer_scroll, selected, count, visible);
    let mut lines = Vec::new();
    for (index, entry) in app.drawer_entries().enumerate().skip(first).take(visible) {
        let location = entry.location();
        let line = location
            .range
            .map_or_else(String::new, |range| format!(":{}", range.start));
        let id = display_text(&entry.saved.directive.id);
        let path = location.path.display();
        let instruction = display_text(
            entry
                .saved
                .directive
                .instruction
                .lines()
                .next()
                .unwrap_or_default(),
        );
        let stale = if entry.rewritten || entry.attached.is_none() {
            " · code changed"
        } else {
            ""
        };
        row_hit(
            hits,
            area,
            lines.len(),
            Command::DrawerItem,
            Argument::Number(index + 1),
        );
        lines.push(
            Line::raw(format!("{id} {path}{line}{stale} · {instruction}")).style(selected_style(
                app,
                Pane::Drawer,
                index == selected,
            )),
        );
    }
    if lines.is_empty() {
        lines.push(Line::raw("No open comments"));
    }
    lines
}

fn selected_style(app: &App, pane: Pane, selected: bool) -> Style {
    if selected && app.focus == pane {
        Style::new().add_modifier(Modifier::REVERSED)
    } else {
        Style::new()
    }
}

fn row_hit(hits: &mut HitMap, area: Rect, row: usize, command: Command, argument: Argument) {
    let y = area
        .y
        .saturating_add(u16::try_from(row).unwrap_or(u16::MAX));
    if y < area.bottom() {
        hits.insert(
            Rect::new(area.x, y, area.width, 1),
            Hit::Action(Invocation { command, argument }),
        );
    }
}
