// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::HashMap,
    io,
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use imara_diff::{Algorithm, Diff, InternedInput};
use tokio_util::sync::CancellationToken;

use crate::{
    domain::WorkspaceVersion,
    syntax::Syntax,
    vcs::{
        Change, ChangeKind, Comparison, Content, FileMode, FileVersion, Provenance, Unavailable,
    },
};

const CONTEXT: u32 = 3;
const MAX_INPUT_LINES: usize = 70_000;
const REVIEW_LINE_BUDGET: usize = 300_000;
/// The time for the syntax of all files. Usually a small part of it is enough.
const SYNTAX_LIMIT: Duration = Duration::from_millis(1500);

type Digest = blake3::Hash;

pub(crate) struct Review {
    pub generation: WorkspaceVersion,
    pub files: Vec<Arc<File>>,
    pub mark_scope: String,
    pub evidence: super::structural::Evidence,
}

pub(crate) struct File {
    pub path: PathBuf,
    pub renamed_from: Option<PathBuf>,
    pub kind: ChangeKind,
    pub(super) base_mode: Option<FileMode>,
    pub(super) current_mode: Option<FileMode>,
    pub provenance: Provenance,
    pub risk: super::risk::FileRisk,
    pub hunks: Vec<Hunk>,
    pub added: u32,
    pub removed: u32,
    pub description: Option<String>,
    /// A summary can be accepted only if its source was available.
    pub summary_identity: Option<Digest>,
    base: Option<Text>,
    current: Option<Text>,
    budget_limited: bool,
    /// There was no time for the risks. The next refresh tries again.
    syntax_missed: bool,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct HunkId {
    pub fingerprint: Digest,
    pub base_start: u32,
    pub current_start: u32,
}

pub(crate) struct Hunk {
    pub id: HunkId,
    pub base: Range<u32>,
    pub current: Range<u32>,
    pub lines: Vec<ReviewLine>,
    pub(super) paired: Arc<PairedLines>,
}

/// One change as the current file shows it. The range is empty where lines were
/// only removed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CurrentChange {
    pub lines: Range<u32>,
    pub removed: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LineChange {
    Added,
    Changed,
    /// Lines before this one were removed.
    Removed,
}

impl CurrentChange {
    /// The line that shows this change. Lines removed at the end of a file have
    /// no line after them.
    pub(crate) fn anchor(&self, count: usize) -> usize {
        (self.lines.start as usize).min(count.saturating_sub(1))
    }

    pub(crate) fn at(&self, line: usize, count: usize) -> Option<LineChange> {
        let index = line as u32;
        if self.lines.is_empty() {
            (self.anchor(count) == line).then_some(LineChange::Removed)
        } else if !self.lines.contains(&index) {
            None
        } else if index - self.lines.start < self.removed {
            Some(LineChange::Changed)
        } else {
            Some(LineChange::Added)
        }
    }
}

/// Omitted unchanged source between immutable diff hunks. These ranges are
/// presentation data and never participate in a patch or mark identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ContextGap {
    pub base: Range<u32>,
    pub current: Range<u32>,
}

impl ContextGap {
    pub(crate) fn len(&self) -> usize {
        self.base.len()
    }

    pub(crate) fn line(&self, offset: usize) -> Option<ReviewLine> {
        if offset >= self.len() {
            return None;
        }
        Some(ReviewLine {
            base: Some(self.base.start + offset as u32),
            current: Some(self.current.start + offset as u32),
        })
    }
}

#[derive(Default)]
pub(super) struct PairedLines {
    rows: Vec<[Option<usize>; 2]>,
    by_line: Vec<usize>,
}

impl PairedLines {
    fn new(lines: &[ReviewLine]) -> Self {
        let mut paired = Self {
            rows: Vec::new(),
            by_line: vec![0; lines.len()],
        };
        let mut start = 0;
        while let Some(line) = lines.get(start) {
            if line.base.is_some() && line.current.is_some() {
                paired.push([Some(start), Some(start)]);
                start += 1;
            } else {
                let count = lines[start..]
                    .iter()
                    .take_while(|line| line.base.is_none() || line.current.is_none())
                    .count();
                let change = start..start + count;
                let mut left = change.clone().filter(|&index| lines[index].base.is_some());
                let mut right = change
                    .clone()
                    .filter(|&index| lines[index].current.is_some());
                loop {
                    let row = [left.next(), right.next()];
                    if row == [None, None] {
                        break;
                    }
                    paired.push(row);
                }
                start = change.end;
            }
        }
        paired
    }

