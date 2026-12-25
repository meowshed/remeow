// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

mod activity;
mod artifacts;
mod auxiliary;
mod composer;
mod conversations;
mod dashboard;
mod explore;
mod help;
mod hierarchy;
mod icons;
mod protections;
mod review;
mod search;
mod syntax;
pub mod terminal;
mod tracker;

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};

use crate::app::{
    App, Hit, HitMap, Modal, Pane, Prompt, explore::MajorMode, handoff::Dialog, watch,
};
use crate::config::{
    Command, ThemeRole,
    invocation::{Argument, Invocation},
};
use crate::review::Row;
use crate::vcs::{ChangeKind, display_path, display_text};

pub fn draw(frame: &mut Frame<'_>, app: &App) {
    draw_with_hits(frame, app);
}

pub(crate) fn draw_with_hits(frame: &mut Frame<'_>, app: &App) -> HitMap {
    let mut hits = HitMap::default();
    let area = frame.area();
    let layout = app.layout_for(area);
    if area.width < crate::app::layout::MIN_WIDTH || area.height < crate::app::layout::MIN_HEIGHT {
        frame.render_widget(
            Paragraph::new("Terminal too small. Resize to 20×8 or larger. Ctrl-c exits.")
                .wrap(Wrap { trim: true }),
            area,
        );
        return hits;
    }
    let body = layout.body;
    let status = layout.status;
    draw_panes(frame, app, &layout, &mut hits);
    let mode = app.interaction_mode_label();
    let focus_label = app.reading_focus_label();
    let mut hints = vec![(
        Command::Help,
        format!("{} help", app.key_hint(Command::Help)),
    )];
    if status.width >= 100 {
        hints.extend(app.reading_hints());
    }
    let hint = if let Some(prefix) = app.chord_label() {
        format!("{prefix} … · Esc cancel")
    } else {
        hints
            .iter()
            .map(|(_, label)| label.as_str())
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let notice = app.notice_sources().next().map(|(_, text)| text);
    let protection = protections::activity(app);
    let selected_diagnostic = app
        .focused_diagnostic()
        .and_then(|item| item.text.lines().next());
    let caret_hint = app.caret_hint();
    let selected_notice = caret_hint
        .as_deref()
        .or(notice)
        .or(selected_diagnostic)
        .or(protection.as_deref())
        .filter(|_| app.chord_label().is_none());
    let fs_status = app.watch_status();
    let fs = match fs_status {
        Some(watch::Status::Changed(count)) => Some(format!("FS changed (+{count} files)")),
        Some(watch::Status::Unknown) => Some("FS changed (count unknown)".into()),
        Some(watch::Status::Manual) => Some("FS watcher unavailable · manual refresh".into()),
        _ => None,
    };
    // Hints use the same commands as the keyboard and only become pointer
    // targets on an idle status line, without competing with live notices.
    let show_hints = !layout.compact
        && fs.is_none()
        && selected_notice.is_none()
        && app.chord_label().is_none()
        && app
            .delivery_counts()
            .is_none_or(|(_, failed, _)| failed == 0);
    let failure = app.delivery_counts().and_then(|(_, failed, stale)| {
        (failed > 0).then(|| format!("{}!{failed} failed", if stale { "stale " } else { "" }))
    });
    let has_message = selected_notice.is_some() || failure.is_some() || fs.is_some();
    let mut extra = match (fs, selected_notice, app.chord_label()) {
        (Some(fs), Some(notice), _) if status.width >= 75 && failure.is_none() => {
            format!("{} · {fs}", display_text(notice))
        }
        (Some(fs), Some(notice), _) => format!("{fs} · {}", display_text(notice)),
        (Some(fs), _, Some(_)) => format!("{fs} · {hint}"),
        (Some(fs), _, _) => {
            let binding = app
                .settings
                .keymap
                .bindings()
                .filter(|(_, command)| *command == Command::Refresh)
                .min_by_key(|(key, _)| key.len())
                .map_or_else(|| ":refresh".into(), |(key, _)| format!("[{key}] refresh"));
            format!("{fs} · {binding}")
        }
        _ => selected_notice.map_or(hint, display_text),
    };
    if let Some(failure) = failure
        && app.chord_label().is_none()
    {
        extra = format!("{failure} · {extra}");
    }
    let style = Style::new().fg(app
        .settings
        .theme
        .color(ThemeRole::BarText)
        .resolve(app.truecolor));
    let status_text = if !layout.compact
        && status.width < 65
        && app.chord_label().is_none()
        && app
            .delivery_counts()
            .is_some_and(|(_, failed, _)| failed > 0)
    {
        let (_, failed, stale) = app.delivery_counts().expect("known failed delivery count");
        let fs = match fs_status {
            Some(watch::Status::Changed(count)) => format!("FS+{count}"),
            Some(watch::Status::Unknown) => "FS changed".into(),
            Some(watch::Status::Manual) | None => "FS?".into(),
            Some(watch::Status::Clean) => "FS clean".into(),
        };
        format!(
            "{mode}  {}  {}!{failed} {fs}",
            focus_label,
            if stale { "~" } else { "" }
        )
    } else if layout.compact {
        format!("{mode}  {}  Esc back · {extra}", focus_label)
    } else {
        format!("{mode}  {}  {extra}", focus_label)
    };
    frame.render_widget(Paragraph::new(status_text.as_str()).style(style), status);
    let mut hint_width = status.width;
    if app.repository.is_some() && app.chord_label().is_none() {
        let icons = icons::Icons::new(app);
        let label = app.current_agent().map_or_else(
            || format!("[{}Connect agent]", icons.prefix("󰚩 ")),
            |binding| {
                let state = agent_activity_label(app, binding.id);
                let name = short_agent_name(&binding.observation);
                if state == "unknown" {
                    format!("[{}{name}]", icons.prefix("󰚩 "))
                } else {
                    format!("[{name} · {}{state}]", icons.activity(&state))
                }
            },
        );
        let chat = if app.chat.status.unread > 0 {
            format!("[{}{} new]", icons.prefix("󰍩 "), app.chat.status.unread)
        } else if app.current_agent().is_some() {
            format!("[{}Threads]", icons.prefix("󰍩 "))
        } else {
            String::new()
        };
        let chat_width = u16::try_from(Line::raw(chat.as_str()).width()).unwrap_or(u16::MAX);
        let gap = u16::from(chat_width > 0);
        let width = u16::try_from(Line::raw(label.as_str()).width()).unwrap_or(u16::MAX);
        let chat_rect = Rect::new(
            status.right().saturating_sub(chat_width),
            status.y,
            chat_width.min(status.width),
            status.height,
        );
        hint_width = hint_width.saturating_sub(chat_width);
        hits.insert(chat_rect, Hit::Action(Invocation::plain(Command::Threads)));
        // The result of the last action has priority over the agent shortcut.
        let needed = if has_message {
            Line::raw(status_text.as_str()).width() + 1
        } else {
            18
        };
        if usize::from(status.width.saturating_sub(chat_width + gap)) >= usize::from(width) + needed
        {
            let rect = Rect::new(chat_rect.x - width - gap, status.y, width, status.height);
            let clipped = Rect::new(
                status.x,
                status.y,
                rect.x.saturating_sub(status.x + 1),
                status.height,
            );
            hint_width = clipped.width;
            frame.render_widget(Clear, status);
            frame.render_widget(Paragraph::new(status_text).style(style), clipped);
            frame.render_widget(Paragraph::new(label).style(style), rect);
            let command = if app.current_agent().is_some() {
                Command::AgentStatus
            } else {
                Command::AgentConnect
            };
            hits.insert(rect, Hit::Action(Invocation::plain(command)));
        }
        if chat_width > 0 {
            frame.render_widget(Paragraph::new(chat).style(style), chat_rect);
        }
    }
    if show_hints {
        let mut start = u16::try_from(Line::raw(format!("{mode}  {}  ", focus_label)).width())
            .unwrap_or(u16::MAX);
        for (command, label) in &hints {
            let width = u16::try_from(Line::raw(label.as_str()).width()).unwrap_or(u16::MAX);
            if start.saturating_add(width) > hint_width {
                break;
            }
            hits.insert(
                Rect::new(status.x + start, status.y, width, 1),
                Hit::Action(Invocation::plain(*command)),
            );
            start = start.saturating_add(width + 3);
        }
    }
    if app.repository.is_some() && app.chord_label().is_none() && status.width >= 32 {
        // The progress header and explicit activity command provide a stable route
        // to all sources, including notices that cannot fit on the status line.
        if app
            .delivery_counts()
            .is_some_and(|(_, failed, _)| failed > 0)
        {
            let start = u16::try_from(Line::raw(format!("{mode}  {}  ", focus_label)).width())
                .unwrap_or(u16::MAX);
            hits.insert(
                Rect::new(
                    status.x + start,
                    status.y,
                    status.width.saturating_sub(start).min(10),
                    1,
                ),
                Hit::Action(Invocation::plain(Command::Activity)),
            );
        }
    }
    if let Some(modal) = &app.modal {
        hits = HitMap::default();
        draw_modal(frame, app, modal, area, &mut hits);
    }
    draw_chord(frame, app, body, &mut hits);
    let theme = &app.settings.theme;
    for cell in &mut frame.buffer_mut().content {
        if !app.colors_enabled {
            cell.fg = Color::Reset;
            cell.bg = Color::Reset;
            cell.modifier.remove(Modifier::DIM);
        } else {
            if cell.fg == Color::Reset {
                cell.fg = theme.color(ThemeRole::Text).resolve(app.truecolor);
            }
            if cell.bg == Color::Reset {
                cell.bg = theme.color(ThemeRole::Background).resolve(app.truecolor);
            }
            if !app.indexed_colors {
                cell.fg = ansi16(cell.fg);
                cell.bg = ansi16(cell.bg);
            }
        }
    }
    hits
}

fn ansi16(color: Color) -> Color {
    const PALETTE: [(Color, [u8; 3]); 16] = [
        (Color::Black, [0, 0, 0]),
        (Color::Red, [128, 0, 0]),
        (Color::Green, [0, 128, 0]),
        (Color::Yellow, [128, 128, 0]),
        (Color::Blue, [0, 0, 128]),
        (Color::Magenta, [128, 0, 128]),
        (Color::Cyan, [0, 128, 128]),
        (Color::Gray, [192, 192, 192]),
        (Color::DarkGray, [128, 128, 128]),
        (Color::LightRed, [255, 0, 0]),
        (Color::LightGreen, [0, 255, 0]),
        (Color::LightYellow, [255, 255, 0]),
        (Color::LightBlue, [0, 0, 255]),
        (Color::LightMagenta, [255, 0, 255]),
        (Color::LightCyan, [0, 255, 255]),
        (Color::White, [255, 255, 255]),
    ];
    let rgb = match color {
        Color::Indexed(index @ 0..=15) => return PALETTE[index as usize].0,
        Color::Indexed(index @ 16..=231) => {
            let index = index - 16;
            let level = |n: u8| if n == 0 { 0 } else { 55 + 40 * n };
            [level(index / 36), level(index / 6 % 6), level(index % 6)]
        }
        Color::Indexed(index @ 232..=255) => [8 + 10 * (index - 232); 3],
        Color::Rgb(r, g, b) => [r, g, b],
        _ => return color,
    };
    PALETTE
        .iter()
        .min_by_key(|(_, candidate)| {
            rgb.iter()
                .zip(candidate)
                .map(|(a, b)| (i32::from(*a) - i32::from(*b)).pow(2))
                .sum::<i32>()
        })
        .map_or(Color::Reset, |(color, _)| *color)
}

/// Name an agent without its instance ID, which the agent dialog shows in full.
fn short_agent_name(observation: &crate::agent::Observation) -> String {
    let label = display_text(&observation.label);
    let name = label
        .split(" · ")
        .filter(|part| !part.contains(observation.instance.as_str()))
        .collect::<Vec<_>>()
        .join(" · ");
    // A label that is only an ID can still be a readable name chosen by the user.
    match (name.is_empty(), label.chars().count()) {
        (false, _) => name,
        (true, ..=24) => label,
        (true, _) => observation.provider.clone(),
    }
}

fn agent_activity_label(app: &App, binding: i64) -> String {
    app.repository
        .as_ref()
        .and_then(|view| {
            app.live_status
                .active_activity(&view.comparison.workspace, binding)
        })
        .unwrap_or_else(|| {
            if app.chat.status.binding == Some(binding) {
                app.chat.status.activity.name().into()
            } else {
                "unknown".into()
            }
        })
}

fn draw_panes(
    frame: &mut Frame<'_>,
    app: &App,
    layout: &crate::app::layout::PaneLayout,
    hits: &mut HitMap,
) {
    for pane in [Pane::Sidebar, Pane::Main, Pane::Context, Pane::Drawer] {
        let rect = layout.pane(pane);
        if !rect.is_empty() {
            draw_pane(frame, app, layout, pane, hits);
        }
    }
    for pane in [Pane::Sidebar, Pane::Context, Pane::Drawer] {
        if let Some(divider) = layout.divider(pane) {
            hits.insert(divider, Hit::Divider(pane, layout.body));
        }
    }
}

fn draw_pane(
    frame: &mut Frame<'_>,
    app: &App,
    layout: &crate::app::layout::PaneLayout,
    pane: Pane,
    hits: &mut HitMap,
) {
    let area = layout.pane(pane);
    let content = layout.content(pane);
    hits.insert(area, Hit::Pane(pane));
    let theme = &app.settings.theme;
    let border = if pane == app.focus {
        theme.color(ThemeRole::BorderActive)
    } else {
        theme.color(ThemeRole::Border)
    };
    let ascii_border = crate::config::BorderStyle::Preset(crate::config::BorderPreset::Ascii);
    let mut block = Block::default()
        .title(icons::Icons::new(app).pane(pane))
        .borders(layout.borders(pane))
        .border_set(if theme.ascii_glyphs {
            ascii_border.symbols()
        } else {
            ratatui::symbols::border::PLAIN
        })
        .title_style(Style::new().fg(border.resolve(app.truecolor)).add_modifier(
            if pane == app.focus {
                Modifier::BOLD
            } else {
                Modifier::empty()
            },
        ))
        .border_style(Style::new().fg(border.resolve(app.truecolor)));
    if layout.compact && pane == app.focus && area.width >= 24 {
        block = block.title(Line::raw("[Esc back]").right_aligned());
        hits.insert(
            Rect::new(content.right() - 10, area.y, 10, 1),
            Hit::Action(Invocation::plain(Command::Cancel)),
        );
    }
    if pane == Pane::Main
        && app.settings.editor.is_some()
        && area.width >= 24
        && app.command_available(Command::OpenEditor)
    {
        block = block.title(Line::raw("[Edit]").right_aligned());
        hits.insert(
            Rect::new(content.right() - 6, area.y, 6, 1),
            Hit::Action(Invocation::plain(Command::OpenEditor)),
        );
    } else if pane == Pane::Main
        && area.width >= 24
        && app
            .repository
            .as_ref()
            .is_none_or(|view| view.comparison.workspace.is_directory())
    {
        block = block.title(Line::raw("[Open folder]").right_aligned());
        hits.insert(
            Rect::new(content.right() - 13, area.y, 13, 1),
            Hit::Action(Invocation::plain(Command::OpenFolder)),
        );
    }
    if pane == Pane::Main && app.command_available(Command::Worktrees) && content.height > 0 {
        hits.insert(
            Rect::new(content.x, content.y, content.width, 1),
            Hit::Action(Invocation::plain(Command::Worktrees)),
        );
    }
    if pane == Pane::Main && app.explore.mode == MajorMode::Review {
        if app.repository.as_ref().is_some_and(|view| {
            view.review.files.is_empty()
                && (!view.comparison.workspace.is_directory() || view.checkpoint.is_some())
        }) {
            for (offset, (action, _)) in app
                .starter_actions()
                .into_iter()
                .take(usize::from(content.height.saturating_sub(3)))
                .enumerate()
            {
                hits.insert(
                    Rect::new(content.x, content.y + 3 + offset as u16, content.width, 1),
                    Hit::Action(action),
                );
            }
        }
        if app.repository.is_some() && content.width >= 34 && content.height > 0 {
            let progress = app.review_progress_label();
            let count_width =
                u16::try_from(Line::raw(progress.as_str()).width()).unwrap_or(u16::MAX);
            if count_width + 3 < content.width {
                let lines = review::lines(app, content.width, 2);
                if let Some(first) = lines.first() {
                    let right = content.x + u16::try_from(first.width()).unwrap_or(u16::MAX);
                    hits.insert(
                        Rect::new(right.saturating_sub(count_width), content.y, count_width, 1),
                        Hit::Action(Invocation::plain(Command::Activity)),
                    );
                }
            }
        }
        if app.repository.is_some() && content.height > 1 {
            hits.insert(
                Rect::new(content.x, content.y + 1, content.width, 1),
                Hit::Action(Invocation::plain(Command::ReviewInfo)),
            );
        }
        let rows = usize::from(content.height.saturating_sub(2));
        for (offset, visual) in review::visual_rows(app, rows, content.width)
            .into_iter()
            .enumerate()
        {
            let cursor = visual.source.cursor;
            if let Some(number) = app.review.row_number(cursor) {
                let y = content
                    .y
                    .saturating_add(2)
                    .saturating_add(u16::try_from(offset).unwrap_or(u16::MAX));
                let x = content.x;
                let width = content.width;
                if let Some(columns) = app.review.paired_cursors(cursor) {
                    use crate::review::Side;
                    let left = width.saturating_sub(1) / 2;
                    for (rect, side) in [
                        (Rect::new(x, y, left, 1), Side::Base),
                        (
                            Rect::new(x + left + 1, y, width.saturating_sub(left + 1), 1),
                            Side::Current,
                        ),
                    ] {
                        if let Some(source) = columns[side.index()] {
                            hits.insert(
                                rect,
                                Hit::Review {
                                    row: number,
                                    is_code: true,
                                    fold: false,
                                    side: Some(side),
                                },
                            );
                            let prefix = app.paired_prefix_width(source, side);
                            let code_start = rect.x + prefix;
                            let Some(segment) = visual.source.start(app, side, visual.segment)
                            else {
                                continue;
                            };
                            let left = segment.column;
                            hits.insert(
                                rect,
                                Hit::Source {
                                    row: crate::app::caret::SourceRow::Review(source),
                                    side: Some(side),
                                    left,
                                    code_start,
                                },
                            );
                        }
                    }
                    continue;
                }
                hits.insert(
                    Rect::new(x, y, width, 1),
                    Hit::Review {
                        row: number,
                        is_code: cursor.row.is_source(),
                        fold: false,
                        side: None,
                    },
                );
                if let Some(file) = app
                    .repository
                    .as_ref()
                    .and_then(|view| view.review.files.get(cursor.file))
                    && let Some(entry) = file.row_line(cursor.row)
                {
                    let prefix = review::code_prefix(app, cursor.file, " ", ' ', entry, width)
                        .chars()
                        .count() as u16;
                    let code_start = x.saturating_add(prefix);
                    let side = app.review.line_side(entry);
                    let Some(segment) = visual.source.start(app, side, visual.segment) else {
                        continue;
                    };
                    let left = segment.column;
                    hits.insert(
                        Rect::new(x, y, width, 1),
                        Hit::Source {
                            row: crate::app::caret::SourceRow::Review(cursor),
                            side: Some(app.review.line_side(entry)),
                            left,
                            code_start,
                        },
                    );
                }
                if content.width >= 2
                    && matches!(cursor.row, Row::File | Row::Hunk(_) | Row::Gap(_))
                {
                    hits.insert(
                        Rect::new(x + 1, y, 1, 1),
                        Hit::Review {
                            row: number,
                            is_code: false,
                            fold: true,
                            side: None,
                        },
                    );
                }
            }
        }
    }
    let lines = match pane {
        Pane::Main if app.explore.mode == MajorMode::Explore => explore::lines(
            app,
            content.width,
            usize::from(content.height),
            content,
            hits,
        ),
        Pane::Main => review::lines(app, content.width, usize::from(content.height)),
        Pane::Sidebar | Pane::Context | Pane::Drawer => auxiliary::lines(app, pane, content, hits),
    };
    debug_assert_eq!(block.inner(area), content);
    frame.render_widget(block, area);
    frame.render_widget(
        Paragraph::new(lines)
            .style(Style::new().fg(theme.color(ThemeRole::Text).resolve(app.truecolor))),
        content,
    );
}

fn draw_modal(frame: &mut Frame<'_>, app: &App, modal: &Modal, area: Rect, hits: &mut HitMap) {
    if matches!(modal, Modal::Hierarchy) {
        hierarchy::draw(frame, app, area, hits);
        return;
    }
    if matches!(modal, Modal::Dashboard) {
        dashboard::draw(frame, app, area, hits);
        return;
    }
    if matches!(modal, Modal::Picker) {
        search::draw(frame, app, area, hits);
        return;
    }
    if let Modal::Help(dialog) = modal {
        help::draw(frame, app, dialog, area, hits);
        return;
    }
    if let Modal::Prompt(prompt) = modal {
        draw_prompt(frame, app, prompt, area);
        return;
    }
    if let Modal::Handoff(Dialog::Preview { plan, offset, .. }) = modal {
        draw_handoff_preview(frame, app, area, plan, *offset, hits);
        return;
    }
    if let Modal::LanguagePreview { offset } = modal {
        draw_language_preview(frame, app, area, *offset);
        return;
    }
    let mut modal_actions = Vec::new();
    let mut workspace_title = None;
    let (title, mut lines) = match modal {
        Modal::Themes(picker) => {
            let visible = usize::from(area.height.saturating_sub(4)).max(1);
            let mut lines = vec![Line::raw(format!("Filter: {}", picker.query))];
            let start = picker.selected.saturating_sub(visible.saturating_sub(1));
            for (index, row) in picker.rows.iter().enumerate().skip(start).take(visible) {
                modal_actions.push((
                    lines.len(),
                    Invocation {
                        command: Command::ThemeRow,
                        argument: crate::config::invocation::Argument::Number(index),
                    },
                ));
                lines.push(Line::raw(format!(
                    "{} {}",
                    if index == picker.selected { ">" } else { " " },
                    row
                )));
            }
            lines.push(Line::raw("↑/↓ preview · Enter choose · Esc restore"));
            ("Color schemes", lines)
        }
        Modal::Conversation(dialog) => conversations::lines(
            app,
            dialog,
            area.width.min(86).saturating_sub(2),
            area.height,
            &mut modal_actions,
        ),
        Modal::Activity(dialog) => activity::lines(app, dialog, area, &mut modal_actions),
        Modal::ReviewInfo { offset } => {
            let rows = app.comparison_info_rows();
            let visible = usize::from(area.height.saturating_sub(3));
            let start = (*offset).min(rows.len().saturating_sub(visible));
            let mut lines: Vec<_> = rows
                .into_iter()
                .skip(start)
                .take(visible)
                .map(Line::raw)
                .collect();
            lines.push(Line::raw("j/k scroll · Esc back"));
            ("Comparison details", lines)
        }
        Modal::Hierarchy => unreachable!("hierarchy rendered above"),
        Modal::Help(_) => unreachable!("help rendered above"),
        Modal::DiscardDraft(_) => {
            modal_actions.push((1, Invocation::plain(Command::Cancel)));
            modal_actions.push((2, Invocation::plain(Command::Choose)));
            modal_actions.push((3, Invocation::plain(Command::KeepDraft)));
            (
                "Discard draft?",
                vec![
                    Line::raw("The draft has unsaved changes."),
                    Line::raw("[Esc keep editing]"),
                    Line::raw("[Enter discard draft]"),
                    Line::raw("[Ctrl-s keep draft locally]"),
                ],
            )
        }
        Modal::ConfigError { message } => {
            let mut lines = message
                .lines()
                .map(|line| Line::from(display_text(line)))
                .collect::<Vec<_>>();
            lines.push(Line::from("Esc to close"));
            ("Config error", lines)
        }
        Modal::Prompt(_) => unreachable!("prompt rendered above"),
        Modal::Historical(dialog) => {
            use crate::app::historical::Kind;
            let mut lines = Vec::new();
            let title = match dialog.kind {
                Kind::Commit => {
                    lines.push(Line::raw("Commit or revision"));
                    lines.extend(composer::lines(
                        &dialog.query.editor,
                        &dialog.query.text,
                        area.width.saturating_sub(2),
                        1,
                    ));
                    let choices = app
                        .repository
                        .as_ref()
                        .map_or_else(Vec::new, |view| dialog.choices(&view.commits));
                    let visible = usize::from(area.height.saturating_sub(7)).max(1);
                    let first = dialog.selected.saturating_sub(visible.saturating_sub(1));
                    for (index, commit) in choices.iter().enumerate().skip(first).take(visible) {
                        let marker = if index == dialog.selected { '›' } else { ' ' };
                        let id = &commit.id[..12.min(commit.id.len())];
                        modal_actions.push((
                            lines.len(),
                            Invocation {
                                command: Command::HistoryRow,
                                argument: Argument::Number(index + 1),
                            },
                        ));
                        lines.push(Line::raw(format!(
                            "{marker} {id}  {} · {} parent(s)",
                            display_text(&commit.subject),
                            commit.parents.len()
                        )));
                    }
                    if let Some(commit) = choices.get(dialog.selected) {
                        modal_actions
                            .push((lines.len(), Invocation::plain(Command::HistoryParent)));
                        let age = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(0, |time| time.as_secs() as i64)
                            .saturating_sub(commit.timestamp)
                            .max(0)
                            / 86_400;
                        lines.push(Line::raw(format!("Commit age: {age}d")));
                        lines.push(Line::raw(if commit.parents.is_empty() {
                            "Root commit · empty tree".into()
                        } else {
                            format!(
                                "Parent {}/{} · Tab choose · {}",
                                dialog.parent,
                                commit.parents.len(),
                                commit
                                    .parents
                                    .get(dialog.parent - 1)
                                    .map(|id| &id[..12.min(id.len())])
                                    .unwrap_or("")
                            )
                        }));
                    }
                    lines.push(Line::raw("Enter inspect · Esc back"));
                    "Inspect commit"
                }
                Kind::Range | Kind::MergeBase => {
                    for (index, (label, input)) in
                        [("Base", &dialog.base), ("Target", &dialog.target)]
                            .into_iter()
                            .enumerate()
                    {
                        modal_actions.push((
                            lines.len(),
                            Invocation {
                                command: Command::HistoryField,
                                argument: Argument::Number(index + 1),
                            },
                        ));
                        lines.push(Line::raw(format!(
                            "{} {label}",
                            if index == dialog.field { "›" } else { " " }
                        )));
                        lines.extend(composer::lines(
                            &input.editor,
                            &input.text,
                            area.width.saturating_sub(2),
                            1,
                        ));
                    }
                    lines.push(Line::raw("Tab field · Enter inspect · Esc back"));
                    if dialog.kind == Kind::MergeBase {
                        "Merge-base to target"
                    } else {
                        "Compare revisions"
                    }
                }
            };
            if let Some(error) = &dialog.error {
                lines.push(Line::raw(display_text(error)));
            }
            (title, lines)
        }
        Modal::CompareAgainst { selected } => {
            let options = app.comparison_options();
            let visible = usize::from(area.height.saturating_sub(4)).max(1);
            let first = selected.saturating_sub(visible.saturating_sub(1));
            let mut lines = Vec::new();
            for (index, (label, request)) in
                options.into_iter().enumerate().skip(first).take(visible)
            {
                if let Some(request) = request {
                    use crate::app::{RepositoryRequest, checkpoints::ComparisonAction};
                    let invocation = match request {
                        ComparisonAction::Repository(RepositoryRequest::Git) => Invocation {
                            command: Command::UseCheckpoint,
                            argument: Argument::Text("base".into()),
                        },
                        ComparisonAction::Repository(RepositoryRequest::Checkpoint(id)) => {
                            Invocation {
                                command: Command::UseCheckpoint,
                                argument: Argument::Text(id.to_string()),
                            }
                        }
                        ComparisonAction::Historical(kind) => Invocation::plain(kind.command()),
                        ComparisonAction::ReturnLive => Invocation::plain(Command::HistoryReturn),
                        _ => unreachable!("comparison picker options"),
                    };
                    modal_actions.push((lines.len(), invocation));
                }
                let marker = if index == *selected { "›" } else { " " };
                lines.push(Line::raw(format!("{marker} {}", display_text(&label))));
            }
            if !app.historical() {
                modal_actions.push((lines.len(), Invocation::plain(Command::CreateCheckpoint)));
                lines.push(Line::raw("Create checkpoint · Leader C"));
            }
            ("Compare against", lines)
        }
        Modal::Protections { selected } => (
            "Protected regions",
            protections::list(app, *selected, area.height, &mut modal_actions),
        ),
        Modal::ProtectionEvidence { selected, offset } => (
            "Protection evidence",
            protections::evidence(app, *selected, *offset, area.height, &mut modal_actions),
        ),
        Modal::Round(dialog) => {
            let mut rows = vec![Line::raw(app.review_progress_label())];
            if let Some(view) = &app.repository {
                rows.push(Line::raw(format!(
                    "Workspace {}",
                    crate::vcs::display_path(&view.comparison.workspace.root)
                )));
                rows.push(Line::raw(format!(
                    "Base {}",
                    display_text(&view.comparison.base.label)
                )));
                if let Some(checkpoint) = &view.checkpoint {
                    rows.push(Line::raw(format!("Checkpoint #{} → disk", checkpoint.id)));
                }
                if let Some(delivery) = &view.latest_delivery {
                    rows.push(Line::raw(format!(
                        "Round {} · delivery {}",
                        delivery.iteration,
                        if delivery.acknowledged {
                            "acknowledged"
                        } else {
                            "pending"
                        }
                    )));
                }
            }
            // Keep the outcome control and summary reachable at compact heights.
            let available = usize::from(area.height.saturating_sub(9));
            rows.truncate(available);
            let progress = app.review.progress();
            rows.push(Line::raw(format!(
                "{} unavailable · {} open directives",
                progress.unavailable_files,
                app.directives
                    .entries
                    .iter()
                    .filter(|entry| entry.actionable())
                    .count()
            )));
            rows.push(Line::raw(app.checks_coverage_label()));
            modal_actions.push((rows.len(), Invocation::plain(Command::RoundVerdict)));
            rows.push(Line::raw(format!(
                "Outcome: {} · Tab change",
                dialog.verdict.label()
            )));
            rows.push(Line::raw("Summary (optional)"));
            rows.extend(composer::lines(
                &dialog.summary.editor,
                &dialog.summary.text,
                area.width.saturating_sub(2),
                1,
            ));
            if let Some(notice) = &app.round_notice {
                rows.push(Line::raw(display_text(notice)));
            }
            modal_actions.push((rows.len(), Invocation::plain(Command::Choose)));
            rows.push(Line::raw("Enter record · Esc back"));
            ("Review round", rows)
        }
        Modal::CheckpointName(name) => {
            modal_actions.push((1, Invocation::plain(Command::Choose)));
            (
                "Create checkpoint",
                vec![
                    Line::raw(format!("Name › {}", display_text(name))),
                    Line::raw("Enter capture · Esc cancel"),
                ],
            )
        }
        Modal::Reject(dialog) => {
            use crate::app::reject::Dialog as Reject;
            let visible = usize::from(area.height.saturating_sub(7)).max(1);
            match dialog {
                Reject::Loading => ("Reverse patch", vec![Line::raw("Checking source…")]),
                Reject::Patch { offset } => {
                    let mut lines = Vec::new();
                    if let Some(plan) = &app.reject_preview {
                        lines.push(Line::raw(format!(
                            "File  {}",
                            crate::vcs::display_path(&plan.path)
                        )));
                        lines.push(Line::raw(format!("Base  {}", display_text(&plan.base))));
                        lines.push(Line::raw("Preview only · write coordination unavailable"));
                        let patch = plan.patch.split_terminator('\n');
                        let offset = (*offset).min(patch.clone().count().saturating_sub(visible));
                        lines.extend(
                            patch
                                .skip(offset)
                                .take(visible)
                                .map(|line| Line::raw(display_text(line))),
                        );
                    }
                    lines.push(Line::raw(":reject_patch PATH · j/k scroll · Esc return"));
                    ("Reverse patch", lines)
                }
                Reject::History { records, offset } => {
                    use crate::store::MutationState;
                    let mut lines = vec![Line::raw(
                        "Restore unavailable · write coordination required",
                    )];
                    if records.is_empty() {
                        lines.push(Line::raw("No recorded file writes"));
                    }
                    lines.extend(records.iter().skip(*offset).take(visible).map(|record| {
                        let state = match record.state {
                            MutationState::Applied => "applied",
                            MutationState::NotApplied => "not applied",
                            MutationState::Pending => "pending",
                            MutationState::NeedsAttention => "needs attention",
                        };
                        Line::raw(format!(
                            "{} · checkpoints {} → {} · {state}",
                            display_text(&record.id),
                            record.before_id,
                            record.after_id
                        ))
                    }));
                    lines.push(Line::raw("Esc return"));
                    ("Undo evidence", lines)
                }
                Reject::Exported(path) => (
                    "Patch exported",
                    vec![
                        Line::raw(crate::vcs::display_path(path)),
                        Line::raw("Esc return"),
                    ],
                ),
                Reject::Unavailable(error) => (
                    "Reverse patch unavailable",
                    vec![Line::raw(display_text(error)), Line::raw("Esc return")],
                ),
                Reject::CheckingStage => {
                    ("Stage accepted hunk", vec![Line::raw("Checking index…")])
                }
                Reject::Stage { plan, offset } => {
                    let mut lines = vec![
                        Line::raw(crate::vcs::display_path(&plan.path)),
                        Line::raw(if plan.partly_staged {
                            "Index → staging result · existing staged changes"
                        } else {
                            "Index → staging result"
                        }),
                    ];
                    let patch = plan.preview.split_terminator('\n');
                    let offset = (*offset).min(patch.clone().count().saturating_sub(visible));
                    lines.extend(
                        patch
                            .skip(offset)
                            .take(visible)
                            .map(|row| Line::raw(display_text(row))),
                    );
                    modal_actions.push((lines.len(), Invocation::plain(Command::Choose)));
                    lines.push(Line::raw("Enter stage · j/k scroll · Esc cancel"));
                    ("Stage accepted hunk", lines)
                }
                Reject::Staged => (
                    "Hunk staged",
                    vec![Line::raw("Git index updated · Esc return")],
                ),
                Reject::StageError(error) => (
                    "Staging unavailable",
                    vec![Line::raw(display_text(error)), Line::raw("Esc return")],
                ),
            }
        }
        Modal::Handoff(Dialog::Preview { .. }) => unreachable!("handoff preview rendered above"),
        Modal::Handoff(Dialog::Draft(draft)) => {
            let mut lines = vec![Line::raw("Goal · Alt-Enter newline")];
            let count = usize::from(
                area.height
                    .saturating_sub(8 + u16::from(app.composer_notice.is_some())),
            )
            .max(1);
            lines.extend(composer::lines(
                &draft.editor,
                &draft.instruction,
                area.width.saturating_sub(2),
                count,
            ));
            modal_actions.push((lines.len(), Invocation::plain(Command::SendPins)));
            lines.push(Line::raw(format!(
                "[{}] Context pins · Alt-p",
                if draft.pins { "x" } else { " " }
            )));
            modal_actions.push((lines.len(), Invocation::plain(Command::SendDirectives)));
            lines.push(Line::raw(format!(
                "[{}] Directives · Alt-d",
                if draft.directives { "x" } else { " " }
            )));
            modal_actions.push((lines.len(), Invocation::plain(Command::SendReferences)));
            lines.push(Line::raw(format!(
                "[{}] Workflow references · Alt-e",
                if draft.references { "x" } else { " " }
            )));
            modal_actions.push((lines.len(), Invocation::plain(Command::Choose)));
            lines.push(Line::raw("Enter/Ctrl-s preview · Esc cancel"));
            lines.push(Line::raw("Ctrl-e editor · Ctrl-r import"));
            if let Some(notice) = &app.composer_notice {
                lines.push(Line::raw(display_text(notice)));
            }
            ("Send to agent", lines)
        }
        Modal::Handoff(Dialog::Waiting) => ("Handoff", vec![Line::raw("Preparing handoff…")]),
        Modal::Handoff(Dialog::Queue { entries, offset }) => {
            let mut lines = entries
                .iter()
                .skip(*offset)
                .take(usize::from(area.height.saturating_sub(3)))
                .enumerate()
                .map(|(index, entry)| {
                    let state = match (entry.acknowledged, entry.consumer.as_ref()) {
                        (true, _) => "acknowledged",
                        (_, Some(_)) => "claimed",
                        _ => "queued",
                    };
                    modal_actions.push((
                        index,
                        Invocation {
                            command: Command::UseCheckpoint,
                            argument: Argument::Text(entry.snapshot_id.to_string()),
                        },
                    ));
                    Line::raw(format!(
                        "Iteration {} · binding {} · {state}",
                        entry.iteration, entry.binding_id
                    ))
                })
                .collect::<Vec<_>>();
            if lines.is_empty() {
                lines.push(Line::raw("No queued handoffs"));
            }
            lines.push(Line::raw("Click compare · j/k scroll · Esc close"));
            ("Handoffs", lines)
        }
        Modal::Markdown(picker) => {
            let visible = usize::from(area.height.saturating_sub(4));
            let start = picker.selected.saturating_sub(visible.saturating_sub(1));
            let mut lines = vec![Line::raw(app.markdown_path().unwrap_or_default())];
            lines.extend(
                picker
                    .rows
                    .iter()
                    .enumerate()
                    .skip(start)
                    .take(visible)
                    .map(|(index, choice)| {
                        let selected = index == picker.selected;
                        let pointer = if selected { '›' } else { ' ' };
                        let text = match choice {
                            crate::app::markdown::Choice::Heading(heading) => format!(
                                "{}{}  {}",
                                "  ".repeat(heading.level.saturating_sub(1)),
                                heading.line + 1,
                                display_text(&heading.title)
                            ),
                            crate::app::markdown::Choice::Link(link) => format!(
                                "{} · {}",
                                display_text(&link.title),
                                display_text(&link.destination)
                            ),
                        };
                        let line = Line::raw(format!("{pointer} {text}"));
                        if selected {
                            line.style(
                                Style::new().add_modifier(ratatui::style::Modifier::REVERSED),
                            )
                        } else {
                            line
                        }
                    }),
            );
            if picker.rows.is_empty() {
                lines.push(Line::raw("No headings in the parsed source"));
            }
            lines.push(Line::raw("↑/↓ select · Enter open · Esc close"));
            (
                if picker.outline {
                    "Markdown outline"
                } else {
                    "Repository references"
                },
                lines,
            )
        }
        Modal::Risk(panel) => {
            let details = panel.title == "Risk evidence";
            let visible = usize::from(area.height.saturating_sub(5 + u16::from(details)));
            let first = panel.selected.saturating_sub(visible.saturating_sub(1));
            let mut lines = vec![Line::raw(panel.coverage.clone())];
            if details {
                lines.push(Line::raw(app.blast_status()));
            }
            lines.extend(panel.rows.iter().enumerate().skip(first).take(visible).map(
                |(index, row)| {
                    let selected = panel.selected == index;
                    let line = Line::raw(format!(
                        "{} {}",
                        if selected { '›' } else { ' ' },
                        row.label
                    ));
                    if selected {
                        line.style(Style::new().add_modifier(ratatui::style::Modifier::REVERSED))
                    } else {
                        line
                    }
                },
            ));
            if panel.rows.is_empty() {
                lines.push(Line::raw("No reported findings in this scope"));
            }
            lines.push(Line::raw(panel.footer.clone()));
            (panel.title, lines)
        }
        Modal::LanguageLoading => (
            "Language server",
            vec![Line::raw("Preparing the configured language server…")],
        ),
        Modal::LanguagePreview { .. } => unreachable!("language preview uses its own layout"),
        Modal::LanguageHover { text, offset } => {
            let visible = usize::from(area.height.saturating_sub(3));
            let mut lines: Vec<_> = text
                .lines()
                .skip(*offset)
                .take(visible)
                .map(|line| Line::raw(display_text(line)))
                .collect();
            lines.push(Line::raw("j/k scroll · Esc close"));
            ("Symbol information", lines)
        }
        Modal::Picker => unreachable!("picker uses its own layout"),
        Modal::Basket { selected, rows } => {
            let available = usize::from(area.height.saturating_sub(3));
            let first = selected.saturating_sub(available.saturating_sub(1));
            let mut lines: Vec<_> = rows
                .iter()
                .enumerate()
                .skip(first)
                .take(available)
                .map(|(index, row)| {
                    let marker = if index == *selected { "›" } else { " " };
                    let state = if row.active { "" } else { "[inactive] " };
                    let location = &row.pin.location;
                    let range = location.range.map_or_else(String::new, |range| {
                        format!(":{}–{}", range.start, range.end)
                    });
                    Line::raw(format!(
                        "{marker} {state}{}{range}",
                        location.path.display()
                    ))
                })
                .collect();
            if lines.is_empty() {
                lines.push(Line::raw("No context pins"));
            }
            lines.push(Line::raw("j/k select · Enter open · x unpin"));
            ("Context Basket", lines)
        }
        Modal::SourceSearch(dialog) => {
            let mut lines = vec![Line::raw(format!(
                "{} · {} · {} · {} matches",
                if dialog.backwards {
                    "Backward"
                } else {
                    "Forward"
                },
                if dialog.literal { "literal" } else { "regex" },
                if dialog.case_sensitive {
                    "case"
                } else {
                    "ignore case"
                },
                if dialog.count == crate::app::source_search::MAX_MATCHES {
                    "10000+".to_owned()
                } else {
                    dialog.count.to_string()
                }
            ))];
            lines.extend(composer::lines(
                &dialog.editor,
                &dialog.query,
                area.width.min(56).saturating_sub(2),
                1,
            ));
            if let Some(error) = &dialog.error {
                lines.push(Line::raw(display_text(error)));
            }
            lines.push(Line::raw(
                "Alt-r mode · Alt-c case · Enter find · Esc cancel",
            ));
            ("Find in viewport", lines)
        }
        Modal::HistoricalEditor { path, line } => (
            "Open current counterpart",
            vec![
                Line::raw(format!("{}:{}", display_path(path), line.saturating_add(1))),
                Line::raw("Historical line · Enter opens current source"),
            ],
        ),
        Modal::DirectiveDraft(draft) => {
            let mut lines = vec![Line::raw(format!("{:?} · Alt-k type", draft.kind))];
            if let Some(location) = draft.reference() {
                let source = location
                    .range
                    .map_or_else(String::new, |range| format!(":{}", range.start));
                let prefix = draft
                    .id()
                    .map_or_else(String::new, |id| format!("{} · ", display_text(id)));
                lines.push(Line::raw(format!(
                    "{prefix}{}{source}",
                    location.path.display()
                )));
                if let Some(excerpt) = location
                    .excerpt
                    .as_deref()
                    .and_then(|text| text.lines().next())
                {
                    lines.push(Line::raw(display_text(excerpt)));
                }
            }
            let count = usize::from(
                area.height
                    .saturating_sub(4 + u16::from(app.composer_notice.is_some())),
            )
            .saturating_sub(lines.len())
            .max(1);
            lines.extend(composer::lines(
                &draft.editor,
                &draft.instruction,
                area.width.saturating_sub(2),
                count,
            ));
            lines.push(Line::raw(
                "Enter/Ctrl-s save · Alt-Enter newline · Esc cancel",
            ));
            if let Some(notice) = &app.composer_notice {
                lines.push(Line::raw(display_text(notice)));
            }
            ("Directive", lines)
        }
        Modal::Directives { selected, matching } => {
            let visible = usize::from(area.height.saturating_sub(4)).max(1);
            let first = selected.saturating_sub(visible.saturating_sub(1));
            let matching_location = matching.as_ref().map(|capture| &capture.location);
            let entries = app.directive_entries(matching_location).count();
            let mut lines: Vec<_> = app
                .directive_entries(matching_location)
                .enumerate()
                .skip(first)
                .take(visible)
                .map(|(index, entry)| {
                    let marker = if index == *selected { "›" } else { " " };
                    let location = entry.location();
                    let range = location.range.map_or(0, |range| range.start);
                    let stale = if entry.attached.is_none() {
                        " Stale"
                    } else {
                        ""
                    };
                    let directive = &entry.saved.directive;
                    modal_actions.push((
                        index - first,
                        Invocation {
                            command: Command::Directive,
                            argument: Argument::Text(directive.id.clone()),
                        },
                    ));
                    let line = directive.instruction.lines().next().unwrap_or_default();
                    Line::raw(format!(
                        "{marker} {} {:?}{stale} {:?} {}:{range} · {}",
                        display_text(&directive.id),
                        entry.saved.status,
                        directive.kind,
                        location.path.display(),
                        display_text(line)
                    ))
                })
                .collect();
            if matching.is_some() && entries < first.saturating_add(visible) {
                let marker = if *selected == entries { "›" } else { " " };
                lines.push(Line::raw(format!("{marker} New directive here")));
            }
            if lines.is_empty() {
                lines.push(Line::raw("No directives"));
            }
            lines.push(Line::raw(
                "Enter edit · Alt-h thread · Alt-r resolve · Alt-t attach",
            ));
            ("Directive checklist", lines)
        }
        Modal::DirectiveHistoryLoading(_) => ("Thread", vec![Line::raw("Reading thread…")]),
        Modal::DirectiveHistory {
            history,
            offset,
            candidate,
        } => {
            let id = history.thread.directive_id.as_deref().unwrap_or_default();
            let entry = app
                .directives
                .entries
                .iter()
                .find(|entry| entry.saved.directive.id == id);
            let mut lines = vec![Line::raw(format!(
                "{} · {:?} · {}",
                history.thread.id,
                history.thread.state,
                display_text(id)
            ))];
            if let Some(anchor) = entry.and_then(|entry| entry.attached.as_ref()) {
                let start = anchor.range.map_or(0, |range| range.start);
                lines.push(Line::raw(format!("{}:{start}", anchor.path.display())));
            } else if let Some(anchor) = &history.thread.confirmed_anchor {
                let start = anchor.location.range.map_or(0, |range| range.start);
                lines.push(Line::raw(format!(
                    "Stale · last confirmed {}:{start}",
                    anchor.location.path.display()
                )));
                if let Some(proposed) = history.candidates.get(*candidate) {
                    let label = format!(
                        "Candidate {}/{} · {}:{}–{}",
                        *candidate + 1,
                        history.candidates.len(),
                        proposed.path.display(),
                        proposed.range.start,
                        proposed.range.end,
                    );
                    lines.push(Line::raw(proposed.reason));
                    let excerpt = anchor.location.excerpt.as_deref().unwrap_or_default();
                    let width = area.width.min(86).saturating_sub(2);
                    if width >= 46 && area.height >= 13 {
                        let left = std::iter::once("Saved text")
                            .chain(excerpt.lines())
                            .chain(std::iter::repeat(""));
                        let right = std::iter::once(label.as_str())
                            .chain(proposed.context.lines())
                            .chain(std::iter::repeat(""));
                        let half = (width - 1) / 2;
                        for (old, new) in left
                            .zip(right)
                            .take(5.min(usize::from(area.height.saturating_sub(9))))
                        {
                            let mut cells =
                                syntax::fit(vec![Span::raw(display_text(old))], half, Style::new());
                            cells.push(Span::raw("│"));
                            cells.extend(syntax::fit(
                                vec![Span::raw(display_text(new))],
                                width - half - 1,
                                Style::new(),
                            ));
                            lines.push(Line::from(cells));
                        }
                    } else {
                        lines.push(Line::raw(label));
                        lines.push(Line::raw(display_text(
                            proposed.context.lines().next().unwrap_or_default(),
                        )));
                    }
                }
            }
            let visible = usize::from(area.height)
                .saturating_sub(lines.len() + 3)
                .max(1);
            lines.extend(
                history
                    .messages
                    .iter()
                    .flat_map(|message| {
                        let author = message
                            .agent_binding_id
                            .map_or_else(|| "Reviewer".to_owned(), |id| format!("Agent {id}"));
                        std::iter::once(Line::raw(format!("{author} · {}", message.id))).chain(
                            message
                                .body
                                .lines()
                                .map(|line| Line::raw(display_text(line))),
                        )
                    })
                    .skip(*offset)
                    .take(visible),
            );
            modal_actions.push((lines.len(), Invocation::plain(Command::Choose)));
            let has_candidates = history.candidates.len() > 1;
            let can_attach = history.version.is_some()
                && history
                    .candidates
                    .get(*candidate)
                    .is_some_and(|item| item.current);
            lines.push(Line::raw(match (has_candidates, can_attach) {
                (true, true) => "Enter conversation · Tab candidate · Alt-t attach",
                (false, true) => "Enter conversation · Alt-t attach · Esc close",
                (true, false) => "Enter conversation · Tab candidate · Esc close",
                (false, false) => "Enter conversation · j/k scroll · Esc close",
            }));
            ("Directive thread", lines)
        }
        Modal::AcceptFile {
            ids,
            skipped,
            path,
            section,
            ..
        } => {
            let mut lines = vec![Line::raw(display_path(path))];
            if let Some(section) = section {
                lines.push(Line::raw(display_text(&section.title)));
                lines.push(Line::raw(format!(
                    "{} eligible · {skipped} with open fixes · {} crossing the section",
                    ids.len(),
                    section.mixed
                )));
                let visible = usize::from(area.height.saturating_sub(6));
                let start = section
                    .offset
                    .min(section.hunks.len().saturating_sub(visible));
                lines.extend(
                    section
                        .hunks
                        .iter()
                        .skip(start)
                        .take(visible)
                        .map(|row| Line::raw(row.clone())),
                );
            } else {
                lines.push(Line::raw(format!(
                    "{} eligible · {skipped} with open fixes",
                    ids.len()
                )));
            }
            lines.push(Line::raw(if section.is_some() {
                "Enter accept · j/k scroll · Esc cancel"
            } else {
                "Enter accept · Esc cancel"
            }));
            (
                if section.is_some() {
                    "Accept Markdown section"
                } else {
                    "Accept file"
                },
                lines,
            )
        }
        Modal::AgentTarget { selected, path } => {
            modal_actions.push((2, Invocation::plain(Command::Choose)));
            let mut lines = vec![
                Line::raw(
                    selected
                        .as_deref()
                        .map_or_else(|| "Worktree from target document".into(), display_path),
                ),
                Line::raw(format!("Target JSON › {}", display_text(path))),
                Line::raw("Enter/Ctrl-s preview · Esc cancel"),
            ];
            if selected.is_none() && app.command_available(Command::Worktrees) {
                modal_actions.push((lines.len(), Invocation::plain(Command::Worktrees)));
                lines.push(Line::raw("Choose worktree · Ctrl-w"));
            }
            ("Connect agent", lines)
        }
        Modal::AgentPending => ("Agent binding", vec![Line::raw("Reading agent binding…")]),
        Modal::AgentPreview(preview) => {
            let observation = &preview.observation;
            let mut lines = vec![
                Line::raw(format!("Worktree {}", display_path(&observation.workspace))),
                Line::raw(format!("{} · {}", observation.provider, observation.label)),
                Line::raw(format!("Instance {}", observation.instance)),
                Line::raw(format!(
                    "{} · target {}",
                    observation.adapter, observation.target.id
                )),
            ];
            if let Some(previous) = &preview.previous {
                lines.push(Line::raw(format!(
                    "Current binding {} · {}",
                    previous.id, previous.observation.label
                )));
            }
            modal_actions.push((lines.len(), Invocation::plain(Command::Choose)));
            lines.push(Line::raw("Enter confirm binding · Esc cancel"));
            ("Confirm agent binding", lines)
        }
        Modal::Tracker(dialog) => tracker::dialog(dialog, area, &mut modal_actions),
        Modal::WorktreeTask(dialog) => {
            use crate::app::worktree_tasks::Dialog;
            let mut lines = Vec::new();
            if let Some(notice) = &app.worktree_task_notice {
                lines.push(Line::raw(display_text(notice)));
            }
            let title = match dialog {
                Dialog::Draft(form) => {
                    if let Some(issue) = &form.issue {
                        lines.push(Line::raw(tracker::label(&issue.task)));
                    }
                    let fields = if form.with_task { 4 } else { 3 };
                    for (index, label) in ["Branch", "Checkout path", "Base", "Task goal"]
                        .into_iter()
                        .take(fields)
                        .enumerate()
                    {
                        modal_actions.push((
                            lines.len(),
                            Invocation {
                                command: Command::WorktreeField,
                                argument: Argument::Number(index + 1),
                            },
                        ));
                        let marker = if index == form.selected { ">" } else { " " };
                        if index == 3 && form.selected == 3 {
                            lines.push(Line::raw(format!("{marker} {label}")));
                            let count = usize::from(area.height.saturating_sub(3))
                                .saturating_sub(lines.len())
                                .max(1);
                            lines.extend(composer::lines(
                                &form.goal_editor,
                                &form.fields[3],
                                area.width.saturating_sub(2),
                                count,
                            ));
                        } else {
                            lines.push(Line::raw(format!(
                                "{marker} {label} · {}",
                                display_text(&form.fields[index])
                            )));
                        }
                    }
                    modal_actions.push((lines.len(), Invocation::plain(Command::Choose)));
                    lines.push(Line::raw(
                        "[Preview] · Tab field · Ctrl-u clear · Ctrl-e editor · Esc cancel",
                    ));
                    if form.with_task {
                        "Create worktree and send task"
                    } else {
                        "New worktree"
                    }
                }
                Dialog::Preview(preview) => {
                    if let Some(issue) = &preview.form.issue {
                        lines.push(Line::raw(tracker::label(&issue.task)));
                    }
                    lines.push(Line::raw(format!(
                        "Branch · {}",
                        display_text(&preview.plan.branch)
                    )));
                    lines.extend(conversations::wrap(
                        &format!("Checkout · {}", display_path(&preview.plan.path)),
                        area.width.min(86).saturating_sub(2),
                    ));
                    let revision = preview
                        .plan
                        .base
                        .revision
                        .as_ref()
                        .map_or("", |revision| revision.id.as_str());
                    lines.push(Line::raw(format!(
                        "Base · {} ({revision})",
                        display_text(&preview.plan.base.label)
                    )));
                    if preview.form.with_task {
                        lines.push(Line::raw(format!(
                            "Task goal · {}",
                            display_text(&preview.form.fields[3])
                        )));
                        lines.push(Line::raw(format!(
                            "Context pins to check · {}",
                            preview.pins.len()
                        )));
                    }
                    modal_actions.push((lines.len(), Invocation::plain(Command::Choose)));
                    lines.push(Line::raw("[Create] · Enter confirm · Esc edit"));
                    "Verify worktree"
                }
                Dialog::Waiting { creating } => {
                    lines.push(Line::raw(if *creating {
                        "Creating Git worktree…"
                    } else {
                        "Validating Git worktree…"
                    }));
                    "Worktree"
                }
                Dialog::Existing(workspace) => {
                    lines.push(Line::raw("This issue is linked to an open checkout"));
                    lines.push(Line::raw(display_path(&workspace.root)));
                    modal_actions.push((lines.len(), Invocation::plain(Command::Choose)));
                    lines.push(Line::raw("[Open checkout] · Enter open · Esc return"));
                    "Open issue worktree"
                }
            };
            (title, lines)
        }
        Modal::Launch(dialog) => {
            use crate::app::launch::Dialog;
            let mut lines = Vec::new();
            let discovery = matches!(
                dialog,
                Dialog::DiscoverSelect { .. }
                    | Dialog::DiscoverPreparing(_)
                    | Dialog::DiscoverPreview(_)
                    | Dialog::DiscoverRunning(_)
                    | Dialog::DiscoverResults { .. }
            );
            match dialog {
                Dialog::DiscoverSelect {
                    worktree,
                    adapters,
                    selected,
                } => {
                    if let Some(notice) = &app.launch_notice {
                        lines.push(Line::raw(display_text(notice)));
                    }
                    if let Some(root) = worktree.as_ref().or_else(|| {
                        app.repository
                            .as_ref()
                            .map(|view| &view.comparison.workspace.root)
                    }) {
                        lines.push(Line::raw(format!("Worktree {}", display_path(root))));
                    }
                    if adapters.is_empty() {
                        lines.push(Line::raw(
                            "No discovery-capable adapters. See :integrations.",
                        ));
                    }
                    let capacity =
                        usize::from(area.height.saturating_sub(3)).saturating_sub(lines.len());
                    let first = selected.saturating_sub(capacity.saturating_sub(1));
                    for (index, label) in adapters
                        .iter()
                        .map(String::as_str)
                        .chain(std::iter::once("Enter target file (advanced)"))
                        .enumerate()
                        .skip(first)
                        .take(capacity)
                    {
                        let marker = if index == *selected { ">" } else { " " };
                        modal_actions.push((
                            lines.len(),
                            Invocation {
                                command: Command::ChooseAgent,
                                argument: Argument::Number(index + 1),
                            },
                        ));
                        lines.push(Line::raw(format!("{marker} {label}")));
                    }
                    lines.push(Line::raw(if worktree.is_none() {
                        "Enter select · j/k move · Ctrl-w worktree · Esc return"
                    } else {
                        "Enter select · j/k move · Esc return"
                    }));
                }
                Dialog::DiscoverPreparing(choice) => lines.push(Line::raw(format!(
                    "Preparing {} discovery…",
                    choice.adapter
                ))),
                Dialog::DiscoverPreview(plan) => {
                    lines.push(Line::raw(format!(
                        "Worktree {}",
                        display_path(&plan.preview.worktree)
                    )));
                    lines.push(Line::raw(format!(
                        "Discover {} sessions",
                        plan.selection.adapter
                    )));
                    if let crate::adapter::OperationPreview::RunProfile {
                        profile,
                        executable,
                        ..
                    } = &plan.preview.profile
                    {
                        lines.push(Line::raw(format!("{profile} · {executable}")));
                    }
                    modal_actions.push((lines.len(), Invocation::plain(Command::Choose)));
                    lines.push(Line::raw("[Discover] · Enter confirm · Esc return"));
                }
                Dialog::DiscoverRunning(choice) => lines.push(Line::raw(format!(
                    "Discovering {} sessions…",
                    choice.adapter
                ))),
                Dialog::DiscoverResults {
                    plan,
                    observations,
                    selected,
                } => {
                    lines.push(Line::raw(format!(
                        "{} · {} sessions",
                        plan.selection.adapter,
                        observations.len()
                    )));
                    let capacity = usize::from(area.height.saturating_sub(4));
                    let first = selected.saturating_sub(capacity.saturating_sub(1));
                    for (index, observation) in
                        observations.iter().enumerate().skip(first).take(capacity)
                    {
                        let marker = if index == *selected { ">" } else { " " };
                        modal_actions.push((
                            lines.len(),
                            Invocation {
                                command: Command::ChooseAgent,
                                argument: Argument::Number(index + 1),
                            },
                        ));
                        lines.push(Line::raw(format!(
                            "{marker} {} · {}",
                            display_text(&observation.label),
                            display_text(&observation.instance)
                        )));
                    }
                    if observations.is_empty() {
                        lines.push(Line::raw("No sessions found for this worktree."));
                        lines.push(Line::raw(
                            "Esc to choose another adapter or enter a target file.",
                        ));
                    } else {
                        lines.push(Line::raw("Enter select · j/k move · Esc return"));
                    }
                }
                Dialog::Select { choices, selected } => {
                    if let Some(notice) = &app.launch_notice {
                        lines.push(Line::raw(display_text(notice)));
                    }
                    let capacity =
                        usize::from(area.height.saturating_sub(3)).saturating_sub(lines.len());
                    let first = selected.saturating_sub(capacity.saturating_sub(1));
                    for (index, choice) in choices.iter().enumerate().skip(first).take(capacity) {
                        let marker = if index == *selected { ">" } else { " " };
                        modal_actions.push((
                            lines.len(),
                            Invocation {
                                command: Command::ChooseAgent,
                                argument: Argument::Number(index + 1),
                            },
                        ));
                        lines.push(Line::raw(format!(
                            "{marker} {} · {} · {}",
                            choice.adapter,
                            choice.agent,
                            choice.model.as_deref().unwrap_or("provider default")
                        )));
                    }
                    if choices.is_empty() {
                        lines.push(Line::raw(
                            "No launch-capable adapters. Use :agent_connect to attach.",
                        ));
                    }
                    lines.push(Line::raw("Enter preview · j/k select · Esc return"));
                }
                Dialog::Preparing(_) => lines.push(Line::raw("Preparing agent launch…")),
                Dialog::Preview(plan) => {
                    lines.push(Line::raw(format!(
                        "Worktree {}",
                        display_path(&plan.preview.worktree)
                    )));
                    lines.push(Line::raw(format!(
                        "{} · {} · {}",
                        plan.selection.adapter,
                        plan.selection.agent,
                        plan.selection
                            .model
                            .as_deref()
                            .unwrap_or("provider default")
                    )));
                    if let Some(previous) = &plan.previous {
                        lines.push(Line::raw(format!(
                            "Current agent {}",
                            display_text(&previous.observation.label)
                        )));
                    }
                    if let crate::adapter::OperationPreview::RunProfile {
                        profile,
                        executable,
                        ..
                    } = &plan.preview.profile
                    {
                        lines.push(Line::raw(format!("{profile} · {executable}")));
                    }
                    modal_actions.push((lines.len(), Invocation::plain(Command::Choose)));
                    lines.push(Line::raw("[Launch] · Enter confirm · Esc return"));
                }
                Dialog::Starting(_) => lines.push(Line::raw("Starting the selected agent…")),
            }
            (
                if discovery {
                    "Connect agent"
                } else {
                    "New agent session"
                },
                lines,
            )
        }
        Modal::Integrations { offset } => {
            let catalogue = crate::adapter::lifecycle::Catalogue::from_settings(&app.settings);
            let mut lines = Vec::new();
            for adapter in catalogue.adapters.iter().skip(*offset) {
                let mut actions = Vec::new();
                if adapter.discover {
                    actions.push("discover");
                } else {
                    actions.push("explicit target");
                }
                if adapter.launch {
                    actions.push("launch");
                }
                if adapter.focus {
                    actions.push("focus");
                }
                if adapter.chat_wake {
                    actions.push("chat wake");
                }
                if adapter.review_wake {
                    actions.push("review wake");
                }
                let selected = if catalogue.defaults.adapter.as_ref() == Some(&adapter.id) {
                    " (default)"
                } else {
                    ""
                };
                if lines.len() >= usize::from(area.height.saturating_sub(3)) {
                    break;
                }
                lines.push(Line::raw(format!(
                    "{}{} · {}",
                    adapter.id,
                    selected,
                    actions.join(" · ")
                )));
                for (id, agent) in &adapter.agents {
                    let models = if agent.models.is_empty() {
                        "provider default".into()
                    } else {
                        agent.models.join(", ")
                    };
                    if lines.len() >= usize::from(area.height.saturating_sub(3)) {
                        break;
                    }
                    lines.push(Line::raw(format!("  {id} · {models}")));
                }
            }
            if lines.is_empty() {
                lines.push(Line::raw("No integrations configured"));
            }
            lines.push(Line::raw("j/k scroll · Esc return"));
            ("Agent integrations", lines)
        }
        Modal::AgentStatus => {
            let mut lines = if let Some(binding) = app.current_agent() {
                vec![
                    Line::raw(display_path(&binding.observation.workspace)),
                    Line::raw(format!(
                        "{} · status {}",
                        binding.observation.label,
                        agent_activity_label(app, binding.id)
                    )),
                    Line::raw(format!(
                        "{} · binding {} · {}",
                        binding.observation.provider, binding.id, binding.observation.instance
                    )),
                ]
            } else {
                vec![Line::raw("No agent connected")]
            };
            if app.current_agent().is_some() {
                modal_actions.push((lines.len(), Invocation::plain(Command::OpenAgentTerminal)));
                lines.push(Line::raw("[Open agent terminal] · <Leader>T"));
                if let Some(notice) = &app.chat.notice {
                    lines.push(Line::raw(display_text(notice)));
                }
            }
            modal_actions.push((lines.len(), Invocation::plain(Command::NewAgent)));
            lines.push(Line::raw("[Start new agent in this checkout] · <Leader>n"));
            modal_actions.push((lines.len(), Invocation::plain(Command::AgentConnect)));
            lines.push(Line::raw("Change agent · Leader a"));
            if app.current_agent().is_some() {
                modal_actions.push((lines.len(), Invocation::plain(Command::AgentDisconnect)));
                lines.push(Line::raw("Disconnect · Alt-x"));
            }
            ("Worktree agent", lines)
        }
        Modal::Artifacts(dialog) => artifacts::lines(app, dialog, area, &mut modal_actions),
        Modal::References => {
            let references = &app.references;
            let mut lines = vec![Line::raw(format!(
                "{} · review session {}",
                display_path(&app.workspace),
                crate::store::DEFAULT_SESSION
            ))];
            if let Some(notice) = &references.notice {
                lines.push(Line::raw(display_text(notice)));
            } else if references.entries.is_empty() {
                lines.push(Line::raw("No workflow references in this session"));
            }
            let rows = usize::from(area.height.saturating_sub(11)).clamp(1, 7);
            let start = references.selected.saturating_sub(rows.saturating_sub(1));
            for (index, reference) in references.entries.iter().enumerate().skip(start).take(rows) {
                let marker = if index == references.selected {
                    ">"
                } else {
                    " "
                };
                modal_actions.push((
                    lines.len(),
                    Invocation {
                        command: Command::ShowReference,
                        argument: Argument::Number(index + 1),
                    },
                ));
                lines.push(Line::raw(format!(
                    "{marker} {} · {} · {}",
                    reference.kind.label(),
                    display_text(&reference.id),
                    display_text(&reference.label)
                )));
            }
            if let Some(reference) = references.entries.get(references.selected) {
                if let Some(version) = &reference.version {
                    lines.push(Line::raw(format!("Version {}", display_text(version))));
                }
                if let Some(input) = &reference.checked_input {
                    let result = reference
                        .outcome
                        .map_or_else(String::new, |outcome| format!(" · {}", outcome.label()));
                    lines.push(Line::raw(format!("Checked {}{result}", input.label())));
                }
                if let Some(path) = &reference.path {
                    lines.push(Line::raw(path.display()));
                }
                if let Some(url) = &reference.url {
                    lines.push(Line::raw(display_text(url)));
                }
                if let Some(summary) = reference
                    .note
                    .as_deref()
                    .and_then(|note| note.lines().find(|line| !line.trim().is_empty()))
                {
                    lines.push(Line::raw(display_text(summary)));
                }
            }
            lines.push(Line::raw(
                "Enter follow · j/k select · r reload · Esc close",
            ));
            ("Workflow references", lines)
        }
        Modal::Checks => {
            let checks = &app.checks;
            let mut lines = vec![
                Line::raw(checks.label().unwrap_or_default()),
                Line::raw(app.checks_coverage_label()),
            ];
            if let Some(notice) = &checks.notice {
                lines.push(Line::raw(display_text(notice)));
            } else if let Some(age) = checks.fetched() {
                lines.push(Line::raw(format!("Fetched {}s ago", age.as_secs())));
            }
            let runs = checks.runs();
            if runs.is_empty() && checks.notice.is_none() {
                lines.push(Line::raw("No check runs for this endpoint"));
            }
            let rows = usize::from(area.height.saturating_sub(12)).clamp(1, 7);
            let start = checks.selected.saturating_sub(rows.saturating_sub(1));
            for (index, run) in runs.iter().enumerate().skip(start).take(rows) {
                let marker = if index == checks.selected { ">" } else { " " };
                modal_actions.push((
                    lines.len(),
                    Invocation {
                        command: Command::CheckRow,
                        argument: Argument::Number(index + 1),
                    },
                ));
                lines.push(Line::raw(format!(
                    "{marker} {} · {} · {}",
                    display_text(&run.name),
                    display_text(run.state_label()),
                    run.endpoint.label()
                )));
            }
            if let Some(run) = runs.get(checks.selected) {
                if let Some(stamp) = run.completed_at.as_ref().or(run.started_at.as_ref()) {
                    lines.push(Line::raw(display_text(stamp)));
                }
                if let Some(summary) = run
                    .summary
                    .as_deref()
                    .and_then(|text| text.lines().find(|line| !line.trim().is_empty()))
                {
                    lines.push(Line::raw(display_text(summary)));
                }
                if let Some(location) = &run.location {
                    modal_actions
                        .push((lines.len(), Invocation::plain(Command::LanguageDefinition)));
                    lines.push(Line::raw(format!(
                        "{}:{} · gd open checked source",
                        location.path.display(),
                        location.line
                    )));
                }
                if let Some(url) = &run.url {
                    modal_actions.push((lines.len(), Invocation::plain(Command::Choose)));
                    lines.push(Line::raw(display_text(url)));
                }
            }
            lines.push(Line::raw(
                "j/k select · Tab endpoint · r refresh · Enter open run",
            ));
            ("Checks", lines)
        }
        Modal::Dashboard => unreachable!("dashboard renders in its own frame"),
        Modal::WorkspaceSession(dialog) => {
            let (title, selected, rows, detach) = app.workspace_dialog_rows(dialog);
            let visible =
                usize::from(area.height.saturating_sub(4 + u16::from(detach.is_some()))).max(1);
            let start = selected.saturating_sub(visible.saturating_sub(1));
            let mut lines = Vec::new();
            for (index, label) in rows.iter().enumerate().skip(start).take(visible) {
                modal_actions.push((
                    lines.len(),
                    Invocation {
                        command: Command::WorkspaceSessionRow,
                        argument: Argument::Number(index + 1),
                    },
                ));
                let marker = if index == selected { ">" } else { " " };
                lines.push(Line::raw(format!("{marker} {label}")));
            }
            if rows.is_empty() {
                lines.push(Line::raw("No saved workspace sessions"));
            }
            if let Some(label) = detach {
                modal_actions.push((lines.len(), Invocation::plain(Command::WorkspaceDetach)));
                lines.push(Line::raw(label));
            }
            lines.push(Line::raw("j/k select · Enter open or toggle · Esc close"));
            workspace_title = Some(title);
            ("Workspace", lines)
        }
        Modal::Worktrees(picker) => {
            let mut lines = Vec::new();
            if let Some(view) = &app.repository {
                let send_task = app.command_available(Command::SendAgentTask);
                let show_issue = app.command_available(Command::WorktreeIssue);
                let footer = 4 + u16::from(send_task) + u16::from(show_issue);
                let visible = usize::from(area.height.saturating_sub(3 + footer)).max(1);
                let first = picker.selected.saturating_sub(visible.saturating_sub(1));
                lines.push(Line::from(if picker.editing {
                    format!("Filter: {} · Esc finish", display_text(&picker.query.text))
                } else if picker.query.text.is_empty() {
                    "/ search branches and paths".into()
                } else {
                    format!("Filter: {} · / edit", display_text(&picker.query.text))
                }));
                if picker.rows.is_empty() {
                    lines.push(Line::raw("No matching worktrees"));
                }
                for (row, &index) in picker.rows.iter().enumerate().skip(first).take(visible) {
                    let workspace = &view.worktrees[index];
                    let active = workspace.root == view.comparison.workspace.root;
                    let state = if !workspace.available {
                        " · unavailable"
                    } else if active {
                        let dirty = view.comparison.changes.iter().any(|change| {
                            change.provenance.staged
                                || change.provenance.unstaged
                                || change.provenance.untracked
                                || change.kind == ChangeKind::Conflict
                        });
                        if dirty {
                            " · active, dirty"
                        } else {
                            " · active"
                        }
                    } else if workspace.locked {
                        " · locked"
                    } else {
                        " · status unscanned"
                    };
                    let branch = workspace.branch.as_deref().map_or_else(
                        || "detached".into(),
                        |branch| display_text(branch.strip_prefix("refs/heads/").unwrap_or(branch)),
                    );
                    if workspace.available {
                        modal_actions.push((
                            lines.len(),
                            Invocation {
                                command: Command::Worktree,
                                argument: Argument::Text((index + 1).to_string()),
                            },
                        ));
                    }
                    let selected = if row == picker.selected { ">" } else { " " };
                    let path = if area.width < 65 {
                        workspace
                            .root
                            .file_name()
                            .map(|name| display_path(std::path::Path::new(name)))
                            .unwrap_or_else(|| display_path(&workspace.root))
                    } else {
                        display_path(&workspace.root)
                    };
                    let context = if active {
                        let label = app.worktree_context();
                        if label.is_empty() {
                            String::new()
                        } else {
                            format!(" · {label}")
                        }
                    } else {
                        app.navigation
                            .cached_context(&workspace.root)
                            .map_or_else(String::new, |label| format!(" · last seen {label}"))
                    };
                    lines.push(Line::from(format!(
                        "{selected} {} {}{branch}{state} · {}{path}{context}",
                        index + 1,
                        icons::Icons::new(app).branch(),
                        icons::Icons::new(app).folder(),
                    )));
                }
                if app.command_available(Command::AgentConnect) {
                    modal_actions.push((lines.len(), Invocation::plain(Command::AgentConnect)));
                    lines.push(Line::raw("Connect agent to selected worktree"));
                } else {
                    lines.push(Line::from("j/k move · Enter or click switch · Esc close"));
                }
                if send_task {
                    modal_actions.push((lines.len(), Invocation::plain(Command::SendAgentTask)));
                    lines.push(Line::raw("Send task to selected worktree"));
                }
                modal_actions.push((lines.len(), Invocation::plain(Command::NewWorktree)));
                lines.push(Line::raw("New worktree · Leader W"));
                modal_actions.push((lines.len(), Invocation::plain(Command::NewIssueWorktree)));
                lines.push(Line::raw("New worktree from issue · Leader w"));
                if show_issue {
                    modal_actions.push((lines.len(), Invocation::plain(Command::WorktreeIssue)));
                    lines.push(Line::raw("Show current worktree issue"));
                }
                modal_actions.push((lines.len(), Invocation::plain(Command::NewTaskWorktree)));
                lines.push(Line::raw("Create worktree and send task"));
            } else {
                lines.push(Line::from("No Git or Jujutsu worktree found"));
            }
            ("Worktrees", lines)
        }
    };
    modal_actions.retain(|(row, action)| {
        if app.action_available(action) {
            true
        } else {
            if let Some(line) = lines.get_mut(*row) {
                line.style = line.style.add_modifier(Modifier::DIM);
            }
            false
        }
    });
    // Build the keyboard menu from the same typed actions used by the mouse.
    // Do this before clipping so footer actions remain reachable in small terminals.
    let available_actions: Vec<_> = modal_actions
        .iter()
        .filter(|(_, action)| {
            (!matches!(modal, Modal::Worktrees(_)) || action.command != Command::Worktree)
                && !matches!(
                    modal,
                    Modal::Conversation(crate::app::conversations::Dialog::Thread {
                        draft: None,
                        ..
                    })
                )
        })
        .filter_map(|(row, action)| {
            lines
                .get(*row)
                .map(|line| (*row, action.clone(), line.clone()))
        })
        .collect();
    hits.popup_actions = available_actions
        .iter()
        .map(|(_, action, _)| action.clone())
        .collect();
    let mut popup_title = None;
    if let Some(selected) = app
        .popup_selection(&hits.popup_actions)
        .filter(|_| !available_actions.is_empty())
    {
        let selected = selected.min(available_actions.len() - 1);
        let mut menu_lines = Vec::new();
        if let Modal::Worktrees(picker) = modal
            && let Some(view) = &app.repository
            && let Some(workspace) = picker.number().and_then(|number| {
                number
                    .checked_sub(1)
                    .and_then(|index| view.worktrees.get(index))
            })
        {
            menu_lines.push(Line::raw(format!(
                "Worktree {}",
                display_path(&workspace.root)
            )));
        }
        if app.popup_default_actions() {
            menu_lines.extend(
                lines
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| !modal_actions.iter().any(|(row, _)| row == index))
                    .map(|(_, line)| line.clone())
                    .take(usize::from(area.height.saturating_sub(5))),
            );
        }
        let capacity = usize::from(area.height.saturating_sub(3)).saturating_sub(menu_lines.len());
        let first = selected.saturating_sub(capacity.saturating_sub(1));
        modal_actions.clear();
        for (index, (_, action, line)) in available_actions
            .into_iter()
            .enumerate()
            .skip(first)
            .take(capacity)
        {
            let marker = if index == selected { ">" } else { " " };
            let label = line.to_string();
            modal_actions.push((menu_lines.len(), action));
            menu_lines.push(Line::raw(format!(
                "{marker} {}",
                label.trim_start_matches([' ', '>'])
            )));
        }
        menu_lines.push(Line::raw(if app.popup_default_actions() {
            "Enter select · j/k move · Esc return"
        } else {
            if area.width < 50 {
                "Enter · j/k · Esc back"
            } else {
                "Enter select · j/k move · Esc back to popup"
            }
        }));
        lines = menu_lines;
        if !app.popup_default_actions() {
            popup_title = Some(format!(
                "{} · actions",
                workspace_title.as_deref().unwrap_or(title)
            ));
        }
    } else if available_actions.first().is_some_and(|(_, first, _)| {
        available_actions
            .iter()
            .any(|(_, action, _)| action.command != first.command)
    }) {
        popup_title = Some(format!(
            "{} · {} actions",
            workspace_title.as_deref().unwrap_or(title),
            app.key_hint(Command::PopupActions)
        ));
    }
    let diagnostic = matches!(modal, Modal::ConfigError { .. });
    let binding = matches!(
        modal,
        Modal::Handoff(_)
            | Modal::Activity(_)
            | Modal::ReviewInfo { .. }
            | Modal::WorkspaceSession(_)
            | Modal::Checks
            | Modal::References
            | Modal::Artifacts(_)
            | Modal::Conversation(_)
            | Modal::AgentTarget { .. }
            | Modal::AgentStatus
            | Modal::Integrations { .. }
            | Modal::WorktreeTask(_)
            | Modal::Tracker(_)
            | Modal::Launch(_)
            | Modal::AgentPreview(_)
            | Modal::DirectiveHistory { .. }
            | Modal::Reject(_)
            | Modal::Protections { .. }
            | Modal::ProtectionEvidence { .. }
            | Modal::LanguageHover { .. }
            | Modal::Risk(_)
            | Modal::Markdown(_)
            | Modal::AcceptFile {
                section: Some(_),
                ..
            }
    );
    let width = area.width.min(if diagnostic {
        92
    } else if binding {
        86
    } else {
        56
    });
    let desired_height = if diagnostic {
        10
    } else {
        u16::try_from(lines.len() + 2).unwrap_or(u16::MAX)
    };
    let height = area.height.min(desired_height);
    let rect = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    // Keep the final instruction/action visible even when static dialog content
    // exceeds the window. Only draw hit targets for displayed rows.
    let capacity = usize::from(height.saturating_sub(2));
    if !diagnostic && lines.len() > capacity && capacity >= 3 {
        let last = lines.len() - 1;
        let retained = capacity - 2;
        let footer = lines.pop().expect("dialog footer");
        let omitted = lines.len() - retained;
        lines.truncate(retained);
        lines.push(Line::raw(format!("… {omitted} more rows")));
        lines.push(footer);
        modal_actions.retain_mut(|(row, _)| {
            if *row == last {
                *row = capacity - 1;
                true
            } else {
                *row < retained
            }
        });
    }
    for (offset, action) in modal_actions {
        let y = rect
            .y
            .saturating_add(1)
            .saturating_add(u16::try_from(offset).unwrap_or(u16::MAX));
        if y < rect.bottom().saturating_sub(1) {
            hits.insert(
                Rect::new(rect.x + 1, y, rect.width.saturating_sub(2), 1),
                Hit::Action(action),
            );
        }
    }
    frame.render_widget(Clear, rect);
    let paragraph = Paragraph::new(lines)
        .style(
            Style::new().fg(app
                .settings
                .theme
                .color(ThemeRole::Text)
                .resolve(app.truecolor)),
        )
        .block(
            Block::default()
                .border_set(app.settings.theme.border_style.symbols())
                .title(
                    popup_title
                        .as_deref()
                        .or(workspace_title.as_deref())
                        .unwrap_or(title),
                )
                .borders(Borders::ALL)
                .border_style(
                    Style::new().fg(app
                        .settings
                        .theme
                        .color(ThemeRole::FloatBorder)
                        .resolve(app.truecolor)),
                )
                .title_style(
                    Style::new().fg(app
                        .settings
                        .theme
                        .color(ThemeRole::FloatTitle)
                        .resolve(app.truecolor)),
                ),
        );
    frame.render_widget(
        if diagnostic {
            paragraph.wrap(Wrap { trim: false })
        } else {
            paragraph
        },
        rect,
    );
}

