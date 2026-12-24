// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use unicode_segmentation::UnicodeSegmentation;

use super::{
    App, Pane,
    caret::{cell_width, line_text},
    explore::MajorMode,
};
use crate::review::{Row, Side};

#[derive(Clone, Copy, Default)]
struct Horizontal {
    left: usize,
    // Explicit viewport scrolling persists until a source move or resize.
    manual: bool,
    caret: usize,
    width: u16,
}

#[derive(Default)]
pub(crate) struct State {
    explore: Horizontal,
    review: [Horizontal; 2],
    context: [Horizontal; 2],
    context_top: usize,
    pub(super) manual_vertical: bool,
    context_manual: Option<usize>,
}

impl State {
    fn slot(&self, pane: Pane, side: Side, explore: bool) -> Horizontal {
        match pane {
            Pane::Context => self.context[side.index()],
            Pane::Main if explore => self.explore,
            _ => self.review[side.index()],
        }
    }

    fn slot_mut(&mut self, pane: Pane, side: Side, explore: bool) -> &mut Horizontal {
        match pane {
            Pane::Context => &mut self.context[side.index()],
            Pane::Main if explore => &mut self.explore,
            _ => &mut self.review[side.index()],
        }
    }
}

fn reveal(previous: Horizontal, caret: usize, glyph: usize, width: u16, margin: u16) -> Horizontal {
    let usable = usize::from(width.max(1));
    let margin = usize::from(margin)
        .max(1)
        .min(usable.saturating_sub(glyph) / 2);
    let manual = previous.manual && previous.caret == caret && previous.width == width;
    let mut left = previous.left;
    if !manual {
        if caret < left.saturating_add(margin) {
            left = caret.saturating_sub(margin);
        } else if caret.saturating_add(glyph).saturating_add(margin) > left.saturating_add(usable) {
            left = caret
                .saturating_add(glyph)
                .saturating_add(margin)
                .saturating_sub(usable);
        }
    }
    Horizontal {
        left,
        manual,
        caret,
        width,
    }
}

impl App {
    pub(crate) fn source_number(&self, line: usize, active: usize) -> String {
        if self.settings.reading.relative_numbers && line != active {
            line.abs_diff(active).to_string()
        } else {
            (line + 1).to_string()
        }
    }

    pub(crate) fn review_number(&self, file: usize, side: Side, number: u32) -> String {
        let cursor = self.review.cursor();
        let active = (cursor.file == file)
            .then(|| {
                let Row::Line(hunk, line) = cursor.row else {
                    return None;
                };
                let row = self
                    .repository
                    .as_ref()?
                    .review
                    .files
                    .get(file)?
                    .hunks
                    .get(hunk)?
                    .lines
                    .get(line)?;
                if side == Side::Base {
                    row.base
                } else {
                    row.current
                }
            })
            .flatten();
        self.source_number(number as usize, active.unwrap_or(number) as usize)
    }

    fn reading_side(&self, pane: Pane) -> Option<Side> {
        match pane {
            Pane::Context => self.auxiliary.context.as_ref().map(|source| source.side()),
            Pane::Main if self.explore.mode == MajorMode::Explore => Some(Side::Current),
            Pane::Main => {
                let cursor = self.review.cursor();
                let Row::Line(hunk, row) = cursor.row else {
                    return None;
                };
                let file = self.repository.as_ref()?.review.files.get(cursor.file)?;
                Some(
                    self.review
                        .line_side(*file.hunks.get(hunk)?.lines.get(row)?),
                )
            }
            _ => None,
        }
    }

    pub(crate) fn paired_prefix_width(&self, cursor: crate::review::Cursor, side: Side) -> u16 {
        let number = self.repository.as_ref().and_then(|view| {
            let Row::Line(hunk, row) = cursor.row else {
                return None;
            };
            let line = view
                .review
                .files
                .get(cursor.file)?
                .hunks
                .get(hunk)?
                .lines
                .get(row)?;
            if side == Side::Base {
                line.base
            } else {
                line.current
            }
        });
        let digits = number.map_or(4, |number| {
            self.review_number(cursor.file, side, number).len().max(4)
        });
        (digits + 4) as u16
    }