    fn push(&mut self, row: [Option<usize>; 2]) {
        for line in row.into_iter().flatten() {
            self.by_line[line] = self.rows.len();
        }
        self.rows.push(row);
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn row(&self, index: usize) -> [Option<usize>; 2] {
        self.rows[index]
    }

    pub(super) fn position(&self, line: usize) -> Option<usize> {
        self.by_line.get(line).copied()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ReviewLine {
    pub base: Option<u32>,
    pub current: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Side {
    Base,
    #[default]
    Current,
}

impl Side {
    pub(crate) fn index(self) -> usize {
        match self {
            Self::Base => 0,
            Self::Current => 1,
        }
    }
}

impl ReviewLine {
    fn unchanged(self) -> bool {
        self.base.is_some() && self.current.is_some()
    }

    pub(super) fn location(self) -> (Side, u32) {
        if let Some(line) = self.current {
            (Side::Current, line)
        } else {
            (Side::Base, self.base.expect("diff line has a side"))
        }
    }

    fn marker(self) -> u8 {
        match (self.base, self.current) {
            (Some(_), Some(_)) => b' ',
            (Some(_), None) => b'-',
            _ => b'+',
        }
    }
}

struct Text {
    bytes: Arc<[u8]>,
    starts: Vec<u32>,
    identity: Digest,
    syntax: Mutex<Colors>,
}

/// The syntax of a text comes and goes with its distance from the screen.
#[derive(Clone, Default)]
enum Colors {
    #[default]
    Missing,
    /// The language is unknown, the text is too large or there was no time.
    Failed,
    Ready(Arc<Syntax>),
}

impl Text {
    fn colors(&self) -> MutexGuard<'_, Colors> {
        self.syntax.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn new(bytes: Arc<[u8]>, max_lines: usize) -> Option<Self> {
        let mut starts = Vec::new();
        let mut offset = 0;
        for line in imara_diff::sources::byte_lines(&bytes) {
            if starts.len() == max_lines {
                return None;
            }
            starts.push(offset);
            offset += u32::try_from(line.len()).ok()?;
        }
        starts.push(offset);
        let identity = blake3::hash(&bytes);
        Some(Self {
            bytes,
            starts,
            identity,
            syntax: Mutex::default(),
        })
    }

    fn len(&self) -> usize {
        self.starts.len() - 1
    }

    fn line(&self, index: u32) -> Option<&str> {
        let index = index as usize;
        let start = *self.starts.get(index)? as usize;
        let end = *self.starts.get(index + 1)? as usize;
        std::str::from_utf8(&self.bytes[start..end]).ok()
    }
}

impl Review {
    #[cfg(test)]
    pub(crate) fn build(
        comparison: &Comparison,
        generation: WorkspaceVersion,
        cancel: &CancellationToken,
    ) -> io::Result<Self> {
        Self::refresh(comparison, generation, cancel, None)
    }

    pub(crate) fn refresh(
        comparison: &Comparison,
        generation: WorkspaceVersion,
        cancel: &CancellationToken,
        previous: Option<(&Comparison, &Self)>,
    ) -> io::Result<Self> {
        if cancel.is_cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let mut remaining = REVIEW_LINE_BUDGET;
        let mut syntax_remaining = crate::syntax::MAX_BYTES * 16;
        let mut changes: Vec<_> = comparison.changes.iter().collect();
        let (old_changes, old_files) =
            previous.map_or_else(Default::default, |(comparison, review)| {
                (
                    comparison
                        .changes
                        .iter()
                        .map(|change| (&change.path, change))
                        .collect::<HashMap<_, _>>(),
                    review
                        .files
                        .iter()
                        .map(|file| (&file.path, file))
                        .collect::<HashMap<_, _>>(),
                )
            });
        changes.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        let mut files = Vec::with_capacity(changes.len());
        for change in changes {
            if cancel.is_cancelled() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let reusable = old_files
                .get(&change.path)
                .filter(|file| {
                    !file.budget_limited && !file.syntax_missed && file.input_lines() <= remaining
                })
                .filter(|_| old_changes.get(&change.path) == Some(&change));
            let file = if let Some(file) = reusable {
                file.retry_syntax();
                Planned::Kept(Arc::clone(file))
            } else {
                let file = File::build(change, remaining);
                // A file on the screen does not lose its colors when it changes.
                let colored = old_files
                    .get(&change.path)
                    .is_some_and(|file| file.syntax_bytes() > 0);
                let work = file.plan_syntax(colored, &mut syntax_remaining);
                Planned::New(Box::new(file), work)
            };
            remaining -= file.file().input_lines();
            files.push(file);
        }
        let files = analyse_files(files, cancel);
        let revision = comparison
            .base
            .revision
            .as_ref()
            .map_or("", |revision| revision.id.as_str());
        let mark_scope = format!("review:{}:", blake3::hash(revision.as_bytes()));
        let evidence = super::structural::Evidence::build(&files, cancel);
        if cancel.is_cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Ok(Self {
            generation,
            files,
            mark_scope,
            evidence,
        })
    }

    pub(crate) fn mark_ids(&self, file: usize) -> impl Iterator<Item = String> + '_ {
        self.files[file]
            .mark_ids()
            .map(|id| format!("{}{id}", self.mark_scope))
    }

    pub(crate) fn unavailable_mark_prefix(&self, file: usize) -> Option<String> {
        let file = &self.files[file];
        (file.provenance.incomplete || file.budget_limited)
            .then(|| format!("{}{}:", self.mark_scope, file.mark_path_key()))
    }
}

/// What to do for a new file before it is shown.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Work {
    sides: [bool; 2],
    colored: bool,
}

/// A file of the next review, before its syntax and risks are known.
enum Planned {
    Kept(Arc<File>),
    New(Box<File>, Work),
}

impl Planned {
    fn file(&self) -> &File {
        match self {
            Self::Kept(file) => file,
            Self::New(file, _) => file,
        }
    }
}

/// Analyse the new files on some of the processors. The next refresh tries again
/// what does not fit into the time.
fn analyse_files(mut files: Vec<Planned>, cancel: &CancellationToken) -> Vec<Arc<File>> {
    let deadline = Instant::now() + SYNTAX_LIMIT;
    let mut waiting: Vec<_> = files
        .iter_mut()
        .filter_map(|file| match file {
            Planned::New(file, work) => Some((file, *work)),
            Planned::Kept(_) => None,
        })
        .collect();
    let threads = std::thread::available_parallelism()
        .map_or(1, |count| count.get() / 2)
        .clamp(1, 8)
        .min(waiting.len());
    if threads <= 1 {
        for (file, work) in waiting {
            file.analyse(work, deadline, cancel);
        }
    } else {
        // Large files first, so that no thread ends with one alone.
        waiting.sort_by_key(|(file, _)| file.input_lines());
        let queue = Mutex::new(waiting);
        let next = || queue.lock().ok()?.pop();
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    while let Some((file, work)) = next() {
                        file.analyse(work, deadline, cancel);
                    }
                });
            }
        });
    }
    files
        .into_iter()
        .map(|file| match file {
            Planned::Kept(file) => file,
            Planned::New(file, _) => Arc::new(*file),
        })
        .collect()
}