fn draw_language_preview(frame: &mut Frame<'_>, app: &App, area: Rect, offset: u16) {
    let Some(plan) = &app.language.preview else {
        return;
    };
    let width = area.width.min(86);
    let height = area.height.min(16);
    if height < 4 || width < 8 {
        return;
    }
    let rect = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    let theme = &app.settings.theme;
    let style = Style::new().fg(theme.color(ThemeRole::Text).resolve(app.truecolor));
    let border = Block::default()
        .border_set(app.settings.theme.border_style.symbols())
        .title("Start language server")
        .borders(Borders::ALL)
        .border_style(Style::new().fg(theme.color(ThemeRole::FloatBorder).resolve(app.truecolor)))
        .title_style(Style::new().fg(theme.color(ThemeRole::FloatTitle).resolve(app.truecolor)));
    let inner = border.inner(rect);
    frame.render_widget(Clear, rect);
    frame.render_widget(border, rect);
    let mut lines = vec![
        Line::raw(format!("Server {}", display_text(&plan.key.id))),
        Line::raw(format!("Root {}", display_path(&plan.key.root))),
        Line::raw(format!("Executable {}", display_path(&plan.executable))),
    ];
    if let Some(path) = &plan.declaration.origin.source {
        lines.push(Line::raw(format!("Config {}", display_path(path))));
    }
    lines.extend(
        plan.declaration.value.argv[1..]
            .iter()
            .enumerate()
            .map(|(index, arg)| Line::raw(format!("Argument {} {arg:?}", index + 1))),
    );
    lines.push(Line::raw(format!(
        "Environment {}",
        plan.declaration.value.env_allow.join(", ")
    )));
    let body = Rect::new(inner.x, inner.y, inner.width, inner.height - 1);
    let rows = lines
        .iter()
        .map(|line| line.width().max(1).div_ceil(usize::from(inner.width)))
        .sum::<usize>();
    let max = u16::try_from(rows.saturating_sub(usize::from(body.height))).unwrap_or(u16::MAX);
    frame.render_widget(
        Paragraph::new(lines)
            .style(style)
            .wrap(Wrap { trim: false })
            .scroll((offset.min(max), 0)),
        body,
    );
    frame.render_widget(
        Paragraph::new("Enter connect & remember · Esc decline & remember · j/k scroll")
            .style(style),
        Rect::new(inner.x, inner.bottom() - 1, inner.width, 1),
    );
}

