// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use crate::config::ThemeRole;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use unicode_width::UnicodeWidthStr;

use crate::{
    app::{
        App, Hit, HitMap,
        hierarchy::{Children, Tree},
    },
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    vcs::display_text,
};

pub(super) fn draw(frame: &mut Frame<'_>, app: &App, area: Rect, hits: &mut HitMap) {
    let Some(session) = &app.hierarchy.session else {
        return;
    };
    if area.width < 18 || area.height < 6 {
        return;
    }
    let tree = &session.tree;
    let width = area.width.saturating_sub(2).min(132);
    let height = area.height.saturating_sub(2).min(36);
    let panel = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    let theme = &app.settings.theme;
    let style = Style::new().fg(theme.color(ThemeRole::Text).resolve(app.truecolor));
    let accent = style.fg(theme.color(ThemeRole::Accent).resolve(app.truecolor));
    let muted = style.fg(theme.color(ThemeRole::Muted).resolve(app.truecolor));
    let title = format!(
        "{} hierarchy · {}",
        if tree.direction.calls() {
            "Call"
        } else {
            "Type"
        },
        tree.direction.label()
    );
    let inner = super::popup::frame(frame, app, &title, panel, hits);
    let rows = tree.rows();
    let selected = tree
        .selected
        .and_then(|selected| rows.iter().position(|id| *id == selected));
    let breadcrumb = session
        .history
        .iter()
        .map(Tree::root_label)
        .chain(std::iter::once(tree.root_label()))
        .collect::<Vec<_>>()
        .join(if theme.ascii_glyphs { " > " } else { " › " });
    let position = format!(
        "{} / {} visible · {} loaded · {} marked · {}{}",
        selected.map_or(0, |index| index + 1),
        rows.len(),
        tree.nodes.len(),
        tree.marked.len(),
        tree.sort.label(),
        if tree.partial { " · bounded" } else { "" }
    );
    let header = if tree.filtering {
        let mut lines = super::composer::lines(
            &tree.filter_editor,
            &tree.filter,
            inner.width.saturating_sub(2),
            1,
        );
        if let Some(line) = lines.first_mut() {
            line.spans.insert(0, Span::raw("/ "));
        }
        lines.push(Line::styled(position, muted));
        lines
    } else {
        vec![
            Line::styled(
                if breadcrumb.is_empty() {
                    "Loading hierarchy…".into()
                } else {
                    breadcrumb
                },
                accent,
            ),
            Line::styled(
                if tree.filter.is_empty() {
                    position
                } else {
                    format!("/{}/ · {position}", tree.filter)
                },
                muted,
            ),
        ]
    };
    frame.render_widget(
        Paragraph::new(header).style(style),
        Rect::new(inner.x, inner.y, inner.width, 2.min(inner.height)),
    );
    let footer: Vec<Line<'_>> = if app.settings.keymap.keys == crate::config::KeySet::Classic {
        vec![
            Line::raw("↑/↓ move · ←/→ fold · Backspace back · / filter · s sort · K/J reroot"),
            Line::raw(
                "Enter jump · Ctrl-v context · Space mark · Ctrl-q list · y copy · Esc close",
            ),
        ]
    } else if inner.width >= 85 {
        vec![
            Line::raw(
                "j/k move · h/l fold · Tab toggle · K/J reroot · BS back · / filter · s sort",
            ),
            Line::raw(
                "Enter jump · Ctrl-v context · Space mark · Ctrl-q list · o site · y copy · zO/zC · q close",
            ),
        ]
    } else {
        vec![
            Line::raw("j/k · h/l · Tab · K/J · BS · / · s"),
            Line::raw("Enter jump · ^v split · Space mark · ^q · o · y"),
            Line::raw("zO/zC fold · ^d/^u preview · q close"),
        ]
    };
    let footer_height = (footer.len() as u16).min(inner.height.saturating_sub(3));
    let content = Rect::new(
        inner.x,
        inner.y + 2,
        inner.width,
        inner.height.saturating_sub(2 + footer_height),
    );
    let (tree_area, preview_area) = if content.width >= 94 {
        let tree_width = content.width * 54 / 100;
        let divider = Rect::new(content.x + tree_width, content.y, 1, content.height);
        let line = if theme.ascii_glyphs { "|" } else { "│" };
        frame.render_widget(
            Paragraph::new(vec![Line::styled(line, muted); usize::from(content.height)]),
            divider,
        );
        (
            Rect::new(content.x, content.y, tree_width, content.height),
            Rect::new(
                divider.right(),
                content.y,
                content.width.saturating_sub(tree_width + 1),
                content.height,
            ),
        )
    } else if content.height >= 8 {
        let tree_height = content.height * 58 / 100;
        let divider = Rect::new(content.x, content.y + tree_height, content.width, 1);
        frame.render_widget(
            Paragraph::new(Line::styled(
                if theme.ascii_glyphs {
                    "-".repeat(usize::from(content.width))
                } else {
                    "─".repeat(usize::from(content.width))
                },
                muted,
            )),
            divider,
        );
        (
            Rect::new(content.x, content.y, content.width, tree_height),
            Rect::new(
                content.x,
                divider.bottom(),
                content.width,
                content.height.saturating_sub(tree_height + 1),
            ),
        )
    } else {
        (content, Rect::default())
    };
    let visible = usize::from(tree_area.height);
    let top = selected
        .unwrap_or(0)
        .saturating_sub(visible / 2)
        .min(rows.len().saturating_sub(visible));
    let mut lines = Vec::new();
    for (row, id) in rows.iter().copied().skip(top).take(visible).enumerate() {
        let node = &tree.nodes[id];
        let mark = if tree.marked.contains(&id) {
            if theme.ascii_glyphs { "*" } else { "●" }
        } else {
            " "
        };
        let branch = if node.cycle {
            if theme.ascii_glyphs { "@" } else { "↻" }
        } else {
            match &node.children {
                Children::Loading => {
                    if theme.ascii_glyphs {
                        "~"
                    } else {
                        "…"
                    }
                }
                Children::Failed(_) => "!",
                Children::Loaded(children) if children.is_empty() => {
                    if theme.ascii_glyphs {
                        "."
                    } else {
                        "·"
                    }
                }
                _ if node.expanded => {
                    if theme.ascii_glyphs {
                        "v"
                    } else {
                        "▾"
                    }
                }
                _ => {
                    if theme.ascii_glyphs {
                        ">"
                    } else {
                        "▸"
                    }
                }
            }
        };
        let kind = match node.item.kind {
            5 => "C",
            6 | 12 => "f",
            11 => "I",
            23 => "S",
            _ => {
                if theme.ascii_glyphs {
                    "."
                } else {
                    "·"
                }
            }
        };
        let kind = if theme.nerd_fonts && !theme.ascii_glyphs {
            match node.item.kind {
                5 => "󰌗",
                6 | 12 => "󰊕",
                11 => "󰌆",
                23 => "󰙅",
                _ => kind,
            }
        } else {
            kind
        };
        let indent = "  ".repeat(node.depth.min(8).min(usize::from(tree_area.width / 8)));
        let prefix = format!("{mark}{indent}{branch} {kind} ");
        let count = if node.item.call_count > 0 {
            format!(
                " {}{}",
                if theme.ascii_glyphs { "x" } else { "×" },
                node.item.call_count
            )
        } else {
            String::new()
        };
        let name = format!("{}{count}", node.item.name);
        let location = node
            .item
            .definition
            .as_ref()
            .map_or_else(|| node.item.path_label.clone(), |site| site.label());
        let remaining =
            usize::from(tree_area.width).saturating_sub(prefix.width() + name.width() + 2);
        let label = if location.width() <= remaining {
            location
        } else {
            location.rsplit('/').next().unwrap_or(&location).to_owned()
        };
        let mut spans = vec![
            Span::styled(prefix, accent),
            Span::styled(display_text(&name), style.add_modifier(Modifier::BOLD)),
        ];
        if remaining >= 6 {
            spans.push(Span::styled(format!("  {}", display_text(&label)), muted));
        }
        let line = Line::from(super::syntax::fit(spans, tree_area.width, style));
        lines.push(if tree.selected == Some(id) {
            line.style(style.add_modifier(Modifier::REVERSED))
        } else {
            line
        });
        hits.insert(
            Rect::new(tree_area.x, tree_area.y + row as u16, tree_area.width, 1),
            Hit::Action(Invocation {
                command: Command::HierarchyRow,
                argument: Argument::Number(id),
            }),
        );
    }
    if lines.is_empty() {
        lines.push(Line::raw(tree.notice.as_deref().unwrap_or(
            if tree.nodes.is_empty() {
                "Preparing hierarchy…"
            } else {
                "No matching loaded nodes"
            },
        )));
    }
    frame.render_widget(Paragraph::new(lines).style(style), tree_area);
    if preview_area.width > 0 && preview_area.height > 0 {
        let mut lines = Vec::new();
        if let Some(id) = tree.selected {
            let node = &tree.nodes[id];
            let sites = tree.sites(id);
            let selected_site = tree.site();
            lines.push(Line::styled(
                selected_site.map_or_else(
                    || node.item.path_label.clone(),
                    |site| {
                        format!(
                            "{} · site {}/{} · byte {}",
                            site.label(),
                            tree.site_index + 1,
                            sites.len(),
                            site.byte + 1
                        )
                    },
                ),
                accent,
            ));
            if !node.item.detail.is_empty() {
                lines.push(Line::styled(display_text(&node.item.detail), muted));
            }
            if let Some(Children::Failed(error)) = tree.nodes.get(id).map(|node| &node.children) {
                lines.push(Line::styled(
                    display_text(error),
                    style.fg(theme.color(ThemeRole::Warning).resolve(app.truecolor)),
                ));
            }
            if let Some(notice) = &tree.notice {
                lines.push(Line::styled(display_text(notice), muted));
            }
            match &app.hierarchy.preview {
                Some(Ok(preview)) => {
                    let source = &preview.source;
                    let count = usize::from(preview_area.height).saturating_sub(lines.len());
                    let start = preview
                        .line
                        .saturating_sub(count / 2)
                        .saturating_add_signed(tree.preview_offset)
                        .min(source.len().saturating_sub(count));
                    for index in start..source.len().min(start + count) {
                        let Some(text) = source.line(index) else {
                            continue;
                        };
                        let (syntax, offset) = source.syntax_site(index);
                        let marker = if index == preview.line {
                            if theme.ascii_glyphs { '>' } else { '›' }
                        } else {
                            ' '
                        };
                        let mut spans = vec![Span::styled(
                            format!("{marker}{:>4} ", index + 1),
                            if index == preview.line { accent } else { muted },
                        )];
                        spans.extend(super::syntax::source_spans(
                            app,
                            text.trim_end_matches(['\r', '\n']),
                            offset,
                            syntax.as_deref(),
                            style,
                            preview_area.width.saturating_sub(6),
                        ));
                        lines.push(Line::from(spans));
                    }
                }
                Some(Err(error)) => {
                    lines.push(Line::styled(display_text(&error.to_string()), muted))
                }
                None if selected_site.is_none() => {
                    lines.push(Line::styled("Source unavailable in this workspace", muted))
                }
                None => lines.push(Line::styled("Reading source…", muted)),
            }
        } else if let Some(notice) = &tree.notice {
            lines.push(Line::raw(display_text(notice)));
        }
        frame.render_widget(Paragraph::new(lines).style(style), preview_area);
    }
    frame.render_widget(
        Paragraph::new(footer).style(muted),
        Rect::new(
            inner.x,
            inner.bottom().saturating_sub(footer_height),
            inner.width,
            footer_height,
        ),
    );
}