impl File {
    pub(super) fn side_absent(&self, side: Side) -> bool {
        matches!(
            (side, self.kind),
            (Side::Base, ChangeKind::Added) | (Side::Current, ChangeKind::Deleted)
        )
    }

    fn input_lines(&self) -> usize {
        self.base.as_ref().map_or(0, Text::len) + self.current.as_ref().map_or(0, Text::len)
    }

    fn texts(&self) -> impl Iterator<Item = &Text> {
        [&self.base, &self.current].into_iter().flatten()
    }

    /// The size of the texts whose syntax is in memory.
    pub(crate) fn syntax_bytes(&self) -> usize {
        self.texts()
            .filter(|text| matches!(*text.colors(), Colors::Ready(_)))
            .map(|text| text.bytes.len())
            .sum()
    }

    pub(crate) fn lacks_syntax(&self) -> bool {
        self.texts()
            .any(|text| matches!(*text.colors(), Colors::Missing))
    }

    pub(crate) fn drop_syntax(&self) {
        for text in self.texts() {
            *text.colors() = Colors::Missing;
        }
    }

    fn retry_syntax(&self) {
        for text in self.texts() {
            let mut colors = text.colors();
            if matches!(*colors, Colors::Failed) {
                *colors = Colors::Missing;
            }
        }
    }

