// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{path::PathBuf, sync::Arc};

use anyhow::{Context, Result, bail, ensure};
use tokio_util::sync::CancellationToken;

use super::{File, Hunk, Side};
use crate::{
    store::{DEFAULT_SESSION, ReviewState, Store},
    vcs::{
        Change, ChangeKind, Content, FileMode, FileVersion, Provenance, Revision, VcsBackend,
        Workspace, checkpoint,
        git::{
            GitBackend, IndexSource, apply_stage, check_stage_attributes, stage_patch, stage_source,
        },
        snapshot::SnapshotFile,
    },
};

const FILE_BYTES: u64 = 1024 * 1024;
const LINE_BUDGET: usize = 140_000;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Plan {
    workspace: Workspace,
    pub path: PathBuf,
    mark: String,
    head: Option<Revision>,
    expected: IndexSource,
    working: SnapshotFile,
    patch: Vec<u8>,
    pub preview: String,
    pub partly_staged: bool,
}

impl Plan {
    pub fn apply(&self, cancel: &CancellationToken) -> Result<()> {
        ensure!(!cancel.is_cancelled(), "Staging cancelled");
        verify_acceptance(&self.workspace, &self.mark)?;
        ensure!(
            GitBackend.resolve_base(&self.workspace, "HEAD")?.revision == self.head,
            "HEAD changed after the staging preview; refresh and select the hunk again"
        );
        check_stage_attributes(&self.workspace, &self.path)?;
        ensure!(
            stage_source(&self.workspace, &self.path)? == self.expected,
            "Index changed after the staging preview; refresh and select the hunk again"
        );
        ensure!(
            checkpoint::observe_file(&self.workspace, &self.path, FILE_BYTES)? == self.working,
            "Source changed after the staging preview; review the new bytes first"
        );
        ensure!(!cancel.is_cancelled(), "Staging cancelled");
        apply_stage(&self.workspace, &self.patch)
    }
}

pub(crate) fn prepare(
    workspace: &Workspace,
    file: &File,
    hunk: usize,
    mark: String,
    cancel: &CancellationToken,
) -> Result<Plan> {
    ensure!(workspace.is_git(), "This workspace has no Git index");
    ensure!(
        file.kind == ChangeKind::Modified
            && file.renamed_from.is_none()
            && !file.provenance.incomplete,
        "Staging supports existing regular text files with complete observations"
    );
    let accepted = file.hunks.get(hunk).context("Select an accepted hunk")?;
    verify_acceptance(workspace, &mark)?;
    let head = GitBackend.resolve_base(workspace, "HEAD")?.revision;
    check_stage_attributes(workspace, &file.path)?;
    let expected = stage_source(workspace, &file.path)?;
    let working = checkpoint::observe_file(workspace, &file.path, FILE_BYTES)?;
    let SnapshotFile::Regular { permissions, bytes } = &working else {
        bail!("The reviewed file is no longer a regular file");
    };
    let Content::Text(index_bytes) = &expected.version.content else {
        bail!("The index source is not text")
    };
    ensure!(
        !index_bytes.is_empty(),
        "An empty index entry may be intent-to-add; use Git to stage it"
    );
    ensure!(
        file.source_text(Side::Current)
            .is_some_and(|text| text.as_bytes() == bytes.as_ref()),
        "Source changed since this hunk was accepted; refresh review first"
    );
    let mode = if permissions & 0o100 != 0 {
        FileMode::Executable
    } else {
        FileMode::Regular
    };
    ensure!(
        expected.version.mode == Some(mode),
        "The index and working copy have different file modes"
    );
    ensure!(bytes != index_bytes, "The file content is already staged");

    let index_view = File::build(
        &Change {
            path: file.path.clone(),
            renamed_from: None,
            kind: ChangeKind::Modified,
            base: Some(expected.version.clone()),
            index: None,
            working: Some(FileVersion {
                mode: Some(mode),
                content: Content::Text(Arc::clone(bytes)),
            }),
            provenance: Provenance::default(),
        },
        LINE_BUDGET,
    );
    let mut candidates = index_view
        .hunks
        .iter()
        .filter(|candidate| changes(&index_view, candidate).eq(changes(file, accepted)));
    let matched = candidates.next().context(
        "No exact index hunk matches this acceptance; inspect existing staged or overlapping edits",
    )?;
    ensure!(
        candidates.next().is_none(),
        "Index hunk identity is ambiguous"
    );
    let left = index_view
        .source_offsets(Side::Base, &matched.base)
        .context("Missing index preimage")?;
    let right = index_view
        .source_offsets(Side::Current, &matched.current)
        .context("Missing reviewed postimage")?;
    let mut staged = index_bytes.to_vec();
    staged.splice(left, bytes[right].iter().copied());
    ensure!(
        staged.as_slice() != index_bytes.as_ref(),
        "The selected text is already staged"
    );
    ensure!(!cancel.is_cancelled(), "Staging cancelled");
    let (patch, preview) = stage_patch(&file.path, &expected, &staged)?;
    let partly_staged = file.provenance.staged
        || head
            .as_ref()
            .map(|head| GitBackend.read_revision_file(workspace, head, &file.path))
            .transpose()?
            .flatten()
            .as_ref()
            != Some(&expected.version);
    Ok(Plan {
        workspace: workspace.clone(),
        path: file.path.clone(),
        mark,
        head,
        expected,
        working,
        patch,
        preview,
        partly_staged,
    })
}

fn changes<'a>(file: &'a File, hunk: &'a Hunk) -> impl Iterator<Item = (u8, u32, &'a str)> {
    let mut current = hunk.current.start;
    hunk.lines.iter().filter_map(move |line| {
        let start = current;
        current += u32::from(line.current.is_some());
        match (line.base, line.current) {
            (Some(_), None) => Some((b'-', start, file.text(*line))),
            (None, Some(_)) => Some((b'+', start, file.text(*line))),
            _ => None,
        }
    })
}

fn verify_acceptance(workspace: &Workspace, mark: &str) -> Result<()> {
    let store = Store::existing(workspace)?.context("Accept the hunk before staging")?;
    let session = store
        .session(DEFAULT_SESSION)?
        .context("Accept the hunk before staging")?;
    ensure!(
        session
            .state
            .marks
            .iter()
            .any(|entry| entry.hunk_id == mark && entry.state == ReviewState::Accepted),
        "The hunk is no longer accepted"
    );
    Ok(())
}