fn draw_handoff_preview(
    frame: &mut Frame<'_>,
    app: &App,
    area: Rect,
    plan: &crate::handoff::Preview,
    offset: u16,
    hits: &mut HitMap,
) {
    let width = area.width.min(86);
    let height = area.height.min(22);
    let rect = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .border_set(app.settings.theme.border_style.symbols())
        .title("Review handoff")
        .borders(Borders::ALL)
        .border_style(
            Style::new().fg(app
                .settings
                .theme
                .color(ThemeRole::FloatBorder)
                .resolve(app.truecolor)),
        )
        .title_style(
            Style::new().fg(app
                .settings
                .theme
                .color(ThemeRole::FloatTitle)
                .resolve(app.truecolor)),
        );
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(inner);
    let recipient = format!("Binding #{} · local queue", plan.binding.id);
    let rows = crate::app::handoff::preview_rows(plan, inner.width);
    let start = usize::from(offset).min(rows.len().saturating_sub(usize::from(body.height)));
    frame.render_widget(Paragraph::new(recipient), header);
    frame.render_widget(
        Paragraph::new(
            rows.into_iter()
                .skip(start)
                .take(usize::from(body.height))
                .map(Line::raw)
                .collect::<Vec<_>>(),
        ),
        body,
    );
    let publish = if crate::adapter::notifies(&app.settings, &plan.binding.observation, false) {
        "Enter publish and notify · j/k scroll · Esc cancel"
    } else {
        "Enter publish · j/k scroll · Esc cancel"
    };
    let publish = if footer.width < 45 {
        if publish.contains("notify") {
            "Enter publish+notify · Esc"
        } else {
            "Enter publish · Esc cancel"
        }
    } else {
        publish
    };
    frame.render_widget(Paragraph::new(publish), footer);
    hits.insert(footer, Hit::Action(Invocation::plain(Command::Choose)));
}

