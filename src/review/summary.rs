// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;
use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::{
    app::directives::{State, blocks_acceptance},
    domain::WorkspaceVersion,
    packet::{Location, RepoPath},
    store::{DirectiveStatus, Store, Thread},
    vcs::{Baseline, Comparison, Revision},
};

use super::{Cursor, Review, ReviewView, Row};

#[derive(Serialize)]
pub struct Summary {
    pub baseline: Baseline,
    pub revision: Option<Revision>,
    pub files: Vec<FileSummary>,
    pub reviewed_files: usize,
    pub hunks: usize,
    pub reviewed_hunks: usize,
    pub unavailable_files: usize,
    pub directives: Vec<DirectiveSummary>,
    pub threads: Vec<ThreadSummary>,
    pub latest_round: Option<(i64, crate::store::RoundOutcome)>,
}

#[derive(Serialize)]
pub struct FileSummary {
    pub path: RepoPath,
    pub kind: String,
    pub added: u32,
    pub removed: u32,
    pub reviewed: bool,
    pub incomplete: bool,
    pub description: Option<String>,
}

#[derive(Serialize)]
pub struct DirectiveSummary {
    pub id: String,
    pub status: DirectiveStatus,
    pub attached: bool,
    /// The code at the anchor is not the one of the comment any more.
    pub rewritten: bool,
    pub anchor: Location,
    pub instruction: String,
}

#[derive(Serialize)]
pub struct ThreadSummary {
    pub thread: Thread,
    pub unread: usize,
}

/// Produce the same comparison and accepted-mark counts as the interactive review.
pub fn summarize(
    store: &Store,
    session: &str,
    comparison: &Comparison,
    cancel: &CancellationToken,
) -> Result<Summary> {
    let review = Review::refresh(comparison, WorkspaceVersion::default(), cancel, None)?;
    let state = store
        .session(session)?
        .map_or_else(State::default, |session| {
            State::from_session(comparison, session, cancel)
        });
    let mut view = ReviewView::default();
    view.update(None, &review, 24);
    view.restore_review_marks(
        &review,
        &state.marks,
        |cursor| blocks_acceptance(&state.entries, &review, cursor),
        24,
    );
    let progress = view.progress();
    let files = review
        .files
        .iter()
        .enumerate()
        .map(|(index, file)| {
            Ok(FileSummary {
                path: RepoPath::from_relative(&file.path)?,
                kind: format!("{:?}", file.kind).to_ascii_lowercase(),
                added: file.added,
                removed: file.removed,
                reviewed: view.accepted(Cursor {
                    file: index,
                    row: Row::File,
                }),
                incomplete: file.provenance.incomplete
                    || review.unavailable_mark_prefix(index).is_some(),
                description: file.description.clone(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let directives = state
        .entries
        .iter()
        .filter(|entry| entry.actionable())
        .map(|entry| DirectiveSummary {
            id: entry.saved.directive.id.clone(),
            status: entry.saved.status,
            attached: entry.attached.is_some(),
            rewritten: entry.rewritten,
            anchor: entry.location().clone(),
            instruction: entry.saved.directive.instruction.clone(),
        })
        .collect();
    let threads = store
        .conversations(session)?
        .into_iter()
        .filter(|entry| entry.unread > 0 || entry.thread.state == crate::store::ThreadState::Open)
        .map(|entry| ThreadSummary {
            thread: entry.thread,
            unread: entry.unread,
        })
        .collect();
    Ok(Summary {
        baseline: comparison.base.clone(),
        revision: comparison.head.clone(),
        files,
        reviewed_files: progress.reviewed_files,
        hunks: progress.hunks,
        reviewed_hunks: progress.reviewed_hunks,
        unavailable_files: progress.unavailable_files,
        directives,
        threads,
        latest_round: store.latest_round(session)?,
    })
}
