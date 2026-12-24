// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Bounded, display-only evidence derived from the canonical line diff.

use std::{collections::HashMap, ops::Range, sync::Arc};

use imara_diff::{Algorithm, Diff, InternedInput};
use tokio_util::sync::CancellationToken;
use unicode_segmentation::UnicodeSegmentation;

use super::{File, Side};

const MAX_PAIR_BYTES: usize = 4096;
const MAX_PAIR_TOKENS: usize = 256;
const MAX_PAIRS: usize = 4096;
const MAX_EVIDENCE_BYTES: usize = 2 * 1024 * 1024;
const MAX_MOVE_LINES: usize = 128;
const MAX_MOVE_BYTES: usize = 16 * 1024;
const MAX_MOVE_RUNS: usize = 4096;

#[derive(Default)]
pub(crate) struct Evidence {
    pub files: Vec<FileEvidence>,
    pub moves: Vec<Move>,
    pub ambiguous_moves: usize,
    pub skipped_moves: usize,
    spans: HashMap<(usize, usize, u32), Vec<Range<usize>>>,
}

#[derive(Default, Debug, Eq, PartialEq)]
pub(crate) struct FileEvidence {
    pub aligned: usize,
    pub skipped: usize,
    pub whitespace: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Block {
    pub file: usize,
    pub lines: Range<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Move {
    pub before: Block,
    pub after: Block,
}

#[derive(Default)]
struct Occurrences {
    before: Vec<Block>,
    after: Vec<Block>,
}

impl Evidence {
    pub(crate) fn build(files: &[Arc<File>], cancel: &CancellationToken) -> Self {
        let mut result = Self::default();
        let mut pairs = MAX_PAIRS;
        let mut bytes_remaining = MAX_EVIDENCE_BYTES;
        let mut runs_remaining = MAX_MOVE_RUNS;
        let mut move_bytes_remaining = MAX_EVIDENCE_BYTES;
        let mut blocks = HashMap::<blake3::Hash, Occurrences>::new();
        for (index, file) in files.iter().enumerate() {
            if cancel.is_cancelled() {
                return result;
            }
            let mut stats = FileEvidence::default();
            for hunk in &file.hunks {
                for row_index in 0..hunk.paired.len() {
                    let [Some(left), Some(right)] = hunk.paired.row(row_index) else {
                        stats.skipped += 1;
                        continue;
                    };
                    if left == right {
                        continue;
                    }
                    let (Some(before), Some(after)) =
                        (hunk.lines[left].base, hunk.lines[right].current)
                    else {
                        continue;
                    };
                    let (Some(old), Some(new)) = (
                        file.source_line(Side::Base, before),
                        file.source_line(Side::Current, after),
                    ) else {
                        stats.skipped += 1;
                        continue;
                    };
                    let bytes = old.len() + new.len();
                    if cancel.is_cancelled() || pairs == 0 || bytes > bytes_remaining {
                        stats.skipped += 1;
                        continue;
                    }
                    pairs -= 1;
                    bytes_remaining -= bytes;
                    if let Some(aligned) = align(old, new) {
                        stats.aligned += 1;
                        stats.whitespace += usize::from(aligned.whitespace);
                        result
                            .spans
                            .insert((index, Side::Base.index(), before), aligned.before);
                        result
                            .spans
                            .insert((index, Side::Current.index(), after), aligned.after);
                    } else {
                        stats.skipped += 1;
                    }
                }
                for side in [Side::Base, Side::Current] {
                    let mut line_index = 0;
                    while line_index < hunk.lines.len() {
                        let line = hunk.lines[line_index];
                        let changed = match side {
                            Side::Base => line.base.filter(|_| line.current.is_none()),
                            Side::Current => line.current.filter(|_| line.base.is_none()),
                        };
                        let Some(start) = changed else {
                            line_index += 1;
                            continue;
                        };
                        let run = hunk.lines[line_index..]
                            .iter()
                            .take_while(|line| match side {
                                Side::Base => line.base.is_some() && line.current.is_none(),
                                Side::Current => line.current.is_some() && line.base.is_none(),
                            })
                            .count();
                        line_index += run;
                        if run < 3 {
                            continue;
                        }
                        if cancel.is_cancelled() || runs_remaining == 0 || run > MAX_MOVE_LINES {
                            result.skipped_moves += 1;
                            continue;
                        }
                        runs_remaining -= 1;
                        let range = start..start + run as u32;
                        let Some((hash, bytes)) =
                            block_identity(file, side, range.clone(), move_bytes_remaining)
                        else {
                            result.skipped_moves += 1;
                            continue;
                        };
                        move_bytes_remaining -= bytes;
                        let occurrences = blocks.entry(hash).or_default();
                        let targets = if side == Side::Base {
                            &mut occurrences.before
                        } else {
                            &mut occurrences.after
                        };
                        targets.push(Block {
                            file: index,
                            lines: range,
                        });
                    }
                }
            }
            result.files.push(stats);
        }
        for occurrences in blocks.into_values() {
            match (occurrences.before.as_slice(), occurrences.after.as_slice()) {
                ([before], [after]) if before != after => result.moves.push(Move {
                    before: before.clone(),
                    after: after.clone(),
                }),
                (before, after) if !before.is_empty() && !after.is_empty() => {
                    result.ambiguous_moves += 1
                }
                _ => {}
            }
        }
        result.moves.sort_by_key(|item| {
            (
                item.before.file,
                item.before.lines.start,
                item.after.file,
                item.after.lines.start,
            )
        });
        result
    }

    pub(crate) fn spans(&self, file: usize, side: Side, line: u32) -> &[Range<usize>] {
        self.spans
            .get(&(file, side.index(), line))
            .map_or(&[], Vec::as_slice)
    }
}

fn block_identity(
    file: &File,
    side: Side,
    lines: Range<u32>,
    budget: usize,
) -> Option<(blake3::Hash, usize)> {
    let source_bytes = file.source_offsets(side, &lines)?.len();
    if source_bytes > MAX_MOVE_BYTES.min(budget) {
        return None;
    }
    let mut hash = blake3::Hasher::new();
    let mut bytes = 0;
    let mut meaningful = 0;
    for number in lines {
        let line = file.source_line(side, number)?;
        bytes += line.len();
        meaningful += usize::from(!line.trim().is_empty());
        hash.update(&(line.len() as u64).to_le_bytes());
        hash.update(line.as_bytes());
    }
    (meaningful >= 3).then(|| (hash.finalize(), bytes))
}

#[derive(Debug, Eq, PartialEq)]
struct Alignment {
    before: Vec<Range<usize>>,
    after: Vec<Range<usize>>,
    whitespace: bool,
}

fn align(before: &str, after: &str) -> Option<Alignment> {
    if before.len() + after.len() > MAX_PAIR_BYTES {
        return None;
    }
    let before = before.strip_suffix('\n').unwrap_or(before);
    let after = after.strip_suffix('\n').unwrap_or(after);
    let old: Vec<_> = before
        .split_word_bound_indices()
        .take(MAX_PAIR_TOKENS + 1)
        .collect();
    let new: Vec<_> = after
        .split_word_bound_indices()
        .take(MAX_PAIR_TOKENS + 1)
        .collect();
    if old.len() > MAX_PAIR_TOKENS
        || new.len() > MAX_PAIR_TOKENS
        || old.is_empty()
        || new.is_empty()
    {
        return None;
    }
    let mut input = InternedInput::default();
    input.update_before(old.iter().map(|(_, token)| *token));
    input.update_after(new.iter().map(|(_, token)| *token));
    let diff = Diff::compute(Algorithm::Histogram, &input);
    let meaningful = |token: &&str| token.chars().any(|ch| ch.is_alphanumeric() || ch == '_');
    let old_words = old.iter().filter(|(_, token)| meaningful(token)).count();
    let new_words = new.iter().filter(|(_, token)| meaningful(token)).count();
    let mut same_words = old_words;
    let mut result = Alignment {
        before: Vec::new(),
        after: Vec::new(),
        whitespace: before
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .eq(after.chars().filter(|ch| !ch.is_whitespace())),
    };
    let range = |tokens: &[(usize, &str)], range: Range<u32>| -> Option<Range<usize>> {
        let first = tokens.get(range.start as usize)?;
        let last = tokens.get(range.end.checked_sub(1)? as usize)?;
        (!range.is_empty()).then_some(first.0..last.0 + last.1.len())
    };
    for hunk in diff.hunks() {
        same_words -= old[hunk.before.start as usize..hunk.before.end as usize]
            .iter()
            .filter(|(_, token)| meaningful(token))
            .count();
        if let Some(span) = range(&old, hunk.before) {
            result.before.push(span);
        }
        if let Some(span) = range(&new, hunk.after) {
            result.after.push(span);
        }
    }
    let reordered = if old_words == new_words && same_words > 0 {
        let mut tokens = old
            .iter()
            .filter(|(_, token)| meaningful(token))
            .map(|(_, token)| *token)
            .collect::<Vec<_>>();
        let mut replacement = new
            .iter()
            .filter(|(_, token)| meaningful(token))
            .map(|(_, token)| *token)
            .collect::<Vec<_>>();
        tokens.sort_unstable();
        replacement.sort_unstable();
        tokens == replacement
    } else {
        false
    };
    let confident = result.whitespace
        || reordered
        || (same_words > 0 && same_words * 5 >= old_words.min(new_words) * 2);
    (confident && (!result.before.is_empty() || !result.after.is_empty())).then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_relocated_blocks_are_unique_and_long_pairs_are_bounded() {
        use crate::vcs::{Change, ChangeKind, Content, FileMode, FileVersion, Provenance};
        let file = |path: &str, before: &str, after: &str| {
            Arc::new(File::build(
                &Change {
                    path: path.into(),
                    renamed_from: None,
                    kind: ChangeKind::Modified,
                    base: Some(FileVersion {
                        mode: Some(FileMode::Regular),
                        content: Content::Text(Arc::from(before.as_bytes())),
                    }),
                    index: None,
                    working: Some(FileVersion {
                        mode: Some(FileMode::Regular),
                        content: Content::Text(Arc::from(after.as_bytes())),
                    }),
                    provenance: Provenance::default(),
                },
                10_000,
            ))
        };
        let moved = "fn moved() {\n    work();\n}\n";
        let left = file(
            "a.rs",
            &format!("header\n{moved}footer\n"),
            "header\nfooter\n",
        );
        let right = file(
            "b.rs",
            "other-header\nfooter\n",
            &format!("other-header\n{moved}footer\n"),
        );
        let long = file(
            "long.rs",
            &format!("let value = {};\n", "a".repeat(MAX_PAIR_BYTES)),
            "let value = b;\n",
        );
        let cancel = CancellationToken::new();
        let evidence = Evidence::build(&[left.clone(), right.clone(), long], &cancel);
        assert_eq!(
            evidence.moves,
            vec![Move {
                before: Block {
                    file: 0,
                    lines: 1..4
                },
                after: Block {
                    file: 1,
                    lines: 1..4
                }
            }]
        );
        assert_eq!(evidence.files[2].skipped, 1);
        let duplicate = file(
            "c.rs",
            "other-header\nfooter\n",
            &format!("other-header\n{moved}footer\n"),
        );
        let ambiguous = Evidence::build(&[left, right, duplicate], &cancel);
        assert!(ambiguous.moves.is_empty());
        assert_eq!(ambiguous.ambiguous_moves, 1);
    }

    #[test]
    fn alignment_marks_tokens_without_changing_original_bytes() {
        let old = "let result = call(界, old_value);";
        let new = "let result = call(界, new_value);";
        let changed = align(old, new).unwrap();
        assert_eq!(&old[changed.before[0].clone()], "old_value");
        assert_eq!(&new[changed.after[0].clone()], "new_value");
        assert!(align("    value", "  value").unwrap().whitespace);
        assert!(align("unrelated source", "different content").is_none());
        assert!(align(&"x".repeat(MAX_PAIR_BYTES), "x").is_none());
        assert!(align("call(a, b)", "call(b, a)").is_some());
        assert!(align("call(value)", "Some(call(value))").is_some());
    }
}
