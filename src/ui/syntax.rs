// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use ratatui::{
    style::{Modifier, Style},
    text::Span,
};

use crate::{
    app::App,
    syntax::{Role, Syntax},
};

pub(super) fn source_spans(
    app: &App,
    text: &str,
    offset: usize,
    syntax: Option<&Syntax>,
    style: Style,
    width: u16,
) -> Vec<Span<'static>> {
    highlighted_spans(app, text, offset, syntax, style, width, true)
}

fn highlighted_spans(
    app: &App,
    text: &str,
    offset: usize,
    syntax: Option<&Syntax>,
    style: Style,
    width: u16,
    markdown_rendered: bool,
) -> Vec<Span<'static>> {
    let end = text
        .char_indices()
        .nth(usize::from(width) * 2)
        .map_or(text.len(), |(offset, _)| offset);
    let slice = &text[..end];
    if markdown_rendered
        && !app.markdown_raw
        && let Some(markdown) = syntax.and_then(|tree| tree.markdown.as_ref())
        && let Some(pretty) = markdown.render(slice, offset)
    {
        let heading = markdown
            .headings
            .iter()
            .any(|heading| heading.bytes.start < offset + end && offset < heading.bytes.end);
        let style = if heading {
            style
                .fg(app.settings.theme.active_border.resolve(app.truecolor))
                .add_modifier(Modifier::BOLD)
        } else {
            style
        };
        let mut spans = vec![escaped(&pretty, style, width)];
        if end < text.len() {
            spans.push(Span::styled("…", style));
        }
        return spans;
    }
    let highlights = syntax.map_or(&[][..], |tree| tree.highlights(offset..offset + end));
    let mut spans = Vec::new();
    let mut start = 0;
    for highlight in highlights {
        let left = highlight.bytes.start.saturating_sub(offset).min(end);
        let right = highlight.bytes.end.saturating_sub(offset).min(end);
        if left > start {
            spans.push(escaped(&slice[start..left], style, width));
        }
        if left < right {
            let styled = role_style(app, style, highlight.role);
            spans.push(escaped(&slice[left..right], styled, width));
        }
        start = right;
    }
    if start < end {
        spans.push(escaped(&slice[start..], style, width));
    }
    if end < text.len() {
        spans.push(Span::styled("…", style));
    }
    spans
}

pub(super) struct SourceViewport {
    pub width: u16,
    pub left: usize,
    pub start_byte: Option<usize>,
    pub caret: Option<usize>,
    pub key: crate::app::caret::LineKey,
}

