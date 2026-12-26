// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use crate::config::ThemeRole;
use std::{fmt::Write as _, ops::Range};

use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span},
};

use crate::{
    app::{App, Pane},
    review::{Cursor, File, Hunk, ReviewLine, Row, Side},
    vcs::{ChangeKind, display_path, display_text},
};

/// The current file and what it is compared with, for the title of the pane.
pub(super) fn title(app: &App, width: u16) -> (String, String) {
    let Some(repository) = &app.repository else {
        return (
            super::suffix(&display_path(&app.workspace), width),
            String::new(),
        );
    };
    let review = &repository.review;
    let comparison = &repository.comparison;
    let base = &comparison.base;
    let label = display_text(&base.label);
    let revision = base.revision.as_ref().map_or_else(
        || "empty tree".into(),
        |revision| display_text(&revision.id.chars().take(12).collect::<String>()),
    );
    // From complete to short. The first that leaves room for the file is used.
    let descriptions: Vec<String> = if let Some(target) = &comparison.target {
        let live = app.key_hint(crate::config::Command::CompareAgainst);
        let short = |count: usize| &target.id[..count.min(target.id.len())];
        vec![
            format!(
                "Historical · {label} ({revision}) → {} · {live} live",
                short(12)
            ),
            format!("Historical · {revision} → {}", short(8)),
            "Historical".into(),
        ]
    } else if let Some(lens) = app.risk_lens() {
        vec![format!("{lens} · {label}"), lens.to_string()]
    } else if let Some(checkpoint) = &repository.checkpoint {
        let age = checkpoint
            .metadata
            .as_ref()
            .map_or_else(String::new, |meta| {
                format!(" · {}s old", meta.age_seconds())
            });
        let id = checkpoint.id;
        vec![
            format!(
                "Checkpoint #{id} · {label}{age} → disk · {} included, {} excluded, {} unavailable",
                checkpoint.coverage.included, checkpoint.coverage.excluded, checkpoint.unavailable,
            ),
            format!("Checkpoint #{id} · {label}{age} → disk"),
            format!("#{id} → disk"),
        ]
    } else if comparison.workspace.is_directory() {
        vec![
            "Directory · Create a checkpoint to review changes".into(),
            "Directory · checkpoint required".into(),
            "Need checkpoint".into(),
        ]
    } else {
        vec![
            format!("Base {label} ({revision}) → current"),
            format!("{revision} → disk"),
        ]
    };
    let file = review.files.get(app.review.cursor().file);
    let path = file.map_or_else(
        || display_path(&app.workspace),
        |file| super::icons::Icons::new(app).path(&file.path),
    );
    let cells = |text: &str| u16::try_from(Line::raw(text).width()).unwrap_or(u16::MAX);
    let room = cells(&path).min(12) + 2;
    let description = descriptions
        .into_iter()
        .find(|text| cells(text).saturating_add(room) <= width)
        .unwrap_or_default();
    let free = if description.is_empty() {
        width
    } else {
        width - cells(&description) - 2
    };
    let scope = file.and_then(|file| {
        let (_, side, range) = app.review.source_range(review)?;
        let number = range.start - 1;
        let line = file.source_line(side, number)?;
        let indentation = line.len() - line.trim_start_matches([' ', '\t']).len();
        let start = file.source_offsets(side, &(number..number + 1))?.start + indentation;
        let syntax = file.syntax(side)?;
        syntax
            .markdown
            .as_ref()
            .and_then(|markdown| markdown.at(start))
            .map(|heading| heading.breadcrumb.as_str())
            .or_else(|| syntax.scope(start, false).map(|scope| scope.label.as_str()))
            .map(|label| format!("{path} :: {}", display_text(label)))
    });
    let title = scope
        .filter(|text| cells(text) <= free)
        .unwrap_or_else(|| super::suffix(&path, free));
    (title, description)
}

/// The first review takes a moment. Until then its files are here.
fn found(app: &App, height: usize) -> Vec<Line<'static>> {
    let Some(found) = &app.found else {
        return Vec::new();
    };
    let count = found.files.len();
    let title = match (count, found.checked) {
        (1, true) => "Reading 1 changed file…".into(),
        (_, true) => format!("Reading {count} changed files…"),
        (1, false) => "1 file was changed last time. Checking…".into(),
        (_, false) => format!("{count} files were changed last time. Checking…"),
    };
    let color = |role: ThemeRole| app.settings.theme.color(role).resolve(app.truecolor);
    let icons = super::icons::Icons::new(app);
    let rows = found.files.iter().map(|(path, kind)| {
        let (mark, role) = match kind {
            ChangeKind::Added => ('+', ThemeRole::DiffAdded),
            ChangeKind::Deleted => ('-', ThemeRole::DiffRemoved),
            _ => ('~', ThemeRole::DiffChanged),
        };
        let style = Style::new().fg(color(role));
        Line::styled(format!("{mark} {}", icons.path(path)), style)
    });
    std::iter::once(Line::from(title))
        .chain(rows)
        .take(height)
        .collect()
}

pub(super) fn lines(app: &App, width: u16, height: usize) -> Vec<Line<'static>> {
    let Some(repository) = &app.repository else {
        return found(app, height);
    };
    let review = &repository.review;
    let mut lines = Vec::new();
    if review.files.is_empty() {
        if !repository.comparison.workspace.is_directory() || repository.checkpoint.is_some() {
            lines.push(Line::from("No changed files"));
            lines.extend(
                app.starter_actions()
                    .into_iter()
                    .take(height.saturating_sub(lines.len()))
                    .map(|(_, label)| Line::raw(label)),
            );
        }
        return lines;
    }
    if app.review.all_accepted() {
        lines.push(Line::from("Everything is accepted."));
        lines.extend(
            app.starter_actions()
                .into_iter()
                .take(height.saturating_sub(lines.len()))
                .map(|(_, label)| Line::raw(label)),
        );
        return lines;
    }
    if app.review.is_empty() && app.review.risk_filter().is_some() {
        lines.push(Line::from(
            "No findings or open comments here · :review_all",
        ));
        return lines;
    }
    let body = height.saturating_sub(lines.len());
    lines.extend(visual_rows(app, body, width).into_iter().map(|visual| {
        let cursor = visual.source.cursor;
        let file = &review.files[cursor.file];
        if let Some(columns) = app.review.paired_cursors(cursor) {
            paired_line(app, file, cursor, columns, visual.selected, width, &visual)
        } else {
            row_line(app, cursor, file, visual.selected, width, &visual)
        }
    }));
    lines
}

#[derive(Clone)]
pub(super) struct VisualReviewRow {
    pub cursor: Cursor,
    starts: [std::sync::Arc<[crate::app::viewport::Segment]>; 2],
}

impl VisualReviewRow {
    pub(super) fn start(
        &self,
        app: &App,
        side: Side,
        segment: usize,
    ) -> Option<crate::app::viewport::Segment> {
        if app.settings.reading.wrap {
            self.starts[side.index()].get(segment).copied()
        } else {
            Some(crate::app::viewport::Segment {
                byte: 0,
                column: app.source_left(Pane::Main, side),
            })
        }
    }
}

pub(super) fn visual_rows(
    app: &App,
    height: usize,
    width: u16,
) -> Vec<crate::app::viewport::VisualRow<VisualReviewRow>> {
    use crate::app::viewport::{segment_at, segments, visual_rows};
    let Some(view) = &app.repository else {
        return Vec::new();
    };
    let groups = app.review.rows(height).map(|(cursor, selected)| {
        let mut visual = VisualReviewRow {
            cursor,
            starts: Default::default(),
        };
        if !app.settings.reading.wrap {
            return (visual, 1, selected.then_some(0));
        }
        let file = &view.review.files[cursor.file];
        let mut count = 1;
        let mut active = 0;
        let columns = app.review.paired_cursors(cursor);
        let halves = app.left_column(width);
        for side in [Side::Base, Side::Current] {
            let (source, code_width) = if let Some(columns) = columns {
                let Some(source) = columns[side.index()] else {
                    continue;
                };
                let column_width = if side == Side::Base {
                    halves
                } else {
                    width.saturating_sub(halves + 1)
                };
                (
                    source,
                    column_width.saturating_sub(app.paired_prefix_width(source, side)),
                )
            } else {
                let Some(row) = file.row_line(cursor.row) else {
                    break;
                };
                if app.review.line_side(row) != side {
                    continue;
                }
                (
                    cursor,
                    width.saturating_sub(
                        code_prefix(app, cursor.file, " ", ' ', row, width)
                            .chars()
                            .count() as u16,
                    ),
                )
            };
            let Some(row) = file.row_line(source.row) else {
                continue;
            };
            let number = if side == Side::Base {
                row.base
            } else {
                row.current
            };
            let Some(text) = number.and_then(|number| file.source_line(side, number)) else {
                continue;
            };
            let starts = segments(text, code_width);
            count = count.max(starts.len());
            if selected && cursor == source && app.review.line_side(row) == side {
                active = segment_at(&starts, app.caret_for(Pane::Main).actual_column(text));
            }
            visual.starts[side.index()] = starts.into();
        }
        (visual, count, selected.then_some(active))
    });
    visual_rows(groups, height)
}