    pub(crate) fn source_code_width(&self, pane: Pane, side: Side) -> u16 {
        let width = self.layout().content(pane).width;
        match pane {
            Pane::Context => width.saturating_sub(6),
            Pane::Main if self.explore.mode == MajorMode::Explore => {
                let digits = self
                    .explore
                    .document
                    .as_ref()
                    .map_or(1, |doc| doc.len().to_string().len());
                width.saturating_sub(digits as u16 + 4)
            }
            Pane::Main if self.review.paired() => {
                let left = width.saturating_sub(1) / 2;
                let width = if side == Side::Base {
                    left
                } else {
                    width.saturating_sub(left + 1)
                };
                width.saturating_sub(self.paired_prefix_width(self.review.cursor(), side))
            }
            Pane::Main => {
                if width >= 24 {
                    let cursor = self.review.cursor();
                    let left = self.paired_prefix_width(cursor, Side::Base);
                    let right = self.paired_prefix_width(cursor, Side::Current);
                    width.saturating_sub(left + right - 1)
                } else {
                    let cursor = self.review.cursor();
                    let number = self
                        .repository
                        .as_ref()
                        .and_then(|view| {
                            let Row::Line(hunk, row) = cursor.row else {
                                return None;
                            };
                            let line = view
                                .review
                                .files
                                .get(cursor.file)?
                                .hunks
                                .get(hunk)?
                                .lines
                                .get(row)?;
                            line.current
                                .or(line.base)
                                .map(|line| (line + 1).to_string().len())
                        })
                        .unwrap_or(1);
                    width.saturating_sub(number as u16 + 4)
                }
            }
            _ => 0,
        }
    }

    fn horizontal(&self, pane: Pane, side: Side, width: u16) -> Horizontal {
        let previous = self
            .reading_view
            .slot(pane, side, self.explore.mode == MajorMode::Explore);
        if self.reading_side(pane) != Some(side) {
            return previous;
        }
        let Some(text) = self.source_line_in(pane) else {
            return previous;
        };
        let caret = self.caret_for(pane);
        let column = caret.actual_column(text);
        let glyph = line_text(text)[caret.byte(text)..]
            .graphemes(true)
            .next()
            .map_or(1, cell_width);
        reveal(
            previous,
            column,
            glyph,
            width,
            self.settings.reading.sidescrolloff,
        )
    }

    pub(crate) fn source_left(&self, pane: Pane, side: Side) -> usize {
        if self.settings.reading.wrap {
            0
        } else {
            self.horizontal(pane, side, self.source_code_width(pane, side))
                .left
        }
    }

    pub(super) fn sync_source_viewports(&mut self) {
        let manual_vertical = std::mem::take(&mut self.reading_view.manual_vertical);
        if !manual_vertical && self.modal.is_none() && self.pane_visible(Pane::Main) {
            let height = self.review_height();
            let margin = usize::from(self.settings.reading.scrolloff);
            match self.explore.mode {
                MajorMode::Review => self.review.fit_margin(height, margin),
                MajorMode::Explore => self.explore.fit_margin(height, margin),
            }
        }
        if self.pane_visible(Pane::Context) {
            self.reading_view.context_top = self.context_top();
        }
        for pane in [Pane::Main, Pane::Context] {
            if self.pane_visible(pane)
                && let Some(side) = self.reading_side(pane)
            {
                let width = self.source_code_width(pane, side);
                let state = self.horizontal(pane, side, width);
                *self
                    .reading_view
                    .slot_mut(pane, side, self.explore.mode == MajorMode::Explore) = state;
            }
        }
    }

    pub(super) fn scroll_source_horizontal(&mut self, right: bool) {
        let pane = self.focus;
        let Some(side) = self.reading_side(pane) else {
            return;
        };
        let width = self.source_code_width(pane, side);
        let mut state = self.horizontal(pane, side, width);
        let max = self.source_line_in(pane).map_or(0, |text| {
            line_text(text)
                .graphemes(true)
                .map(cell_width)
                .sum::<usize>()
                .saturating_sub(1)
        });
        state.left = if right {
            state.left.saturating_add(1).min(max)
        } else {
            state.left.saturating_sub(1)
        };
        state.manual = true;
        *self
            .reading_view
            .slot_mut(pane, side, self.explore.mode == MajorMode::Explore) = state;
    }

    pub(crate) fn context_top(&self) -> usize {
        let count = self
            .auxiliary
            .context
            .as_ref()
            .map_or(0, |source| source.len());
        let height = usize::from(
            self.layout()
                .content(Pane::Context)
                .height
                .saturating_sub(2),
        )
        .max(1);
        let selected = self.auxiliary.context_line;
        let margin = if self.reading_view.context_manual == Some(selected) {
            0
        } else {
            usize::from(self.settings.reading.scrolloff).min((height - 1) / 2)
        };
        self.reading_view
            .context_top
            .min(selected.saturating_sub(margin))
            .max(selected.saturating_add(margin).saturating_sub(height - 1))
            .min(count.saturating_sub(height))
    }