/// Render a horizontally scrolled source line. The selected source cell
/// keeps its exact byte coordinate in both raw and formatted projections.
pub(super) fn caret_spans(
    app: &App,
    text: &str,
    offset: usize,
    syntax: Option<&Syntax>,
    style: Style,
    viewport: SourceViewport,
) -> Vec<Span<'static>> {
    let SourceViewport {
        width,
        left,
        start_byte,
        caret,
        key,
    } = viewport;
    use crate::app::caret::{cell_column, cell_width, line_text};
    use unicode_segmentation::UnicodeSegmentation;

    let text = line_text(text);
    let markdown = (!app.markdown_raw)
        .then(|| syntax.and_then(|tree| tree.markdown.as_ref()))
        .flatten();
    let style = if markdown.is_some_and(|metadata| {
        metadata
            .headings
            .iter()
            .any(|heading| heading.bytes.start < offset + text.len() && offset < heading.bytes.end)
    }) {
        style
            .fg(app.settings.theme.active_border.resolve(app.truecolor))
            .add_modifier(Modifier::BOLD)
    } else {
        style
    };
    let paint = app.visual_paint(&key, text);
    let width = usize::from(width);
    let limit = left.saturating_add(width);
    let fits = start_byte.is_some()
        || text
            .graphemes(true)
            .try_fold(0usize, |column, cluster| {
                let next = column + cell_width(cluster);
                (next <= limit).then_some(next)
            })
            .is_some();
    if markdown.is_none()
        && left == 0
        && fits
        && caret.is_none()
        && paint.selection.is_none()
        && !paint.backdrop
        && !app.settings.reading.wrap
    {
        return source_spans(app, text, offset, syntax, style, width as u16);
    }
    if width == 0 {
        return Vec::new();
    }
    let leading = !app.settings.reading.wrap && left > 0;
    let trailing = !app.settings.reading.wrap && !fits;
    let begin = left + usize::from(leading);
    let end = left + width.saturating_sub(usize::from(trailing));
    let caret_cell = caret.map(|byte| cell_column(text, byte));
    let start_byte = start_byte.unwrap_or_default();
    let highlights = syntax.map_or(&[][..], |tree| {
        tree.highlights(offset + start_byte..offset + text.len())
    });
    let mut highlight_index = 0;
    let mut current = if app.settings.reading.wrap { left } else { 0 };
    let mut painted = begin;
    let mut result = Vec::new();
    let muted = style.fg(app.settings.theme.muted.resolve(app.truecolor));
    if leading {
        result.push(Span::styled("‹", muted));
    }
    for (relative, cluster) in text[start_byte..].grapheme_indices(true) {
        let byte = start_byte + relative;
        let size = cell_width(cluster);
        let column = current;
        current += size;
        if current <= begin {
            continue;
        }
        if column >= end {
            break;
        }
        if column < begin {
            continue;
        }
        if column + size > end {
            if painted == begin && app.settings.reading.wrap {
                result.push(Span::styled("…", muted));
                painted += 1;
            }
            break;
        }
        if column > painted {
            result.push(Span::styled(" ".repeat(column - painted), style));
        }
        while highlights
            .get(highlight_index)
            .is_some_and(|highlight| highlight.bytes.end <= offset + byte)
        {
            highlight_index += 1;
        }
        let mut cell_style = highlights
            .get(highlight_index)
            .filter(|highlight| highlight.bytes.start <= offset + byte)
            .map_or(style, |highlight| role_style(app, style, highlight.role));
        if paint.backdrop {
            cell_style = cell_style.add_modifier(Modifier::DIM);
        }
        if paint
            .selection
            .as_ref()
            .is_some_and(|range| column < range.end && current > range.start)
        {
            cell_style = cell_style.add_modifier(Modifier::REVERSED);
        }
        let mut symbol = String::new();
        if let Some(glyph) =
            markdown.and_then(|metadata| metadata.display_cell(offset + byte, cluster))
        {
            symbol.push(glyph);
        } else {
            super::review::append_source(&mut symbol, cluster, size.max(1) as u16);
        }
        if symbol.is_empty() {
            symbol.push(' ');
        }
        for (range, label) in &paint.matches {
            if range.contains(&column) {
                cell_style = cell_style
                    .remove_modifier(Modifier::DIM)
                    .fg(app.settings.theme.diff_added.resolve(app.truecolor))
                    .add_modifier(Modifier::BOLD);
                if *label != ' ' && column == range.start {
                    symbol = label.to_string();
                    symbol.push_str(&" ".repeat(size.saturating_sub(1)));
                    cell_style = cell_style
                        .bg(app.settings.theme.active_border.resolve(app.truecolor))
                        .fg(ratatui::style::Color::Black);
                }
                break;
            }
        }
        if caret_cell == Some(column) {
            cell_style = cell_style
                .remove_modifier(Modifier::DIM | Modifier::REVERSED)
                .fg(ratatui::style::Color::Black)
                .bg(app.settings.theme.active_border.resolve(app.truecolor))
                .add_modifier(Modifier::BOLD);
        }
        if let Some(last) = result.last_mut().filter(|last| last.style == cell_style) {
            last.content.to_mut().push_str(&symbol);
        } else {
            result.push(Span::styled(symbol, cell_style));
        }
        painted = current;
    }
    if text.is_empty() && caret_cell == Some(0) {
        result.push(Span::styled(
            " ",
            style.bg(app.settings.theme.active_border.resolve(app.truecolor)),
        ));
    }
    if trailing {
        if painted < end {
            result.push(Span::styled(" ".repeat(end - painted), style));
        }
        result.push(Span::styled("›", muted));
    }
    result
}