    /// Which sides fit into the rest of the byte budget of the review. Only risks
    /// and files that already had colors need a syntax this early.
    fn plan_syntax(&self, colored: bool, remaining: &mut usize) -> Work {
        let needed = colored || super::risk::needs_syntax(&self.path);
        let sides = [Side::Base, Side::Current].map(|side| {
            let Some(text) = self.source(side) else {
                return false;
            };
            let bytes = text.bytes.len();
            let fits = needed
                && bytes <= *remaining
                && bytes <= crate::syntax::MAX_BYTES
                && Syntax::supports(self.side_path(side));
            if fits {
                *remaining -= bytes;
            }
            fits
        });
        Work { sides, colored }
    }

    fn side_path(&self, side: Side) -> &Path {
        match side {
            Side::Base => self.renamed_from.as_deref().unwrap_or(&self.path),
            Side::Current => &self.path,
        }
    }

    fn analyse(&mut self, work: Work, deadline: Instant, cancel: &CancellationToken) {
        let mut trees = [None, None];
        for side in [Side::Base, Side::Current] {
            let Some(text) = self.source(side).filter(|_| work.sides[side.index()]) else {
                continue;
            };
            let path = self.side_path(side);
            let source = std::str::from_utf8(&text.bytes).ok();
            let tree = if work.colored {
                source
                    .and_then(|source| Syntax::analyse_until(path, source, deadline, cancel))
                    .map(|syntax| {
                        let tree = syntax.tree().clone();
                        *text.colors() = Colors::Ready(syntax);
                        tree
                    })
            } else {
                source.and_then(|source| Syntax::tree_until(path, source, deadline, cancel))
            };
            self.syntax_missed |= tree.is_none() && Instant::now() >= deadline;
            trees[side.index()] = tree;
        }
        self.risk = super::risk::FileRisk::analyse(self, &trees, cancel);
    }

    pub(super) fn build(change: &Change, remaining: usize) -> Self {
        let mut file = Self {
            path: change.path.clone(),
            renamed_from: change.renamed_from.clone(),
            kind: change.kind,
            base_mode: change.base.as_ref().and_then(|version| version.mode),
            current_mode: change.working.as_ref().and_then(|version| version.mode),
            provenance: change.provenance,
            risk: super::risk::FileRisk::default(),
            hunks: Vec::new(),
            added: 0,
            removed: 0,
            description: mode_change(change),
            summary_identity: None,
            base: None,
            current: None,
            budget_limited: false,
            syntax_missed: false,
        };
        match (
            text_bytes(change.base.as_ref()),
            text_bytes(change.working.as_ref()),
        ) {
            (Some(base), Some(current)) if base == current => {
                if file.description.is_none() {
                    let description = match change.kind {
                        ChangeKind::Renamed | ChangeKind::Copied => "Content unchanged",
                        ChangeKind::IndexOnly => "No base-to-current text change · index differs",
                        ChangeKind::Conflict => "No base-to-current text change · index conflict",
                        _ => "No base-to-current text change",
                    };
                    file.description = Some(description.into());
                }
            }
            (Some(base), Some(current)) => {
                let base = Text::new(base, remaining.min(MAX_INPUT_LINES));
                let current = base.as_ref().and_then(|base| {
                    Text::new(
                        current,
                        remaining.saturating_sub(base.len()).min(MAX_INPUT_LINES),
                    )
                });
                if let (Some(base), Some(current)) = (base, current) {
                    let input = InternedInput::new(base.bytes.as_ref(), current.bytes.as_ref());
                    let mut diff = Diff::compute(Algorithm::Histogram, &input);
                    diff.postprocess_lines(&input);
                    file.added = diff.count_additions();
                    file.removed = diff.count_removals();
                    file.hunks = context_hunks(diff.hunks(), &base, &current);
                    file.base = Some(base);
                    file.current = Some(current);
                    return file;
                }
                file.description = Some("Text diff exceeds the review line budget".into());
                file.budget_limited = true;
                return file;
            }
            _ => {
                let base = describe(change.base.as_ref());
                let current = describe(change.working.as_ref());
                file.description = Some(format!("Base: {base} · Current: {current}"));
            }
        }
        if !change.provenance.incomplete {
            file.summary_identity = Some(summary_identity(change));
        }
        file
    }

