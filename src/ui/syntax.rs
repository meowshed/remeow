// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use crate::config::{ThemeRole, theme::relative_luminance};
use ratatui::{
    style::{Color, Modifier, Style},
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
        && !app.settings.theme.ascii_glyphs
        && let Some(markdown) = syntax.and_then(|tree| tree.markdown.as_ref())
        && let Some(pretty) = markdown.render(slice, offset)
    {
        let heading = markdown
            .headings
            .iter()
            .any(|heading| heading.bytes.start < offset + end && offset < heading.bytes.end);
        let style = if heading {
            style
                .fg(app
                    .settings
                    .theme
                    .color(ThemeRole::Accent)
                    .resolve(app.truecolor))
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

pub(super) struct SourceViewport<'a> {
    pub width: u16,
    pub left: usize,
    pub start_byte: Option<usize>,
    pub caret: Option<usize>,
    pub key: crate::app::caret::LineKey,
    pub identity: Option<blake3::Hash>,
    pub intraline: &'a [std::ops::Range<usize>],
    /// The look of the changed words.
    pub changed: Style,
}

/// Render a horizontally scrolled source line. The selected source cell
/// keeps its exact byte coordinate in both raw and formatted projections.
pub(super) fn caret_spans(
    app: &App,
    text: &str,
    offset: usize,
    syntax: Option<&Syntax>,
    style: Style,
    viewport: SourceViewport<'_>,
) -> Vec<Span<'static>> {
    let SourceViewport {
        width,
        left,
        start_byte,
        caret,
        key,
        identity,
        intraline,
        changed,
    } = viewport;
    use crate::app::caret::{cell_column, cell_width, line_text};
    use unicode_segmentation::UnicodeSegmentation;

    let text = line_text(text);
    let markdown = (!app.markdown_raw && !app.settings.theme.ascii_glyphs)
        .then(|| syntax.and_then(|tree| tree.markdown.as_ref()))
        .flatten();
    let style = if markdown.is_some_and(|metadata| {
        metadata
            .headings
            .iter()
            .any(|heading| heading.bytes.start < offset + text.len() && offset < heading.bytes.end)
    }) {
        style
            .fg(app
                .settings
                .theme
                .color(ThemeRole::Accent)
                .resolve(app.truecolor))
            .add_modifier(Modifier::BOLD)
    } else {
        style
    };
    let paint = app.visual_paint(&key, text);
    let search_matches = app.source_search_matches(key.pane, text);
    let semantic = if key.side == crate::review::Side::Current {
        let tokens = app.semantic_tokens(&key.path, identity);
        let first = tokens.partition_point(|token| token.bytes.end <= offset);
        let last = tokens.partition_point(|token| token.bytes.start < offset + text.len());
        &tokens[first..last.max(first)]
    } else {
        &[]
    };
    let occurrences = app.occurrence_ranges(&key, identity, offset, text.len());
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
        && search_matches.is_empty()
        && semantic.is_empty()
        && occurrences.is_empty()
        && intraline.is_empty()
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
    let mut semantic_index = 0;
    let mut search_index = 0;
    let mut current = if app.settings.reading.wrap { left } else { 0 };
    let mut painted = begin;
    let mut result = Vec::new();
    let muted = style.fg(app
        .settings
        .theme
        .color(ThemeRole::Muted)
        .resolve(app.truecolor));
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
        while semantic
            .get(semantic_index)
            .is_some_and(|token| token.bytes.end <= offset + byte)
        {
            semantic_index += 1;
        }
        if let Some(token) = semantic
            .get(semantic_index)
            .filter(|token| token.bytes.start <= offset + byte)
        {
            cell_style = role_style(
                app,
                style,
                if token.readonly && token.role == Role::Variable {
                    Role::Constant
                } else {
                    token.role
                },
            );
            if token.declaration {
                cell_style = cell_style.add_modifier(Modifier::BOLD);
            }
            if token.deprecated {
                cell_style = cell_style.add_modifier(Modifier::CROSSED_OUT);
            }
        }
        if let Some(occurrence) = occurrences.iter().find(|item| {
            item.bytes.start < offset + byte + cluster.len() && offset + byte < item.bytes.end
        }) {
            cell_style = cell_style.add_modifier(Modifier::UNDERLINED);
            if occurrence.kind == 3 {
                cell_style = cell_style.add_modifier(Modifier::BOLD);
            }
            if occurrence.kind == 1 {
                cell_style = cell_style.add_modifier(Modifier::ITALIC);
            }
        }
        while search_matches
            .get(search_index)
            .is_some_and(|range| range.end <= byte)
        {
            search_index += 1;
        }
        if search_matches
            .get(search_index)
            .is_some_and(|range| range.start < byte + cluster.len() && byte < range.end)
        {
            cell_style = cell_style
                .fg(app
                    .settings
                    .theme
                    .color(ThemeRole::Warning)
                    .resolve(app.truecolor))
                .add_modifier(Modifier::UNDERLINED | Modifier::BOLD);
        }
        if intraline
            .iter()
            .any(|range| range.start < byte + cluster.len() && byte < range.end)
        {
            cell_style = cell_style.patch(changed);
        }
        if paint.backdrop {
            if app.settings.theme.preset == crate::config::ThemePreset::Adaptive
                && app.colors_enabled
            {
                cell_style = cell_style.add_modifier(Modifier::DIM);
            } else if app.colors_enabled {
                cell_style = cell_style.fg(app
                    .settings
                    .theme
                    .color(ThemeRole::Muted)
                    .resolve(app.truecolor));
            }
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
                    .fg(app
                        .settings
                        .theme
                        .color(ThemeRole::DiffAdded)
                        .resolve(app.truecolor))
                    .add_modifier(Modifier::BOLD);
                if *label != ' ' && column == range.start {
                    symbol = label.to_string();
                    symbol.push_str(&" ".repeat(size.saturating_sub(1)));
                    cell_style = highlight_cell(app, cell_style, true);
                }
                break;
            }
        }
        if caret_cell == Some(column) {
            cell_style = highlight_cell(app, cell_style, false).add_modifier(super::popup::CARET);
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
            highlight_cell(app, style, false).add_modifier(super::popup::CARET),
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

/// Choose a legible caret or jump label over the resolved background. An
/// explicit configured foreground wins; reset requests an automatic contrast.
fn highlight_cell(app: &App, style: Style, flash: bool) -> Style {
    let style = style
        .remove_modifier(Modifier::DIM | Modifier::REVERSED)
        .add_modifier(Modifier::BOLD);
    if !app.colors_enabled {
        return style.add_modifier(Modifier::REVERSED);
    }
    let theme = &app.settings.theme;
    let look = theme.look(if flash {
        ThemeRole::JumpLabel
    } else {
        ThemeRole::Caret
    });
    let mut background = look
        .background
        .map_or(Color::Reset, |color| color.resolve(app.truecolor));
    if background == Color::Reset {
        return style.add_modifier(Modifier::REVERSED);
    }
    if !app.indexed_colors {
        background = super::ansi16(background);
    }
    let mut foreground = look
        .foreground
        .map_or(Color::Reset, |color| color.resolve(app.truecolor));
    if foreground == Color::Reset {
        foreground = contrast_text(background);
    }
    style.fg(foreground).bg(background)
}

fn contrast_text(background: Color) -> Color {
    let rgb = match background {
        Color::Rgb(r, g, b) => [r, g, b],
        Color::Indexed(index @ 16..=231) => {
            let index = index - 16;
            let level = |n: u8| if n == 0 { 0 } else { 55 + 40 * n };
            [level(index / 36), level(index / 6 % 6), level(index % 6)]
        }
        Color::Indexed(index @ 232..=255) => [8 + 10 * (index - 232); 3],
        Color::Black
        | Color::Blue
        | Color::Red
        | Color::Magenta
        | Color::Green
        | Color::Cyan
        | Color::LightBlue
        | Color::Indexed(0 | 1 | 2 | 4 | 5 | 6 | 12) => return Color::White,
        _ => return Color::Black,
    };
    if relative_luminance(rgb) > 0.179 {
        Color::Black
    } else {
        Color::White
    }
}

fn role_style(app: &App, style: Style, role: Role) -> Style {
    let theme = &app.settings.theme;
    let color = theme
        .look(match role {
            Role::Keyword => ThemeRole::SyntaxKeyword,
            Role::String => ThemeRole::SyntaxString,
            Role::Comment => ThemeRole::SyntaxComment,
            Role::Constant => ThemeRole::SyntaxConstant,
            Role::Type => ThemeRole::SyntaxType,
            Role::Function => ThemeRole::SyntaxFunction,
            Role::Heading => ThemeRole::SyntaxHeading,
            Role::Variable => ThemeRole::SyntaxVariable,
            Role::Parameter => ThemeRole::SyntaxParameter,
            Role::Property => ThemeRole::SyntaxProperty,
            Role::Namespace => ThemeRole::SyntaxNamespace,
            Role::Operator => ThemeRole::SyntaxOperator,
            Role::Macro => ThemeRole::SyntaxMacro,
        })
        .foreground;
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

/// Add the highlight of the cursor line to a row.
pub(super) fn cursor_line(app: &App, row: Style) -> Style {
    if app.settings.reading.cursor_line && app.colors_enabled {
        app.settings.theme.cursor_line(row, app.truecolor)
    } else {
        row
    }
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
    fn shipped_rgb_roles_and_automatic_caret_colors_have_readable_contrast() {
        use crate::config::{Theme, ThemePreset};
        let luminance = |color| match color {
            Color::Rgb(r, g, b) => relative_luminance([r, g, b]),
            Color::Black => 0.0,
            Color::White => 1.0,
            _ => panic!("expected a known RGB role"),
        };
        let contrast = |a, b| {
            let a = luminance(a);
            let b = luminance(b);
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        let check = |name: &str, theme: &Theme| {
            let color = |role| theme.color(role).color;
            for role in ThemeRole::ALL {
                let look = theme.look(*role);
                if let Some(foreground) = look.foreground
                    && look.background.is_none()
                {
                    assert!(
                        contrast(foreground.color, color(ThemeRole::Background)) >= 4.5,
                        "{name} {role:?}"
                    );
                }
            }
            for role in [
                ThemeRole::CursorLine,
                ThemeRole::Selection,
                ThemeRole::Visual,
                ThemeRole::FloatBackground,
                ThemeRole::BarBackground,
                ThemeRole::DiffAddedLine,
                ThemeRole::DiffRemovedLine,
                ThemeRole::DiffAddedWord,
                ThemeRole::DiffRemovedWord,
            ] {
                assert!(
                    contrast(color(ThemeRole::Text), color(role)) >= 4.5,
                    "{name} text on {role:?}"
                );
            }
            for role in [
                ThemeRole::Caret,
                ThemeRole::JumpLabel,
                ThemeRole::Match,
                ThemeRole::MatchCurrent,
            ] {
                let background = color(role);
                assert!(
                    contrast(contrast_text(background), background) >= 4.5,
                    "{name} {role:?}"
                );
            }
        };
        for preset in [
            ThemePreset::Dark,
            ThemePreset::Light,
            ThemePreset::HighContrast,
            ThemePreset::HighContrastLight,
        ] {
            let mut theme = Theme::default();
            theme.apply_preset(preset);
            check(&format!("{preset:?}"), &theme);
        }
        let dir = tempfile::tempdir().unwrap();
        let source =
            crate::config::Sources::new(crate::config::Options::default(), dir.path()).unwrap();
        let mut settings = source
            .load(dir.path(), &tokio_util::sync::CancellationToken::new())
            .unwrap();
        let ids = settings.themes.keys().cloned().collect::<Vec<_>>();
        assert_eq!(ids.len(), 59);
        for id in ids {
            settings.select_theme(&id).unwrap();
            check(&id, &settings.theme);
            if id.ends_with("colorblind") {
                // Blue and orange stay different without red or green vision.
                let warmth = |role| match settings.theme.color(role).color {
                    Color::Rgb(red, _, blue) => i16::from(red) - i16::from(blue),
                    color => panic!("expected RGB, found {color:?}"),
                };
                assert!(warmth(ThemeRole::DiffAdded) < -80, "{id}");
                assert!(warmth(ThemeRole::DiffRemoved) > 80, "{id}");
            }
        }
        for background in [Color::Rgb(0, 0, 0), Color::Rgb(250, 250, 250)] {
            assert!(contrast(contrast_text(background), background) >= 4.5);
        }
        assert_eq!(contrast_text(Color::Indexed(16)), Color::White);
        assert_eq!(contrast_text(Color::Indexed(231)), Color::Black);
        assert_eq!(contrast_text(Color::Indexed(232)), Color::White);
    }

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
                        identity: None,
                        intraline: &[],
                        changed: Style::new(),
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
