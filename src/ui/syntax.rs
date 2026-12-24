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
            let color = match highlight.role {
                Role::Keyword | Role::Type | Role::Heading => {
                    Some(app.settings.theme.active_border)
                }
                Role::String => Some(app.settings.theme.diff_added),
                Role::Comment => Some(app.settings.theme.muted),
                Role::Constant => Some(app.settings.theme.diff_removed),
                Role::Function => None,
            };
            let mut styled = color.map_or(style, |color| style.fg(color.resolve(app.truecolor)));
            if matches!(
                highlight.role,
                Role::Keyword | Role::Function | Role::Heading
            ) {
                styled = styled.add_modifier(Modifier::BOLD);
            }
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
    pub caret: Option<usize>,
    pub key: crate::app::caret::LineKey,
}

/// Render a horizontally scrolled source line. The selected source cell
/// keeps its exact byte coordinate even when Markdown is rendered elsewhere.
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
        caret,
        key,
    } = viewport;
    use crate::app::caret::{cell_column, cell_width, line_text};
    use unicode_segmentation::UnicodeSegmentation;

    let text = line_text(text);
    let paint = app.visual_paint(&key, text);
    if left == 0 && caret.is_none() && paint.selection.is_none() && !paint.backdrop {
        return source_spans(app, text, offset, syntax, style, width);
    }
    let mut column = 0;
    let mut start = 0;
    for (byte, cluster) in text.grapheme_indices(true) {
        if column >= left {
            start = byte;
            break;
        }
        column += cell_width(cluster);
        start = byte + cluster.len();
    }
    let spans = highlighted_spans(
        app,
        &text[start..],
        offset + start,
        syntax,
        style,
        width,
        false,
    );
    let caret_cell = caret.map(|byte| cell_column(text, byte));
    let mut current = column;
    let mut result: Vec<Span<'static>> = Vec::new();
    for span in spans {
        for grapheme in span.styled_graphemes(Style::new()) {
            let size = Span::raw(grapheme.symbol).width().max(1);
            let mut symbol = grapheme.symbol.to_owned();
            let mut style = span.style;
            if paint.backdrop {
                style = style.add_modifier(Modifier::DIM);
            }
            if paint
                .selection
                .as_ref()
                .is_some_and(|range| current < range.end && current + size > range.start)
            {
                style = style.add_modifier(Modifier::REVERSED);
            }
            for (range, label) in &paint.matches {
                if range.contains(&current) {
                    style = style
                        .remove_modifier(Modifier::DIM)
                        .fg(app.settings.theme.diff_added.resolve(app.truecolor))
                        .add_modifier(Modifier::BOLD);
                    if *label != ' ' && current == range.start {
                        symbol = label.to_string();
                        symbol.push_str(&" ".repeat(size.saturating_sub(1)));
                        style = style
                            .bg(app.settings.theme.active_border.resolve(app.truecolor))
                            .fg(ratatui::style::Color::Black);
                    }
                    break;
                }
            }
            if caret_cell == Some(current) {
                style = style
                    .remove_modifier(Modifier::DIM | Modifier::REVERSED)
                    .fg(ratatui::style::Color::Black)
                    .bg(app.settings.theme.active_border.resolve(app.truecolor))
                    .add_modifier(Modifier::BOLD);
            }
            if let Some(last) = result.last_mut().filter(|last| last.style == style) {
                last.content.to_mut().push_str(&symbol);
            } else {
                result.push(Span::styled(symbol, style));
            }
            current += size;
        }
    }
    if caret_cell == Some(current) {
        result.push(Span::styled(
            " ",
            style.bg(app.settings.theme.active_border.resolve(app.truecolor)),
        ));
    }
    result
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