fn row_line(
    app: &App,
    cursor: Cursor,
    file: &File,
    selected: bool,
    width: u16,
    visual: &crate::app::viewport::VisualRow<VisualReviewRow>,
) -> Line<'static> {
    let theme = &app.settings.theme;
    let pointer = if selected { "›" } else { " " };
    let accepted = app.review.accepted(cursor);
    let folded = app.review.folded(cursor);
    let icons = super::icons::Icons::new(app);
    let icon = icons.fold(folded);
    let mut style = Style::new();
    let tags = app.risk_labels(file, cursor.row);
    let mut value = match cursor.row {
        Row::File => {
            style = style.fg(theme.color(ThemeRole::Accent).resolve(app.truecolor));
            let kind = match file.kind {
                ChangeKind::Added if file.provenance.untracked => "untracked",
                ChangeKind::Added => "added",
                ChangeKind::Deleted => "deleted",
                ChangeKind::Modified => "modified",
                ChangeKind::Renamed => "renamed",
                ChangeKind::Copied => "copied",
                ChangeKind::Conflict => "conflict",
                ChangeKind::IndexOnly => "index only",
                ChangeKind::Unavailable => "unavailable",
            };
            let state = if accepted {
                format!("{}[accepted] ", icons.prefix("󰄬 "))
            } else {
                String::new()
            };
            let endpoint = file.renamed_from.as_ref().map_or_else(
                || icons.path(&file.path),
                |old| format!("{} ← {}", icons.path(&file.path), display_path(old)),
            );
            let mut line = format!("{pointer}{icon} {state}{endpoint} · {kind}");
            let protected_changes = app
                .protection_entries()
                .iter()
                .filter(|entry| {
                    entry.status.changed()
                        && entry
                            .saved
                            .region
                            .location
                            .path
                            .to_native()
                            .is_ok_and(|path| path == file.path)
                })
                .count();
            if protected_changes > 0 {
                write!(line, " · protection changed ({protected_changes})").unwrap();
            }
            if file.added != 0 || file.removed != 0 {
                write!(line, " +{} -{}", file.added, file.removed).unwrap();
            }
            if file.provenance.staged {
                line.push_str(" · staged");
            }
            if file.provenance.unstaged {
                line.push_str(" · unstaged");
            }
            if file.provenance.incomplete {
                line.push_str(" · incomplete");
            }
            if app.needs_fix(cursor) {
                write!(line, " · {}[needs fix]", icons.prefix("󰀪 ")).unwrap();
            }
            line
        }
        Row::Detail => {
            style = style.fg(theme.color(ThemeRole::Muted).resolve(app.truecolor));
            format!(
                "{pointer}  {}",
                file.description.as_deref().expect("projected detail")
            )
        }
        Row::Hunk(index) => {
            style = style.fg(theme.color(ThemeRole::Accent).resolve(app.truecolor));
            let state = if accepted { " [accepted]" } else { "" };
            let directive = if app.needs_fix(cursor) {
                " [needs fix]"
            } else {
                ""
            };
            format!(
                "{pointer}{icon} {}{state}{directive}",
                header(&file.hunks[index])
            )
        }
        Row::Gap(_) => {
            style = style.fg(theme.color(ThemeRole::Muted).resolve(app.truecolor));
            let hidden = app.review.gap_hidden(cursor, file).unwrap_or_default();
            let vim = app.settings.keymap.keys == crate::config::KeySet::Vim;
            let lines = if hidden == 1 { "line" } else { "lines" };
            match (hidden, vim) {
                (0, true) => format!("{pointer}{icon} Unchanged lines shown · zc hide"),
                (0, false) => format!("{pointer}{icon} Unchanged lines shown · Enter hide"),
                (_, true) => format!(
                    "{pointer}{icon} … {hidden} unchanged {lines} hidden · zo show · zc hide"
                ),
                (_, false) => {
                    format!("{pointer}{icon} … {hidden} unchanged {lines} hidden · Enter show")
                }
            }
        }
        Row::Line(_, _) | Row::Context(_, _) => {
            let line = file.row_line(cursor.row).expect("projected source line");
            let mut colors = change_colors(app, line);
            // With wrapping it covers every part of the line.
            if cursor == app.review.cursor() {
                colors = colors.under_cursor(app);
            }
            if !app.exact_visual() && app.review.in_selection(cursor, file) {
                colors = colors.reversed();
            }
            let spans = code_spans(
                app,
                file,
                (line, app.review.line_side(line), selected),
                code_prefix(app, cursor.file, pointer, colors.marker, line, width),
                colors,
                width,
                visual,
            );
            return Line::from(if colors.filled {
                super::syntax::fit(spans, width, colors.text)
            } else {
                spans
            });
        }
    };
    if !tags.is_empty() {
        style = style.fg(theme.color(ThemeRole::Warning).resolve(app.truecolor));
    }
    for tag in tags {
        // A cut word says nothing. A shorter one or none is better.
        let room = usize::from(width).saturating_sub(Line::raw(value.as_str()).width());
        let words = [tag, crate::review::risk::Rule::short(tag)];
        if let Some(tag) = words.into_iter().find(|tag| tag.len() + 3 <= room) {
            write!(value, " [{tag}]").unwrap();
        }
    }
    if matches!(cursor.row, Row::File)
        && let Some(hint) = file.risk.noise
    {
        write!(value, " · {}", hint.label()).unwrap();
    }
    if selected || app.review.in_selection(cursor, file) {
        style = style.add_modifier(Modifier::REVERSED);
    }
    Line::from(value).style(style)
}

fn paired_line(
    app: &App,
    file: &File,
    current: Cursor,
    cursors: [Option<Cursor>; 2],
    selected: bool,
    width: u16,
    visual: &crate::app::viewport::VisualRow<VisualReviewRow>,
) -> Line<'static> {
    let theme = &app.settings.theme;
    let left = app.left_column(width);
    // The highlight goes through both columns, also where one has no line.
    let highlighted = cursors.contains(&Some(app.review.cursor()));
    let empty = if highlighted {
        super::syntax::cursor_line(app, Style::new())
    } else {
        Style::new()
    };
    let cell = |side: Side, width: u16| {
        let Some(cursor) = cursors[side.index()] else {
            return vec![Span::styled(" ".repeat(usize::from(width)), empty)];
        };
        let Some(row) = file.row_line(cursor.row) else {
            return vec![Span::styled(" ".repeat(usize::from(width)), empty)];
        };
        let number = match side {
            Side::Base => row.base,
            Side::Current => row.current,
        }
        .expect("a paired cell has a source line");
        let active = selected && current == cursor && app.review.line_side(row) == side;
        let mut colors = change_colors(app, row);
        if highlighted {
            colors = colors.under_cursor(app);
        }
        if !app.exact_visual() && app.review.selected_in_column(cursor, file, side) {
            colors = colors.reversed();
        }
        let marker = colors.marker;
        let pointer = if active { '›' } else { ' ' };
        let prefix = format!(
            "{pointer}{marker} {:>4} ",
            app.review_number(current.file, side, number)
        );
        super::syntax::fit(
            code_spans(
                app,
                file,
                (row, side, active),
                prefix,
                colors,
                width,
                visual,
            ),
            width,
            colors.text,
        )
    };
    let mut spans = cell(Side::Base, left);
    spans.push(Span::styled(
        "│",
        empty.fg(theme.color(ThemeRole::Border).resolve(app.truecolor)),
    ));
    spans.extend(cell(Side::Current, width.saturating_sub(left + 1)));
    Line::from(spans)
}

/// The look of a base or current line. The background shows the change and the
/// text keeps the colors of its syntax. Where no background can be shown, the
/// text without syntax has the color of the change.
#[derive(Clone, Copy)]
struct ChangeColors {
    marker: char,
    sign: Style,
    text: Style,
    word: Style,
    filled: bool,
}

impl ChangeColors {
    fn under_cursor(self, app: &App) -> Self {
        let text = super::syntax::cursor_line(app, self.text);
        Self {
            sign: super::syntax::cursor_line(app, self.sign),
            text,
            filled: self.filled || text != self.text,
            ..self
        }
    }

    fn reversed(self) -> Self {
        let reverse = |style: Style| style.add_modifier(Modifier::REVERSED);
        Self {
            sign: reverse(self.sign),
            text: reverse(self.text),
            ..self
        }
    }
}

fn change_colors(app: &App, line: ReviewLine) -> ChangeColors {
    let (marker, sign, row, word) = match (line.base, line.current) {
        (_, None) => (
            '-',
            ThemeRole::DiffRemoved,
            ThemeRole::DiffRemovedLine,
            ThemeRole::DiffRemovedWord,
        ),
        (None, _) => (
            '+',
            ThemeRole::DiffAdded,
            ThemeRole::DiffAddedLine,
            ThemeRole::DiffAddedWord,
        ),
        _ => {
            return ChangeColors {
                marker: ' ',
                sign: Style::new(),
                text: Style::new(),
                word: Style::new(),
                filled: false,
            };
        }
    };
    let theme = &app.settings.theme;
    let sign = Style::new().fg(theme.color(sign).resolve(app.truecolor));
    let row = theme.look(row).style(app.truecolor);
    if row.bg.is_none() || !app.colors_enabled {
        return ChangeColors {
            marker,
            sign,
            text: sign,
            word: Style::new().add_modifier(Modifier::UNDERLINED | Modifier::BOLD),
            filled: false,
        };
    }
    ChangeColors {
        marker,
        sign: row.patch(sign),
        text: row,
        word: theme.look(word).style(app.truecolor),
        filled: true,
    }
}

fn header(hunk: &Hunk) -> String {
    fn range(lines: &Range<u32>) -> (u32, usize) {
        (lines.start + u32::from(!lines.is_empty()), lines.len())
    }
    let (base, removed) = range(&hunk.base);
    let (current, added) = range(&hunk.current);
    format!("@@ -{base},{removed} +{current},{added} @@")
}

pub(super) fn code_prefix(
    app: &App,
    file: usize,
    pointer: &str,
    marker: char,
    line: ReviewLine,
    width: u16,
) -> String {
    let number = |side: Side, value: Option<u32>| {
        value.map_or_else(String::new, |line| app.review_number(file, side, line))
    };
    let before = number(Side::Base, line.base);
    let current = number(Side::Current, line.current);
    let separator = if app.settings.theme.ascii_glyphs {
        '|'
    } else {
        '│'
    };
    if width >= 24 {
        format!("{pointer}{marker} {before:>4} {current:>4} {separator} ")
    } else {
        let visible = if line.current.is_some() {
            current
        } else {
            before
        };
        format!("{pointer}{marker} {visible} ")
    }
}