    pub(crate) fn gap(&self, index: usize) -> Option<ContextGap> {
        if self.budget_limited || self.hunks.is_empty() || index > self.hunks.len() {
            return None;
        }
        self.base.as_ref()?;
        self.current.as_ref()?;
        let previous = index.checked_sub(1).and_then(|index| self.hunks.get(index));
        let next = self.hunks.get(index);
        let base = previous.map_or(0, |hunk| hunk.base.end)
            ..next.map_or(self.source_line_count(Side::Base) as u32, |hunk| {
                hunk.base.start
            });
        let current = previous.map_or(0, |hunk| hunk.current.end)
            ..next.map_or(self.source_line_count(Side::Current) as u32, |hunk| {
                hunk.current.start
            });
        (!base.is_empty() && base.len() == current.len()).then_some(ContextGap { base, current })
    }

    /// The changes in the lines of the current file, from top to bottom.
    pub(crate) fn current_changes(&self) -> Vec<CurrentChange> {
        let mut changes = Vec::new();
        for hunk in &self.hunks {
            let mut next = hunk.current.start;
            for block in hunk.lines.chunk_by(|a, b| a.unchanged() == b.unchanged()) {
                let start = next;
                next += block.iter().filter(|line| line.current.is_some()).count() as u32;
                if !block[0].unchanged() {
                    changes.push(CurrentChange {
                        removed: block.iter().filter(|line| line.base.is_some()).count() as u32,
                        lines: start..next,
                    });
                }
            }
        }
        changes
    }

    pub(crate) fn text(&self, line: ReviewLine) -> &str {
        let (side, index) = line.location();
        self.source_line(side, index)
            .expect("line in review source")
    }

    pub(crate) fn source_text(&self, side: Side) -> Option<&str> {
        std::str::from_utf8(&self.source(side)?.bytes).ok()
    }

    pub(crate) fn mark_ids(&self) -> impl Iterator<Item = String> + '_ {
        let mut counts = HashMap::new();
        for hunk in &self.hunks {
            *counts.entry(hunk.id.fingerprint).or_insert(0_u32) += 1;
        }
        let file_key = self.mark_path_key();
        self.summary_identity
            .into_iter()
            .map(move |identity| format!("{file_key}:{identity}"))
            .chain(self.hunks.iter().map(move |hunk| {
                let identity = hunk.id.fingerprint;
                let count = counts[&identity];
                if count == 1 {
                    format!("{file_key}:{identity}")
                } else {
                    format!(
                        "{file_key}:{identity}:{}:{}:{}:{}",
                        self.base.as_ref().expect("hunk base source").identity,
                        self.current.as_ref().expect("hunk current source").identity,
                        hunk.id.base_start,
                        hunk.id.current_start,
                    )
                }
            }))
    }

    fn mark_path_key(&self) -> Digest {
        blake3::hash(self.path.as_os_str().as_encoded_bytes())
    }

    pub(crate) fn source_identity(&self, side: Side) -> Option<Digest> {
        self.source(side).map(|source| source.identity)
    }

    pub(crate) fn source_line(&self, side: Side, index: u32) -> Option<&str> {
        self.source(side)?.line(index)
    }

    pub(crate) fn source_line_count(&self, side: Side) -> usize {
        self.source(side).map_or(0, Text::len)
    }

    pub(crate) fn source_offsets(&self, side: Side, lines: &Range<u32>) -> Option<Range<usize>> {
        let starts = &self.source(side)?.starts;
        Some(*starts.get(lines.start as usize)? as usize..*starts.get(lines.end as usize)? as usize)
    }

    pub(crate) fn source_lines_for_bytes(
        &self,
        side: Side,
        bytes: Range<usize>,
    ) -> Option<Range<u32>> {
        let source = self.source(side)?;
        if bytes.is_empty() || bytes.end > source.bytes.len() {
            return None;
        }
        let line = |byte: usize| {
            source
                .starts
                .partition_point(|&start| start as usize <= byte)
                .saturating_sub(1) as u32
        };
        Some(line(bytes.start)..line(bytes.end - 1) + 1)
    }

    /// The syntax, if it is in memory. Files near the screen get it soon.
    pub(crate) fn syntax(&self, side: Side) -> Option<Arc<Syntax>> {
        match &*self.source(side)?.colors() {
            Colors::Ready(syntax) => Some(Arc::clone(syntax)),
            _ => None,
        }
    }

    /// The syntax for work that cannot do without. It may take a moment.
    pub(crate) fn read_syntax(
        &self,
        side: Side,
        cancel: &CancellationToken,
    ) -> Option<Arc<Syntax>> {
        let text = self.source(side)?;
        let known = text.colors().clone();
        match known {
            Colors::Ready(syntax) => return Some(syntax),
            Colors::Failed => return None,
            Colors::Missing => {}
        }
        let syntax = std::str::from_utf8(&text.bytes)
            .ok()
            .and_then(|source| Syntax::analyse(self.side_path(side), source, cancel));
        if syntax.is_some() || !cancel.is_cancelled() {
            *text.colors() = syntax.clone().map_or(Colors::Failed, Colors::Ready);
        }
        syntax
    }

    pub(super) fn line_range(
        &self,
        side: Side,
        bytes: Range<usize>,
    ) -> Option<crate::packet::LineRange> {
        let starts = &self.source(side)?.starts;
        let line = |byte| starts.partition_point(|start| *start as usize <= byte) as u32;
        let start = line(bytes.start);
        let end = line(bytes.end.checked_sub(1)?);
        (start > 0 && end >= start).then_some(crate::packet::LineRange { start, end })
    }

    fn source(&self, side: Side) -> Option<&Text> {
        match side {
            Side::Base => self.base.as_ref(),
            Side::Current => self.current.as_ref(),
        }
    }
}

