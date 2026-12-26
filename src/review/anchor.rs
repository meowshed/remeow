// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::ops::Range;

use crate::{
    packet::{LineRange, MAX_EXCERPT_BYTES},
    store::DirectiveEvidence,
};

const CONTEXT_LINES: usize = 2;

pub(crate) struct SourceLines<'a> {
    text: &'a str,
    starts: Vec<usize>,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Attachment {
    Exact(LineRange),
    Unbound,
}

impl<'a> SourceLines<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        let mut starts = Vec::new();
        let mut start = 0;
        for line in text.split_inclusive('\n') {
            starts.push(start);
            start += line.len();
        }
        starts.push(start);
        Self { text, starts }
    }

    pub(crate) fn excerpt(&self, range: LineRange) -> Option<&'a str> {
        let lines = as_indices(range)?;
        let excerpt = self.lines(lines)?;
        (excerpt.len() <= MAX_EXCERPT_BYTES).then_some(excerpt)
    }

    /// The lines from the start of the range that fit into an excerpt.
    pub(crate) fn fitting(&self, range: LineRange) -> Option<LineRange> {
        let lines = as_indices(range)?;
        self.starts.get(lines.end)?;
        let limit = self.starts[lines.start] + MAX_EXCERPT_BYTES;
        let end = self.starts.partition_point(|start| *start <= limit) - 1;
        as_range(lines.start..end.min(lines.end)).filter(|range| range.start <= range.end)
    }

    pub(crate) fn byte_range(&self, range: LineRange) -> Option<Range<usize>> {
        let lines = as_indices(range)?;
        Some(*self.starts.get(lines.start)?..*self.starts.get(lines.end)?)
    }

    pub(crate) fn line_range(&self, bytes: Range<usize>) -> Option<LineRange> {
        if bytes.is_empty() || bytes.end > self.text.len() {
            return None;
        }
        let line = |byte| self.starts.partition_point(|start| *start <= byte);
        Some(LineRange {
            start: u32::try_from(line(bytes.start)).ok()?,
            end: u32::try_from(line(bytes.end - 1)).ok()?,
        })
    }

    pub(crate) fn capture(&self, range: LineRange) -> Option<DirectiveEvidence> {
        let lines = as_indices(range)?;
        self.excerpt(range)?;
        let (before, after) = self.context(lines);
        Some(DirectiveEvidence {
            document: blake3::hash(self.text.as_bytes()).to_hex().to_string(),
            before,
            after,
            syntax_key: None,
        })
    }

    pub(crate) fn locate(
        &self,
        original: LineRange,
        excerpt: &str,
        evidence: Option<&DirectiveEvidence>,
    ) -> Attachment {
        if excerpt.is_empty() {
            return Attachment::Unbound;
        }
        if evidence.is_some_and(|evidence| {
            evidence.document.as_str() == blake3::hash(self.text.as_bytes()).to_hex().as_str()
        }) && self.excerpt(original) == Some(excerpt)
        {
            return Attachment::Exact(original);
        }
        let same_context = |range: &Range<usize>, evidence: &DirectiveEvidence| {
            let (before, after) = self.context(range.clone());
            evidence.before == before && evidence.after == after
        };
        if excerpt.trim().is_empty() {
            // Blank text says nothing about its place, so only its neighbours do.
            let mut found = self
                .matching(excerpt)
                .filter(|range| evidence.is_some_and(|evidence| same_context(range, evidence)));
            return match (found.next(), found.next()) {
                (Some(range), None) => to_attachment(range),
                _ => Attachment::Unbound,
            };
        }
        let mut matches = self.matching(excerpt);
        let Some(first) = matches.next() else {
            return Attachment::Unbound;
        };
        let Some(second) = matches.next() else {
            return to_attachment(first);
        };
        let Some(evidence) = evidence else {
            return Attachment::Unbound;
        };
        let mut exact_context = [first, second]
            .into_iter()
            .chain(matches)
            .filter(|range| same_context(range, evidence));
        match (exact_context.next(), exact_context.next()) {
            (Some(range), None) => to_attachment(range),
            _ => Attachment::Unbound,
        }
    }

    pub(crate) fn candidates<'s>(
        &'s self,
        excerpt: &'s str,
    ) -> impl Iterator<Item = LineRange> + 's {
        self.matching(excerpt).filter_map(as_range)
    }

    /// Locate the bytes between two unique boundaries without assuming that
    /// replacing a range preserves its line count.
    pub(crate) fn bracket(&self, evidence: &DirectiveEvidence) -> Option<(u32, Range<usize>)> {
        let (start, end) = self.edges(evidence);
        let (start, end) = (start?, end?);
        if end < start {
            return None;
        }
        Some((
            u32::try_from(start + 1).ok()?,
            self.starts[start]..self.starts[end],
        ))
    }

    /// Where the lines before the range end, and where those after it start.
    /// Only one place in the text may have them.
    fn edges(&self, evidence: &DirectiveEvidence) -> (Option<usize>, Option<usize>) {
        let last = self.starts.len() - 1;
        let only = |saved: &str, lines: &dyn Fn(usize) -> Range<usize>| {
            let saved = blake3::Hash::from_hex(saved).ok()?;
            let mut found = (0..=last).filter(|&line| {
                let context = self.lines(lines(line)).unwrap_or_default();
                blake3::hash(context.as_bytes()) == saved
            });
            let line = found.next()?;
            found.next().is_none().then_some(line)
        };
        (
            only(&evidence.before, &|line| {
                line.saturating_sub(CONTEXT_LINES)..line
            }),
            only(&evidence.after, &|line| {
                line..(line + CONTEXT_LINES).min(last)
            }),
        )
    }

    /// The place of lines that were rewritten or removed. The surest sign wins:
    /// the lines around it, what is left of the text, the symbol it was in, and
    /// at last the old line number. Only an empty text has no place.
    pub(crate) fn nearest(
        &self,
        original: LineRange,
        excerpt: &str,
        evidence: Option<&DirectiveEvidence>,
        symbol: Option<Range<usize>>,
    ) -> Option<LineRange> {
        let last = self.starts.len() - 1;
        let old = as_indices(original)?;
        // At least one line, and inside of the text.
        let place = |start: usize, end: usize| {
            let start = start.min(last.checked_sub(1)?);
            as_range(start..end.clamp(start + 1, last))
        };
        let (before, after) = evidence.map_or((None, None), |evidence| self.edges(evidence));
        match (before, after) {
            (Some(start), Some(end)) if start < end => return place(start, end),
            // The lines are gone. The line before them stands for them.
            (Some(start), Some(end)) if start == end => {
                let line = start.saturating_sub(1);
                return place(line, line + 1);
            }
            (Some(start), None) => return place(start, start + old.len()),
            (None, Some(end)) => return place(end.saturating_sub(old.len()), end),
            _ => {}
        }
        if !excerpt.trim().is_empty()
            && let Some(range) = self
                .matching(excerpt)
                .min_by_key(|range| range.start.abs_diff(old.start))
        {
            return as_range(range);
        }
        let mut left: Vec<_> = excerpt
            .lines()
            .map(str::trim)
            .enumerate()
            .filter(|(_, line)| line.chars().any(char::is_alphanumeric))
            .collect();
        left.sort_by_key(|(_, line)| std::cmp::Reverse(line.len()));
        for (offset, line) in left.into_iter().take(16) {
            let mut found = self
                .text
                .lines()
                .enumerate()
                .filter(|(_, text)| text.trim() == line);
            if let (Some((index, _)), None) = (found.next(), found.next()) {
                let start = index.saturating_sub(offset);
                return place(start, (start + old.len()).max(index + 1));
            }
        }
        if let Some(symbol) = symbol.and_then(|bytes| self.line_range(bytes))
            && !(symbol.start..=symbol.end).contains(&original.start)
        {
            let start = symbol.start as usize - 1;
            return place(start, start + 1);
        }
        place(old.start, old.end)
    }

    pub(crate) fn shares_context(&self, range: LineRange, evidence: &DirectiveEvidence) -> bool {
        as_indices(range).is_some_and(|range| {
            let (before, after) = self.context(range);
            before == evidence.before || after == evidence.after
        })
    }

    fn matching<'s>(&'s self, excerpt: &'s str) -> impl Iterator<Item = Range<usize>> + 's {
        let len = excerpt.len();
        self.starts
            .iter()
            .copied()
            .enumerate()
            .filter_map(move |(start_line, start)| {
                let end = start.checked_add(len)?;
                if len == 0 || self.text.get(start..end)? != excerpt {
                    return None;
                }
                let end_line = self.starts.binary_search(&end).ok()?;
                Some(start_line..end_line)
            })
    }

    fn context(&self, lines: Range<usize>) -> (String, String) {
        let before = self.lines(lines.start.saturating_sub(CONTEXT_LINES)..lines.start);
        let after = self.lines(lines.end..(lines.end + CONTEXT_LINES).min(self.starts.len() - 1));
        (Self::fingerprint(before), Self::fingerprint(after))
    }

    fn fingerprint(text: Option<&str>) -> String {
        blake3::hash(text.unwrap_or_default().as_bytes())
            .to_hex()
            .to_string()
    }

    fn lines(&self, range: Range<usize>) -> Option<&'a str> {
        self.text
            .get(*self.starts.get(range.start)?..*self.starts.get(range.end)?)
    }
}

