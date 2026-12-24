// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
};

use crate::{
    app::{App, Hit, HitMap, Pane},
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    review::{Cursor, Row},
    vcs::display_text,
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
    let Some(view) = &app.repository else {
        return Vec::new();
    };
    let height = usize::from(area.height.saturating_sub(2));
    let visible = height.saturating_sub(1);
    let selected = app
        .auxiliary
        .sidebar
        .min(view.review.files.len().saturating_sub(1));
    let first = selected.saturating_sub(visible.saturating_sub(1));
    let mut lines = Vec::new();
    for (index, file) in view
        .review
        .files
        .iter()
        .enumerate()
        .skip(first)
        .take(visible)
    {
        let cursor = Cursor {
            file: index,
            row: Row::File,
        };
        let status = if app.needs_fix(cursor) {
            '!'
        } else if app.review.accepted(cursor) {
            '✓'
        } else if file.provenance.untracked {
            '+'
        } else {
            ' '
        };
        let tag = app
            .risk_labels(file, Row::File)
            .first()
            .map_or_else(String::new, |tag| format!(" [{tag}]"));
        let icons = super::icons::Icons::new(app);
        let text = format!("{} {}{tag}", icons.review(status), icons.path(&file.path));
        let style = selected_style(app, Pane::Sidebar, index == selected);
        row_hit(
            hits,
            area,
            lines.len(),
            Command::SidebarFile,
            Argument::Number(index + 1),
        );
        lines.push(Line::raw(text).style(style));
    }
    if visible != 0 && lines.is_empty() {
        lines.push(Line::raw("No changed files"));
    }
    row_hit(hits, area, lines.len(), Command::Basket, Argument::None);
    lines.push(Line::raw("[Context basket]"));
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
        Line::raw(source.label()),
    ];
    let height = usize::from(area.height.saturating_sub(4));
    let code_width = area.width.saturating_sub(8);
    let left = app
        .carets
        .context
        .left(source.line(selected).unwrap_or_default(), code_width);
    let first = selected
        .saturating_sub(height / 2)
        .min(source.len().saturating_sub(height));
    for index in first..source.len().min(first + height) {
        if let Some(text) = source.line(index) {
            let code_start = area.x + 1 + 6;
            hits.insert(
                Rect::new(
                    code_start,
                    area.y + 3 + (index - first) as u16,
                    code_width,
                    1,
                ),
                Hit::Source {
                    row: crate::app::caret::SourceRow::Context(index),
                    side: None,
                    left,
                    code_start,
                },
            );
            let marker = if source
                .current_identity()
                .is_some_and(|identity| app.diagnostic_at(source.path(), identity, index).is_some())
            {
                '!'
            } else {
                ' '
            };
            let line = format!(" {:>4}{marker}", index + 1);
            let text = text.strip_suffix('\n').unwrap_or(text);
            let (syntax, start) = source.syntax_site(index);
            let style = Style::new();
            let mut spans = vec![Span::styled(line, style)];
            spans.extend(super::syntax::caret_spans(
                app,
                text,
                start,
                syntax,
                style,
                super::syntax::SourceViewport {
                    width: code_width,
                    left,
                    caret: (index == selected && app.focus == Pane::Context && app.modal.is_none())
                        .then(|| app.caret_byte(Pane::Context)),
                    key: crate::app::caret::LineKey {
                        pane: Pane::Context,
                        path: source.path().to_owned(),
                        side: source.side(),
                        line: index,
                    },
                },
            ));
            lines.push(Line::from(spans));
        }
    }
    lines
}

fn drawer(app: &App, area: Rect, hits: &mut HitMap) -> Vec<Line<'static>> {
    let visible = usize::from(area.height.saturating_sub(2));
    if let Some(rows) = &app.search.quickfix {
        let visible = visible.saturating_sub(1);
        let selected = app.auxiliary.drawer.min(rows.len().saturating_sub(1));
        let first = selected.saturating_sub(visible.saturating_sub(1));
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
    let selected = app
        .auxiliary
        .drawer
        .min(app.drawer_entries().count().saturating_sub(1));
    let first = selected.saturating_sub(visible.saturating_sub(1));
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
        let stale = if entry.attached.is_none() {
            " · stale"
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
        lines.push(Line::raw("No open directives"));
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
        .saturating_add(1 + u16::try_from(row).unwrap_or(u16::MAX - 1));
    if y < area.bottom().saturating_sub(1) {
        hits.insert(
            Rect::new(area.x.saturating_add(1), y, area.width.saturating_sub(2), 1),
            Hit::Action(Invocation { command, argument }),
        );
    }
}
