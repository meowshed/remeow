// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use crate::config::ThemeRole;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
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

pub(super) fn draw(frame: &mut Frame<'_>, app: &App, area: Rect, hits: &mut HitMap) {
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
    hits.insert(panel, Hit::Occluded);
    let theme = &app.settings.theme;
    let style = Style::new().fg(theme.color(ThemeRole::Text).resolve(app.truecolor));
    let block = Block::default()
        .border_set(app.settings.theme.border_style.symbols())
        .borders(Borders::ALL)
        .title(
            if picker.scope == Scope::Tracked
                && app
                    .repository
                    .as_ref()
                    .is_some_and(|view| !view.comparison.workspace.is_git())
            {
                "Live grep · Repo (tracked scope unavailable)"
            } else {
                picker.scope.label()
            },
        )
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
    let mode = if picker.scope.is_text() {
        format!(
            "{} · {}",
            if picker.options.literal {
                "Literal"
            } else {
                "Regex"
            },
            if picker.options.case_sensitive {
                "Case sensitive"
            } else {
                "Ignore case"
            }
        )
    } else if matches!(picker.scope, Scope::Files | Scope::Jumps) {
        "Fuzzy · ignore case".to_owned()
    } else if picker.scope == Scope::SyntaxSymbols {
        "Syntax symbols".to_owned()
    } else {
        "LSP symbols".to_owned()
    };
    let marked = picker
        .rows
        .iter()
        .filter(|row| picker.is_marked(row))
        .count();
    let status = format!("{status} · {mode} · {marked} marked");
    let mut query = super::composer::lines(
        &picker.editor,
        &picker.query,
        inner.width.saturating_sub(2),
        1,
    )
    .pop()
    .unwrap_or_default();
    query.spans.insert(0, Span::raw("> "));
    frame.render_widget(
        Paragraph::new(vec![query, Line::raw(status)]).style(style),
        Rect::new(inner.x, inner.y, inner.width, 2),
    );
    let compact = inner.width < 65;
    let threads = matches!(picker.scope, Scope::Directives | Scope::Threads);
    let jumps = picker.scope == Scope::Jumps;
    let mut footer = if jumps {
        vec![
            "Enter jump · Ctrl-v split · Esc back",
            "Ctrl-x mark · Ctrl-q quickfix · Tab preview",
        ]
    } else if compact {
        if threads {
            vec![
                "Enter thread · Tab preview · Esc back",
                "^x mark · ^q quickfix · Alt-a all",
            ]
        } else {
            vec![
                "Enter open · Tab preview · Esc back",
                "^v context · ^p pin · ^q list · ^x mark",
            ]
        }
    } else if threads {
        vec![
            "Enter thread · Ctrl-q quickfix",
            "Ctrl-x mark · Alt-a all · Tab preview · Alt-Up/Down recent",
        ]
    } else {
        vec![
            "Enter open · Ctrl-v split · Ctrl-p pin · Ctrl-q quickfix",
            "Ctrl-x mark · Alt-a all · Tab preview · Alt-Up/Down recent",
        ]
    };
    if compact && inner.height >= 8 && !threads {
        footer.push("Alt-a all · Alt-Up/Down recent");
    }
    if picker.scope == Scope::Files {
        footer.push("Ctrl-r refresh files");
    }
    if picker.scope.is_text() {
        footer.push("Ctrl-s scope · Alt-c case · Alt-r literal/regex");
    }
    let footer_height = footer.len() as u16;
    let content_height = inner.height.saturating_sub(2 + footer_height);
    let wide = inner.width >= 70;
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
            let marker = if index == picker.selected { '›' } else { ' ' };
            let icons = super::icons::Icons::new(app);
            let mark = icons.review(app.picker_file_mark(hit));
            let detail =
                if preview_width == 0 && !hit.snippet.is_empty() && !picker.scope.is_symbols() {
                    format!("  {}", display_text(&hit.snippet))
                } else {
                    String::new()
                };
            let label = if picker.scope.is_symbols() {
                format!("{} · {}", display_text(&hit.snippet), hit.location.label())
            } else {
                hit.location.label()
            };
            let selected_mark = if picker.is_marked(hit) { '✓' } else { ' ' };
            let y = inner.y + 2 + (index - first) as u16;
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
            let mut line = Line::raw(format!(
                "{marker}{selected_mark}{mark} {}{label}{detail}",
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
                lines.push(Line::raw("Enter opens the conversation"));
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
        }
        frame.render_widget(Paragraph::new(lines).style(style), preview_inner);
    }
    for (row, text) in footer.iter().enumerate() {
        for (label, command) in [
            ("Enter open", Command::Choose),
            ("Enter thread", Command::Choose),
            ("Tab preview", Command::PickerPreview),
            ("^x mark", Command::PickerMark),
            ("Ctrl-x mark", Command::PickerMark),
            ("Alt-a all", Command::PickerAll),
            ("^q list", Command::PickerQuickfix),
            ("^q quickfix", Command::PickerQuickfix),
            ("Ctrl-q quickfix", Command::PickerQuickfix),
            ("^p pin", Command::PickerPin),
            ("Ctrl-p pin", Command::PickerPin),
            ("^v context", Command::PickerSplit),
            ("Ctrl-v split", Command::PickerSplit),
            ("Ctrl-r refresh files", Command::PickerRefreshFiles),
            ("Ctrl-s scope", Command::PickerScope),
            ("Alt-c case", Command::PickerCase),
            ("Alt-r literal/regex", Command::PickerLiteral),
            ("Esc back", Command::Cancel),
        ] {
            if let Some(start) = text.find(label) {
                let left = u16::try_from(Line::raw(&text[..start]).width()).unwrap_or(u16::MAX);
                let width = u16::try_from(Line::raw(label).width())
                    .unwrap_or(u16::MAX)
                    .min(inner.width.saturating_sub(left));
                if width > 0 {
                    hits.insert(
                        Rect::new(
                            inner.x + left,
                            inner.bottom() - footer_height + row as u16,
                            width,
                            1,
                        ),
                        Hit::Action(Invocation::plain(command)),
                    );
                }
            }
        }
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