fn as_indices(range: LineRange) -> Option<Range<usize>> {
    let (start, end) = (range.start.checked_sub(1)? as usize, range.end as usize);
    (start < end).then_some(start..end)
}

fn to_attachment(range: Range<usize>) -> Attachment {
    as_range(range).map_or(Attachment::Unbound, Attachment::Exact)
}

fn as_range(range: Range<usize>) -> Option<LineRange> {
    match (u32::try_from(range.start + 1), u32::try_from(range.end)) {
        (Ok(start), Ok(end)) => Some(LineRange { start, end }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start: u32) -> LineRange {
        LineRange { start, end: start }
    }

    #[test]
    fn unique_exact_source_can_move_and_duplicates_need_context() {
        let first = SourceLines::new("one\ntwo\nchosen\nfour\nfive\n");
        let evidence = first.capture(line(3)).unwrap();
        let moved = SourceLines::new("intro\none\ntwo\nchosen\nfour\nfive\n\nchosen\n");
        assert_eq!(
            moved.locate(line(3), "chosen\n", Some(&evidence)),
            Attachment::Exact(line(4))
        );
        let ambiguous =
            SourceLines::new("one\ntwo\nchosen\nfour\nfive\none\ntwo\nchosen\nfour\nfive\n");
        assert_eq!(
            ambiguous.locate(line(3), "chosen\n", Some(&evidence)),
            Attachment::Unbound
        );
        let rewritten = SourceLines::new("one\ntwo\nother\nfour\nfive\n");
        assert_eq!(
            rewritten.locate(line(3), "chosen\n", Some(&evidence)),
            Attachment::Unbound
        );
    }

    #[test]
    fn rewritten_lines_keep_their_place() {
        let old = "one\ntwo\nchosen line\nother line\nfive\nsix\nseven\n";
        let range = LineRange { start: 3, end: 4 };
        let excerpt = "chosen line\nother line\n";
        let evidence = SourceLines::new(old).capture(range).unwrap();
        let find = |text: &str| {
            let found = SourceLines::new(text).nearest(range, excerpt, Some(&evidence), None);
            found.map(|range| (range.start, range.end))
        };
        // The lines around are the same: all of the new text between them.
        assert_eq!(
            find("zero\none\ntwo\na\nb\nc\nfive\nsix\nseven\n"),
            Some((4, 6))
        );
        // The lines were removed.
        assert_eq!(find("zero\none\ntwo\nfive\nsix\nseven\n"), Some((3, 3)));
        // Only one side is left.
        assert_eq!(find("zero\none\ntwo\na\nb\nc\n"), Some((4, 5)));
        assert_eq!(find("a\nb\nc\nd\nfive\nsix\n"), Some((3, 4)));
        // Only a part of the text is left.
        assert_eq!(find("a\nb\nc\nd\n  other line\ne\n"), Some((4, 5)));
        // Nothing is left: the old line number, inside of the text.
        assert_eq!(find("a\nb\nc\nd\ne\n"), Some((3, 4)));
        assert_eq!(find("a\n"), Some((1, 1)));
        assert_eq!(find(""), None);
        // The symbol is somewhere else now.
        let text = "a\nb\nc\nd\nfn it() {\n}\n";
        let symbol = text.find("fn").unwrap()..text.len();
        assert_eq!(
            SourceLines::new(text).nearest(range, excerpt, Some(&evidence), Some(symbol)),
            Some(line(5))
        );
    }

    #[test]
    fn a_blank_line_is_found_by_its_neighbours() {
        let first = SourceLines::new("one\ntwo\n\nfour\nfive\n");
        let evidence = first.capture(line(3)).unwrap();
        let moved = SourceLines::new("intro\n\none\ntwo\n\nfour\nfive\n");
        assert_eq!(
            moved.locate(line(3), "\n", Some(&evidence)),
            Attachment::Exact(line(5))
        );
        let changed = SourceLines::new("one\nother\n\nfour\nfive\n");
        assert_eq!(
            changed.locate(line(3), "\n", Some(&evidence)),
            Attachment::Unbound
        );
    }

    #[test]
    fn a_long_range_is_cut_at_a_whole_line() {
        let text = format!("{}\n", "x".repeat(1023)).repeat(20);
        let source = SourceLines::new(&text);
        let all = LineRange { start: 3, end: 20 };
        assert_eq!(source.fitting(all), Some(LineRange { start: 3, end: 18 }));
        assert_eq!(source.fitting(line(20)), Some(line(20)));
        assert_eq!(source.fitting(line(21)), None);
        let long = "x".repeat(MAX_EXCERPT_BYTES + 1);
        assert_eq!(SourceLines::new(&long).fitting(line(1)), None);
    }

    #[test]
    fn overlapping_excerpt_candidates_remain_ambiguous() {
        let overlapping = SourceLines::new("same\nsame\nsame\n");
        let range = LineRange { start: 1, end: 2 };
        assert_eq!(
            overlapping.locate(range, "same\nsame\n", None),
            Attachment::Unbound
        );
        let evidence = overlapping.capture(range).unwrap();
        assert_eq!(
            overlapping.locate(range, "same\nsame\n", Some(&evidence)),
            Attachment::Exact(range)
        );
    }
}
