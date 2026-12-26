// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::Path,
    sync::Arc,
};

use tokio_util::sync::CancellationToken;

use super::model::{File, Hunk, HunkId, PairedLines, Review, ReviewLine, Side};
use crate::{
    packet::LineRange,
    store::{ReviewMark, ReviewState},
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Cursor {
    pub file: usize,
    pub row: Row,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Row {
    #[default]
    File,
    Detail,
    Hunk(usize),
    Line(usize, usize),
    Gap(usize),
    Context(usize, usize),
}

impl Row {
    pub(crate) fn hunk(self) -> Option<usize> {
        match self {
            Self::Hunk(hunk) | Self::Line(hunk, _) => Some(hunk),
            _ => None,
        }
    }

    pub(crate) fn gap(self) -> Option<usize> {
        match self {
            Self::Gap(gap) | Self::Context(gap, _) => Some(gap),
            _ => None,
        }
    }

    pub(crate) fn is_source(self) -> bool {
        matches!(self, Self::Line(_, _) | Self::Context(_, _))
    }
}

/// Where a row is in its review, also when it is hidden.
fn order(cursor: Cursor) -> (usize, usize, usize) {
    let (section, line) = match cursor.row {
        Row::File | Row::Detail => (0, 0),
        Row::Gap(gap) => (2 * gap + 1, 0),
        Row::Context(gap, line) => (2 * gap + 1, line),
        Row::Hunk(hunk) => (2 * hunk + 2, 0),
        Row::Line(hunk, line) => (2 * hunk + 2, line),
    };
    (cursor.file, section, line)
}

/// Regex matches resolve to the grapheme positions a source caret can occupy.
pub(crate) fn search_positions<'a>(
    pattern: &'a regex::Regex,
    text: &'a str,
) -> impl Iterator<Item = usize> + 'a {
    use unicode_segmentation::UnicodeSegmentation;
    let text = text.strip_suffix('\n').unwrap_or(text);
    let mut graphemes = text.grapheme_indices(true).peekable();
    let mut current = 0;
    let mut previous = None;
    pattern.find_iter(text).filter_map(move |found| {
        while graphemes
            .peek()
            .is_some_and(|(start, _)| *start <= found.start())
        {
            current = graphemes.next().expect("peeked grapheme").0;
        }
        if previous == Some(current) {
            return None;
        }
        previous = Some(current);
        Some(current)
    })
}

impl File {
    pub(crate) fn row_line(&self, row: Row) -> Option<ReviewLine> {
        match row {
            Row::Line(hunk, line) => self.hunks.get(hunk)?.lines.get(line).copied(),
            Row::Context(gap, offset) => self.gap(gap)?.line(offset),
            _ => None,
        }
    }

    /// The line of the current file to read for a review row.
    pub(crate) fn current_line(&self, row: Row) -> u32 {
        let last = (self.source_line_count(Side::Current) as u32).saturating_sub(1);
        let first_change = |hunk: &super::Hunk| {
            self.current_changes()
                .iter()
                .find(|change| change.lines.start >= hunk.current.start)
                .map_or(hunk.current.start, |change| change.lines.start)
        };
        let line = match row {
            Row::Line(hunk, line) => self.hunks.get(hunk).and_then(|hunk| {
                // A removed line leads to the one that follows it.
                hunk.lines
                    .get(line..)?
                    .iter()
                    .find_map(|line| line.current)
                    .or(Some(hunk.current.end))
            }),
            Row::Context(..) => self.row_line(row).and_then(|line| line.current),
            Row::Gap(gap) => self.gap(gap).map(|gap| gap.current.start),
            Row::Hunk(hunk) => self.hunks.get(hunk).map(first_change),
            _ => self.hunks.first().map(first_change),
        };
        line.unwrap_or_default().min(last)
    }

