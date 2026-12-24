// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};

use crate::{
    app::{
        App,
        search::{Scope, Status},
    },
    vcs::display_text,
};

pub(super) fn draw(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let Some(picker) = &app.search.picker else {
        return;
    };
    if area.height < 6 || area.width < 12 {
        return;
    }
    let width = area.width.min(108);
    let height = area.height.min(23);
    let panel = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, panel);
    let theme = &app.settings.theme;
    let style = Style::new().fg(theme.text.resolve(app.truecolor));
    let block = Block::default()
        .border_set(app.settings.theme.border_style.symbols())
        .borders(Borders::ALL)
        .title(picker.scope.label())
        .style(style);
    let inner = block.inner(panel);
    frame.render_widget(block, panel);
    let status = match &picker.status {
        Status::Working => format!("{} matches · searching…", picker.rows.len()),
        Status::Ready {
            result_limit,
            scan_limit,
            skipped,
        } => {
            let mut status = if picker.scope != Scope::Files && picker.query.is_empty() {
                "Type a regular expression".into()
            } else if picker.rows.is_empty() {
                "No matches".into()
            } else {
                format!("{} matches", picker.rows.len())
            };
            if *result_limit {
                status.push_str(" · result limit reached");
            }
            if *scan_limit {
                status.push_str(" · scan limit reached");
            }
            if *skipped != 0 {
                status.push_str(&format!(" · {skipped} unreadable or non-text"));
            }
            status
        }
        Status::Error(error) => display_text(error.lines().next().unwrap_or(error)),
    };
    let status = picker.notice.map_or(status, str::to_owned);
    frame.render_widget(
        Paragraph::new(vec![
            Line::raw(format!("> {}", display_text(&picker.query))),
            Line::raw(status),
        ])
        .style(style),
        Rect::new(inner.x, inner.y, inner.width, 2),
    );
    let compact = inner.width < 65;
    let footer = if compact {
        if picker.scope == Scope::Directives {
            vec!["Enter thread · Esc back", "^q quickfix · ^s scope"]
        } else {
            vec!["Enter open · Esc back", "^v context · ^p pin · ^q list"]
        }
    } else if matches!(picker.scope, Scope::Files | Scope::Symbols) {
        vec!["Enter open · Ctrl-v split · Ctrl-p pin · Ctrl-q quickfix"]
    } else if picker.scope == Scope::Directives {
        vec!["Enter thread · Ctrl-q quickfix · Ctrl-s scope"]
    } else {
        vec!["Enter open · Ctrl-v split · Ctrl-p pin · Ctrl-q quickfix · Ctrl-s scope"]
    };
    let footer_height = footer.len() as u16;
    let content_height = inner.height.saturating_sub(2 + footer_height);
    let preview_width = if inner.width >= 70 && !picker.rows.is_empty() {
        inner.width / 2
    } else {
        0
    };
    let results_width = inner.width.saturating_sub(preview_width);
    let visible = usize::from(content_height);
    let first = picker.selected.saturating_sub(visible.saturating_sub(1));
    let items = picker
        .rows
        .iter()
        .enumerate()
        .skip(first)
        .take(visible)
        .map(|(index, hit)| {
            let marker = if index == picker.selected { '›' } else { ' ' };
            let icons = super::icons::Icons::new(app);
            let mark = icons.review(app.picker_file_mark(hit));
            let detail = if preview_width == 0
                && !hit.snippet.is_empty()
                && picker.scope != Scope::Symbols
            {
                format!("  {}", display_text(&hit.snippet))
            } else {
                String::new()
            };
            let label = if picker.scope == Scope::Symbols {
                format!("{} · {}", display_text(&hit.snippet), hit.location.label())
            } else {
                hit.location.label()
            };
            let mut line = Line::raw(format!(
                "{marker}{mark} {}{label}{detail}",
                icons.file(hit.location.path())
            ));
            if index == picker.selected {
                line = line.style(style.add_modifier(Modifier::REVERSED));
            }
            line
        })
        .collect::<Vec<_>>();
    frame.render_widget(
        Paragraph::new(items).style(style),
        Rect::new(inner.x, inner.y + 2, results_width, content_height),
    );
    if preview_width != 0 {
        let preview_area = Rect::new(
            inner.x + results_width,
            inner.y + 2,
            preview_width,
            content_height,
        );
        let block = Block::default()
            .border_set(app.settings.theme.border_style.symbols())
            .borders(Borders::LEFT);
        let preview_inner = block.inner(preview_area);
        frame.render_widget(block, preview_area);
        let mut lines = Vec::new();
        match &picker.preview {
            Some(Ok(preview)) => {
                let source = &preview.source;
                lines.push(Line::raw(super::icons::Icons::new(app).path(source.path())));
                lines.push(Line::raw(source.label()));
                let count = usize::from(preview_inner.height.saturating_sub(2));
                let first = preview
                    .line
                    .saturating_sub(count / 2)
                    .min(source.len().saturating_sub(count));
                for index in first..source.len().min(first + count) {
                    let Some(text) = source.line(index) else {
                        continue;
                    };
                    let marker = if index == preview.line { '›' } else { ' ' };
                    let (syntax, start) = source.syntax_site(index);
                    let mut spans = vec![Span::raw(format!("{marker}{:>4} ", index + 1))];
                    spans.extend(super::syntax::source_spans(
                        app,
                        text.trim_end_matches(['\r', '\n']),
                        start,
                        syntax,
                        style,
                        preview_inner.width,
                    ));
                    lines.push(Line::from(spans));
                }
            }
            Some(Err(error)) => {
                if let Some(hit) = picker.rows.get(picker.selected) {
                    lines.push(Line::raw(display_text(&hit.snippet)));
                }
                lines.push(Line::raw(display_text(&error.to_string())));
            }
            None => lines.push(Line::raw("Reading preview…")),
        }
        frame.render_widget(Paragraph::new(lines).style(style), preview_inner);
    }
    frame.render_widget(
        Paragraph::new(footer.into_iter().map(Line::raw).collect::<Vec<_>>()).style(style),
        Rect::new(
            inner.x,
            inner.bottom() - footer_height,
            inner.width,
            footer_height,
        ),
    );
}