fn draw_prompt(frame: &mut Frame<'_>, app: &App, prompt: &Prompt, area: Rect) {
    let width = area.width.min(78);
    let slots = usize::from(area.height.saturating_sub(4)).min(8);
    let mut lines = vec![Line::raw(match &prompt.error {
        Some(error) => display_text(error),
        None => "Tab complete · Enter run · Esc cancel".into(),
    })];
    if let Some(menu) = &prompt.completion {
        let first = menu.selected.saturating_sub(slots.saturating_sub(1));
        lines.extend(
            menu.items
                .iter()
                .enumerate()
                .skip(first)
                .take(slots)
                .map(|(index, item)| {
                    let text = if index == menu.selected { "›" } else { " " };
                    Line::raw(format!(
                        "{text} {}  ·  {}",
                        display_text(&item.value),
                        item.detail
                    ))
                }),
        );
    }
    let height = area
        .height
        .min(u16::try_from(lines.len() + 3).unwrap_or(u16::MAX));
    let rect = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, rect);
    popup(frame, app, "Command", rect, Vec::new());
    let inner = rect.inner(ratatui::layout::Margin {
        horizontal: 1,
        vertical: 1,
    });
    if inner.is_empty() {
        return;
    }
    let [input, hints] =
        Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(inner);
    let position =
        u16::try_from(Line::raw(&prompt.text[..prompt.cursor()]).width() + 1).unwrap_or(u16::MAX);
    let offset = position.saturating_sub(input.width.saturating_sub(1));
    frame.render_widget(
        Paragraph::new(format!(":{}", prompt.text)).scroll((0, offset)),
        input,
    );
    frame.set_cursor_position((input.x + position - offset, input.y));
    frame.render_widget(Paragraph::new(lines), hints);
}