    pub(crate) fn row_for_source(&self, side: Side, number: u32) -> Option<Row> {
        let line = self.hunks.iter().enumerate().find_map(|(hunk, item)| {
            item.lines.iter().position(|row| match side { Side::Base => row.base, Side::Current => row.current } == Some(number)).map(|line| Row::Line(hunk, line))
        });
        line.or_else(|| {
            (0..=self.hunks.len()).find_map(|index| {
                let gap = self.gap(index)?;
                let range = match side {
                    Side::Base => gap.base,
                    Side::Current => gap.current,
                };
                range
                    .contains(&number)
                    .then(|| Row::Context(index, (number - range.start) as usize))
            })
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Motion {
    Up,
    Down,
    HalfUp,
    HalfDown,
    First,
    Last,
    PreviousHunk,
    NextHunk,
    PreviousUnreviewed,
    NextUnreviewed,
    FileScope,
    ToggleFold,
    FoldAll,
    UnfoldAll,
    AcceptHunk,
    AcceptFile,
}

#[derive(Clone, Copy, Default)]
struct Mark {
    folded: bool,
    accepted: bool,
}

fn restore_saved_mark(mark: &mut Mark, accepted: bool) {
    if mark.accepted != accepted {
        *mark = Mark {
            accepted,
            folded: accepted,
        };
    }
}

struct FileMarks {
    file: Mark,
    hunks: Vec<Mark>,
}

impl FileMarks {
    fn new(file: &File) -> Self {
        Self {
            file: Mark::default(),
            hunks: vec![Mark::default(); file.hunks.len()],
        }
    }

    fn accepted(&self) -> bool {
        if self.hunks.is_empty() {
            self.file.accepted
        } else {
            self.hunks.iter().all(|mark| mark.accepted)
        }
    }
}

struct SourceSelection {
    start: usize,
    end: usize,
    origin: usize,
    side: Side,
}

#[derive(Clone, Copy)]
struct SourceObject {
    file: usize,
    side: Side,
    range: LineRange,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RiskFilter {
    pub rows: BTreeMap<usize, BTreeSet<usize>>,
    pub order: Option<Vec<usize>>,
}

impl RiskFilter {
    fn contains(&self, cursor: Cursor) -> bool {
        self.rows
            .get(&cursor.file)
            .is_some_and(|hunks| cursor.row.hunk().is_none_or(|hunk| hunks.contains(&hunk)))
    }

    pub(crate) fn hunk_count(&self) -> usize {
        self.rows.values().map(BTreeSet::len).sum()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Progress {
    pub files: usize,
    pub reviewed_files: usize,
    pub hunks: usize,
    pub reviewed_hunks: usize,
    pub unavailable_files: usize,
    pub hidden_files: usize,
    pub hidden_hunks: usize,
}

#[derive(Default)]
pub(crate) struct ReviewView {
    cursor: Cursor,
    top: usize,
    single_file: bool,
    marks: Vec<FileMarks>,
    progress: Progress,
    projection: Projection,
    paired: bool,
    column: Side,
    pub fallback: Option<&'static str>,
    selection: Option<SourceSelection>,
    object: Option<SourceObject>,
    risk_filter: Option<RiskFilter>,
    risk_fallback: Option<(Cursor, Cursor)>,
    expanded_gaps: HashMap<(usize, usize), GapExpansion>,
    show_accepted: bool,
    /// An accepted change that a jump shows although the others are hidden.
    revealed: Option<Cursor>,
    /// Changes whenever other rows may be visible.
    version: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GapAction {
    Toggle,
    Expand,
    Collapse,
    All,
}

#[derive(Clone, Copy, Debug, Default)]
struct GapExpansion {
    leading: usize,
    trailing: usize,
}

impl ReviewView {
    pub(crate) fn update(&mut self, old: Option<&Review>, next: &Review, height: usize) {
        let lines_above = self.position().unwrap_or_default().saturating_sub(self.top);
        let mut marks: Vec<_> = next.files.iter().map(|file| FileMarks::new(file)).collect();
        self.fallback = None;
        let previous_selection = self.selection.take();
        self.risk_filter = None;
        self.risk_fallback = None;
        self.revealed = None;
        let old_gaps = std::mem::take(&mut self.expanded_gaps);
        let object = self.object.take();
        let mut mapped_range = None;
        if let Some(old) = old {
            let paths = FilePaths::new(old, next);
            for ((file, gap), expansion) in old_gaps {
                if let Some(previous) = old.files.get(file)
                    && let Some(mapped) = paths.find(previous)
                    && same_sources(previous, &next.files[mapped])
                    && previous.gap(gap) == next.files[mapped].gap(gap)
                {
                    self.expanded_gaps.insert((mapped, gap), expansion);
                }
            }
            self.object = object.and_then(|mut object| {
                let file = old.files.get(object.file)?;
                let index = paths.find(file)?;
                let unchanged = file.source_identity(object.side).is_some_and(|identity| {
                    next.files[index].source_identity(object.side) == Some(identity)
                });
                object.file = index;
                unchanged.then_some(object)
            });
            mapped_range = previous_selection.as_ref().and_then(|selection| {
                let anchor = |row| {
                    let cursor = self.projection.at(row - 1, selection.side);
                    let (cursor, fallback) = remap(old, next, &paths, cursor);
                    fallback.is_none().then_some(cursor)
                };
                Some((
                    anchor(selection.start)?,
                    anchor(selection.end)?,
                    anchor(selection.origin)?,
                    selection.side,
                ))
            });
            for (file, previous) in old.files.iter().zip(&self.marks) {
                if !previous.file.folded
                    && !previous.file.accepted
                    && !previous
                        .hunks
                        .iter()
                        .any(|mark| mark.folded || mark.accepted)
                {
                    continue;
                }
                if let Some(index) = paths.find(file) {
                    restore_marks(file, previous, &next.files[index], &mut marks[index]);
                }
            }
            (self.cursor, self.fallback) = remap(old, next, &paths, self.cursor);
        } else {
            self.cursor = Cursor::default();
            self.single_file = false;
        }
        self.marks = marks;
        self.rebuild(next);
        self.restore_selection(mapped_range, next);
        if (self.selection.is_none() && previous_selection.is_some()
            || self.object.is_none() && object.is_some())
            && self.fallback.is_none()
        {
            self.fallback = Some("Selection changed · range cleared");
        }
        self.top = self
            .position()
            .unwrap_or_default()
            .saturating_sub(lines_above);
        self.fit(height);
    }

    fn restore_selection(
        &mut self,
        anchors: Option<(Cursor, Cursor, Cursor, Side)>,
        review: &Review,
    ) {
        if let Some((start, end, origin, side)) = anchors
            && self.projection.accepts(start)
            && self.projection.accepts(end)
            && let (Some(start), Some(end)) = (self.row_number(start), self.row_number(end))
            && let Some(origin) = self.row_number(origin)
            && self.selection_side(start, end, review) == Some(side)
        {
            self.selection = Some(SourceSelection {
                start: start.min(end),
                end: start.max(end),
                origin,
                side,
            });
        }
    }

    pub(crate) fn set_paired(&mut self, review: &Review, paired: bool, height: usize) {
        if self.paired == paired {
            self.fit(height);
            return;
        }
        let lines_above = self.position().unwrap_or_default().saturating_sub(self.top);
        let anchors = self.selection.take().map(|selection| {
            let at = |row| self.projection.at(row - 1, selection.side);
            (
                at(selection.start),
                at(selection.end),
                at(selection.origin),
                selection.side,
            )
        });
        if let Some((_, _, _, side)) = anchors {
            self.column = side;
        } else if paired
            && let Some(file) = review.files.get(self.cursor.file)
            && let Some(line) = file.row_line(self.cursor.row)
        {
            self.column = self.line_side(line);
        }
        self.paired = paired;
        self.rebuild(review);
        self.restore_selection(anchors, review);
        self.top = self
            .position()
            .unwrap_or_default()
            .saturating_sub(lines_above);
        self.fit(height);
    }

    pub(crate) fn paired(&self) -> bool {
        self.paired
    }

    pub(crate) fn column(&self) -> Side {
        self.column
    }

    pub(crate) fn choose_column(&mut self, side: Side) {
        self.column = side;
        if self.paired
            && let Some(row) = self.position()
        {
            self.cursor = self.projection.at(row, side);
        }
        self.clear_selection();
    }

    pub(crate) fn line_side(&self, line: ReviewLine) -> Side {
        if line.current.is_none() || (self.column == Side::Base && line.base.is_some()) {
            Side::Base
        } else {
            Side::Current
        }
    }

    pub(crate) fn paired_cursors(&self, cursor: Cursor) -> Option<[Option<Cursor>; 2]> {
        self.paired
            .then(|| self.projection.paired_cursors(cursor))
            .flatten()
    }

    pub(crate) fn row_number(&self, cursor: Cursor) -> Option<usize> {
        self.projection.position(cursor).map(|row| row + 1)
    }

    /// A hidden line has the row of the block that hides it.
    fn shows(&self, cursor: Cursor) -> bool {
        self.projection.position(cursor).is_some_and(|row| {
            [Side::Current, Side::Base]
                .into_iter()
                .any(|side| self.projection.at(row, side) == cursor)
        })
    }

    pub(crate) fn contains_row(&self, row: usize) -> bool {
        row != 0 && row <= self.projection.len
    }

    pub(crate) fn can_select(&self, start: usize, end: usize, review: &Review) -> bool {
        self.selection_side(start, end, review).is_some()
    }

    fn selection_side(&self, start: usize, end: usize, review: &Review) -> Option<Side> {
        if !self.contains_row(start) || !self.contains_row(end) {
            return None;
        }
        let start = self.projection.at(start - 1, self.column);
        let end = self.projection.at(end - 1, self.column);
        if start.file != end.file {
            return None;
        }
        let file = &review.files[start.file];
        let first = file.row_line(start.row)?;
        let last = file.row_line(end.row)?;
        let base = first.base.is_some() && last.base.is_some();
        let current = first.current.is_some() && last.current.is_some();
        // From a removed to an added line both sides are in it. The comment goes
        // to the lines that are still there.
        Some(if base && (self.column == Side::Base || !current) {
            Side::Base
        } else {
            Side::Current
        })
    }

    /// The lines of the selected rows, from top to bottom.
    fn selected_lines<'a>(
        &'a self,
        file: &'a File,
        selected: &SourceSelection,
    ) -> impl DoubleEndedIterator<Item = ReviewLine> + 'a {
        let side = selected.side;
        (selected.start - 1..selected.end)
            .filter_map(move |row| file.row_line(self.projection.at(row, side).row))
    }

    /// The text of the selected rows of both sides.
    pub(crate) fn selected_text(&self, review: &Review) -> Option<String> {
        let file = review.files.get(self.cursor.file)?;
        let lines = self.selected_lines(file, self.selection.as_ref()?);
        Some(lines.map(|line| file.text(line)).collect())
    }

    /// Whether the selection goes from one side of a change to the other.
    fn selects_both_sides(&self, file: &File) -> bool {
        self.selection.as_ref().is_some_and(|selected| {
            [selected.start, selected.end].into_iter().any(|row| {
                file.row_line(self.projection.at(row - 1, selected.side).row)
                    .is_some_and(|line| match selected.side {
                        Side::Base => line.base.is_none(),
                        Side::Current => line.current.is_none(),
                    })
            })
        })
    }

    pub(crate) fn select_row(&mut self, row: usize) {
        self.cursor = self.projection.at(row - 1, self.column);
        self.clear_selection();
        self.fallback = None;
    }

    pub(crate) fn select_range(&mut self, start: usize, end: usize, review: &Review) {
        if let Some(side) = self.selection_side(start, end, review) {
            self.select_row(end);
            self.selection = Some(SourceSelection {
                start: start.min(end),
                end: start.max(end),
                origin: start,
                side,
            });
        }
    }

    pub(crate) fn in_selection(&self, cursor: Cursor, file: &File) -> bool {
        if let Some(object) = &self.object {
            if cursor.file != object.file {
                return false;
            }
            let Some(line) = file.row_line(cursor.row) else {
                return false;
            };
            let number = match object.side {
                Side::Base => line.base,
                Side::Current => line.current,
            };
            return number
                .is_some_and(|line| (object.range.start..=object.range.end).contains(&(line + 1)));
        }
        let (Some(selection), Some(line)) = (&self.selection, file.row_line(cursor.row)) else {
            return false;
        };
        let matches_side = match selection.side {
            Side::Base => line.base.is_some(),
            Side::Current => line.current.is_some(),
        };
        (matches_side || self.selects_both_sides(file))
            && self
                .row_number(cursor)
                .is_some_and(|row| (selection.start..=selection.end).contains(&row))
    }

    pub(crate) fn selected_in_column(&self, cursor: Cursor, file: &File, side: Side) -> bool {
        (self
            .selection
            .as_ref()
            .is_some_and(|selection| selection.side == side)
            || self.object.is_some_and(|object| object.side == side))
            && self.in_selection(cursor, file)
    }

    pub(crate) fn clear_selection(&mut self) {
        self.selection = None;
        self.object = None;
    }

    pub(crate) fn scroll(&mut self, delta: isize, height: usize) {
        let height = height.max(1);
        let Some(position) = self.position() else {
            return;
        };
        self.top = self
            .window(height)
            .0
            .saturating_add_signed(delta)
            .min(self.projection.len.saturating_sub(height));
        let bottom = self
            .top
            .saturating_add(height - 1)
            .min(self.projection.len - 1);
        if position < self.top || position > bottom {
            self.cursor = self
                .projection
                .at(position.clamp(self.top, bottom), self.column);
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.projection.files.is_empty()
    }

    pub(crate) fn restore_cursor(&mut self, cursor: Cursor, height: usize) {
        if self.projection.position(cursor).is_some() && self.projection.accepts(cursor) {
            self.cursor = cursor;
            self.fit(height);
        }
    }

    pub(crate) fn reveal(&mut self, review: &Review, cursor: Cursor, side: Side, height: usize) {
        if self
            .risk_filter
            .as_ref()
            .is_some_and(|filter| cursor.row.gap().is_some() || !filter.contains(cursor))
        {
            self.risk_filter = None;
            self.risk_fallback = None;
        }
        let marks = &mut self.marks[cursor.file];
        marks.file.folded = false;
        if let Some(hunk) = cursor.row.hunk() {
            marks.hunks[hunk].folded = false;
        }
        if let Row::Context(gap, offset) = cursor.row
            && let Some(range) = review.files[cursor.file].gap(gap)
        {
            let expansion = self.expanded_gaps.entry((cursor.file, gap)).or_default();
            if offset < range.len() / 2 {
                expansion.leading = expansion.leading.max((offset + 1).min(range.len()));
            } else {
                expansion.trailing = expansion.trailing.max(range.len().saturating_sub(offset));
            }
        }
        self.clear_selection();
        self.cursor = cursor;
        self.revealed = Some(cursor);
        self.column = side;
        self.fallback = None;
        self.rebuild(review);
        self.fit(height);
    }

    /// Search every line, like a search that opens folds. Accepted changes stay
    /// hidden, and a filter keeps the search to its rows.
    pub(crate) fn find(
        &mut self,
        review: &Review,
        pattern: &regex::Regex,
        byte: usize,
        backwards: bool,
        height: usize,
    ) -> Option<usize> {
        let shown = self.find_shown(review, pattern, byte, backwards);
        let hidden = if shown.is_some_and(|(.., here)| here) {
            None
        } else {
            self.find_hidden(review, pattern, backwards)
        };
        let from = order(self.cursor);
        // The distance in the direction of the search, with one turn at the end.
        let rank = |cursor: Cursor| {
            let at = order(cursor);
            let turned = if backwards { at >= from } else { at <= from };
            (turned, at)
        };
        let hidden_first = match (&shown, &hidden) {
            (_, None) => false,
            (None, Some(_)) => true,
            (Some((shown, ..)), Some((hidden, ..))) => {
                let (shown, hidden) = (rank(*shown), rank(*hidden));
                if shown.0 != hidden.0 {
                    !hidden.0
                } else if backwards {
                    hidden.1 > shown.1
                } else {
                    hidden.1 < shown.1
                }
            }
        };
        if hidden_first {
            let (cursor, side, byte) = hidden?;
            self.reveal(review, cursor, side, height);
            return Some(byte);
        }
        let (cursor, side, byte, _) = shown?;
        self.cursor = cursor;
        self.column = side;
        self.fit(height);
        Some(byte)
    }

    /// The lines without a row on the screen that a search can open.
    fn hidden_lines<'a>(
        &'a self,
        review: &'a Review,
    ) -> impl Iterator<Item = (Cursor, Side, &'a str)> + 'a {
        let files = review.files.iter().enumerate();
        files
            .filter(|(index, _)| self.risk_filter.is_none() && !self.hides(*index, None))
            .flat_map(move |(index, file)| {
                let gaps = (0..=file.hunks.len()).flat_map(move |gap| {
                    let length = file.gap(gap).map_or(0, |range| range.len());
                    (0..length).map(move |line| Row::Context(gap, line))
                });
                let hunks = file.hunks.iter().enumerate();
                let lines = hunks
                    .filter(move |(hunk, _)| !self.hides(index, Some(*hunk)))
                    .flat_map(|(hunk, item)| {
                        (0..item.lines.len()).map(move |line| Row::Line(hunk, line))
                    });
                gaps.chain(lines).filter_map(move |row| {
                    let cursor = Cursor { file: index, row };
                    if self.shows(cursor) {
                        return None;
                    }
                    let line = file.row_line(row)?;
                    let (side, number) = match line.current {
                        Some(number) => (Side::Current, number),
                        None => (Side::Base, line.base?),
                    };
                    Some((cursor, side, file.source_line(side, number)?))
                })
            })
    }

    fn find_hidden(
        &self,
        review: &Review,
        pattern: &regex::Regex,
        backwards: bool,
    ) -> Option<(Cursor, Side, usize)> {
        let from = order(self.cursor);
        let mut best = None;
        for (cursor, side, text) in self.hidden_lines(review) {
            let at = order(cursor);
            // Backwards the rows above the cursor win, and the lowest of them.
            // Forwards those above it come last.
            let key = (at < from, at);
            let better = best
                .as_ref()
                .is_none_or(|(known, _): &(_, (Cursor, Side, usize))| {
                    if backwards {
                        key > *known
                    } else {
                        key < *known
                    }
                });
            if !better {
                continue;
            }
            let mut positions = search_positions(pattern, text);
            let byte = if backwards {
                positions.last()
            } else {
                positions.next()
            };
            if let Some(byte) = byte {
                best = Some((key, (cursor, side, byte)));
            }
        }
        best.map(|(_, hit)| hit)
    }

    /// The next match in the rows that are shown, and whether it is in the line of
    /// the cursor.
    fn find_shown(
        &self,
        review: &Review,
        pattern: &regex::Regex,
        byte: usize,
        backwards: bool,
    ) -> Option<(Cursor, Side, usize, bool)> {
        let start = self.position()?;
        let len = self.projection.len;
        for offset in 0..=len {
            let position = if backwards {
                (start + len - offset) % len
            } else {
                (start + offset) % len
            };
            let preferred = self.projection.at(position, self.column);
            let alternate_side = if self.column == Side::Base {
                Side::Current
            } else {
                Side::Base
            };
            let alternate = self.projection.at(position, alternate_side);
            for cursor in [preferred, alternate] {
                let file = &review.files[cursor.file];
                let Some(line) = file.row_line(cursor.row) else {
                    continue;
                };
                let side = self.line_side(line);
                let number = match side {
                    Side::Base => line.base,
                    Side::Current => line.current,
                };
                let Some(source) = number.and_then(|number| file.source_line(side, number)) else {
                    continue;
                };
                let eligible = |position: &usize| {
                    offset != 0
                        || cursor != self.cursor
                        || if backwards {
                            *position < byte
                        } else {
                            *position > byte
                        }
                };
                let mut positions = search_positions(pattern, source);
                let found = if backwards {
                    positions.filter(eligible).last()
                } else {
                    positions.find(eligible)
                };
                if let Some(byte) = found {
                    let here = offset == 0 && cursor == self.cursor;
                    return Some((cursor, side, byte, here));
                }
            }
        }
        None
    }

    pub(crate) fn search_count(
        &self,
        review: &Review,
        pattern: &regex::Regex,
        limit: usize,
    ) -> usize {
        let mut count = 0;
        for position in 0..self.projection.len {
            let first = self.projection.at(position, Side::Current);
            let second = self.projection.at(position, Side::Base);
            for cursor in [Some(first), (first != second).then_some(second)]
                .into_iter()
                .flatten()
            {
                let file = &review.files[cursor.file];
                let Some(line) = file.row_line(cursor.row) else {
                    continue;
                };
                let side = self.line_side(line);
                let number = match side {
                    Side::Current => line.current,
                    Side::Base => line.base,
                };
                if let Some(text) = number.and_then(|number| file.source_line(side, number)) {
                    count += pattern
                        .find_iter(text)
                        .take(limit.saturating_sub(count))
                        .count();
                    if count >= limit {
                        return count;
                    }
                }
            }
        }
        for (.., text) in self.hidden_lines(review) {
            if count >= limit {
                break;
            }
            count += pattern
                .find_iter(text)
                .take(limit.saturating_sub(count))
                .count();
        }
        count
    }

    pub(crate) fn awaits_review(&self, index: usize) -> bool {
        let marks = &self.marks[index];
        match &self.risk_filter {
            Some(filter) => filter.rows.get(&index).is_some_and(|hunks| {
                if marks.hunks.is_empty() {
                    !marks.file.accepted
                } else {
                    hunks
                        .iter()
                        .any(|&hunk| marks.hunks.get(hunk).is_some_and(|mark| !mark.accepted))
                }
            }),
            None => !marks.accepted(),
        }
    }

    pub(crate) fn unreviewed_file(&self, backwards: bool) -> Option<usize> {
        let order = self
            .risk_filter
            .as_ref()
            .and_then(|filter| filter.order.as_deref());
        let candidates: Vec<usize> =
            order.map_or_else(|| (0..self.marks.len()).collect(), |order| order.to_vec());
        let current = candidates
            .iter()
            .position(|index| *index == self.cursor.file)?;
        let pending = |index: &usize| self.awaits_review(*index);
        if backwards {
            candidates[..current].iter().rev().copied().find(pending)
        } else {
            candidates[current + 1..].iter().copied().find(pending)
        }
    }

    pub(crate) fn cursor(&self) -> Cursor {
        self.cursor
    }

    pub(crate) fn select_file(&mut self, review: &Review, file: usize, height: usize) {
        let next = Cursor {
            file,
            row: Row::File,
        };
        if review.files.get(file).is_some() {
            if self
                .risk_filter
                .as_ref()
                .is_some_and(|filter| !filter.contains(next))
            {
                self.risk_filter = None;
                self.risk_fallback = None;
            }
            self.cursor = next;
            self.revealed = Some(next);
            self.clear_selection();
            self.fallback = None;
            self.rebuild(review);
            self.fit(height);
        }
    }

    /// The files on the screen and one screen around it. Those on the screen come
    /// first, then the ones below.
    pub(crate) fn near(&self, height: usize) -> Vec<usize> {
        let (top, _) = self.window(height);
        let end = self.projection.len.min(top.saturating_add(height));
        let below = self.projection.len.min(end.saturating_add(height));
        let mut files = Vec::new();
        for rows in [top..end, end..below, top.saturating_sub(height)..top] {
            for file in self.projection.files_in(rows) {
                if !files.contains(&file) {
                    files.push(file);
                }
            }
        }
        files
    }

    pub(crate) fn rows(&self, height: usize) -> impl Iterator<Item = (Cursor, bool)> + '_ {
        let (top, selected) = self.window(height);
        let end = self.projection.len.min(top.saturating_add(height));
        (top..end).map(move |row| {
            let current = row == selected;
            let cursor = if current && self.projection.accepts(self.cursor) {
                self.cursor
            } else {
                self.projection.at(row, self.column)
            };
            (cursor, current)
        })
    }

    /// Whether an accepted file or change is left out.
    pub(crate) fn hides(&self, file: usize, hunk: Option<usize>) -> bool {
        if self.show_accepted {
            return false;
        }
        let Some(marks) = self.marks.get(file) else {
            return false;
        };
        let revealed = self.revealed.filter(|cursor| cursor.file == file);
        match hunk {
            None => marks.accepted() && revealed.is_none(),
            Some(hunk) => {
                marks.hunks.get(hunk).is_some_and(|mark| mark.accepted)
                    && !revealed.is_some_and(|cursor| {
                        cursor.row.hunk().is_none_or(|revealed| revealed == hunk)
                    })
            }
        }
    }

    pub(crate) fn shows_accepted(&self) -> bool {
        self.show_accepted
    }

    pub(crate) fn version(&self) -> usize {
        self.version
    }

    /// Nothing is left on the screen because all of it was accepted.
    pub(crate) fn all_accepted(&self) -> bool {
        !self.marks.is_empty()
            && (0..self.marks.len()).all(|file| self.marks[file].accepted())
            && self.is_empty()
    }

    pub(crate) fn toggle_accepted(&mut self, review: &Review, height: usize) {
        self.show_accepted = !self.show_accepted;
        self.hide_accepted(review, height);
    }

    /// Hide what a jump has shown.
    pub(crate) fn hide_accepted(&mut self, review: &Review, height: usize) {
        self.revealed = None;
        self.clear_selection();
        self.rebuild(review);
        self.fit(height);
    }

    /// The nearest change that is still there when the one at the cursor went.
    fn next_shown(&self, order: &[usize]) -> Option<Cursor> {
        let gone = self.hides(self.cursor.file, None)
            || self
                .cursor
                .row
                .hunk()
                .is_some_and(|hunk| self.hides(self.cursor.file, Some(hunk)));
        if !gone {
            return None;
        }
        let shown = |file: usize| {
            let hunks = self.marks[file].hunks.len();
            let rows: Vec<_> = if hunks == 0 {
                vec![Row::File]
            } else {
                (0..hunks).map(Row::Hunk).collect()
            };
            rows.into_iter()
                .filter(move |row| !self.hides(file, None) && !self.hides(file, row.hunk()))
                .map(move |row| Cursor { file, row })
                .filter(|cursor| {
                    self.risk_filter
                        .as_ref()
                        .is_none_or(|filter| filter.contains(*cursor))
                })
        };
        let at = order.iter().position(|file| *file == self.cursor.file);
        let (before, after) = order.split_at(at.unwrap_or(0));
        let hunk = self.cursor.row.hunk().unwrap_or(0);
        let mut next = after.iter().flat_map(|&file| shown(file)).filter(|cursor| {
            cursor.file != self.cursor.file || cursor.row.hunk().is_none_or(|row| row >= hunk)
        });
        next.next().or_else(|| {
            let here = shown(self.cursor.file)
                .filter(|cursor| cursor.row.hunk().is_some_and(|row| row < hunk));
            before
                .iter()
                .flat_map(|&file| shown(file))
                .chain(here)
                .last()
        })
    }

    pub(crate) fn progress(&self) -> Progress {
        self.progress
    }

    pub(crate) fn single_file(&self) -> bool {
        self.single_file
    }

    pub(crate) fn accepted(&self, cursor: Cursor) -> bool {
        if cursor.row.gap().is_some() {
            return false;
        }
        let file = &self.marks[cursor.file];
        cursor
            .row
            .hunk()
            .map_or_else(|| file.accepted(), |hunk| file.hunks[hunk].accepted)
    }

    pub(crate) fn folded(&self, cursor: Cursor) -> bool {
        if let Some(gap) = cursor.row.gap() {
            return !self.expanded_gaps.contains_key(&(cursor.file, gap));
        }
        let file = &self.marks[cursor.file];
        cursor
            .row
            .hunk()
            .map_or(file.file.folded, |hunk| file.hunks[hunk].folded)
    }

    pub(crate) fn gap_hidden(&self, cursor: Cursor, file: &File) -> Option<usize> {
        let gap = cursor.row.gap()?;
        let total = file.gap(gap)?.len();
        let expansion = self
            .expanded_gaps
            .get(&(cursor.file, gap))
            .copied()
            .unwrap_or_default();
        Some(total.saturating_sub(expansion.leading + expansion.trailing))
    }

    pub(crate) fn change_gap(&mut self, review: &Review, action: GapAction, height: usize) {
        let Some(gap) = self.cursor.row.gap() else {
            return;
        };
        let file = &review.files[self.cursor.file];
        let Some(range) = file.gap(gap) else { return };
        let key = (self.cursor.file, gap);
        let action = if action == GapAction::Toggle {
            if self.expanded_gaps.contains_key(&key) {
                GapAction::Collapse
            } else {
                GapAction::Expand
            }
        } else {
            action
        };
        let position = self.position().unwrap_or_default().saturating_sub(self.top);
        match action {
            GapAction::Collapse => {
                self.expanded_gaps.remove(&key);
                self.cursor.row = Row::Gap(gap);
                self.clear_selection();
            }
            GapAction::Expand | GapAction::All => {
                let expansion = self.expanded_gaps.entry(key).or_default();
                let count = if action == GapAction::All {
                    range.len()
                } else {
                    20
                };
                if gap == 0 {
                    expansion.trailing = expansion.trailing.saturating_add(count).min(range.len());
                } else if gap == file.hunks.len() {
                    expansion.leading = expansion.leading.saturating_add(count).min(range.len());
                } else if action == GapAction::All {
                    expansion.leading = range.len().saturating_sub(expansion.trailing);
                } else {
                    expansion.leading = expansion
                        .leading
                        .saturating_add(count / 2)
                        .min(range.len().saturating_sub(expansion.trailing));
                    expansion.trailing = expansion
                        .trailing
                        .saturating_add(count - count / 2)
                        .min(range.len().saturating_sub(expansion.leading));
                }
            }
            GapAction::Toggle => unreachable!(),
        }
        self.rebuild(review);
        self.top = self.position().unwrap_or_default().saturating_sub(position);
        self.fit(height);
    }

    pub(crate) fn can_accept(&self, review: &Review, action: Motion) -> bool {
        let Some(file) = review.files.get(self.cursor.file) else {
            return false;
        };
        !file.provenance.incomplete
            && if file.hunks.is_empty() {
                file.summary_identity.is_some()
            } else {
                action == Motion::AcceptFile
                    || self.at_file()
                    || !self.selected_hunks(review).is_empty()
            }
    }

    pub(crate) fn mark_targets(&self, review: &Review, whole_file: bool) -> Vec<String> {
        let Some(file) = review.files.get(self.cursor.file) else {
            return Vec::new();
        };
        if whole_file || file.hunks.is_empty() {
            return review.mark_ids(self.cursor.file).collect();
        }
        let hunks = self.selected_hunks(review);
        review
            .mark_ids(self.cursor.file)
            .enumerate()
            .filter(|(index, _)| hunks.contains(index))
            .map(|(_, id)| id)
            .collect()
    }

    /// The cursor is on the name or the description of a file.
    pub(crate) fn at_file(&self) -> bool {
        matches!(self.cursor.row, Row::File | Row::Detail)
    }

    /// The hunks that the selection touches, or the one at the cursor.
    pub(crate) fn selected_hunks(&self, review: &Review) -> BTreeSet<usize> {
        if let Some(object) = &self.object {
            let lines = object.range.start - 1..object.range.end;
            return review
                .files
                .get(object.file)
                .map_or_else(BTreeSet::new, |file| {
                    let hunks = file.hunks.iter().enumerate();
                    hunks
                        .filter(|(_, hunk)| {
                            let hunk = match object.side {
                                Side::Base => &hunk.base,
                                Side::Current => &hunk.current,
                            };
                            hunk.start < lines.end && lines.start < hunk.end
                        })
                        .map(|(index, _)| index)
                        .collect()
                });
        }
        if let Some(selected) = &self.selection {
            return (selected.start..=selected.end)
                .filter_map(|row| self.projection.at(row - 1, selected.side).row.hunk())
                .collect();
        }
        self.cursor.row.hunk().into_iter().collect()
    }

    pub(crate) fn restore_review_marks(
        &mut self,
        review: &Review,
        saved: &[ReviewMark],
        blocked: impl Fn(Cursor) -> bool,
        height: usize,
    ) {
        let ids: HashSet<_> = saved
            .iter()
            .filter(|mark| mark.state == ReviewState::Accepted)
            .map(|mark| mark.hunk_id.as_str())
            .collect();
        // A jump keeps showing what was accepted before it. What is accepted now goes.
        self.revealed = self.revealed.filter(|cursor| self.accepted(*cursor));
        for (index, marks) in self.marks.iter_mut().enumerate() {
            let previously_accepted = marks.accepted();
            if marks.hunks.is_empty() {
                let accepted = review.mark_ids(index).next().is_some_and(|id| {
                    ids.contains(id.as_str())
                        && !blocked(Cursor {
                            file: index,
                            row: Row::File,
                        })
                });
                restore_saved_mark(&mut marks.file, accepted);
            } else {
                for (hunk, (id, mark)) in review.mark_ids(index).zip(&mut marks.hunks).enumerate() {
                    restore_saved_mark(
                        mark,
                        ids.contains(id.as_str())
                            && !blocked(Cursor {
                                file: index,
                                row: Row::Hunk(hunk),
                            }),
                    );
                }
                let accepted = marks.accepted();
                if previously_accepted != accepted {
                    marks.file.folded = accepted;
                }
            }
        }
        self.rebuild(review);
        self.fit(height);
    }

    pub(crate) fn fold_accepted_file(&mut self, review: &Review, file: usize, height: usize) {
        let Some(marks) = self.marks.get_mut(file) else {
            return;
        };
        marks.file.folded = marks.accepted();
        for mark in &mut marks.hunks {
            mark.folded |= mark.accepted;
        }
        self.rebuild(review);
        self.fit(height);
    }

    pub(crate) fn source_range<'a>(
        &self,
        review: &'a Review,
    ) -> Option<(&'a File, Side, LineRange)> {
        if let Some(object) = &self.object {
            return Some((review.files.get(object.file)?, object.side, object.range));
        }
        let file = review.files.get(self.cursor.file)?;
        let projected_line = |cursor: Cursor| file.row_line(cursor.row);
        let (side, range) = if let Some(selected) = &self.selection {
            let mut lines = self
                .selected_lines(file, selected)
                .filter_map(|entry| match selected.side {
                    Side::Base => entry.base,
                    Side::Current => entry.current,
                });
            let first = lines.next()?;
            let last = lines.next_back().unwrap_or(first);
            (selected.side, first..last + 1)
        } else if let Some(line) = projected_line(self.cursor) {
            let side = self.line_side(line);
            let line = match side {
                Side::Base => line.base?,
                Side::Current => line.current?,
            };
            (side, line..line + 1)
        } else {
            return self.change_range(review);
        };
        Some((
            file,
            side,
            LineRange {
                start: range.start + 1,
                end: range.end,
            },
        ))
    }

    /// The lines of the whole change around the cursor.
    pub(crate) fn change_range<'a>(
        &self,
        review: &'a Review,
    ) -> Option<(&'a File, Side, LineRange)> {
        let file = review.files.get(self.cursor.file)?;
        let hunk = file.hunks.get(self.cursor.row.hunk()?)?;
        let (side, range) = if hunk.current.is_empty() {
            (Side::Base, &hunk.base)
        } else {
            (Side::Current, &hunk.current)
        };
        Some((
            file,
            side,
            LineRange {
                start: range.start + 1,
                end: range.end,
            },
        ))
    }

    /// The unchanged lines that the cursor row hides, or the whole block when it
    /// hides none.
    pub(crate) fn hidden_range<'a>(&self, review: &'a Review) -> Option<(&'a File, LineRange)> {
        let index = self.cursor.row.gap()?;
        let file = review.files.get(self.cursor.file)?;
        let block = file.gap(index)?.current;
        let shown = self
            .expanded_gaps
            .get(&(self.cursor.file, index))
            .copied()
            .unwrap_or_default();
        let start = block.start + u32::try_from(shown.leading).ok()?;
        let end = block.end.checked_sub(u32::try_from(shown.trailing).ok()?)?;
        let hidden = if start < end { start..end } else { block };
        Some((
            file,
            LineRange {
                start: hidden.start + 1,
                end: hidden.end,
            },
        ))
    }

    pub(crate) fn select_object(
        &mut self,
        review: &Review,
        function: bool,
        around: bool,
        byte: usize,
    ) -> Option<()> {
        let (file, side, selection) = self.source_range(review)?;
        let cursor = self.cursor;
        if function {
            let line = selection.start.saturating_sub(1);
            let start = file.source_offsets(side, &(line..line + 1))?.start + byte;
            if let Some(scope) = file
                .read_syntax(side, &CancellationToken::new())
                .as_ref()
                .and_then(|syntax| syntax.scope(start, true))
                && let Some(bytes) = crate::syntax::trimmed(
                    file.source_text(side)?,
                    if around {
                        scope.outer.clone()
                    } else {
                        scope.inner.clone()
                    },
                )
                && let Some(range) = file.line_range(side, bytes)
            {
                self.selection = None;
                self.object = Some(SourceObject {
                    file: cursor.file,
                    side,
                    range,
                });
                return Some(());
            }
        }
        let hunk = file.hunks.get(cursor.row.hunk()?)?;
        let line_range = |side: Side| {
            if around {
                let context = match side {
                    Side::Base => &hunk.base,
                    Side::Current => &hunk.current,
                };
                return (!context.is_empty()).then(|| context.clone());
            }
            let mut changed =
                hunk.lines
                    .iter()
                    .filter_map(|row| match (side, row.base, row.current) {
                        (Side::Base, Some(line), None) | (Side::Current, None, Some(line)) => {
                            Some(line)
                        }
                        _ => None,
                    });
            let first = changed.next()?;
            Some(first..changed.next_back().unwrap_or(first) + 1)
        };
        let alternate = if side == Side::Base {
            Side::Current
        } else {
            Side::Base
        };
        let (side, lines) = line_range(side)
            .map(|range| (side, range))
            .or_else(|| line_range(alternate).map(|range| (alternate, range)))?;
        self.selection = None;
        self.object = Some(SourceObject {
            file: cursor.file,
            side,
            range: LineRange {
                start: lines.start + 1,
                end: lines.end,
            },
        });
        Some(())
    }

    pub(crate) fn apply(&mut self, review: &Review, action: Motion, height: usize) {
        if action == Motion::ToggleFold && self.cursor.row.gap().is_some() {
            self.change_gap(review, GapAction::Toggle, height);
            return;
        }
        if action == Motion::FoldAll {
            self.expanded_gaps.clear();
        }
        let Some(position) = self.position() else {
            return;
        };
        self.fallback = None;
        self.clear_selection();
        let half = (height / 2).max(1);
        let row = match action {
            Motion::Up => position.saturating_sub(1),
            Motion::Down => position.saturating_add(1),
            Motion::HalfUp => position.saturating_sub(half),
            Motion::HalfDown => position.saturating_add(half),
            Motion::First => 0,
            Motion::Last => self.projection.len - 1,
            Motion::NextHunk
            | Motion::PreviousHunk
            | Motion::NextUnreviewed
            | Motion::PreviousUnreviewed => self.jump(position, action).unwrap_or(position),
            _ => {
                self.adjust(review, action);
                self.rebuild(review);
                self.fit(height);
                return;
            }
        };
        let row = row.min(self.projection.len - 1);
        if row != position {
            self.cursor = self.projection.at(row, self.column);
        }
        self.fit(height);
    }

    pub(crate) fn apply_visual(&mut self, review: &Review, action: Motion, height: usize) {
        if self.paired
            && self.selection.is_none()
            && let Some(line) = review.files[self.cursor.file].row_line(self.cursor.row)
        {
            self.column = self.line_side(line);
        }
        let origin = self
            .selection
            .as_ref()
            .map(|selection| selection.origin)
            .or_else(|| self.row_number(self.cursor));
        self.apply(review, action, height);
        if matches!(
            action,
            Motion::Up
                | Motion::Down
                | Motion::HalfUp
                | Motion::HalfDown
                | Motion::First
                | Motion::Last
        ) && let (Some(start), Some(end)) = (origin, self.row_number(self.cursor))
        {
            self.select_range(start, end, review);
        }
    }

    fn adjust(&mut self, review: &Review, action: Motion) {
        let selected = &mut self.marks[self.cursor.file];
        match action {
            Motion::FileScope => self.single_file = !self.single_file,
            Motion::ToggleFold => {
                let mark = match self.cursor.row.hunk() {
                    Some(hunk) if !selected.file.folded => &mut selected.hunks[hunk],
                    _ => &mut selected.file,
                };
                mark.folded = !mark.folded;
            }
            Motion::FoldAll | Motion::UnfoldAll => {
                let fold = action == Motion::FoldAll;
                for marks in &mut self.marks {
                    marks.file.folded = fold;
                    for hunk in &mut marks.hunks {
                        hunk.folded = fold;
                    }
                }
            }
            Motion::AcceptHunk | Motion::AcceptFile => {
                if !self.can_accept(review, action) {
                    return;
                }
                self.revealed = None;
                let selected = &mut self.marks[self.cursor.file];
                let accepted = Mark {
                    folded: true,
                    accepted: true,
                };
                if action == Motion::AcceptFile || selected.hunks.is_empty() {
                    selected.file = accepted;
                    selected.hunks.fill(accepted);
                } else if let Some(hunk) = self.cursor.row.hunk() {
                    selected.hunks[hunk] = accepted;
                }
            }
            _ => unreachable!("only projection changes go through adjust"),
        }
    }

    fn jump(&self, position: usize, action: Motion) -> Option<usize> {
        let unreviewed = matches!(action, Motion::NextUnreviewed | Motion::PreviousUnreviewed);
        let targets = &self.projection.targets;
        let match_target = |&(_, cursor): &(usize, Cursor)| !unreviewed || !self.accepted(cursor);
        if matches!(action, Motion::PreviousHunk | Motion::PreviousUnreviewed) {
            let first = targets.partition_point(|(row, _)| *row < position);
            targets[..first]
                .iter()
                .rev()
                .find(|target| match_target(target))
                .map(|target| target.0)
        } else {
            let first = targets.partition_point(|(row, _)| *row <= position);
            targets[first..]
                .iter()
                .find(|target| match_target(target))
                .map(|target| target.0)
        }
    }

    fn rebuild_progress(&mut self, review: &Review) {
        let mut progress = Progress {
            files: review.files.len(),
            ..Progress::default()
        };
        for (index, (file, marks)) in review.files.iter().zip(&self.marks).enumerate() {
            let available = !file.provenance.incomplete
                && (!file.hunks.is_empty() || file.summary_identity.is_some());
            progress.unavailable_files += usize::from(!available);
            progress.reviewed_files += usize::from(available && marks.accepted());
            progress.hunks += file.hunks.len();
            progress.reviewed_hunks += marks
                .hunks
                .iter()
                .filter(|mark| mark.accepted && available)
                .count();
            let included = (!self.single_file || self.cursor.file == index)
                && self
                    .risk_filter
                    .as_ref()
                    .is_none_or(|filter| filter.rows.contains_key(&index))
                && !self.hides(index, None);
            if !included {
                progress.hidden_files += 1;
                progress.hidden_hunks += file.hunks.len();
            } else if let Some(filter) = &self.risk_filter {
                progress.hidden_hunks += file.hunks.len().saturating_sub(filter.rows[&index].len());
            }
        }
        self.progress = progress;
    }

    fn rebuild(&mut self, review: &Review) {
        self.version += 1;
        let order: Vec<_> = self
            .risk_filter
            .as_ref()
            .and_then(|filter| filter.order.clone())
            .unwrap_or_else(|| (0..self.marks.len()).collect());
        if let Some(next) = self.next_shown(&order) {
            self.cursor = next;
        }
        self.rebuild_progress(review);
        let order = self
            .risk_filter
            .as_ref()
            .and_then(|filter| filter.order.as_ref())
            .filter(|_| !self.single_file);
        let range = if self.single_file && !review.files.is_empty() {
            self.cursor.file..self.cursor.file + 1
        } else if order.is_some() {
            0..0
        } else {
            0..review.files.len()
        };
        let files = order.into_iter().flatten().copied().chain(range);
        let projection = Projection::build(
            review,
            &self.marks,
            files,
            self.paired,
            self.risk_filter.as_ref(),
            &self.expanded_gaps,
            &|file, hunk| self.hides(file, hunk),
        );
        self.projection = projection;
    }

    pub(crate) fn risk_filter(&self) -> Option<&RiskFilter> {
        self.risk_filter.as_ref()
    }

    pub(crate) fn fold_noise(&mut self, review: &Review, files: &[usize], height: usize) {
        self.clear_selection();
        for &index in files {
            self.marks[index].file.folded = true;
        }
        if files.contains(&self.cursor.file) {
            self.cursor.row = Row::File;
        }
        self.rebuild(review);
        self.fit(height);
    }

    pub(crate) fn filter_risk(
        &mut self,
        review: &Review,
        filter: Option<RiskFilter>,
        height: usize,
    ) {
        if self.risk_filter == filter {
            return;
        }
        let clear = filter.is_none();
        if clear
            && let Some((original, fallback)) = self.risk_fallback.take()
            && self.cursor == fallback
        {
            self.cursor = original;
        }
        self.clear_selection();
        self.risk_filter = filter;
        self.rebuild(review);
        if self
            .risk_filter
            .as_ref()
            .is_some_and(|filter| !filter.contains(self.cursor))
            && self.projection.len > 0
        {
            let first = self.projection.at(0, self.column);
            self.risk_fallback = Some((self.cursor, first));
            self.cursor = first;
        }
        self.fit(height);
    }

    pub(crate) fn fit_margin(&mut self, height: usize, margin: usize) {
        let height = height.max(1);
        let margin = margin.min((height - 1) / 2);
        let Some(selected) = self.position() else {
            return;
        };
        let top = self.window(height).0;
        self.top = top
            .min(selected.saturating_sub(margin))
            .max(selected.saturating_add(margin).saturating_sub(height - 1))
            .min(self.projection.len.saturating_sub(height));
    }

    pub(crate) fn recenter(&mut self, height: usize) {
        self.top = self
            .position()
            .unwrap_or_default()
            .saturating_sub(height / 2);
        self.fit(height);
    }

    pub(crate) fn fit(&mut self, height: usize) {
        self.top = self.window(height).0;
    }

    fn position(&self) -> Option<usize> {
        self.projection.position(self.cursor)
    }

    fn window(&self, height: usize) -> (usize, usize) {
        let height = height.max(1);
        let selected = self.position().unwrap_or_default();
        let top = self
            .top
            .min(selected)
            .max(selected.saturating_sub(height - 1))
            .min(self.projection.len.saturating_sub(height));
        (top, selected)
    }
}

#[derive(Default)]
struct Projection {
    files: Vec<ProjectedFile>,
    file_positions: HashMap<usize, usize>,
    targets: Vec<(usize, Cursor)>,
    len: usize,
}

struct ProjectedFile {
    index: usize,
    start: usize,
    detail: bool,
    hunks: Vec<ProjectedHunk>,
    gaps: Vec<ProjectedGap>,
}

struct ProjectedHunk {
    index: usize,
    start: usize,
    lines: usize,
    paired: Option<Arc<PairedLines>>,
}

struct ProjectedGap {
    index: usize,
    start: usize,
    total: usize,
    leading: usize,
    trailing: usize,
}

impl ProjectedGap {
    fn header(&self) -> usize {
        self.start + self.leading
    }
    fn end(&self) -> usize {
        self.start + self.leading + 1 + self.trailing
    }

    fn at(&self, row: usize) -> Row {
        if row < self.header() {
            Row::Context(self.index, row - self.start)
        } else if row == self.header() {
            Row::Gap(self.index)
        } else {
            Row::Context(
                self.index,
                self.total - self.trailing + row - self.header() - 1,
            )
        }
    }

    fn position(&self, row: Row) -> usize {
        match row {
            Row::Context(_, offset) if offset < self.leading => self.start + offset,
            Row::Context(_, offset)
                if offset >= self.total - self.trailing && offset < self.total =>
            {
                self.header() + 1 + offset - (self.total - self.trailing)
            }
            _ => self.header(),
        }
    }
}

impl Projection {
    fn build(
        review: &Review,
        marks: &[FileMarks],
        files: impl Iterator<Item = usize>,
        paired: bool,
        filter: Option<&RiskFilter>,
        expanded: &HashMap<(usize, usize), GapExpansion>,
        hidden: &dyn Fn(usize, Option<usize>) -> bool,
    ) -> Self {
        let mut projection = Self::default();
        for index in files {
            if hidden(index, None) {
                continue;
            }
            let included = filter.and_then(|filter| filter.rows.get(&index));
            if filter.is_some() && included.is_none() {
                continue;
            }
            let file = &review.files[index];
            let state = &marks[index];
            let start = projection.len;
            projection.len += 1;
            let detail = file.description.is_some() && !state.file.folded;
            projection.len += usize::from(detail);
            let mut projected = ProjectedFile {
                index,
                start,
                detail,
                hunks: Vec::new(),
                gaps: Vec::new(),
            };
            if state.file.folded
                || file.hunks.is_empty()
                || included.is_some_and(BTreeSet::is_empty)
            {
                projection.targets.push((
                    start,
                    Cursor {
                        file: index,
                        row: Row::File,
                    },
                ));
            } else {
                // Unchanged lines stay beside the changes that are shown.
                let gap_shown = |gap: usize| {
                    filter.is_none()
                        && (gap > 0 && !hidden(index, Some(gap - 1))
                            || gap < file.hunks.len() && !hidden(index, Some(gap)))
                };
                for (hunk, item) in file.hunks.iter().enumerate() {
                    if gap_shown(hunk) {
                        projection.push_gap(file, &mut projected, hunk, expanded);
                    }
                    if included.is_some_and(|hunks| !hunks.contains(&hunk))
                        || hidden(index, Some(hunk))
                    {
                        continue;
                    }
                    let start = projection.len;
                    let open = !state.hunks[hunk].folded;
                    let pairs = (open && paired).then(|| Arc::clone(&item.paired));
                    let lines = if open {
                        pairs
                            .as_ref()
                            .map_or_else(|| item.lines.len(), |pairs| pairs.len())
                    } else {
                        0
                    };
                    projection.targets.push((
                        start,
                        Cursor {
                            file: index,
                            row: Row::Hunk(hunk),
                        },
                    ));
                    projected.hunks.push(ProjectedHunk {
                        index: hunk,
                        start,
                        lines,
                        paired: pairs,
                    });
                    projection.len += 1 + lines;
                }
                if gap_shown(file.hunks.len()) {
                    projection.push_gap(file, &mut projected, file.hunks.len(), expanded);
                }
            }
            projection
                .file_positions
                .insert(index, projection.files.len());
            projection.files.push(projected);
        }
        projection
    }

    fn push_gap(
        &mut self,
        file: &File,
        projected: &mut ProjectedFile,
        index: usize,
        expanded: &HashMap<(usize, usize), GapExpansion>,
    ) {
        let Some(gap) = file.gap(index) else { return };
        let expansion = expanded
            .get(&(projected.index, index))
            .copied()
            .unwrap_or_default();
        let leading = expansion.leading.min(gap.len());
        let trailing = expansion.trailing.min(gap.len() - leading);
        let row = ProjectedGap {
            index,
            start: self.len,
            total: gap.len(),
            leading,
            trailing,
        };
        self.len = row.end();
        projected.gaps.push(row);
    }

    fn files_in(&self, rows: std::ops::Range<usize>) -> impl Iterator<Item = usize> + '_ {
        let first = self
            .files
            .partition_point(|file| file.start <= rows.start)
            .saturating_sub(1);
        self.files[first.min(self.files.len())..]
            .iter()
            .take_while(move |file| file.start < rows.end)
            .map(|file| file.index)
    }

    fn at(&self, row: usize, side: Side) -> Cursor {
        let index = self.files.partition_point(|file| file.start <= row) - 1;
        let file = &self.files[index];
        let part = if row == file.start {
            Row::File
        } else if file.detail && row == file.start + 1 {
            Row::Detail
        } else if let Some(gap) = file
            .gaps
            .get(
                file.gaps
                    .partition_point(|gap| gap.start <= row)
                    .saturating_sub(1),
            )
            .filter(|gap| gap.start <= row && row < gap.end())
        {
            gap.at(row)
        } else {
            let hunk = file.hunks.partition_point(|hunk| hunk.start <= row) - 1;
            let hunk = &file.hunks[hunk];
            let offset = row - hunk.start;
            if offset == 0 {
                Row::Hunk(hunk.index)
            } else {
                let line = hunk.paired.as_ref().map_or(offset - 1, |paired| {
                    let pair = paired.row(offset - 1);
                    pair[side.index()]
                        .or(pair[1 - side.index()])
                        .expect("paired row has a source")
                });
                Row::Line(hunk.index, line)
            }
        };
        Cursor {
            file: file.index,
            row: part,
        }
    }

    fn accepts(&self, cursor: Cursor) -> bool {
        self.position(cursor).is_some_and(|position| {
            self.at(position, Side::Current) == cursor || self.at(position, Side::Base) == cursor
        })
    }

    fn paired_cursors(&self, cursor: Cursor) -> Option<[Option<Cursor>; 2]> {
        if matches!(cursor.row, Row::Context(_, _)) {
            return Some([Some(cursor), Some(cursor)]);
        }
        let Row::Line(hunk, line) = cursor.row else {
            return None;
        };
        let index = *self.file_positions.get(&cursor.file)?;
        let pairs = self.files[index].hunk(hunk)?.paired.as_ref()?;
        Some(pairs.row(pairs.position(line)?).map(|item| {
            item.map(|line| Cursor {
                file: cursor.file,
                row: Row::Line(hunk, line),
            })
        }))
    }

    fn position(&self, cursor: Cursor) -> Option<usize> {
        let index = *self.file_positions.get(&cursor.file)?;
        let file = &self.files[index];
        let row = match cursor.row {
            Row::Detail if file.detail => file.start + 1,
            Row::Gap(gap) | Row::Context(gap, _) => file
                .gaps
                .iter()
                .find(|item| item.index == gap)
                .map_or(file.start, |gap| gap.position(cursor.row)),
            Row::Hunk(hunk) | Row::Line(hunk, _) => {
                let Some(projection) = file.hunk(hunk) else {
                    return Some(file.start);
                };
                match cursor.row {
                    Row::Line(_, line) => {
                        let physical = match &projection.paired {
                            Some(pairs) => pairs.position(line),
                            None => (line < projection.lines).then_some(line),
                        };
                        physical.map_or(projection.start, |row| projection.start + 1 + row)
                    }
                    _ => projection.start,
                }
            }
            _ => file.start,
        };
        Some(row)
    }
}

impl ProjectedFile {
    fn hunk(&self, index: usize) -> Option<&ProjectedHunk> {
        let slot = self
            .hunks
            .binary_search_by_key(&index, |hunk| hunk.index)
            .ok()?;
        self.hunks.get(slot)
    }
}

struct FilePaths<'a> {
    current: HashMap<&'a Path, usize>,
    previous: HashMap<&'a Path, Option<usize>>,
    renamed: HashMap<&'a Path, usize>,
}

impl<'a> FilePaths<'a> {
    fn new(old: &'a Review, review: &'a Review) -> Self {
        let mut current = HashMap::new();
        let mut previous = HashMap::new();
        for (index, file) in review.files.iter().enumerate() {
            current.insert(file.path.as_path(), index);
            if let Some(alias) = &file.renamed_from {
                previous
                    .entry(alias.as_path())
                    .and_modify(|slot| *slot = None)
                    .or_insert(Some(index));
            }
        }
        let old_paths: HashSet<_> = old.files.iter().map(|file| file.path.as_path()).collect();
        let mut removed = HashMap::new();
        let mut added = HashMap::new();
        for file in &old.files {
            if !current.contains_key(file.path.as_path())
                && !previous.contains_key(file.path.as_path())
                && let Some(digest) = file.source_identity(Side::Current)
            {
                removed
                    .entry(digest)
                    .and_modify(|slot| *slot = None)
                    .or_insert(Some(file.path.as_path()));
            }
        }
        for (index, file) in review.files.iter().enumerate() {
            if !old_paths.contains(file.path.as_path())
                && file.renamed_from.is_none()
                && let Some(digest) = file.source_identity(Side::Current)
                && removed.contains_key(&digest)
            {
                added
                    .entry(digest)
                    .and_modify(|slot| *slot = None)
                    .or_insert(Some(index));
            }
        }
        let renamed = removed
            .into_iter()
            .filter_map(|(digest, old)| Some((old?, added.get(&digest).copied().flatten()?)))
            .collect();
        Self {
            current,
            previous,
            renamed,
        }
    }

