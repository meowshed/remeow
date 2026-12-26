// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    io::Write as _,
    ops::Range,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use tokio_util::sync::CancellationToken;

use super::{File, Hunk, Review, ReviewLine, Side};
use crate::{
    domain::WorkspaceVersion,
    vcs::{Baseline, ChangeKind, FileMode, Workspace, checkpoint, snapshot::SnapshotFile},
};

const FILE_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Plan {
    workspace: Workspace,
    pub path: PathBuf,
    pub base: String,
    pub patch: String,
    preimage: SnapshotFile,
}

impl Plan {
    pub fn export(&self, destination: &Path) -> Result<PathBuf> {
        let destination = self.workspace.root.join(destination);
        let parent = destination.parent().context("choose a patch file path")?;
        let mut file = tempfile::NamedTempFile::new_in(parent).context("open patch destination")?;
        file.write_all(self.patch.as_bytes())?;
        file.as_file().sync_all()?;
        ensure!(
            checkpoint::observe_file(&self.workspace, &self.path, FILE_BYTES)? == self.preimage,
            "source changed since the preview; refresh and select the hunk again"
        );
        file.persist_noclobber(&destination)
            .context("create a new patch file; the destination may already exist")?;
        Ok(destination)
    }
}

pub(crate) fn prepare(
    workspace: &Workspace,
    base: &Baseline,
    file: &File,
    index: usize,
    iteration: bool,
    cancel: &CancellationToken,
) -> Result<Plan> {
    ensure!(
        file.renamed_from.is_none()
            && matches!(
                file.kind,
                ChangeKind::Added | ChangeKind::Deleted | ChangeKind::Modified
            ),
        "only regular file additions, deletions and edits have an exact reverse patch"
    );
    let selected = file
        .hunks
        .get(index)
        .context("select a regular text hunk")?;
    let preimage = checkpoint::observe_file(workspace, &file.path, FILE_BYTES)?;
    ensure!(
        matches_source(&preimage, file, workspace.is_git()),
        "source changed since the review was read; refresh and select the hunk again"
    );
    let base_label = base.revision.as_ref().map_or_else(
        || base.label.clone(),
        |revision| format!("{} · {}", base.label, revision.id),
    );
    let patch = if iteration && !workspace.is_directory() {
        let comparison = workspace.backend().compare(workspace, base, cancel)?;
        let review = Review::refresh(&comparison, WorkspaceVersion::default(), cancel, None)?;
        let pinned = review
            .files
            .iter()
            .find(|candidate| candidate.path == file.path)
            .context(
                "the iteration hunk has no pinned-base counterpart; choose the base comparison",
            )?;
        ensure!(
            pinned.renamed_from.is_none(),
            "the pinned base represents this as a rename"
        );
        ensure!(
            matches_source(&preimage, pinned, workspace.is_git()),
            "source changed while resolving the pinned base; refresh and select again"
        );
        let mut candidates = pinned.hunks.iter().filter(|hunk| {
            pinned.kind == file.kind
                && hunk.current == selected.current
                && patch_lines(pinned, hunk).eq(patch_lines(file, selected))
        });
        let hunk = candidates.next().context(
            "the iteration hunk has no exact base-relative match; choose the base comparison",
        )?;
        ensure!(
            candidates.next().is_none(),
            "multiple base-relative hunks match the selected region"
        );
        reverse_patch(pinned, hunk)?
    } else {
        reverse_patch(file, selected)?
    };
    ensure!(
        checkpoint::observe_file(workspace, &file.path, FILE_BYTES)? == preimage,
        "source changed during the preview; refresh and select again"
    );
    Ok(Plan {
        workspace: workspace.clone(),
        path: file.path.clone(),
        base: base_label,
        patch,
        preimage,
    })
}