    pub(super) fn scroll_source_vertical(&mut self, delta: isize) {
        self.reading_view.manual_vertical = true;
        let height = self.review_height();
        match self.focus {
            Pane::Main if self.explore.mode == MajorMode::Review => {
                self.review.scroll(delta, height)
            }
            Pane::Main => self.explore.scroll(delta, height),
            Pane::Context => {
                let height = usize::from(
                    self.layout()
                        .content(Pane::Context)
                        .height
                        .saturating_sub(2),
                )
                .max(1);
                let count = self
                    .auxiliary
                    .context
                    .as_ref()
                    .map_or(0, |source| source.len());
                let top = self
                    .context_top()
                    .saturating_add_signed(delta)
                    .min(count.saturating_sub(height));
                self.reading_view.context_top = top;
                self.auxiliary.context_line = self
                    .auxiliary
                    .context_line
                    .clamp(top, top + height - 1)
                    .min(count.saturating_sub(1));
                self.reading_view.context_manual = Some(self.auxiliary.context_line);
            }
            _ => {}
        }
    }

    pub(super) fn recenter_source(&mut self) {
        self.reading_view.manual_vertical = true;
        let height = self.review_height();
        match self.focus {
            Pane::Main if self.explore.mode == MajorMode::Explore => self.explore.recenter(height),
            Pane::Main => self.review.recenter(height),
            Pane::Context => {
                let height = usize::from(
                    self.layout()
                        .content(Pane::Context)
                        .height
                        .saturating_sub(2),
                );
                self.reading_view.context_top =
                    self.auxiliary.context_line.saturating_sub(height / 2);
                self.reading_view.context_manual = None;
            }
            _ => {}
        }
    }
}

/// A visual row begins at a grapheme boundary in the original document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Segment {
    pub byte: usize,
    pub column: usize,
}

pub(crate) fn segments(text: &str, width: u16) -> Vec<Segment> {
    let width = usize::from(width.max(1));
    let mut starts = vec![Segment::default()];
    let mut column = 0usize;
    for (byte, grapheme) in line_text(text).grapheme_indices(true) {
        let size = cell_width(grapheme);
        let start = starts.last().expect("at least one row").column;
        if column > start && column + size > start + width {
            starts.push(Segment { byte, column });
        }
        column += size;
    }
    starts
}

pub(crate) fn segment_at(starts: &[Segment], column: usize) -> usize {
    starts
        .partition_point(|start| start.column <= column)
        .saturating_sub(1)
}

#[derive(Clone)]
pub(crate) struct VisualRow<T> {
    pub source: T,
    pub segment: usize,
    pub selected: bool,
}

/// Select display rows while keeping the logical caret visible. A slice of a
/// long source line may occupy the entire viewport. No logical row is changed.
pub(crate) fn visual_rows<T: Clone>(
    groups: impl IntoIterator<Item = (T, usize, Option<usize>)>,
    height: usize,
) -> Vec<VisualRow<T>> {
    use std::collections::VecDeque;
    if height == 0 {
        return Vec::new();
    }
    let mut rows = VecDeque::with_capacity(height);
    let mut selected_seen = false;
    for (source, count, selected) in groups {
        let first = if selected_seen {
            0
        } else {
            selected
                .unwrap_or(count.saturating_sub(1))
                .saturating_sub(height - 1)
        };
        if first > 0 {
            rows.clear();
        }
        for segment in first..count {
            if rows.len() == height {
                if selected_seen {
                    return rows.into();
                }
                rows.pop_front();
            }
            let active = selected == Some(segment);
            rows.push_back(VisualRow {
                source: source.clone(),
                segment,
                selected: active,
            });
            selected_seen |= active;
        }
    }
    rows.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrolling_retains_its_offset_until_the_margin_is_crossed() {
        let first = reveal(Horizontal::default(), 20, 1, 10, 2);
        assert_eq!(first.left, 13);
        assert_eq!(reveal(first, 19, 1, 10, 2).left, first.left);
        assert_eq!(reveal(first, 14, 1, 10, 2).left, 12);
        let manual = Horizontal {
            left: 3,
            manual: true,
            ..first
        };
        assert_eq!(reveal(manual, 20, 1, 10, 2).left, 3);
        assert_eq!(reveal(manual, 21, 1, 10, 2).left, 14);
    }

    #[test]
    fn wrapping_retains_cluster_boundaries_and_selects_the_visible_segment() {
        let starts = segments("a\t界e\u{301}x\n", 5);
        assert_eq!(
            starts.iter().map(|start| start.column).collect::<Vec<_>>(),
            vec![0, 5]
        );
        assert_eq!(segment_at(&starts, 5), 1);
        assert_eq!(
            segments("a\t界e\u{301}x\n", 4)
                .iter()
                .map(|start| start.column)
                .collect::<Vec<_>>(),
            vec![0, 1, 5]
        );
        let rows = visual_rows([(0, 1, None), (1, 100_000, Some(99_995)), (2, 1, None)], 4);
        assert_eq!(rows.len(), 4);
        assert!(
            rows.iter()
                .any(|row| row.source == 1 && row.segment == 99_995 && row.selected)
        );
    }
}
