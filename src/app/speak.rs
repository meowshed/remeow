// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Sentences for a screen reader. They say what colors, marks and the place
//! on the screen show.

use super::{App, Mode, caret::SourceRow, message::plural};
use crate::{
    review::{Cursor, Row, Side},
    vcs::{display_path, display_text},
};

impl App {
    /// The line at the cursor in words, without its text.
    pub(crate) fn describe_line(&self) -> String {
        let mut parts = match self.source_row() {
            Some(SourceRow::Review(cursor)) => self.describe_review(cursor),
            Some(SourceRow::Explore(_) | SourceRow::Context(_)) => self.describe_source(),
            None => None,
        }
        .unwrap_or_else(|| vec!["No source line here".into()]);
        if let Some(problem) = self
            .focused_diagnostic()
            .and_then(|item| item.text.lines().next())
        {
            parts.push(format!("problem: {}", display_text(problem)));
        }
        format!("{}.", parts.join(", "))
    }

    fn describe_review(&self, cursor: Cursor) -> Option<Vec<String>> {
        let view = self.repository.as_ref()?;
        let file = view.review.files.get(cursor.file)?;
        let accepted = if self.review.accepted(cursor) {
            "accepted"
        } else {
            "not accepted"
        };
        let hunks = file.hunks.len();
        Some(match cursor.row {
            Row::File => vec![
                format!("File {}", display_path(&file.path)),
                plural(hunks, "change", "changes"),
                accepted.into(),
            ],
            Row::Hunk(index) => vec![format!("Change {} of {hunks}", index + 1), accepted.into()],
            Row::Gap(_) => vec!["Unchanged lines, hidden".into()],
            Row::Line(..) | Row::Context(..) => {
                let line = file.row_line(cursor.row)?;
                let side = self.review.line_side(line);
                let (kind, number) = match (line.base, line.current) {
                    (None, Some(number)) => ("Added", number),
                    (Some(number), None) => ("Removed", number),
                    (Some(base), Some(current)) => {
                        ("Unchanged", if side == Side::Base { base } else { current })
                    }
                    (None, None) => return None,
                };
                let path = if side == Side::Base {
                    file.renamed_from.as_ref().unwrap_or(&file.path)
                } else {
                    &file.path
                };
                let mut parts = vec![kind.to_owned(), format!("line {}", number + 1)];
                parts.extend(self.describe_comments(
                    path,
                    self.review_packet_side(side),
                    number as usize,
                    file.source_identity(side),
                ));
                let text = file.source_line(side, number)?;
                let words: Vec<_> = view
                    .review
                    .evidence
                    .spans(cursor.file, side, number)
                    .iter()
                    .filter_map(|range| text.get(range.clone()))
                    .map(|word| display_text(word.trim()))
                    .filter(|word| !word.is_empty())
                    .collect();
                if !words.is_empty() {
                    parts.push(format!("changed words: {}", words.join("; ")));
                }
                parts
            }
            Row::Detail => return None,
        })
    }

    fn describe_source(&self) -> Option<Vec<String>> {
        let address = self.current_address()?;
        let (path, line) = address.place();
        let mut parts = vec![format!("Line {}", line + 1), display_path(path)];
        if let Some(document) = self
            .explore
            .document
            .as_ref()
            .filter(|document| document.path == path)
        {
            parts.extend(self.describe_comments(
                path,
                crate::packet::Side::Current,
                line,
                Some(document.identity()),
            ));
        }
        Some(parts)
    }

    fn describe_comments(
        &self,
        path: &std::path::Path,
        side: crate::packet::Side,
        line: usize,
        identity: Option<blake3::Hash>,
    ) -> Vec<String> {
        let (mut threads, mut unread) = (0, 0);
        for thread in self.threads_at(path, side, line, identity) {
            threads += 1;
            unread += usize::from(thread.preview.unread > 0);
        }
        let mut parts = Vec::new();
        if threads > 0 {
            parts.push(plural(threads, "comment", "comments"));
        }
        if unread > 0 {
            parts.push(format!("{unread} not read"));
        }
        parts
    }

    /// How much is selected, for a screen reader that does not see it.
    pub(super) fn selection_label(&self) -> Option<String> {
        if !self.settings.screen_reader || self.mode != Mode::Visual {
            return None;
        }
        let (first, last) = self.exact_line_selection()?;
        Some(format!(
            "{} selected",
            plural(last + 1 - first, "line", "lines")
        ))
    }
}