pub(crate) fn restore_region(
    workspace: &Workspace,
    path: PathBuf,
    id: &str,
    preimage: SnapshotFile,
    span: Range<usize>,
    replacement: &str,
) -> Result<Plan> {
    use std::fmt::Write as _;
    let SnapshotFile::Regular { bytes, .. } = &preimage else {
        bail!("an exact restore patch requires a regular text file");
    };
    let text = std::str::from_utf8(bytes)?;
    let (prefix, changed, suffix) = (
        text.get(..span.start)
            .context("invalid protected range start")?,
        text.get(span.clone()).context("invalid protected range")?,
        text.get(span.end..)
            .context("invalid protected range end")?,
    );
    let prefix_lines = prefix.split_inclusive('\n').count();
    let start = prefix_lines.saturating_sub(3);
    let before = prefix.split_inclusive('\n').skip(start);
    let after = suffix.split_inclusive('\n').take(3);
    let context = before.clone().count() + after.clone().count();
    let left = checked_range(start, context + changed.split_inclusive('\n').count())?;
    let right = checked_range(start, context + replacement.split_inclusive('\n').count())?;
    let old = path_label("a/", &path);
    let new = path_label("b/", &path);
    let mut patch = format!("diff --git {old} {new}\n--- {old}\n+++ {new}\n");
    writeln!(patch, "@@ -{} +{} @@", range(&left), range(&right))?;
    for (marker, lines) in [
        (' ', before.collect::<Vec<_>>()),
        ('-', changed.split_inclusive('\n').collect()),
        ('+', replacement.split_inclusive('\n').collect()),
        (' ', after.collect()),
    ] {
        for line in lines {
            write_line(&mut patch, line, marker);
        }
    }
    ensure!(
        checkpoint::observe_file(workspace, &path, FILE_BYTES)? == preimage,
        "source changed during the restore preview; refresh and select again"
    );
    Ok(Plan {
        workspace: workspace.clone(),
        path,
        base: format!("Protected region {id}"),
        patch,
        preimage,
    })
}

fn checked_range(start: usize, count: usize) -> Result<Range<u32>> {
    Ok(u32::try_from(start)?..u32::try_from(start + count)?)
}

fn patch_lines<'a>(file: &'a File, hunk: &'a Hunk) -> impl Iterator<Item = (u8, &'a str)> {
    hunk.lines.iter().map(|line| {
        let marker = match (line.base, line.current) {
            (Some(_), Some(_)) => b' ',
            (Some(_), None) => b'+',
            _ => b'-',
        };
        (marker, file.text(*line))
    })
}

fn matches_source(preimage: &SnapshotFile, file: &File, git: bool) -> bool {
    if file.kind == ChangeKind::Deleted {
        return preimage == &SnapshotFile::Absent;
    }
    let executable = if git { 0o100 } else { 0o111 };
    matches!((preimage, file.source_text(Side::Current)), (SnapshotFile::Regular { bytes, permissions }, Some(text))
        if bytes.as_ref() == text.as_bytes() &&
            file.current_mode == Some(if permissions & executable != 0 { FileMode::Executable } else { FileMode::Regular }))
}

fn reverse_patch(file: &File, hunk: &Hunk) -> Result<String> {
    use std::fmt::Write as _;
    let old = path_label("a/", &file.path);
    let new = path_label("b/", &file.path);
    let mut output = format!("diff --git {old} {new}\n");
    let (before, after) = match file.kind {
        ChangeKind::Added => {
            writeln!(
                output,
                "deleted file mode {}",
                patch_mode(file.current_mode)?
            )?;
            (old.as_str(), "/dev/null")
        }
        ChangeKind::Deleted => {
            writeln!(output, "new file mode {}", patch_mode(file.base_mode)?)?;
            ("/dev/null", new.as_str())
        }
        _ => (old.as_str(), new.as_str()),
    };
    writeln!(output, "--- {before}\n+++ {after}")?;
    writeln!(
        output,
        "@@ -{} +{} @@",
        range(&hunk.current),
        range(&hunk.base),
    )?;
    let mut added = Vec::new();
    for row in &hunk.lines {
        match (row.base, row.current) {
            (Some(_), Some(_)) => {
                for line in added.drain(..) {
                    emit(&mut output, file, line, '+')?;
                }
                emit(&mut output, file, *row, ' ')?;
            }
            (Some(_), None) => added.push(*row),
            (None, Some(_)) => emit(&mut output, file, *row, '-')?,
            _ => unreachable!("a review row has a source side"),
        }
    }
    for line in added {
        emit(&mut output, file, line, '+')?;
    }
    Ok(output)
}

