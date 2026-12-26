// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use super::*;

impl App {
    pub(in crate::app) fn select_word(&mut self, around: bool) {
        let Some(origin) = self.current_address() else {
            return;
        };
        let Some(text) = self.source_line_in(self.focus) else {
            return;
        };
        let words: Vec<_> = line_text(text).grapheme_indices(true).collect();
        let index = words.partition_point(|(byte, _)| *byte < origin.byte);
        let Some((_, cluster)) = words.get(index) else {
            return;
        };
        let class = word_class(cluster, false);
        let mut start = index;
        let mut end = index;
        while start > 0 && word_class(words[start - 1].1, false) == class {
            start -= 1;
        }
        while words
            .get(end + 1)
            .is_some_and(|(_, cluster)| word_class(cluster, false) == class)
        {
            end += 1;
        }
        if around && class != 0 {
            let previous_end = end;
            while words
                .get(end + 1)
                .is_some_and(|(_, cluster)| word_class(cluster, false) == 0)
            {
                end += 1;
            }
            if previous_end == end {
                while start > 0 && word_class(words[start - 1].1, false) == 0 {
                    start -= 1;
                }
            }
        }
        let Some((anchor, _)) = self.address(origin.row, Some(origin.key.side), words[start].0)
        else {
            return;
        };
        let Some((end, _)) = self.address(origin.row, Some(origin.key.side), words[end].0) else {
            return;
        };
        self.mouse_select(anchor, &end);
    }

    pub(crate) fn visual_mode_label(&self) -> &'static str {
        match self
            .carets
            .selection
            .as_ref()
            .map(|selection| selection.kind)
        {
            Some(SelectionKind::Block) => "VISUAL BLOCK",
            Some(SelectionKind::Character) => "VISUAL",
            _ => "VISUAL LINE",
        }
    }

    pub(super) fn begin_selection(&mut self, kind: SelectionKind) {
        if self
            .carets
            .selection
            .as_ref()
            .is_some_and(|selection| selection.kind == kind)
        {
            self.clear_exact_selection();
            return;
        }
        let Some(anchor) = self.current_address() else {
            return;
        };
        self.mode = crate::app::Mode::Visual;
        self.carets.selection = Some(Selection { kind, anchor });
        self.sync_selection();
    }

    pub(in crate::app) fn clear_exact_selection(&mut self) {
        self.carets.selection = None;
        self.explore.selection = None;
        self.review.clear_selection();
        self.mode = crate::app::Mode::Normal;
    }

    pub(in crate::app) fn sync_selection(&mut self) {
        let Some(selection) = &self.carets.selection else {
            return;
        };
        if self.mode != crate::app::Mode::Visual {
            self.carets.selection = None;
            return;
        }
        let Some(end) = self.current_address() else {
            return;
        };
        let anchor = selection.anchor.clone();
        if both_sides(&anchor, &end) {
            // Characters of two texts have no order. Whole lines have one.
            if let Some(selection) = &mut self.carets.selection {
                selection.kind = SelectionKind::Line;
            }
        } else if !same_source(&anchor.key, &end.key) {
            self.go_address(&anchor);
            return;
        }
        match (anchor.row, end.row) {
            (SourceRow::Explore(start), SourceRow::Explore(_)) => {
                self.explore.selection = Some(start)
            }
            (SourceRow::Review(start), SourceRow::Review(end)) => {
                if let (Some(first), Some(last), Some(view)) = (
                    self.review.row_number(start),
                    self.review.row_number(end),
                    &self.repository,
                ) {
                    self.review.select_range(first, last, &view.review);
                }
            }
            _ => {}
        }
    }

    pub(super) fn swap_selection(&mut self) {
        let Some(end) = self.current_address() else {
            return;
        };
        let Some(selection) = &mut self.carets.selection else {
            return;
        };
        let anchor = std::mem::replace(&mut selection.anchor, end);
        self.go_address(&anchor);
        self.sync_selection();
    }

    pub(in crate::app) fn exact_line_selection(&self) -> Option<(usize, usize)> {
        let selection = self
            .carets
            .selection
            .as_ref()
            .filter(|_| self.exact_visual())?;
        let end = self.current_address()?;
        same_source(&selection.anchor.key, &end.key).then(|| {
            (
                selection.anchor.key.line.min(end.key.line),
                selection.anchor.key.line.max(end.key.line),
            )
        })
    }

    pub(crate) fn exact_visual(&self) -> bool {
        self.mode == crate::app::Mode::Visual && self.carets.selection.is_some()
    }

    pub(crate) fn visual_paint(&self, key: &LineKey, text: &str) -> Paint {
        let selection = self
            .carets
            .selection
            .as_ref()
            .filter(|_| self.exact_visual())
            .and_then(|selection| {
                let end = self.current_address()?;
                if both_sides(&selection.anchor, &end) {
                    let width = cell_column(text, line_text(text).len());
                    return self
                        .selects_line(&selection.anchor, &end, key)
                        .then_some(0..width.max(1));
                }
                selection.cells(&end, key, text)
            });
        let flash = self
            .carets
            .flash
            .as_ref()
            .filter(|flash| flash.version == self.repository_version && self.modal.is_none());
        let selection = flash
            .and_then(|flash| flash.targets.get(flash.selected))
            .and_then(|target| target.selection.as_ref())
            .and_then(|(anchor, end)| {
                Selection {
                    kind: SelectionKind::Character,
                    anchor: anchor.clone(),
                }
                .cells(end, key, text)
            })
            .or(selection);
        let matches = flash
            .into_iter()
            .flat_map(|flash| &flash.targets)
            .filter(|target| &target.address.key == key)
            .map(|target| {
                (
                    cell_column(text, target.matched.start)..cell_column(text, target.matched.end),
                    target.label,
                )
            })
            .collect();
        Paint {
            selection,
            matches,
            backdrop: flash.is_some_and(|flash| {
                flash.character.is_none() || flash.origin.key.pane == key.pane
            }),
        }
    }

    /// Whether a line is between two rows of the review.
    fn selects_line(&self, anchor: &Address, end: &Address, key: &LineKey) -> bool {
        let (SourceRow::Review(first), SourceRow::Review(last)) = (anchor.row, end.row) else {
            return false;
        };
        let row = || {
            let file = self.repository.as_ref()?.review.files.get(first.file)?;
            let line = u32::try_from(key.line).ok()?;
            let here = key.pane == anchor.key.pane
                && (key.path == anchor.key.path || key.path == end.key.path);
            let row = file.row_for_source(key.side, line).filter(|_| here)?;
            self.review.row_number(crate::review::Cursor {
                file: first.file,
                row,
            })
        };
        let (Some(first), Some(last), Some(row)) = (
            self.review.row_number(first),
            self.review.row_number(last),
            row(),
        ) else {
            return false;
        };
        (first.min(last)..=first.max(last)).contains(&row)
    }

    pub(super) fn yank_selection(&mut self) -> Update {
        let Some(end) = self.current_address() else {
            return Update::Unchanged;
        };
        let Some(selection) = &self.carets.selection else {
            return Update::Unchanged;
        };
        if both_sides(&selection.anchor, &end) {
            let review = self.repository.as_ref().map(|view| &view.review);
            let Some(text) = review.and_then(|review| self.review.selected_text(review)) else {
                return Update::Unchanged;
            };
            self.clear_exact_selection();
            self.explore.notice = Some(format!("Yanked {} bytes", text.len()));
            return Update::Yank(text);
        }
        let (start, last) = ordered(&selection.anchor, &end);
        if !same_source(&start.key, &last.key) {
            return Update::Unchanged;
        }
        let line = |index| match start.row {
            SourceRow::Explore(_) => self.explore.document.as_ref().map(|doc| doc.line(index)),
            SourceRow::Context(_) => self.auxiliary.context.as_ref()?.line(index),
            SourceRow::Review(cursor) => self
                .repository
                .as_ref()?
                .review
                .files
                .get(cursor.file)?
                .source_line(start.key.side, u32::try_from(index).ok()?),
        };
        let mut result = String::new();
        for index in start.key.line..=last.key.line {
            let Some(text) = line(index) else {
                continue;
            };
            let key = LineKey {
                line: index,
                ..start.key.clone()
            };
            if let Some(cells) = selection.cells(&end, &key, text) {
                for (byte, cluster) in line_text(text).grapheme_indices(true) {
                    let col = cell_column(text, byte);
                    if col < cells.end && col + cell_width(cluster) > cells.start {
                        result.push_str(cluster);
                    }
                }
            }
            if index != last.key.line || selection.kind == SelectionKind::Line {
                result.push('\n');
            }
        }
        let anchor = start.clone();
        self.clear_exact_selection();
        self.go_address(&anchor);
        self.explore.notice = Some(format!("Yanked {} bytes", result.len()));
        Update::Yank(result)
    }
}