fn code_spans(
    app: &App,
    file: &File,
    source: (ReviewLine, Side, bool),
    mut prefix: String,
    colors: ChangeColors,
    width: u16,
    visual: &crate::app::viewport::VisualRow<VisualReviewRow>,
) -> Vec<Span<'static>> {
    let (row, side, selected) = source;
    let number = match side {
        Side::Base => row.base,
        Side::Current => row.current,
    }
    .expect("a rendered source line has a line number");
    let path = if side == Side::Base {
        file.renamed_from.as_ref().unwrap_or(&file.path)
    } else {
        &file.path
    };
    let marker = app
        .thread_marker(path, side, number as usize, file.source_identity(side))
        .or_else(|| {
            (side == Side::Current
                && file.source_identity(side).is_some_and(|identity| {
                    app.diagnostic_at(&file.path, identity, number as usize)
                        .is_some()
                }))
            .then_some('!')
        });
    let source = file
        .source_line(side, number)
        .expect("a rendered source line has bytes");
    let start = file
        .source_offsets(side, &(number..number + 1))
        .map_or(0, |bytes| bytes.start);
    let terminated = source.ends_with('\n');
    let text = source.strip_suffix('\n').unwrap_or(source);
    let code_width = width.saturating_sub(prefix.chars().count() as u16);
    let Some(segment) = visual.source.start(app, side, visual.segment) else {
        return Vec::new();
    };
    let left = segment.column;
    if visual.segment > 0 {
        prefix = format!(
            "{}{}",
            if selected { "›" } else { "↪" },
            " ".repeat(prefix.chars().count().saturating_sub(1))
        );
    }
    if let Some(marker) = marker {
        prefix.pop();
        prefix.push(marker);
    }
    let marker_style = match marker {
        Some('●' | '*') => colors
            .sign
            .fg(app
                .settings
                .theme
                .color(ThemeRole::Info)
                .resolve(app.truecolor))
            .add_modifier(Modifier::BOLD),
        Some('!') => colors
            .sign
            .fg(app
                .settings
                .theme
                .color(ThemeRole::Warning)
                .resolve(app.truecolor))
            .add_modifier(Modifier::BOLD),
        _ => colors.sign,
    };
    let mut spans = vec![Span::styled(prefix, marker_style)];
    spans.extend(super::syntax::caret_spans(
        app,
        text,
        start,
        file.syntax(side).as_deref(),
        colors.text,
        super::syntax::SourceViewport {
            identity: file.source_identity(side),
            intraline: if app.settings.reading.intraline {
                app.repository
                    .as_ref()
                    .map_or(&[] as &[std::ops::Range<usize>], |view| {
                        view.review
                            .evidence
                            .spans(visual.source.cursor.file, side, number)
                    })
            } else {
                &[]
            },
            changed: colors.word,
            width: code_width,
            left,
            start_byte: app.settings.reading.wrap.then_some(segment.byte),
            caret: (selected && app.focus == Pane::Main && app.modal.is_none())
                .then(|| app.caret_byte(Pane::Main)),
            key: crate::app::caret::LineKey {
                pane: Pane::Main,
                path: if side == Side::Base {
                    file.renamed_from.as_ref().unwrap_or(&file.path).clone()
                } else {
                    file.path.clone()
                },
                side,
                line: number as usize,
            },
        },
    ));
    if !terminated
        && (!app.settings.reading.wrap
            || visual.segment + 1 == visual.source.starts[side.index()].len())
        && (app.settings.reading.wrap || text.char_indices().nth(usize::from(width) * 2).is_none())
    {
        spans.push(Span::styled(" [no newline]", colors.sign));
    }
    let last = !app.settings.reading.wrap
        || visual.segment + 1 == visual.source.starts[side.index()].len();
    if last
        && let Some(note) = app.thread_note(
            path,
            app.review_packet_side(side),
            number as usize,
            file.source_identity(side),
        )
    {
        append_note(app, &mut spans, &note, width, colors.text);
    }
    spans
}

/// Fewer cells than this say nothing about a comment.
const NOTE_CELLS: usize = 12;

/// A comment after the code of its line, as far as there is room for it.
pub(super) fn append_note(
    app: &App,
    spans: &mut Vec<Span<'static>>,
    note: &str,
    width: u16,
    row: Style,
) {
    let used: usize = spans.iter().map(Span::width).sum();
    let free = usize::from(width).saturating_sub(used + 3);
    if free < NOTE_CELLS {
        return;
    }
    let theme = &app.settings.theme;
    let mut text = String::new();
    let mut cells = 0;
    let dots = if theme.ascii_glyphs { "..." } else { "…" };
    let room = free - Span::raw(dots).width();
    let whole = Span::raw(note).width() <= free;
    for cluster in unicode_segmentation::UnicodeSegmentation::graphemes(note, true) {
        cells += Span::raw(cluster).width();
        if !whole && cells > room {
            text.push_str(dots);
            break;
        }
        text.push_str(cluster);
    }
    let muted = theme.color(ThemeRole::Muted).resolve(app.truecolor);
    let style = row.fg(muted).add_modifier(Modifier::ITALIC);
    spans.push(Span::styled("  ", row));
    spans.push(Span::styled(text, style));
}