fn draw_chord(frame: &mut Frame<'_>, app: &App, body: Rect, hits: &mut HitMap) {
    let hints = app.chord_hints();
    if hints.is_empty() || body.height < 3 || body.width < 5 {
        return;
    }
    let lines: Vec<_> = hints
        .iter()
        .map(|(key, text, _)| Line::raw(format!("{key}  {text}")))
        .collect();
    let width = lines.iter().map(Line::width).max().unwrap_or(0) + 2;
    let width = body
        .width
        .min(u16::try_from(width).unwrap_or(u16::MAX))
        .max(5);
    let height = body
        .height
        .min(u16::try_from(lines.len() + 2).unwrap_or(u16::MAX));
    let rect = Rect::new(body.right() - width, body.bottom() - height, width, height);
    hits.insert(rect, Hit::Occluded);
    for (index, (_, _, action)) in hints.into_iter().take(usize::from(height - 2)).enumerate() {
        if let Some(action) = action {
            hits.insert(
                Rect::new(rect.x + 1, rect.y + 1 + index as u16, width - 2, 1),
                Hit::Action(action),
            );
        }
    }
    frame.render_widget(Clear, rect);
    popup(
        frame,
        app,
        app.chord_label().unwrap_or_default(),
        rect,
        lines,
    );
}