fn role_style(app: &App, style: Style, role: Role) -> Style {
    let color = match role {
        Role::Keyword | Role::Type | Role::Heading => Some(app.settings.theme.active_border),
        Role::String => Some(app.settings.theme.diff_added),
        Role::Comment => Some(app.settings.theme.muted),
        Role::Constant => Some(app.settings.theme.diff_removed),
        Role::Function => None,
    };
    let style = color.map_or(style, |color| style.fg(color.resolve(app.truecolor)));
    if matches!(role, Role::Keyword | Role::Function | Role::Heading) {
        style.add_modifier(Modifier::BOLD)
    } else {
        style
    }
}

fn escaped(text: &str, style: Style, width: u16) -> Span<'static> {
    let mut escaped = String::new();
    super::review::append_source(&mut escaped, text, width);
    Span::styled(escaped, style)
}

pub(super) fn fit(spans: Vec<Span<'static>>, width: u16, padding: Style) -> Vec<Span<'static>> {
    let mut remaining = usize::from(width);
    let mut fitted = Vec::new();
    for span in spans {
        let mut text = String::new();
        let mut full = false;
        for grapheme in span.styled_graphemes(Style::new()) {
            let size = Span::raw(grapheme.symbol).width();
            let Some(next) = remaining.checked_sub(size) else {
                full = true;
                break;
            };
            text.push_str(grapheme.symbol);
            remaining = next;
        }
        fitted.push(Span::styled(text, span.style));
        if full {
            break;
        }
    }
    if remaining != 0 {
        fitted.push(Span::styled(" ".repeat(remaining), padding));
    }
    fitted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{
            Pane,
            caret::{LineKey, cell_width},
        },
        review::Side,
    };
    use unicode_segmentation::UnicodeSegmentation;

    #[test]
    fn formatted_markdown_cells_remain_stable_with_caret_wrap_and_raw_toggle() {
        let source = "## Heading 界\n\n- [x] 界 [first](a.rs) [second](b.rs)\n\n| A | B |\n|---|---|\n| x | y |\n\n````md\nhello\n````\n";
        let syntax = Syntax::analyse(
            std::path::Path::new("spec.md"),
            source,
            &tokio_util::sync::CancellationToken::new(),
        )
        .unwrap();
        let mut app = App::new("/demo", 100, 25);
        let mut offset = 0;
        for (index, line) in source.split_inclusive('\n').enumerate() {
            let raw = line.trim_end_matches('\n');
            let render = |app: &App, caret, width, left, start_byte| {
                caret_spans(
                    app,
                    raw,
                    offset,
                    Some(&syntax),
                    Style::default(),
                    SourceViewport {
                        width,
                        left,
                        start_byte,
                        caret,
                        key: LineKey {
                            pane: Pane::Main,
                            path: "spec.md".into(),
                            side: Side::Current,
                            line: index,
                        },
                    },
                )
                .into_iter()
                .map(|span| span.content.into_owned())
                .collect::<String>()
            };
            let formatted = render(&app, None, 100, 0, None);
            for (byte, _) in raw.grapheme_indices(true) {
                assert_eq!(render(&app, Some(byte), 100, 0, None), formatted);
            }
            assert_eq!(
                formatted.graphemes(true).map(cell_width).sum::<usize>(),
                raw.graphemes(true).map(cell_width).sum::<usize>()
            );
            app.markdown_raw = true;
            assert_eq!(render(&app, Some(0), 100, 0, None).trim_end(), raw);
            app.markdown_raw = false;
            app.settings.reading.wrap = true;
            if raw.is_empty() {
                assert_eq!(render(&app, Some(0), 45, 0, Some(0)), " ");
            } else {
                assert_eq!(
                    render(&app, Some(0), 45, 0, Some(0)),
                    render(&app, None, 45, 0, Some(0))
                );
            }
            app.settings.reading.wrap = false;
            offset += line.len();
        }
    }
}
