// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

mod agent;
mod artifacts;
mod auxiliary;
mod bar;
mod comment;
mod compare;
mod composer;
mod conversations;
mod dashboard;
mod details;
mod explore;
mod findings;
mod finish;
mod help;
mod hierarchy;
mod icons;
mod menu;
mod needs;
pub(crate) mod popup;
mod review;
mod search;
mod send;
mod sent;
mod setup;
mod syntax;
pub mod terminal;
mod tracker;
pub(crate) mod window;
mod worktrees;

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Position, Rect},
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, Paragraph, Wrap},
};

use crate::app::{App, Hit, HitMap, Modal, Pane, Prompt, explore::MajorMode, handoff::Dialog};
use crate::config::{Command, ThemeRole, invocation::Invocation};
use crate::review::Row;
use crate::vcs::display_text;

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
    draw_panes(frame, app, &layout, &mut hits);
    bar::draw(frame, app, &layout, &mut hits);
    let mut cursor =
        popup::take_caret(frame).or_else(|| popup::current_row(frame, layout.content(app.focus)));
    if let Some(modal) = &app.modal {
        hits = HitMap::default();
        hits.insert(area, Hit::Dismiss);
        let row = if let Modal::DirectiveDraft(draft) = modal {
            comment::draw(frame, app, draft, area, cursor, &mut hits)
        } else {
            draw_modal(frame, app, modal, area, &mut hits)
        };
        cursor = popup::take_caret(frame)
            .or(row)
            .or_else(|| hits.popup_content());
    }
    if let Some(cursor) = cursor {
        frame.set_cursor_position(cursor);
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
pub(crate) fn short_agent_name(observation: &crate::agent::Observation) -> String {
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
            app.live_status.active_activity(
                &view.comparison.workspace,
                binding,
                !app.settings.screen_reader,
            )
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
    if pane == Pane::Main {
        let folder = area.width >= 24
            && app
                .repository
                .as_ref()
                .is_none_or(|view| view.comparison.workspace.is_directory());
        let button = if folder { " [Open folder]" } else { "" };
        let width = content.width - button.len() as u16;
        let (title, about) = if app.explore.mode == MajorMode::Explore {
            explore::title(app, width)
        } else {
            review::title(app, width)
        };
        let about_width = u16::try_from(Line::raw(about.as_str()).width()).unwrap_or(u16::MAX);
        hits.insert(
            Rect::new(content.x + width - about_width, area.y, about_width, 1),
            Hit::Action(Invocation::plain(Command::ReviewInfo)),
        );
        if folder {
            hits.insert(
                Rect::new(content.right() - 13, area.y, 13, 1),
                Hit::Action(Invocation::plain(Command::OpenFolder)),
            );
        }
        block = block
            .title(title)
            .title(Line::raw(format!("{about}{button}")).right_aligned());
    } else {
        block = block.title(icons::Icons::new(app).pane(pane));
        if pane == Pane::Sidebar && content.width >= 20 {
            let about = if app.auxiliary.files.all {
                "all files"
            } else {
                "changed"
            };
            let width = about.len() as u16;
            hits.insert(
                Rect::new(content.right() - width, area.y, width, 1),
                Hit::Action(Invocation::plain(Command::AllFiles)),
            );
            block = block.title(Line::raw(about).right_aligned());
        }
    }
    if pane == Pane::Main && app.explore.mode == MajorMode::Review {
        if app.repository.as_ref().is_some_and(|view| {
            app.review.all_accepted()
                || view.review.files.is_empty()
                    && (!view.comparison.workspace.is_directory() || view.checkpoint.is_some())
        }) {
            for (offset, (action, _)) in app
                .starter_actions()
                .into_iter()
                .take(usize::from(content.height.saturating_sub(1)))
                .enumerate()
            {
                hits.insert(
                    Rect::new(content.x, content.y + 1 + offset as u16, content.width, 1),
                    Hit::Action(action),
                );
            }
        }
        let rows = usize::from(content.height);
        for (offset, visual) in review::visual_rows(app, rows, content.width)
            .into_iter()
            .enumerate()
        {
            let cursor = visual.source.cursor;
            if let Some(number) = app.review.row_number(cursor) {
                let y = content
                    .y
                    .saturating_add(u16::try_from(offset).unwrap_or(u16::MAX));
                let x = content.x;
                let width = content.width;
                if let Some(columns) = app.review.paired_cursors(cursor) {
                    use crate::review::Side;
                    let left = app.left_column(width);
                    hits.insert(Rect::new(x + left, y, 1, 1), Hit::Columns(content));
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

fn draw_modal(
    frame: &mut Frame<'_>,
    app: &App,
    modal: &Modal,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    match modal {
        Modal::Hierarchy => {
            hierarchy::draw(frame, app, area, hits);
            None
        }
        Modal::Dashboard => dashboard::draw(frame, app, area, hits),
        Modal::Picker => search::draw(frame, app, area, hits),
        Modal::Conversation(dialog) => conversations::draw(frame, app, dialog, area, hits),
        Modal::Menu(dialog) => menu::draw(frame, app, dialog, area, hits),
        Modal::Help(dialog) => help::draw(frame, app, dialog, area, hits),
        Modal::Prompt(prompt) => draw_prompt(frame, app, prompt, area, hits),
        Modal::CompareAgainst { selected } => compare::draw(frame, app, *selected, area, hits),
        Modal::ReviewInfo { offset, open } => {
            compare::draw_info(frame, app, *offset, *open, area, hits);
            None
        }
        Modal::Historical(dialog) => compare::draw_history(frame, app, dialog, area, hits),
        Modal::Round(dialog) => {
            finish::draw_round(frame, app, dialog, area, hits);
            None
        }
        Modal::CheckpointName(name) => {
            finish::draw_checkpoint(frame, app, name, area, hits);
            None
        }
        Modal::Reject(dialog) => {
            finish::draw_reject(frame, app, dialog, area, hits);
            None
        }
        Modal::AcceptSection { .. } => {
            finish::draw_section(frame, app, modal, area, hits);
            None
        }
        Modal::Basket { selected, rows } => {
            findings::draw_pinned(frame, app, (*selected, rows), area, hits)
        }
        Modal::Risk(panel) => findings::draw_findings(frame, app, panel, area, hits),
        Modal::Protections { selected } => {
            findings::draw_protections(frame, app, *selected, area, hits)
        }
        Modal::ProtectionEvidence { selected, offset } => {
            findings::draw_protection(frame, app, *selected, *offset, area, hits);
            None
        }
        Modal::Tracker(dialog) => tracker::draw(frame, app, dialog, area, hits),
        Modal::WorktreeTask(dialog) => tracker::draw_worktree(frame, app, dialog, area, hits),
        Modal::Activity(dialog) => details::draw_messages(frame, app, dialog, area, hits),
        Modal::Checks => details::draw_checks(frame, app, area, hits),
        Modal::References => details::draw_links(frame, app, area, hits),
        Modal::Artifacts(dialog) => artifacts::draw(frame, app, dialog, area, hits),
        Modal::SourceSearch(dialog) => {
            details::draw_find(frame, app, dialog, area, hits);
            None
        }
        Modal::DiscardDraft(_) => {
            details::draw_discard(frame, app, area, hits);
            None
        }
        Modal::Worktrees(picker) => worktrees::draw(frame, app, picker, area, hits),
        Modal::Needs { selected } => needs::draw(frame, app, *selected, area, hits),
        Modal::Launch(dialog) => agent::draw(frame, app, dialog, area, hits),
        Modal::AgentStatus { selected } => agent::draw_status(frame, app, *selected, area, hits),
        Modal::AgentPreview(preview) => {
            agent::draw_confirm(frame, app, preview, area, hits);
            None
        }
        Modal::Handoff(Dialog::Draft(form)) => send::draw(frame, app, form, area, hits),
        Modal::Handoff(Dialog::Preview { plan, offset, .. }) => {
            send::draw_exact(frame, app, plan, *offset, area, hits);
            None
        }
        Modal::Handoff(Dialog::Queue {
            entries,
            selected,
            open,
        }) => sent::draw(frame, app, entries, *selected, *open, area, hits),
        Modal::Handoff(Dialog::NoAgent { selected }) => {
            send::draw_no_agent(frame, app, *selected, area, hits)
        }
        Modal::Handoff(Dialog::Waiting) => {
            let text = ("Send review", "One moment…");
            setup::draw_waiting(frame, app, text, false, area, hits);
            None
        }
        Modal::AgentPending => {
            let text = ("Agent", "Connecting…");
            setup::draw_waiting(frame, app, text, false, area, hits);
            None
        }
        Modal::LanguageLoading => {
            let text = ("Language server", "One moment…");
            setup::draw_waiting(frame, app, text, true, area, hits);
            None
        }
        Modal::DirectiveHistoryLoading(_) => {
            let text = ("Comment history", "One moment…");
            setup::draw_waiting(frame, app, text, true, area, hits);
            None
        }
        Modal::Themes(picker) => setup::draw_themes(frame, app, picker, area, hits),
        Modal::ConfigError { message } => {
            setup::draw_problem(frame, app, message, area, hits);
            None
        }
        Modal::AgentTarget { selected, path } => {
            setup::draw_target(frame, app, selected.as_deref(), path, area, hits);
            None
        }
        Modal::Integrations { offset } => {
            setup::draw_agents(frame, app, *offset, area, hits);
            None
        }
        Modal::LanguagePreview { offset } => {
            setup::draw_server(frame, app, *offset, area, hits);
            None
        }
        Modal::WorkspaceSession(dialog) => setup::draw_layouts(frame, app, dialog, area, hits),
        Modal::Markdown(picker) => details::draw_outline(frame, app, picker, area, hits),
        Modal::LanguageHover { text, offset } => {
            details::draw_symbol(frame, app, text, *offset, area, hits);
            None
        }
        Modal::Directives { selected, matching } => {
            details::draw_comments(frame, app, *selected, matching.as_deref(), area, hits)
        }
        Modal::DirectiveHistory {
            history,
            offset,
            candidate,
        } => {
            details::draw_history(frame, app, history, (*offset, *candidate), area, hits);
            None
        }
        Modal::DirectiveDraft(_) => unreachable!("the comment form is drawn by the caller"),
    }
}

fn draw_prompt(
    frame: &mut Frame<'_>,
    app: &App,
    prompt: &Prompt,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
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
    let rect = popup::place(
        area,
        popup::MEDIUM,
        u16::try_from(lines.len() + 3).unwrap_or(u16::MAX),
    );
    let inner = popup::frame(frame, app, "Command", rect, hits);
    if inner.is_empty() {
        return None;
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
    frame.render_widget(Paragraph::new(lines), hints);
    popup::mark_current_row(frame, app, hints);
    Some(Position::new(input.x + position - offset, input.y))
}

fn draw_chord(frame: &mut Frame<'_>, app: &App, body: Rect, hits: &mut HitMap) {
    let hints = app.chord_hints();
    // The message line names the open key sequence for a screen reader.
    if hints.is_empty() || app.settings.screen_reader || body.height < 3 || body.width < 5 {
        return;
    }
    // One column in the lower right corner, where it covers the least source.
    // A low screen needs more columns.
    let texts: Vec<_> = hints
        .iter()
        .map(|(key, text, _)| format!("{key}  {text}"))
        .collect();
    let label = app.chord_label().unwrap_or_default();
    let widest = texts.iter().map(|text| Line::raw(text).width()).max();
    let inside = usize::from(body.width - 2);
    // The title shares its row with the close button.
    let cell = (widest.unwrap_or(0) + 2)
        .max(Line::raw(label).width() + 4)
        .min(inside);
    let columns = texts
        .len()
        .div_ceil(usize::from(body.height - 2))
        .min(inside / cell)
        .max(1);
    let rows = texts
        .len()
        .div_ceil(columns)
        .min(usize::from(body.height - 2));
    let (width, height) = ((columns * cell) as u16 + 2, rows as u16 + 2);
    let rect = Rect::new(body.right() - width, body.bottom() - height, width, height);
    let inner = popup::frame(frame, app, label, rect, hits);
    for (index, ((_, _, action), text)) in hints
        .into_iter()
        .zip(texts)
        .take(rows * columns)
        .enumerate()
    {
        let cell = Rect::new(
            inner.x + (index / rows * cell) as u16,
            inner.y + (index % rows) as u16,
            cell as u16,
            1,
        );
        if let Some(action) = action {
            hits.insert(cell, Hit::Action(action));
        }
        frame.render_widget(Paragraph::new(text), cell);
    }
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