    fn find(&self, file: &File) -> Option<usize> {
        self.current
            .get(file.path.as_path())
            .copied()
            .or_else(|| self.previous.get(file.path.as_path()).copied().flatten())
            .or_else(|| self.renamed.get(file.path.as_path()).copied())
    }
}

fn same_sources(old: &File, new: &File) -> bool {
    [Side::Base, Side::Current].into_iter().all(|side| {
        old.source_identity(side)
            .is_some_and(|identity| new.source_identity(side) == Some(identity))
    })
}

fn restore_marks(old: &File, history: &FileMarks, new: &File, marks: &mut FileMarks) {
    if new.provenance.incomplete || old.description != new.description {
        return;
    }
    if new.hunks.is_empty() {
        if old.summary_identity.is_some() && old.summary_identity == new.summary_identity {
            marks.file = history.file;
        } else if !history.file.accepted {
            marks.file.folded = history.file.folded;
        }
        return;
    }
    let unchanged = same_sources(old, new);
    let known = index_hunks(&old.hunks, unchanged);
    let next = (!unchanged).then(|| index_hunks(&new.hunks, false));
    for (hunk, mark) in new.hunks.iter().zip(&mut marks.hunks) {
        let key = hunk_key(hunk, unchanged);
        if let Some(Some(old_index)) = known.get(&key)
            && next
                .as_ref()
                .is_none_or(|next| matches!(next.get(&key), Some(Some(_))))
        {
            *mark = history.hunks[*old_index];
        }
    }
    // A folded accepted file expands as soon as it contains an unreviewed change.
    if !history.accepted() || marks.accepted() {
        marks.file.folded = history.file.folded;
    }
}

fn index_hunks(hunks: &[Hunk], exact: bool) -> HashMap<HunkId, Option<usize>> {
    let mut result = HashMap::new();
    for (index, hunk) in hunks.iter().enumerate() {
        result
            .entry(hunk_key(hunk, exact))
            .and_modify(|slot| *slot = None)
            .or_insert(Some(index));
    }
    result
}

fn hunk_key(hunk: &Hunk, exact: bool) -> HunkId {
    let mut key = hunk.id.clone();
    if !exact {
        key.base_start = 0;
        key.current_start = 0;
    }
    key
}

fn remap(
    old: &Review,
    next: &Review,
    paths: &FilePaths<'_>,
    cursor: Cursor,
) -> (Cursor, Option<&'static str>) {
    let Some(previous) = old.files.get(cursor.file) else {
        return (Cursor::default(), None);
    };
    let Some(file) = paths.find(previous) else {
        let target = Cursor {
            file: cursor.file.min(next.files.len().saturating_sub(1)),
            row: Row::File,
        };
        let message = if next.files.is_empty() {
            "Selection vanished"
        } else {
            "File changed · nearest file"
        };
        return (target, Some(message));
    };
    let now = &next.files[file];
    let (row, notice) = match cursor.row {
        Row::File => (Row::File, None),
        Row::Detail if now.description.is_some() => (Row::Detail, None),
        Row::Detail => (Row::File, Some("Details changed · file header")),
        Row::Gap(gap) | Row::Context(gap, _)
            if same_sources(previous, now) && previous.gap(gap) == now.gap(gap) =>
        {
            (cursor.row, None)
        }
        Row::Gap(_) | Row::Context(_, _) => (Row::File, Some("Context changed · file header")),
        Row::Hunk(hunk) => {
            if let Some(index) = locate_hunk(previous, now, hunk) {
                (Row::Hunk(index), None)
            } else {
                (
                    nearest_hunk(now, previous.hunks[hunk].current.start),
                    Some("Hunk changed · nearest change"),
                )
            }
        }
        Row::Line(hunk, line) => {
            let target = previous.hunks[hunk].lines[line];
            if let Some(row) = locate_line(previous, now, target) {
                (row, None)
            } else {
                (
                    nearest_line(now, target),
                    Some("Line changed · nearest change"),
                )
            }
        }
    };
    (Cursor { file, row }, notice)
}

fn locate_hunk(old: &File, new: &File, index: usize) -> Option<usize> {
    let exact = same_sources(old, new);
    let target = hunk_key(&old.hunks[index], exact);
    unique(
        new.hunks
            .iter()
            .enumerate()
            .filter_map(|(index, hunk)| (hunk_key(hunk, exact) == target).then_some(index)),
    )
}

fn locate_line(old: &File, new: &File, target: ReviewLine) -> Option<Row> {
    let (side, line) = target.location();
    find_line(old, new, side, line).or_else(|| {
        // An unchanged context line is represented on both sides.
        if side == Side::Current {
            target
                .base
                .and_then(|line| find_line(old, new, Side::Base, line))
        } else {
            None
        }
    })
}

fn find_line(old: &File, new: &File, side: Side, line: u32) -> Option<Row> {
    let text = old.source_line(side, line)?;
    let mut positions = lines_on_side(new, side);
    if old.source_identity(side) == new.source_identity(side) {
        return positions.find_map(|(row, index)| (index == line).then_some(row));
    }
    let context = neighborhood(old, side, line);
    let mut best = None;
    let mut score = 0;
    for (row, index) in positions {
        if new.source_line(side, index) == Some(text) {
            let candidate = neighborhood(new, side, index);
            let similarity = context
                .iter()
                .zip(candidate)
                .filter(|(left, right)| **left == *right)
                .count();
            if similarity > score {
                score = similarity;
                best = Some(row);
            } else if similarity == score {
                best = None;
            }
        }
    }
    best
}

fn neighborhood(file: &File, side: Side, line: u32) -> [Option<&str>; 2] {
    [
        line.checked_sub(1)
            .and_then(|index| file.source_line(side, index)),
        file.source_line(side, line + 1),
    ]
}

fn nearest_line(file: &File, target: ReviewLine) -> Row {
    let (side, line) = target.location();
    lines_on_side(file, side)
        .min_by_key(|(_, index)| index.abs_diff(line))
        .map_or_else(|| nearest_hunk(file, line), |(row, _)| row)
}

fn nearest_hunk(file: &File, line: u32) -> Row {
    file.hunks
        .iter()
        .enumerate()
        .min_by_key(|(_, hunk)| hunk.current.start.abs_diff(line))
        .map_or(Row::File, |(index, _)| Row::Hunk(index))
}

fn lines_on_side(file: &File, side: Side) -> impl Iterator<Item = (Row, u32)> + '_ {
    file.hunks
        .iter()
        .enumerate()
        .flat_map(move |(hunk, value)| {
            value
                .lines
                .iter()
                .enumerate()
                .filter_map(move |(offset, line)| {
                    let index = match side {
                        Side::Base => line.base,
                        Side::Current => line.current,
                    };
                    index.map(|index| (Row::Line(hunk, offset), index))
                })
        })
}

fn unique<T>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.next().is_none().then_some(first)
}