fn patch_mode(mode: Option<FileMode>) -> Result<&'static str> {
    match mode {
        Some(FileMode::Regular) => Ok("100644"),
        Some(FileMode::Executable) => Ok("100755"),
        _ => bail!("only regular file permissions can be represented in a text patch"),
    }
}

fn emit(output: &mut String, file: &File, row: ReviewLine, marker: char) -> Result<()> {
    let (side, line) = if marker == '+' {
        (Side::Base, row.base.context("missing pinned-base line")?)
    } else {
        (Side::Current, row.current.context("missing current line")?)
    };
    let text = file
        .source_line(side, line)
        .context("missing text for patch preview")?;
    write_line(output, text, marker);
    Ok(())
}

fn write_line(output: &mut String, text: &str, marker: char) {
    output.push(marker);
    output.push_str(text);
    if !text.ends_with('\n') {
        output.push_str("\n\\ No newline at end of file\n");
    }
}

fn range(range: &std::ops::Range<u32>) -> String {
    let count = range.end - range.start;
    let start = range.start + u32::from(count > 0);
    format!("{start},{count}")
}

fn path_label(prefix: &str, path: &Path) -> String {
    use std::fmt::Write as _;
    let mut label = format!("\"{prefix}");
    for &byte in path.as_os_str().as_encoded_bytes() {
        match byte {
            b'"' | b'\\' => {
                label.push('\\');
                label.push(char::from(byte));
            }
            b' '..=b'~' => label.push(char::from(byte)),
            _ => {
                let _ = write!(label, "\\{byte:03o}");
            }
        }
    }
    label.push('"');
    label
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::{
        review::stage::tests::{BEFORE, Fixture, git, refused},
        vcs::{VcsBackend as _, git::GitBackend},
    };

    fn plan(fixture: &Fixture, file: &File, index: usize, iteration: bool) -> Result<Plan> {
        let base = GitBackend.resolve_base(&fixture.workspace, "HEAD")?;
        prepare(
            &fixture.workspace,
            &base,
            file,
            index,
            iteration,
            &CancellationToken::new(),
        )
    }

    #[test]
    fn the_patch_takes_back_one_hunk_and_is_never_written_over_a_file() {
        let fixture = Fixture::new();
        let plan = plan(&fixture, &fixture.file(), 1, false).unwrap();
        let area = tempfile::tempdir().unwrap();
        let target = area.path().join("undo.patch");
        let written = plan.export(&target).unwrap();
        git(
            &fixture.workspace.root,
            &["apply", written.to_str().unwrap()],
        );
        let text = fs::read_to_string(fixture.workspace.root.join("a.txt")).unwrap();
        assert_eq!(text, BEFORE.replace("one", "ONE"));
        assert!(plan.export(&target).is_err());
    }

    #[test]
    fn a_patch_needs_the_text_that_was_reviewed() {
        let fixture = Fixture::new();
        let mut file = fixture.file();
        refused(
            plan(&fixture, &file, 9, false),
            "select a regular text hunk",
        );
        fixture.write(&BEFORE.replace("one", "OTHER"));
        refused(plan(&fixture, &file, 0, false), "source changed since");
        file.renamed_from = Some("old.txt".into());
        refused(plan(&fixture, &file, 0, false), "only regular file");
    }

    #[test]
    fn a_change_of_an_iteration_is_looked_up_in_the_base() {
        let fixture = Fixture::new();
        let file = fixture.file();
        let direct = plan(&fixture, &file, 0, false).unwrap();
        assert_eq!(plan(&fixture, &file, 0, true).unwrap(), direct);
        // The same text is committed now, so the base has no such change.
        fixture.git(&["commit", "--quiet", "-am", "next"]);
        refused(plan(&fixture, &file, 0, true), "no pinned-base counterpart");
        // The line has another old text there.
        fixture.write(&BEFORE.replace("one", "first"));
        fixture.git(&["commit", "--quiet", "-am", "other"]);
        fixture.write(&BEFORE.replace("one", "ONE").replace("last", "LAST"));
        refused(
            plan(&fixture, &file, 0, true),
            "no exact base-relative match",
        );
    }
}
