// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use super::conversations::fit;
use crate::config::ThemeRole;
use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

use crate::{
    app::{
        App, Hit, HitMap,
        search::{Scope, Status},
    },
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    vcs::display_text,
};

/// Columns from which the preview stands beside the results.
const PREVIEW: u16 = 90;

pub(super) fn draw(
    frame: &mut Frame<'_>,
    app: &App,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let picker = app.search.picker.as_ref()?;
    if area.height < 6 || area.width < 12 {
        return None;
    }
    let panel = super::popup::place(area, super::popup::LARGE, (area.height * 4 / 5).max(23));
    let title = if picker.scope == Scope::Tracked
        && app
            .repository
            .as_ref()
            .is_some_and(|view| !view.comparison.workspace.is_git())
    {
        "Find text · All files"
    } else {
        picker.scope.label()
    };
    let inner = super::popup::frame(frame, app, title, panel, hits);
    let theme = &app.settings.theme;
    let style = Style::new().fg(theme.color(ThemeRole::FloatText).resolve(app.truecolor));
    let status = match &picker.status {
        // A count that changes would be read again and again.
        Status::Working if app.settings.screen_reader => "Searching…".into(),
        Status::Working => format!("{} · searching…", matches(picker.rows.len())),
        Status::Ready {
            result_limit,
            scan_limit,
            skipped,
        } => {
            let mut status = if !matches!(picker.scope, Scope::Files | Scope::Jumps)
                && picker.query.is_empty()
                && picker.rows.is_empty()
                && picker.scope != Scope::Todos
                && picker.scope != Scope::DocumentSymbols
                && picker.scope != Scope::SyntaxSymbols
            {
                if picker.scope.is_symbols() || picker.options.literal {
                    "Type search text".into()
                } else {
                    "Type a regular expression".into()
                }
            } else if picker.rows.is_empty() {
                "No matches".into()
            } else {
                matches(picker.rows.len())
            };
            if *result_limit {
                status.push_str(" · more exist");
            }
            if *scan_limit {
                status.push_str(" · not everything searched");
            }
            if *skipped != 0 {
                status.push_str(&format!(
                    " · {} not readable as text",
                    crate::vcs::counted(*skipped, "file")
                ));
            }
            status
        }
        Status::Error(error) => display_text(error.lines().next().unwrap_or(error)),
    };
    // The notice stays, so it must not hide the count or an error.
    let status = match picker.notice {
        Some(notice) => format!("{status} · {notice}"),
        None => status,
    };
    let marked = picker
        .rows
        .iter()
        .filter(|row| picker.is_marked(row))
        .count();
    let status = if marked == 0 {
        status
    } else {
        format!("{status} · {marked} marked")
    };
    let threads = matches!(picker.scope, Scope::Directives | Scope::Threads);
    let label = "Search: ";
    let field = inner.width.saturating_sub(8);
    let mut query = if picker.in_results {
        Line::raw(fit(&display_text(&picker.query), usize::from(field)))
    } else {
        super::composer::lines(&picker.editor, &picker.query, field, 1)
            .pop()
            .unwrap_or_default()
    };
    query.spans.insert(0, Span::raw(label));
    let mut rows = inner.rows();
    let row = rows.next()?;
    frame.render_widget(Paragraph::new(query).style(style), row);
    if picker.in_results {
        // A click on the field goes back to it.
        hits.insert(row, Hit::Key(KeyCode::Char('/'), KeyModifiers::NONE));
    }
    frame.render_widget(
        Paragraph::new(fit(&status, usize::from(inner.width))).style(style),
        rows.next()?,
    );
    let mut top = 2;
    if picker.scope.is_text() {
        let check = |on: bool| if on { "[x]" } else { "[ ]" };
        let options = [
            ("Ctrl-s Where".to_owned(), Command::PickerScope),
            (
                format!("Alt-c {} Match case", check(picker.options.case_sensitive)),
                Command::PickerCase,
            ),
            (
                format!(
                    "Alt-r {} Regular expression",
                    check(!picker.options.literal)
                ),
                Command::PickerLiteral,
            ),
        ];
        let row = rows.next()?;
        let mut x = row.x;
        for (text, command) in options {
            let width = u16::try_from(Line::raw(text.as_str()).width()).unwrap_or(u16::MAX);
            let place = Rect::new(x, row.y, width, 1).intersection(row);
            frame.render_widget(Paragraph::new(text).style(style), place);
            hits.insert(place, Hit::Action(Invocation::plain(command)));
            x = x.saturating_add(width + 3);
        }
        top = 3;
    }
    let content_height = inner.height.saturating_sub(top);
    let wide = area.width >= PREVIEW && !app.settings.screen_reader;
    let preview_width = if picker.rows.is_empty() {
        0
    } else if wide && !picker.preview_toggled {
        inner.width / 2
    } else if !wide && picker.preview_toggled {
        inner.width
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
            let marker = if index == picker.selected { '>' } else { ' ' };
            let icons = super::icons::Icons::new(app);
            let mark = icons.review(app.picker_file_mark(hit));
            let detail = if !hit.snippet.is_empty() && !picker.scope.is_symbols() {
                format!("  {}", display_text(hit.snippet.trim_start()))
            } else {
                String::new()
            };
            let label = if picker.scope.is_symbols() {
                format!("{} · {}", display_text(&hit.snippet), hit.location.label())
            } else {
                hit.location.label()
            };
            let selected_mark = if picker.is_marked(hit) { '*' } else { ' ' };
            let y = inner.y + top + (index - first) as u16;
            hits.insert(
                Rect::new(inner.x, y, results_width.min(3), 1),
                Hit::Action(Invocation {
                    command: Command::PickerMarkRow,
                    argument: Argument::Number(index + 1),
                }),
            );
            hits.insert(
                Rect::new(inner.x + 3, y, results_width.saturating_sub(3), 1),
                Hit::Action(Invocation {
                    command: Command::PickerRow,
                    argument: Argument::Number(index + 1),
                }),
            );
            Line::raw(format!(
                "{marker}{selected_mark}{mark} {}{label}{detail}",
                icons.file(hit.location.path())
            ))
        })
        .collect::<Vec<_>>();
    frame.render_widget(
        Paragraph::new(items).style(style),
        Rect::new(inner.x, inner.y + top, results_width, content_height),
    );
    if preview_width != 0 {
        let preview_area = Rect::new(
            inner.x + results_width,
            inner.y + top,
            preview_width,
            content_height,
        );
        let block = Block::default()
            .border_set(app.settings.theme.border_style.symbols())
            .borders(if results_width > 0 {
                Borders::LEFT
            } else {
                Borders::NONE
            });
        let preview_inner = block.inner(preview_area);
        frame.render_widget(block, preview_area);
        let mut lines = Vec::new();
        if threads {
            if let Some(row) = picker.rows.get(picker.selected) {
                lines.push(Line::raw(row.location.label()));
                lines.extend(super::conversations::wrap(
                    &row.snippet,
                    preview_inner.width,
                ));
                lines.push(Line::raw("Enter opens the thread"));
            }
        } else {
            match &picker.preview {
                Some(Ok(preview)) => {
                    let source = &preview.source;
                    lines.push(Line::raw(super::icons::Icons::new(app).path(source.path())));
                    lines.push(Line::raw(
                        if app.historical() && source.side() == crate::review::Side::Current {
                            "Historical target source"
                        } else {
                            source.label()
                        },
                    ));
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
                            syntax.as_deref(),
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
        }
        frame.render_widget(Paragraph::new(lines).style(style), preview_inner);
    }
    let enter = ("Enter", "Open", KeyCode::Enter, KeyModifiers::NONE);
    let close = ("Esc", "Close", KeyCode::Esc, KeyModifiers::NONE);
    let key = |ch| KeyCode::Char(ch);
    let mut buttons = vec![enter];
    if picker.in_results {
        let available = |command| app.command_available(command);
        for (command, name, label, ch) in [
            (Command::PickerMark, "Space", "Mark", ' '),
            (Command::PickerPin, "p", "Pin", 'p'),
            (Command::PickerSplit, "v", "Beside", 'v'),
            (Command::PickerQuickfix, "l", "Keep as list", 'l'),
            (Command::PickerRefreshFiles, "r", "Refresh", 'r'),
        ] {
            if available(command) {
                buttons.push((name, label, key(ch), KeyModifiers::NONE));
            }
        }
        if !wide {
            let label = if picker.preview_toggled {
                "Results"
            } else {
                "Preview"
            };
            buttons.insert(1, ("o", label, key('o'), KeyModifiers::NONE));
        }
    } else {
        buttons.push(("Tab", "Results", KeyCode::Tab, KeyModifiers::NONE));
    }
    buttons.push(close);
    super::popup::buttons(frame, app, panel, &buttons, hits);
    let results = Rect::new(inner.x, inner.y + top, results_width, content_height);
    let row = super::popup::mark_current_row(frame, app, results);
    if picker.in_results { row } else { None }
}

fn matches(count: usize) -> String {
    match count {
        1 => "1 match".into(),
        _ => format!("{count} matches"),
    }
}