/// A selection from a removed to an added line of the same change, or back.
pub(super) fn both_sides(a: &Address, b: &Address) -> bool {
    matches!((a.row, b.row), (SourceRow::Review(a), SourceRow::Review(b)) if a.file == b.file)
        && a.key.pane == b.key.pane
        && a.key.side != b.key.side
}

fn ordered<'a>(a: &'a Address, b: &'a Address) -> (&'a Address, &'a Address) {
    if (a.key.line, a.byte) <= (b.key.line, b.byte) {
        (a, b)
    } else {
        (b, a)
    }
}

impl Selection {
    fn cells(&self, end: &Address, key: &LineKey, text: &str) -> Option<Range<usize>> {
        let (first, last) = ordered(&self.anchor, end);
        if !same_source(&first.key, key)
            || !same_source(&last.key, key)
            || !(first.key.line..=last.key.line).contains(&key.line)
        {
            return None;
        }
        let width = cell_column(text, line_text(text).len());
        if self.kind == SelectionKind::Line {
            return Some(0..width.max(1));
        }
        if self.kind == SelectionKind::Block {
            return Some(first.column.min(last.column)..first.column.max(last.column) + 1);
        }
        let start = if key.line == first.key.line {
            first.column
        } else {
            0
        };
        let end = if key.line == last.key.line {
            last.column
                + line_text(text)
                    .get(last.byte..)
                    .and_then(|tail| tail.graphemes(true).next())
                    .map_or(1, cell_width)
        } else {
            width.max(1)
        };
        Some(start..end)
    }
}