fn popup(frame: &mut Frame<'_>, app: &App, title: &str, rect: Rect, lines: Vec<Line<'_>>) {
    frame.render_widget(
        Paragraph::new(lines)
            .style(
                Style::new().fg(app
                    .settings
                    .theme
                    .color(ThemeRole::Text)
                    .resolve(app.truecolor)),
            )
            .block(
                Block::default()
                    .border_set(app.settings.theme.border_style.symbols())
                    .title(title)
                    .borders(Borders::ALL)
                    .border_style(
                        Style::new().fg(app
                            .settings
                            .theme
                            .color(ThemeRole::FloatBorder)
                            .resolve(app.truecolor)),
                    )
                    .title_style(
                        Style::new().fg(app
                            .settings
                            .theme
                            .color(ThemeRole::FloatTitle)
                            .resolve(app.truecolor)),
                    ),
            ),
        rect,
    );
}

/// Abbreviate paths from the left so the filename and useful suffix survive.
pub(super) fn suffix(text: &str, width: u16) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    use unicode_width::UnicodeWidthStr;
    let width = usize::from(width);
    if text.width() <= width {
        return text.to_owned();
    }
    if width == 0 {
        return String::new();
    }
    let mut used = 1;
    let mut start = text.len();
    for (byte, cluster) in text.grapheme_indices(true).rev() {
        if used + cluster.width() > width {
            break;
        }
        used += cluster.width();
        start = byte;
    }
    format!("…{}", &text[start..])
}