fn context_hunks(
    changes: impl Iterator<Item = imara_diff::Hunk>,
    base: &Text,
    current: &Text,
) -> Vec<Hunk> {
    let mut groups = Vec::new();
    let mut hunk: Option<Hunk> = None;
    for change in changes {
        if let Some(group) = &hunk
            && change.before.start - group.base.end > 2 * CONTEXT
        {
            groups.extend(hunk.take().map(|group| finish(group, base, current)));
        }
        let group = hunk.get_or_insert_with(|| {
            let leading = CONTEXT.min(change.before.start).min(change.after.start);
            let base_start = change.before.start - leading;
            let current_start = change.after.start - leading;
            Hunk {
                id: HunkId {
                    fingerprint: blake3::hash(&[]),
                    base_start,
                    current_start,
                },
                base: base_start..base_start,
                current: current_start..current_start,
                lines: Vec::new(),
                paired: Arc::default(),
            }
        });
        extend_context(group, change.before.start - group.base.end);
        group
            .lines
            .extend(change.before.clone().map(|line| ReviewLine {
                base: Some(line),
                current: None,
            }));
        group
            .lines
            .extend(change.after.clone().map(|line| ReviewLine {
                base: None,
                current: Some(line),
            }));
        group.base.end = change.before.end;
        group.current.end = change.after.end;
    }
    groups.extend(hunk.map(|group| finish(group, base, current)));
    groups
}

fn extend_context(group: &mut Hunk, count: u32) {
    group.lines.extend((0..count).map(|offset| ReviewLine {
        base: Some(group.base.end + offset),
        current: Some(group.current.end + offset),
    }));
    group.base.end += count;
    group.current.end += count;
}

fn finish(mut hunk: Hunk, base: &Text, current: &Text) -> Hunk {
    let count = CONTEXT
        .min(base.len() as u32 - hunk.base.end)
        .min(current.len() as u32 - hunk.current.end);
    extend_context(&mut hunk, count);
    hunk.paired = Arc::new(PairedLines::new(&hunk.lines));
    let mut fingerprint = blake3::Hasher::new();
    for line in &hunk.lines {
        let (side, index) = line.location();
        let text = match side {
            Side::Base => base,
            Side::Current => current,
        };
        fingerprint.update(&[line.marker()]);
        let bytes = text.line(index).expect("line in diff source").as_bytes();
        fingerprint.update(&(bytes.len() as u32).to_le_bytes());
        fingerprint.update(bytes);
    }
    hunk.id.fingerprint = fingerprint.finalize();
    hunk
}

fn text_bytes(file: Option<&FileVersion>) -> Option<Arc<[u8]>> {
    match file.map(|file| &file.content) {
        None => Some(Arc::from([])),
        Some(Content::Text(bytes)) if std::str::from_utf8(bytes).is_ok() => Some(bytes.clone()),
        _ => None,
    }
}