/// Append terminal-safe source and report whether it fit the formatting budget.
pub(super) fn append_source(output: &mut String, text: &str, width: u16) -> bool {
    let mut chars = text.chars();
    // Ratatui clips by terminal cell width after formatting this bounded prefix.
    for ch in chars.by_ref().take(usize::from(width).saturating_mul(2)) {
        match ch {
            '\t' => output.push_str("    "),
            '\r' => output.push_str("\\r"),
            _ if ch.is_control()
                || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') =>
            {
                output.extend(ch.escape_default());
            }
            _ => output.push(ch),
        }
    }
    if chars.next().is_some() {
        output.push('…');
        false
    } else {
        true
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, sync::Arc};

    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use ratatui::{Terminal, backend::TestBackend};
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::{
        app::repository::RepositoryView,
        domain::WorkspaceVersion,
        review::Review,
        vcs::{
            BackendId, Baseline, Change, Comparison, Content, FileMode, FileVersion, Provenance,
            Revision, Workspace, WorkspaceId,
        },
    };

    fn version(text: &str) -> FileVersion {
        FileVersion {
            mode: Some(FileMode::Regular),
            content: Content::Text(Arc::from(text.as_bytes())),
        }
    }

    fn change(path: &str, before: &str, after: &str) -> Change {
        Change {
            path: path.into(),
            renamed_from: None,
            kind: ChangeKind::Modified,
            base: Some(version(before)),
            index: Some(version(before)),
            working: Some(version(after)),
            provenance: Provenance {
                unstaged: true,
                ..Provenance::default()
            },
        }
    }

    fn load(app: &mut App, changes: Vec<Change>) {
        let backend = BackendId("git".into());
        let comparison = Comparison {
            workspace: Workspace {
                id: WorkspaceId {
                    backend: backend.clone(),
                    identity: PathBuf::from("/demo/.git"),
                },
                root: PathBuf::from("/demo"),
                script: None,
            },
            base: Baseline {
                label: "HEAD".into(),
                revision: Some(Revision {
                    backend,
                    id: "0123456789abcdef".into(),
                }),
            },
            head: None,
            target: None,
            changes,
            ignored: Vec::new(),
        };
        let review = Review::refresh(
            &comparison,
            WorkspaceVersion::default(),
            &CancellationToken::new(),
            app.repository
                .as_ref()
                .map(|view| (view.comparison.as_ref(), view.review.as_ref())),
        )
        .unwrap();
        app.scanned(Ok(Some(RepositoryView {
            git_base: comparison.base.clone(),
            seen: std::sync::Arc::default(),
            notice: None,
            checkpoint: None,
            checkpoints: Vec::new(),
            previous_handoff: None,
            latest_delivery: None,
            latest_round: None,
            pending_launch: None,
            comparison: comparison.into(),
            review: review.into(),
            worktrees: Vec::new(),
            project: None,
            refs: Vec::new(),
            commits: Vec::new(),
            files: Default::default(),
            watch: None,
            directives: None,
            protections: Vec::new(),
            binding: None,
            linked_task: None,
        })));
    }

    fn key(app: &mut App, code: KeyCode, modifiers: KeyModifiers) {
        app.handle(Event::Key(KeyEvent::new(code, modifiers)));
    }

    fn keys(app: &mut App, chars: &str) {
        for ch in chars.chars() {
            key(app, KeyCode::Char(ch), KeyModifiers::NONE);
        }
    }

    fn named(app: &mut App, command: &str) {
        keys(app, ":");
        app.handle(Event::Paste(command.into()));
        key(app, KeyCode::Enter, KeyModifiers::NONE);
    }

    fn render(app: &App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| crate::ui::draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..height)
            .map(|row| {
                (0..width)
                    .map(|column| buffer[(column, row)].symbol())
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n"
    }

    fn sample() -> Vec<Change> {
        let mut second = change("beta.bin", "", "");
        second.working.as_mut().unwrap().content = Content::Binary(Arc::from([0, 7, 9]));
        second.base = None;
        second.kind = ChangeKind::Added;
        second.provenance.untracked = true;
        second.provenance.unstaged = false;
        vec![
            second,
            change(
                "alpha.rs",
                "same\nold λ\nremove me\nend\n",
                "same\nновая 東京\nend\n",
            ),
        ]
    }

    fn selected(app: &App) -> Option<&str> {
        let cursor = app.review.cursor();
        let file = &app.repository.as_ref()?.review.files[cursor.file];
        file.row_line(cursor.row).map(|line| file.text(line))
    }

    fn snapshot(actual: &str, expected: &str) {
        assert_eq!(actual, expected);
    }

    #[test]
    fn unreviewed_file_jumps_skip_accepted_and_preserve_file_scope_and_risk_order() {
        let mut app = App::new("/demo", 100, 25);
        app.use_keys(crate::config::KeySet::Vim);
        load(
            &mut app,
            vec![
                change("a.rs", "old\n", "new\n"),
                change("b.rs", "old\n", "new\n"),
                change("c.rs", "old\n", "new\n"),
            ],
        );
        let review = app.repository.as_ref().unwrap().review.clone();
        app.review.select_file(&review, 1, 25);
        app.review
            .apply(&review, crate::review::Motion::AcceptFile, 25);
        app.review.select_file(&review, 2, 25);
        app.review
            .apply(&review, crate::review::Motion::ToggleFold, 25);
        app.review.select_file(&review, 0, 25);
        keys(&mut app, "]f");
        assert_eq!(app.review.cursor().file, 2);
        assert!(app.review.folded(app.review.cursor()));
        key(&mut app, KeyCode::Char('o'), KeyModifiers::CONTROL);
        assert_eq!(app.review.cursor().file, 0);
        keys(&mut app, "gB");
        assert_eq!(app.review.cursor().file, 2);
        keys(&mut app, "[f");
        assert_eq!(app.review.cursor().file, 0);
        app.review
            .apply(&review, crate::review::Motion::FileScope, 25);
        keys(&mut app, "]f");
        assert_eq!(app.review.cursor().file, 2);
        assert!(app.review.single_file());
        app.review
            .apply(&review, crate::review::Motion::FileScope, 25);
        app.review.filter_risk(
            &review,
            Some(crate::review::RiskFilter {
                rows: [
                    (0, [0].into_iter().collect()),
                    (2, [0].into_iter().collect()),
                ]
                .into_iter()
                .collect(),
                order: Some(vec![2, 0]),
            }),
            25,
        );
        keys(&mut app, "]f");
        assert_eq!(app.review.cursor().file, 0);
        keys(&mut app, "]f");
        assert_eq!(app.review.cursor().file, 0);
    }

    #[test]
    fn unified_and_paired_views_mark_exact_changed_tokens_without_moving_source() {
        let mut app = App::new("/demo", 100, 25);
        app.use_keys(crate::config::KeySet::Vim);
        load(
            &mut app,
            vec![change(
                "code.rs",
                "let value = old_name;\n",
                "let value = new_name;\n",
            )],
        );
        let mut terminal = Terminal::new(TestBackend::new(100, 25)).unwrap();
        terminal.draw(|frame| crate::ui::draw(frame, &app)).unwrap();
        let underlined = |terminal: &Terminal<TestBackend>| {
            terminal
                .backend()
                .buffer()
                .content
                .iter()
                .filter(|cell| cell.modifier.contains(Modifier::UNDERLINED))
                .map(|cell| cell.symbol())
                .collect::<String>()
        };
        let unified = underlined(&terminal);
        assert!(unified.contains("old_name"));
        assert!(unified.contains("new_name"));
        let start = app.review.cursor();
        keys(&mut app, "jj");
        named(&mut app, "describe_line");
        assert_eq!(
            app.message().unwrap().text,
            "Removed, line 1, changed words: old_name."
        );
        app.review.restore_cursor(start, 25);
        let source = app.review.cursor();
        named(&mut app, "intraline");
        terminal.draw(|frame| crate::ui::draw(frame, &app)).unwrap();
        assert!(underlined(&terminal).is_empty());
        assert_eq!(app.review.cursor(), source);
        named(&mut app, "intraline");
        named(&mut app, "side_by_side");
        terminal.draw(|frame| crate::ui::draw(frame, &app)).unwrap();
        let paired = underlined(&terminal);
        assert!(paired.contains("old_name"));
        assert!(paired.contains("new_name"));
        assert_eq!(app.review.cursor(), source);
    }

    #[test]
    fn hidden_context_expands_without_changing_review_marks_or_source_addresses() {
        let mut app = App::new("/demo", 100, 25);
        app.use_keys(crate::config::KeySet::Vim);
        let original = (0..100)
            .map(|i| format!("line {i:03} 界\n"))
            .collect::<String>()
            .trim_end()
            .to_owned();
        let current = original
            .replace("line 020", "changed 020")
            .replace("line 080", "changed 080");
        load(&mut app, vec![change("long.rs", &original, &current)]);
        named(&mut app, "show_accepted");
        let view = app.repository.as_ref().unwrap();
        let file = std::sync::Arc::clone(&view.review.files[0]);
        let ids = file.mark_ids().collect::<Vec<_>>();
        assert_eq!(file.hunks.len(), 2);
        keys(&mut app, "j");
        assert_eq!(app.review.cursor().row, Row::Gap(0));
        assert!(render(&app, 100, 25).contains("17 unchanged lines hidden"));
        assert!(!app.command_available(crate::config::Command::ReviewAcceptHunk));
        assert!(!app.command_available(crate::config::Command::Reject));
        keys(&mut app, "zoj");
        assert_eq!(app.review.cursor().row, Row::Context(0, 0));
        assert_eq!(
            app.review
                .source_range(&app.repository.as_ref().unwrap().review)
                .unwrap()
                .2
                .start,
            1
        );
        keys(&mut app, "w");
        let byte = app.caret_byte(Pane::Main);
        let cursor = app.review.cursor();
        named(&mut app, "review_source");
        assert_eq!(app.focus, Pane::Context);
        assert_eq!(app.auxiliary.context_line, 0);
        assert_eq!(app.caret_byte(Pane::Context), byte);
        keys(&mut app, "q");
        assert_eq!(app.review.cursor(), cursor);
        assert_eq!(app.caret_byte(Pane::Main), byte);
        keys(&mut app, "]ca");
        assert!(app.review.accepted(app.review.cursor()));
        let height = usize::from(app.layout().content(Pane::Main).height);
        app.review.restore_cursor(
            Cursor {
                file: 0,
                row: Row::Gap(1),
            },
            height,
        );
        keys(&mut app, "zO");
        assert_eq!(app.review.gap_hidden(app.review.cursor(), &file), Some(0));
        app.review.restore_cursor(
            Cursor {
                file: 0,
                row: Row::Context(1, 0),
            },
            height,
        );
        assert_eq!(
            app.review
                .source_range(&app.repository.as_ref().unwrap().review)
                .unwrap()
                .2
                .start,
            file.gap(1).unwrap().current.start + 1
        );
        named(&mut app, "side_by_side");
        assert!(app.review.paired());
        assert_eq!(
            app.review.paired_cursors(app.review.cursor()),
            Some([Some(app.review.cursor()), Some(app.review.cursor())])
        );
        keys(&mut app, "zc");
        assert_eq!(app.review.cursor().row, Row::Gap(1));
        assert_eq!(
            app.review.gap_hidden(app.review.cursor(), &file),
            Some(file.gap(1).unwrap().len())
        );
        app.review.restore_cursor(
            Cursor {
                file: 0,
                row: Row::Gap(2),
            },
            height,
        );
        keys(&mut app, "zoG");
        assert!(matches!(
            app.review.cursor().row,
            Row::Gap(2) | Row::Context(2, _)
        ));
        assert_eq!(file.mark_ids().collect::<Vec<_>>(), ids);
        assert!(app.review.accepted(Cursor {
            file: 0,
            row: Row::Hunk(0)
        }));
    }

    #[test]
    fn every_row_of_the_review_can_get_a_comment() {
        let mut app = App::new("/demo", 100, 25);
        app.use_keys(crate::config::KeySet::Vim);
        let original = (0..60)
            .map(|line| {
                if line == 21 {
                    "\n".to_owned()
                } else {
                    format!("line {line}\n")
                }
            })
            .collect::<String>();
        let current = original
            .replace("line 20\n", "changed 20\n")
            .replace("line 50\n", "");
        load(&mut app, vec![change("long.rs", &original, &current)]);
        let mut place = |row| {
            let height = usize::from(app.layout().content(Pane::Main).height);
            app.review.restore_cursor(Cursor { file: 0, row }, height);
            named(&mut app, "comment");
            let screen = render(&app, 100, 25);
            key(&mut app, KeyCode::Esc, KeyModifiers::NONE);
            screen
        };
        let screen = place(Row::File);
        assert!(screen.contains("long.rs, whole file"), "{screen}");
        let screen = place(Row::Gap(0));
        assert!(screen.contains("long.rs:1–17"), "{screen}");
        let screen = place(Row::Hunk(0));
        assert!(screen.contains("long.rs:18–24"), "{screen}");
        // The blank line after the change, which is not changed itself.
        let screen = place(Row::Line(0, 5));
        assert!(screen.contains("long.rs:22"), "{screen}");
        assert!(screen.contains("(blank line)"), "{screen}");
    }

    #[test]
    fn wrapped_review_preserves_source_selection_and_segment_hit_targets() {
        let mut app = App::new("/demo", 40, 13);
        app.use_keys(crate::config::KeySet::Vim);
        let text = format!("{}界e\u{301} TAIL_MARKER", "segment ".repeat(12));
        load(
            &mut app,
            vec![change("long.rs", "old\n", &format!("{text}\n"))],
        );
        keys(&mut app, "]cjj");
        assert!(render(&app, 40, 13).contains("›"));
        keys(&mut app, "$");
        assert!(render(&app, 40, 13).contains("TAIL_MARKER"));
        let left = app.source_left(Pane::Main, Side::Current);
        keys(&mut app, "h");
        assert_eq!(app.source_left(Pane::Main, Side::Current), left);
        named(&mut app, "reading_wrap");
        keys(&mut app, "$");
        let wrapped = render(&app, 40, 13);
        assert!(wrapped.contains("TAIL_MARKER"));
        assert!(wrapped.contains("↪"));
        keys(&mut app, "0v$");
        let update = app.handle(Event::Key(KeyEvent::new(
            KeyCode::Char('y'),
            KeyModifiers::NONE,
        )));
        assert_eq!(update, crate::app::Update::Yank(text.clone()));
        let mut terminal = Terminal::new(TestBackend::new(40, 13)).unwrap();
        terminal
            .draw(|frame| app.set_hit_map(crate::ui::draw_with_hits(frame, &app)))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let (x, y) = (0..13)
            .find_map(|y| {
                (15..40)
                    .find(|&x| buffer[(x, y)].symbol() == "T")
                    .map(|x| (x, y))
            })
            .unwrap();
        terminal
            .draw(|frame| app.set_hit_map(crate::ui::draw_with_hits(frame, &app)))
            .unwrap();
        app.handle(Event::Mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }));
        assert_eq!(
            app.caret_byte(Pane::Main),
            text.find("TAIL_MARKER").unwrap()
        );
        app.handle(Event::Resize(98, 18));
        named(&mut app, "side_by_side");
        assert_eq!(
            app.caret_byte(Pane::Main),
            text.find("TAIL_MARKER").unwrap()
        );
    }

    #[test]
    fn local_search_previews_regex_word_matches_and_preserves_query_during_find() {
        let mut app = App::new("/demo", 100, 25);
        app.use_keys(crate::config::KeySet::Vim);
        let text = "alpha alphabet alpha beta alpha";
        load(
            &mut app,
            vec![change("source.rs", "old\n", &format!("{text}\n"))],
        );
        keys(&mut app, "]cjj");
        keys(&mut app, "*");
        assert_eq!(app.caret_byte(Pane::Main), 15);
        assert_eq!(app.source_search_matches(Pane::Main, text).len(), 3);
        keys(&mut app, "fb");
        key(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        keys(&mut app, "n");
        assert_eq!(app.caret_byte(Pane::Main), 26);
        keys(&mut app, "/beta");
        assert_eq!(app.source_search_matches(Pane::Main, text).len(), 1);
        key(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(app.source_search_matches(Pane::Main, text).len(), 3);
        keys(&mut app, "g/");
        app.handle(Event::Paste(r"\balpha\b".into()));
        key(&mut app, KeyCode::Char('r'), KeyModifiers::ALT);
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(app.caret_byte(Pane::Main), 15);
        named(&mut app, "nohlsearch");
        assert!(app.source_search_matches(Pane::Main, text).is_empty());
        keys(&mut app, "n");
        assert_eq!(app.caret_byte(Pane::Main), 0);
        assert_eq!(app.source_search_matches(Pane::Main, text).len(), 3);
    }

    #[test]
    fn source_caret_flash_and_visual_yank_are_character_exact() {
        let mut app = App::new("/demo", 94, 14);
        app.use_keys(crate::config::KeySet::Vim);
        load(
            &mut app,
            vec![change("source.rs", "old\n", "alpha beta beta 東京\n")],
        );
        keys(&mut app, "]cjj");
        assert_eq!(selected(&app), Some("alpha beta beta 東京\n"));
        keys(&mut app, "w");
        assert_eq!(app.caret_byte(Pane::Main), 6);
        keys(&mut app, "v2l");
        assert!(app.exact_visual());
        let update = app.handle(Event::Key(KeyEvent::new(
            KeyCode::Char('y'),
            KeyModifiers::NONE,
        )));
        assert_eq!(update, crate::app::Update::Yank("bet".into()));
        keys(&mut app, "0fb");
        assert_eq!(app.caret_byte(Pane::Main), 6);
        assert!(render(&app, 94, 14).contains("Flash"));
        keys(&mut app, "a");
        assert_eq!(app.caret_byte(Pane::Main), 11);
        keys(&mut app, "w");
        assert_eq!(app.caret_byte(Pane::Main), 16);
        keys(&mut app, "l");
        assert_eq!(app.caret_byte(Pane::Main), 19);
        keys(&mut app, "0sbeta");
        assert!(render(&app, 94, 14).contains("Flash"));
        keys(&mut app, "a");
        assert_eq!(app.caret_byte(Pane::Main), 6);
        named(&mut app, "side_by_side");
        assert_eq!(app.caret_byte(Pane::Main), 6);
    }

    #[test]
    fn backwards_word_end_crosses_to_the_last_word_on_the_previous_line() {
        let mut app = App::new("/demo", 94, 14);
        app.use_keys(crate::config::KeySet::Vim);
        load(
            &mut app,
            vec![change("source.rs", "old\n", "alpha beta\n gamma\n")],
        );
        keys(&mut app, "]cjjj0w");
        assert_eq!(selected(&app), Some(" gamma\n"));
        assert_eq!(app.caret_byte(Pane::Main), 1);
        keys(&mut app, "ge");
        assert_eq!(selected(&app), Some("alpha beta\n"));
        assert_eq!(app.caret_byte(Pane::Main), 9);
        keys(&mut app, "ge");
        assert_eq!(app.caret_byte(Pane::Main), 4);
    }

    #[test]
    fn nerd_font_mode_decorates_source_and_file_navigation_without_moving_caret() {
        let mut app = App::new("/demo", 94, 14);
        app.use_keys(crate::config::KeySet::Vim);
        load(&mut app, sample());
        keys(&mut app, "]cjj");
        let cursor = app.review.cursor();
        let original = render(&app, 94, 14);
        assert!(original.contains("alpha.rs"));
        assert!(!original.contains('󱘗'));
        app.settings.theme.nerd_fonts = true;
        let decorated = render(&app, 94, 14);
        assert!(decorated.contains("󱘗 alpha.rs"));
        assert!(decorated.contains("󰅀"));
        assert!(decorated.contains("󰚩 Connect agent"));
        assert_eq!(app.review.cursor(), cursor);
        app.handle(Event::Resize(20, 10));
        assert!(render(&app, 20, 10).contains("󱘗 alpha.rs"));
        assert_eq!(app.review.cursor(), cursor);
        app.settings.theme.nerd_fonts = false;
        assert!(!render(&app, 20, 10).contains('󱘗'));
    }

    /// What the main loop does after a frame. The answer has the files it read.
    fn color(app: &mut App) -> Vec<PathBuf> {
        let files = app.uncolored();
        for file in &files {
            for side in [Side::Base, Side::Current] {
                file.read_syntax(side, &CancellationToken::new());
            }
        }
        app.colored();
        files.iter().map(|file| file.path.clone()).collect()
    }

    #[test]
    fn a_section_is_accepted_before_both_sides_have_colors() {
        let text = |rule: &str| format!("# Spec\n\n## Contract\n\n{rule}\n\nEnd.\n");
        let mut app = App::new("/demo", 100, 30);
        app.use_keys(crate::config::KeySet::Vim);
        load(
            &mut app,
            vec![change("design.md", &text("Old."), &text("New."))],
        );
        keys(&mut app, "]cjjjjj");
        assert_eq!(selected(&app), Some("New.\n"));
        // No worker has read any side yet.
        named(&mut app, "accept_section");
        let screen = render(&app, 100, 30);
        assert!(screen.contains("Accepts 1 change"), "{screen}");
    }

    #[test]
    fn the_changed_files_are_there_before_the_first_review() {
        let mut app = App::new("/demo", 60, 14);
        let files = vec![
            (PathBuf::from("src/new.rs"), ChangeKind::Added),
            (PathBuf::from("src/old.rs"), ChangeKind::Modified),
        ];
        let found = |checked| crate::app::repository::Found {
            version: WorkspaceVersion::default(),
            root: PathBuf::from("/demo"),
            checked,
            files: files.clone(),
        };
        app.found(found(false));
        let screen = render(&app, 60, 14);
        assert!(screen.contains("2 files were changed last time. Checking…"));
        assert!(screen.contains("+ src/new.rs"));
        app.found(found(true));
        let screen = render(&app, 60, 14);
        assert!(screen.contains("Reading 2 changed files…"), "{screen}");
        assert!(screen.contains("+ src/new.rs") && screen.contains("~ src/old.rs"));
        load(&mut app, sample());
        assert!(!render(&app, 60, 14).contains("Reading 2"));
    }

    #[test]
    fn only_files_near_the_screen_have_colors() {
        let body = |name: &str| format!("fn {name}() {{ let value = \"text\"; }}\n").repeat(60);
        let files = 40;
        let changes = |last: &str| -> Vec<_> {
            (0..files)
                .map(|index| {
                    let new = if index == files - 1 { last } else { "new" };
                    change(&format!("f{index:02}.rs"), &body("old"), &body(new))
                })
                .collect()
        };
        let mut app = App::new("/demo", 100, 14);
        app.use_keys(crate::config::KeySet::Vim);
        load(&mut app, changes("new"));
        let colored = |app: &App| -> Vec<usize> {
            let review = &app.repository.as_ref().unwrap().review;
            assert_eq!(review.files.len(), files);
            review
                .files
                .iter()
                .enumerate()
                .filter(|(index, file)| {
                    // The order of the files does not depend on the threads.
                    assert_eq!(file.path, PathBuf::from(format!("f{index:02}.rs")));
                    // The risks of a file do not wait for its colors.
                    assert_eq!(file.risk.coverage, crate::review::risk::Coverage::Rust);
                    file.syntax(Side::Base).is_some() && file.syntax(Side::Current).is_some()
                })
                .map(|(index, _)| index)
                .collect()
        };
        assert!(colored(&app).is_empty());
        let asked = app.uncolored();
        assert_eq!(asked[0].path, PathBuf::from("f00.rs"));
        // The running read is not started again.
        assert!(app.uncolored().is_empty());
        app.colored();
        assert_eq!(color(&mut app).len(), asked.len());
        assert!(colored(&app).contains(&0) && colored(&app).len() < files / 2);
        assert!(app.uncolored().is_empty());

        keys(&mut app, "G");
        assert!(color(&mut app).contains(&PathBuf::from("f39.rs")));
        assert!(colored(&app).contains(&0) && colored(&app).contains(&39));
        app.keep_colors(0);
        assert!(!colored(&app).contains(&0) && colored(&app).contains(&39));

        // A change on the screen does not take its colors away for a moment.
        load(&mut app, changes("newer"));
        assert!(colored(&app).contains(&39));
    }

    #[test]
    fn the_cursor_line_is_highlighted_in_both_columns_until_it_is_turned_off() {
        let mut app = App::new("/demo", 100, 14);
        let mut settings = app.settings.clone();
        settings
            .theme
            .apply_preset(crate::config::ThemePreset::Dark);
        app.configure(settings, true);
        load(
            &mut app,
            vec![change("a.rs", "same\ngone\nend\n", "same\nend\nnew\n")],
        );
        let mut terminal = Terminal::new(TestBackend::new(100, 14)).unwrap();
        let mut backgrounds = |app: &App, text: &str| {
            terminal.draw(|frame| crate::ui::draw(frame, app)).unwrap();
            let buffer = terminal.backend().buffer();
            let row = (0..14)
                .find(|&y| {
                    (0..100)
                        .map(|x| buffer[(x, y)].symbol())
                        .collect::<String>()
                        .contains(text)
                })
                .unwrap();
            [20, 90].map(|x| buffer[(x, row)].bg)
        };
        named(&mut app, "side_by_side");
        let plain = backgrounds(&app, "same");
        let removed = backgrounds(&app, "gone");
        keys(&mut app, "jj");
        let cursor = backgrounds(&app, "same");
        assert_ne!(cursor, plain);
        assert_eq!(cursor[0], cursor[1]);
        // The removed line has nothing beside it, and stays recognizable.
        keys(&mut app, "j");
        let changed = backgrounds(&app, "gone");
        assert_ne!(changed[0], removed[0]);
        assert_ne!(changed[0], cursor[0]);
        assert_eq!(changed[1], cursor[1]);
        assert_eq!(backgrounds(&app, "same"), plain);
        named(&mut app, "cursor_line");
        assert_eq!(backgrounds(&app, "gone"), removed);
    }

    #[test]
    fn changed_rows_have_a_background_and_keep_their_syntax_colors() {
        use crate::config::{ThemePreset, ThemeRole};
        let mut app = App::new("/demo", 100, 14);
        load(
            &mut app,
            vec![change(
                "code.rs",
                "let value = old_name;\n",
                "let value = new_name;\n",
            )],
        );
        let mut settings = app.settings.clone();
        settings.theme.apply_preset(ThemePreset::Dark);
        app.configure(settings, true);
        color(&mut app);
        for paired in [false, true] {
            if paired {
                named(&mut app, "side_by_side");
            }
            let mut terminal = Terminal::new(TestBackend::new(100, 14)).unwrap();
            terminal.draw(|frame| crate::ui::draw(frame, &app)).unwrap();
            let buffer = terminal.backend().buffer();
            let color = |role| app.settings.theme.color(role).resolve(true);
            for (name, row, word) in [
                (
                    "old_name",
                    ThemeRole::DiffRemovedLine,
                    ThemeRole::DiffRemovedWord,
                ),
                (
                    "new_name",
                    ThemeRole::DiffAddedLine,
                    ThemeRole::DiffAddedWord,
                ),
            ] {
                let find = |text: &str| {
                    (0..14).find_map(|y| {
                        let line: Vec<_> = (0..100).map(|x| buffer[(x, y)].symbol()).collect();
                        let start = (0..100).find(|x| line[*x..].concat().starts_with(text))?;
                        Some((start as u16, y))
                    })
                };
                let (x, y) = find(name).unwrap();
                assert_eq!(buffer[(x, y)].bg, color(word), "{name}");
                assert_eq!(buffer[(x + 9, y)].bg, color(row), "{name}: to the edge");
                // "let value = " comes before the name.
                let keyword = &buffer[(x - 12, y)];
                assert_eq!(keyword.symbol(), "l");
                assert_eq!(keyword.fg, color(ThemeRole::SyntaxKeyword));
                assert_eq!(keyword.bg, color(row));
            }
        }
    }

    #[test]
    fn paired_projection_keeps_the_source_side_through_switches_and_resize() {
        let mut app = App::new("/demo", 94, 14);
        app.use_keys(crate::config::KeySet::Vim);
        load(&mut app, sample());
        keys(&mut app, "]cjj");
        let historical = app.review.cursor();
        assert_eq!(selected(&app), Some("old λ\n"));
        named(&mut app, "side_by_side");
        assert!(app.review.paired());
        assert_eq!(app.review.cursor(), historical);
        let paired = render(&app, 94, 14);
        snapshot(
            &paired,
            include_str!("../../tests/fixtures/review/paired.txt"),
        );
        keys(&mut app, "gl");
        let current = app.review.cursor();
        assert_eq!(selected(&app), Some("новая 東京\n"));
        assert_ne!(historical, current);
        let view = app.repository.as_ref().unwrap();
        assert_eq!(
            app.review.source_range(&view.review).unwrap().1,
            Side::Current
        );
        named(&mut app, "side_by_side");
        assert!(!app.review.paired());
        assert_eq!(app.review.cursor(), current);
        named(&mut app, "side_by_side");
        app.handle(Event::Resize(52, 14));
        assert!(render(&app, 52, 14).contains("Review, one column"));
        assert_eq!(app.review.cursor(), current);
        app.handle(Event::Resize(94, 14));
        assert!(app.review.paired());
        assert_eq!(app.review.cursor(), current);
        keys(&mut app, "gh");
        assert_eq!(app.review.cursor(), historical);
    }

    #[test]
    fn semantic_panes_show_source_and_directives_and_restore_focus() {
        use crate::{
            app::{Pane, directives::Entry},
            packet::{Directive, DirectiveKind, LineRange, Location, RepoPath, Side},
            store::{DirectiveStatus, StoredDirective},
        };
        let mut app = App::new("/demo", 150, 25);
        app.use_keys(crate::config::KeySet::Vim);
        load(&mut app, sample());
        let location = Location {
            path: RepoPath::from_relative(std::path::Path::new("alpha.rs")).unwrap(),
            side: Side::Current,
            range: Some(LineRange { start: 2, end: 2 }),
            symbol: None,
            source_generation: "disk".into(),
            excerpt: None,
            provenance: None,
        };
        app.directives.entries.push(Entry {
            saved: StoredDirective {
                directive: Directive {
                    id: "d-1".into(),
                    kind: DirectiveKind::Fix,
                    location: location.clone(),
                    instruction: "Confirm the new name".into(),
                },
                status: DirectiveStatus::Open,
                evidence: None,
                original_location: None,
                delivery_version: 0,
            },
            attached: Some(location),
            rewritten: false,
        });
        keys(&mut app, "]cjj");
        named(&mut app, "side_by_side");
        named(&mut app, "toggle_sidebar");
        assert_eq!(app.focus, Pane::Sidebar);
        named(&mut app, "toggle_context");
        named(&mut app, "toggle_drawer");
        assert_eq!(app.focus, Pane::Drawer);
        let text = render(&app, 150, 25);
        for value in [
            "side by side",
            "[Pinned]",
            "Historical source",
            "Confirm the new name",
            "[needs fix]",
        ] {
            assert!(text.contains(value), "{value} missing in {text}");
        }
        let cursor = app.review.cursor();
        app.handle(Event::Resize(40, 12));
        assert_eq!(app.focus, Pane::Drawer);
        assert!(render(&app, 40, 12).contains("Confirm the new name"));
        app.handle(Event::Resize(150, 25));
        assert_eq!(app.focus, Pane::Drawer);
        assert_eq!(app.review.cursor(), cursor);
        keys(&mut app, "q");
        assert_eq!(app.focus, Pane::Main);
        assert!(!render(&app, 150, 25).contains("Confirm the new name"));
        named(&mut app, "focus_sidebar");
        keys(&mut app, "j");
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(
            app.review.cursor(),
            Cursor {
                file: 1,
                row: Row::File
            }
        );
    }

    #[test]
    fn large_risk_summary_drills_to_old_and_current_evidence_and_keeps_the_cursor() {
        let mut app = App::new("/demo", 105, 23);
        app.use_keys(crate::config::KeySet::Vim);
        app.settings.risk.summary_hunks = 120;
        let mut changes = (0..120)
            .map(|index| {
                change(
                    &format!("generated/doc-{index:03}.txt"),
                    "previous\n",
                    "updated\n",
                )
            })
            .collect::<Vec<_>>();
        changes.push(change(
            "src/api.rs",
            "pub fn api() -> u32 { 0 }\n",
            "pub fn api() -> u64 { 0 }\n",
        ));
        changes.push(change(
            "src/t.rs",
            "#[test]\nfn t() { assert!(true); }\n",
            "#[test]\nfn t() {}\n",
        ));
        load(&mut app, changes);
        let screen = render(&app, 105, 23);
        assert!(screen.contains("2 findings."));
        assert!(screen.contains("Weaker test"));
        assert!(screen.contains("Public interface"));
        assert!(screen.contains("No source rule for this type: 120"));
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        let cursor = app.review.cursor();
        assert_eq!(selected(&app), Some("fn t() { assert!(true); }\n"));
        named(&mut app, "risk_filter");
        assert_eq!(app.review.cursor(), cursor);
        let screen = render(&app, 105, 23);
        assert!(screen.contains("2 shown · 120 hidden"));
        assert!(!screen.contains("doc-000"));
        named(&mut app, "risk_resort");
        assert_eq!(app.review.cursor(), cursor);
        named(&mut app, "side_by_side");
        assert_eq!(app.review.cursor(), cursor);
        named(&mut app, "review_all");
        assert_eq!(app.review.cursor(), cursor);
        named(&mut app, "risk_summary");
        keys(&mut app, "j");
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(selected(&app), Some("pub fn api() -> u64 { 0 }\n"));
    }

    #[test]
    fn golden_unified_folds_scope_and_compact_width() {
        let mut app = App::new("/demo", 58, 14);
        app.use_keys(crate::config::KeySet::Vim);
        load(&mut app, sample());
        snapshot(
            &render(&app, 58, 14),
            include_str!("../../tests/fixtures/review/unified.txt"),
        );
        keys(&mut app, "]cjj");
        assert_eq!(selected(&app), Some("old λ\n"));
        named(&mut app, "review_file_scope");
        keys(&mut app, "za");
        assert_eq!(selected(&app), Some("old λ\n"));
        snapshot(
            &render(&app, 58, 14),
            include_str!("../../tests/fixtures/review/scoped-folded.txt"),
        );
        named(&mut app, "review_toggle_fold");
        assert_eq!(selected(&app), Some("old λ\n"));
        app.handle(Event::Resize(20, 10));
        snapshot(
            &render(&app, 20, 10),
            include_str!("../../tests/fixtures/review/narrow.txt"),
        );
        named(&mut app, "review_file_scope");
        keys(&mut app, "zm");
        let folded = render(&app, 20, 10);
        assert!(folded.contains("beta.bin"));
        assert!(!folded.contains("old λ"));
        keys(&mut app, "zR");
        assert!(render(&app, 20, 10).contains("old λ"));
    }

    #[test]
    fn a_selection_can_go_from_removed_to_added_lines() {
        for paired in [false, true] {
            let mut app = App::new("/demo", 140, 14);
            app.use_keys(crate::config::KeySet::Vim);
            load(&mut app, sample());
            if paired {
                named(&mut app, "side_by_side");
                named(&mut app, "review_base_column");
            }
            keys(&mut app, "]cjj");
            assert_eq!(selected(&app), Some("old λ\n"));
            keys(&mut app, "Vjj");
            let view = app.repository.as_ref().unwrap();
            if !paired {
                assert_eq!(selected(&app), Some("новая 東京\n"));
                // The comment belongs to the line that is still there.
                let (_, side, range) = app.review.source_range(&view.review).unwrap();
                assert_eq!((side, range.start, range.end), (Side::Current, 2, 2));
                let file = &view.review.files[app.review.cursor().file];
                let marked = |line: usize| {
                    let hunk = app.review.cursor().row.hunk().unwrap();
                    let row = Row::Line(hunk, line);
                    let cursor = Cursor {
                        row,
                        ..app.review.cursor()
                    };
                    app.review.in_selection(cursor, file)
                };
                assert_eq!(
                    [0, 1, 2, 3, 4].map(marked),
                    [false, true, true, true, false]
                );
                let update = app.handle(Event::Key(KeyEvent::new(
                    KeyCode::Char('y'),
                    KeyModifiers::NONE,
                )));
                let text = "old λ\nremove me\nновая 東京\n";
                assert!(matches!(update, crate::app::Update::Yank(copied) if copied == text));
                assert_eq!(app.mode, crate::app::Mode::Normal);
            } else {
                // The removed lines, and the line below them.
                let (_, side, range) = app.review.source_range(&view.review).unwrap();
                assert_eq!((side, range.start, range.end), (Side::Base, 2, 4));
            }
        }
    }

    #[test]
    fn a_search_opens_hidden_lines_in_the_order_of_the_file() {
        let mut app = App::new("/demo", 96, 20);
        app.use_keys(crate::config::KeySet::Vim);
        let line = |n: usize| match n {
            5 | 40 => format!("needle {n}\n"),
            _ => format!("line {n}\n"),
        };
        let before: String = (0..60).map(line).collect();
        let after = before.replace("line 20\n", "needle new\n");
        load(&mut app, vec![change("src.rs", &before, &after)]);
        keys(&mut app, "/needle");
        assert!(render(&app, 96, 20).contains("3 matches"));
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(selected(&app), Some("needle 5\n"));
        for expected in ["needle new\n", "needle 40\n", "needle 5\n"] {
            keys(&mut app, "n");
            assert_eq!(selected(&app), Some(expected));
        }
        for expected in ["needle 40\n", "needle new\n", "needle 5\n"] {
            keys(&mut app, "N");
            assert_eq!(selected(&app), Some(expected));
        }
    }

    #[test]
    fn a_blocked_accept_leads_to_its_comment() {
        use crate::{
            app::directives::Entry,
            packet::{Directive, DirectiveKind, LineRange, Location, RepoPath, Side},
            store::{DirectiveStatus, StoredDirective},
        };
        let mut app = App::new("/demo", 120, 25);
        app.use_keys(crate::config::KeySet::Vim);
        load(&mut app, sample());
        let location = Location {
            path: RepoPath::from_relative(std::path::Path::new("alpha.rs")).unwrap(),
            side: Side::Current,
            range: Some(LineRange { start: 2, end: 2 }),
            symbol: None,
            source_generation: "disk".into(),
            excerpt: None,
            provenance: None,
        };
        app.directives.entries.push(Entry {
            saved: StoredDirective {
                directive: Directive {
                    id: "d-1".into(),
                    kind: DirectiveKind::Fix,
                    location: location.clone(),
                    instruction: "Confirm the new name".into(),
                },
                status: DirectiveStatus::Open,
                evidence: None,
                original_location: None,
                delivery_version: 0,
            },
            attached: Some(location),
            rewritten: false,
        });
        keys(&mut app, "]cjja");
        let message = app.message().unwrap();
        assert_eq!(message.text, "An open Fix comment blocks this change.");
        let (label, action) = message.button.unwrap();
        assert_eq!(label, "Open");
        assert_eq!(action.command, crate::config::Command::DirectiveThread);
        assert_eq!(
            action.argument,
            crate::config::invocation::Argument::Text("d-1".into())
        );
    }

    #[test]
    fn enter_shows_and_hides_unchanged_lines_in_both_sets() {
        let mut app = App::new("/demo", 96, 20);
        let before: String = (0..12).map(|n| format!("line {n}\n")).collect();
        let after = before.replace("line 11\n", "new\n");
        load(&mut app, vec![change("src.rs", &before, &after)]);
        for (keys, show, hide) in [
            (crate::config::KeySet::Classic, "Enter show", "Enter hide"),
            (crate::config::KeySet::Vim, "zo show", "zc hide"),
        ] {
            app.use_keys(keys);
            key(&mut app, KeyCode::Home, KeyModifiers::CONTROL);
            while app.review.cursor().row.gap().is_none() {
                key(&mut app, KeyCode::Down, KeyModifiers::NONE);
            }
            assert!(render(&app, 96, 20).contains(show));
            key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
            let screen = render(&app, 96, 20);
            assert!(screen.contains("Unchanged lines shown"), "{screen}");
            assert!(screen.contains(hide) && screen.contains("line 3"));
            key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
            assert!(!render(&app, 96, 20).contains("line 3"));
        }
    }

    #[test]
    fn a_label_in_the_file_list_is_never_cut() {
        let mut app = App::new("/demo", 120, 20);
        app.use_keys(crate::config::KeySet::Vim);
        let test = |body: &str| format!("#[test]\nfn t() {{{body}}}\n");
        let changes = ["t.rs", "a_much_longer_name.rs"]
            .map(|name| change(name, &test(" assert!(true); "), &test("")));
        load(&mut app, changes.to_vec());
        named(&mut app, "toggle_sidebar");
        for width in [120, 100, 90, 80, 70] {
            app.handle(Event::Resize(width, 20));
            let screen = render(&app, width, 20);
            for row in screen.lines().filter(|row| row.contains(" [")) {
                let labels = row.matches('[').count();
                assert_eq!(labels, row.matches(']').count(), "{width}: {row}");
            }
        }
    }

    #[test]
    fn a_comment_note_uses_only_the_free_space() {
        let app = App::new("/demo", 80, 20);
        let note = |width| {
            let mut spans = vec![Span::raw("12345678")];
            super::append_note(&app, &mut spans, "Проверь границы", width, Style::new());
            spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
        };
        assert_eq!(note(20), "12345678");
        assert_eq!(note(24), "12345678  Проверь гран…");
        assert_eq!(note(40), "12345678  Проверь границы");
    }

    #[test]
    fn finishing_and_comparing_work_in_a_whole_file() {
        let mut app = App::new("/demo", 100, 14);
        load(&mut app, sample());
        app.explore.mode = crate::app::explore::MajorMode::Explore;
        for command in [
            crate::config::Command::ReviewRound,
            crate::config::Command::CompareAgainst,
            crate::config::Command::Compare,
        ] {
            assert!(app.command_available(command), "{command:?}");
        }
    }

    #[test]
    fn stable_refresh_keeps_screen_row_and_contextual_relocation() {
        let mut app = App::new("/demo", 96, 12);
        app.use_keys(crate::config::KeySet::Vim);
        let before = (0..20).map(|n| format!("line {n}\n")).collect::<String>();
        let after = before.replace("line 11\n", "selected λ\n");
        load(&mut app, vec![change("src.rs", &before, &after)]);
        keys(&mut app, "]cjjjjj");
        assert_eq!(selected(&app), Some("selected λ\n"));
        let cursor = app.review.cursor();
        let row = app.review.row_number(cursor).unwrap();
        let view = app.repository.as_ref().unwrap();
        let original_file = std::sync::Arc::clone(&view.review.files[0]);
        app.review.select_range(row, row + 1, &view.review);
        assert!(app.review.in_selection(cursor, &original_file));
        let original = render(&app, 96, 12);
        load(&mut app, vec![change("src.rs", &before, &after)]);
        assert_eq!(render(&app, 96, 12), original);
        assert!(std::sync::Arc::ptr_eq(
            &original_file,
            &app.repository.as_ref().unwrap().review.files[0]
        ));
        assert!(app.review.in_selection(cursor, &original_file));
        app.review.restore_cursor(cursor, 7);
        app.review.clear_selection();
        named(&mut app, "toggle_sidebar");
        assert_eq!(selected(&app), Some("selected λ\n"));
        named(&mut app, "focus_main");
        let shifted = format!("intro a\nintro b\n{after}");
        load(&mut app, vec![change("src.rs", &before, &shifted)]);
        assert_eq!(selected(&app), Some("selected λ\n"));
        assert_eq!(app.review.fallback, None);
        let missing = shifted.replace("selected λ\n", "replacement\n");
        load(&mut app, vec![change("src.rs", &before, &missing)]);
        assert!(render(&app, 96, 12).contains("Line changed · nearest change"));
        load(&mut app, vec![change("other.rs", "old\n", "new\n")]);
        assert!(render(&app, 96, 12).contains("File changed · nearest file"));
    }

    #[test]
    fn ambiguous_repeated_content_is_reported_as_a_fallback() {
        let mut app = App::new("/demo", 96, 12);
        app.use_keys(crate::config::KeySet::Vim);
        let base = "above\nkeep-before\nold\nkeep-after\nlower\n";
        let after = base.replace("old\n", "selected\n");
        load(&mut app, vec![change("repeat.rs", base, &after)]);
        keys(&mut app, "]cjjjj");
        assert_eq!(selected(&app), Some("selected\n"));
        let repeated = format!("{after}new divider\n{after}");
        load(&mut app, vec![change("repeat.rs", base, &repeated)]);
        assert_eq!(app.review.fallback, Some("Line changed · nearest change"));
    }

    #[test]
    fn large_stream_projects_only_its_window_and_keeps_navigation_available() {
        let mut app = App::new("/demo", 70, 11);
        app.use_keys(crate::config::KeySet::Vim);
        let changes = (0..2000)
            .rev()
            .map(|n| change(&format!("file-{n:04}.rs"), "old\n", "new\n"))
            .collect();
        load(&mut app, changes);
        assert_eq!(app.review.rows(5).count(), 5);
        assert!(render(&app, 70, 11).contains("file-0000.rs"));
        keys(&mut app, "G");
        assert!(render(&app, 70, 11).contains("file-1999.rs"));
        assert_eq!(app.review.cursor().file, 1999);
        key(&mut app, KeyCode::Char('u'), KeyModifiers::CONTROL);
        assert_eq!(app.review.cursor().row, Row::File);
        named(&mut app, "review_first");
        assert_eq!(app.review.cursor(), Cursor::default());
    }

    #[test]
    fn review_progress_counts_entire_comparison_across_folds_filters_and_refresh() {
        let mut app = App::new("/demo", 100, 24);
        app.use_keys(crate::config::KeySet::Vim);
        let changes = |after: &str| {
            let mut missing = change("z.rs", "old\n", "new\n");
            missing.kind = ChangeKind::Unavailable;
            missing.provenance.incomplete = true;
            missing.working = Some(FileVersion {
                mode: Some(FileMode::Regular),
                content: Content::Unavailable(crate::vcs::Unavailable::Unreadable),
            });
            vec![
                change("a.rs", "old\n", after),
                change("b.rs", "before\n", "after\n"),
                missing,
            ]
        };
        load(&mut app, changes("new\n"));
        keys(&mut app, "]ca");
        let progress = app.review.progress();
        assert_eq!(
            (
                progress.files,
                progress.hunks,
                progress.reviewed_files,
                progress.reviewed_hunks,
                progress.unavailable_files
            ),
            (3, 2, 1, 1, 1)
        );
        assert!(render(&app, 100, 24).contains("1 of 3 files"));
        named(&mut app, "review_file_scope");
        let limited = app.review.progress();
        assert_eq!(
            (
                limited.hidden_files,
                limited.hidden_hunks,
                limited.reviewed_hunks
            ),
            (2, 1, 1)
        );
        named(&mut app, "review_file_scope");
        let review = Arc::clone(&app.repository.as_ref().unwrap().review);
        app.review.filter_risk(
            &review,
            Some(crate::review::RiskFilter {
                rows: std::collections::BTreeMap::from([(
                    1,
                    std::collections::BTreeSet::from([0]),
                )]),
                order: None,
            }),
            20,
        );
        let filtered = app.review.progress();
        assert_eq!(
            (
                filtered.hidden_files,
                filtered.hidden_hunks,
                filtered.reviewed_hunks
            ),
            (2, 1, 1)
        );
        load(&mut app, changes("replaced\n"));
        assert_eq!(app.review.progress().reviewed_hunks, 0);
        named(&mut app, "messages");
        assert!(render(&app, 100, 24).contains("Messages"));
        key(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert!(app.modal.is_none());
    }

    #[test]
    fn acceptance_folds_and_reopens_a_changed_hunk() {
        let mut app = App::new("/demo", 72, 12);
        app.use_keys(crate::config::KeySet::Vim);
        load(&mut app, sample());
        keys(&mut app, "]ca]u");
        assert_eq!(app.review.cursor().file, 1);
        keys(&mut app, "gg");
        assert!(!render(&app, 72, 12).contains("[accepted]"));
        named(&mut app, "show_accepted");
        keys(&mut app, "gg");
        assert!(render(&app, 72, 12).contains("[accepted]"));
        keys(&mut app, "A");
        assert!(app.modal.is_none());
        keys(&mut app, "za]cza");
        assert!(render(&app, 72, 12).contains("новая"));
        load(&mut app, sample());
        assert!(render(&app, 72, 12).contains("[accepted]"));
        let mut changed = sample();
        changed[1].working = Some(version("same\nnew replacement\nend\n"));
        load(&mut app, changed);
        let view = render(&app, 72, 12);
        assert!(view.contains("new replacement"));
        assert!(!view.contains("[accepted]"));
    }

    #[test]
    fn accept_covers_a_selection_and_a_file_and_undo_takes_it_back() {
        use crate::app::{Update, directives::Request};
        let mut app = App::new("/demo", 100, 40);
        app.use_keys(crate::config::KeySet::Vim);
        let original = (0..60).map(|n| format!("line {n}\n")).collect::<String>();
        let current = original
            .replace("line 10\n", "first\n")
            .replace("line 30\n", "second\n")
            .replace("line 50\n", "third\n");
        load(&mut app, vec![change("long.rs", &original, &current)]);
        let ids: Vec<_> = {
            let view = app.repository.as_ref().unwrap();
            view.review.mark_ids(0).collect()
        };
        let marked = |update| match update {
            Update::Directive(Request::Mark { ids, accept, .. }) => (ids, accept),
            other => panic!("{other:?}"),
        };
        let press =
            |app: &mut App, code| app.handle(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
        keys(&mut app, "]cjV]cj");
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        let update = press(&mut app, KeyCode::Char('a'));
        assert_eq!(marked(update), (ids[..2].to_vec(), true));
        assert_eq!(app.mode, crate::app::Mode::Normal);
        // The store answers later, so these marks are repeated by hand.
        app.directives.marks = ids[..2]
            .iter()
            .map(|id| crate::store::ReviewMark {
                hunk_id: id.clone(),
                state: crate::store::ReviewState::Accepted,
            })
            .collect();
        keys(&mut app, "gg");
        let update = press(&mut app, KeyCode::Char('a'));
        assert_eq!(marked(update), (ids.clone(), true));
        assert!(app.review.accepted(app.review.cursor()));
        // Undo leaves alone what was accepted before.
        let update = press(&mut app, KeyCode::Char('u'));
        assert_eq!(marked(update), (ids[2..].to_vec(), false));
        let update = press(&mut app, KeyCode::Char('u'));
        assert_eq!(marked(update), (ids[..2].to_vec(), false));
        keys(&mut app, "u");
        assert!(render(&app, 100, 40).contains("Nothing to undo"));
    }

    #[test]
    fn cursor_follows_a_rename_and_hunk_motions_keep_source_positions() {
        let mut app = App::new("/demo", 78, 13);
        app.use_keys(crate::config::KeySet::Vim);
        let before = (0..32).map(|n| format!("line {n}\n")).collect::<String>();
        let after = before
            .replace("line 4\n", "first replacement\n")
            .replace("line 24\n", "second replacement\n");
        load(&mut app, vec![change("before.rs", &before, &after)]);
        keys(&mut app, "]c]cjjjj");
        assert_eq!(selected(&app), Some("line 24\n"));
        let mut renamed = change("after.rs", &before, &after);
        renamed.kind = ChangeKind::Renamed;
        renamed.renamed_from = Some("before.rs".into());
        load(&mut app, vec![renamed]);
        assert_eq!(selected(&app), Some("line 24\n"));
        assert!(render(&app, 78, 13).contains("after.rs"));
        assert_eq!(app.review.fallback, None);
        keys(&mut app, "[c[c");
        assert_eq!(app.review.cursor().row, Row::Hunk(0));
    }

    #[test]
    fn uses_raw_line_endings_and_describes_unavailable_entries() {
        let mut app = App::new("/demo", 82, 16);
        app.use_keys(crate::config::KeySet::Vim);
        let mut unavailable = change("sparse.rs", "", "");
        unavailable.kind = ChangeKind::Unavailable;
        unavailable.provenance.incomplete = true;
        unavailable.working.as_mut().unwrap().content =
            Content::Unavailable(crate::vcs::Unavailable::Sparse);
        load(
            &mut app,
            vec![
                unavailable,
                change("endings.rs", "old\r\nfinish", "old\nfinish\n"),
            ],
        );
        let text = render(&app, 82, 16);
        assert!(text.contains("old\\r"));
        assert!(text.contains("finish [no newline]"));
        assert!(text.contains("sparse path"));
    }
}