fn mode_change(change: &Change) -> Option<String> {
    let before = change.base.as_ref()?.mode?;
    let after = change.working.as_ref()?.mode?;
    (before != after).then(|| format!("Mode: {} → {}", mode_label(before), mode_label(after)))
}

fn mode_label(mode: FileMode) -> &'static str {
    match mode {
        FileMode::Regular => "regular",
        FileMode::Executable => "executable",
        FileMode::Symlink => "symlink",
        FileMode::Gitlink => "submodule",
    }
}

fn describe(file: Option<&FileVersion>) -> String {
    use crate::vcs::display_path;
    match file.map(|file| &file.content) {
        None => "absent".into(),
        Some(Content::Text(bytes)) => format!("text ({} bytes)", bytes.len()),
        Some(Content::Binary(bytes)) => format!("binary ({} bytes)", bytes.len()),
        Some(Content::Symlink(path)) => format!("symlink → {}", display_path(path)),
        Some(Content::Gitlink { object_id }) => object_id.as_ref().map_or_else(
            || "submodule worktree".into(),
            |id| format!("submodule {id}"),
        ),
        Some(Content::Oversized { bytes }) => format!("oversized ({bytes} bytes)"),
        Some(Content::Unavailable(reason)) => match reason {
            Unavailable::Sparse => "sparse path",
            Unavailable::Unsupported => "unsupported entry",
            Unavailable::OverBudget => "exceeds capture budget",
            Unavailable::Obstructed => "obstructed path",
            Unavailable::Unreadable => "unreadable",
            Unavailable::ChangedDuringScan => "changed during scan",
        }
        .into(),
    }
}

fn summary_identity(change: &Change) -> Digest {
    let mut hash = blake3::Hasher::new();
    for file in [
        change.base.as_ref(),
        change.index.as_ref(),
        change.working.as_ref(),
    ] {
        if let Some(file) = file {
            if let Some(mode) = file.mode {
                hash.update(mode_label(mode).as_bytes());
            }
            match &file.content {
                Content::Text(bytes) | Content::Binary(bytes) => {
                    hash.update(blake3::hash(bytes).as_bytes());
                }
                other => {
                    hash.update(format!("{other:?}").as_bytes());
                }
            }
        }
        hash.update(&[0]);
    }
    hash.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(base: &str, current: &str) -> Change {
        let version = |text: &str| FileVersion {
            mode: Some(FileMode::Regular),
            content: Content::Text(Arc::from(text.as_bytes())),
        };
        Change {
            path: "a.rs".into(),
            renamed_from: None,
            kind: ChangeKind::Modified,
            base: Some(version(base)),
            index: None,
            working: Some(version(current)),
            provenance: Provenance::default(),
        }
    }

    #[test]
    fn current_lines_are_added_changed_or_follow_removed_ones() {
        let looks = |base, current: &str| {
            let changes = File::build(&change(base, current), 100).current_changes();
            let count = current.lines().count();
            (0..count)
                .map(
                    |line| match changes.iter().find_map(|change| change.at(line, count)) {
                        None => ' ',
                        Some(LineChange::Added) => '+',
                        Some(LineChange::Changed) => '~',
                        Some(LineChange::Removed) => '-',
                    },
                )
                .collect::<String>()
        };
        assert_eq!(looks("a\nb\nc\n", "a\nB\nnew\nc\n"), " ~+ ");
        assert_eq!(looks("a\nb\nc\n", "a\nc\n"), " -");
        assert_eq!(looks("a\nb\nc\n", "a\nb\n"), " -");
        assert_eq!(looks("", "a\nb\n"), "++");
    }

    #[test]
    fn a_file_without_time_for_its_syntax_is_analysed_again() {
        let change = change("fn late() {}\n", "fn later() {}\n");
        let cancel = CancellationToken::new();
        let mut file = File::build(&change, 100);
        let mut budget = crate::syntax::MAX_BYTES;
        let work = file.plan_syntax(true, &mut budget);
        assert_eq!(work.sides, [true, true]);
        file.analyse(work, Instant::now(), &cancel);
        assert!(file.syntax_missed && file.syntax(Side::Current).is_none());
        let files = analyse_files(
            vec![Planned::New(Box::new(File::build(&change, 100)), work)],
            &cancel,
        );
        assert!(!files[0].syntax_missed && files[0].syntax(Side::Current).is_some());
    }
}
