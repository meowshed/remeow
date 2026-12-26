// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use anyhow::{Result, ensure};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio_util::sync::CancellationToken;

use super::{App, Modal, Prompt, RepositoryRequest, Update, explore::MajorMode};
use crate::{
    config::{Command, Storage, invocation::Invocation},
    store::{DEFAULT_SESSION, RoundOutcome, Store, Verdict},
    vcs::{Baseline, Comparison, Content, checkpoint},
};

/// The name of the checkpoint that an approved review leaves.
pub(crate) const FINISHED_REVIEW: &str = "Finished review";

#[derive(Clone, Copy, Debug)]
pub struct Finished {
    round: i64,
    /// The files as they were approved.
    base: Option<i64>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Dialog {
    pub(crate) summary: Prompt,
    pub(crate) verdict: Verdict,
    generation: crate::domain::WorkspaceVersion,
    session_version: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Request {
    comparison: Arc<Comparison>,
    session_base: Baseline,
    outcome: RoundOutcome,
}

impl Request {
    pub(crate) fn run(mut self, storage: Storage, cancel: &CancellationToken) -> Result<Finished> {
        let workspace = &self.comparison.workspace;
        // Taken before the check, so that it has nothing the reviewer did not see.
        let reviewed = (self.outcome.verdict == Verdict::Reviewed)
            .then(|| checkpoint::capture(workspace, &storage.scope, storage.capture, cancel))
            .transpose()?;
        let mut store = Store::open_with_retention(workspace, storage.retention)?;
        let observed = if let Some(id) = self.outcome.checkpoint {
            store
                .compare_checkpoint(DEFAULT_SESSION, id, &storage.scope, storage.capture, cancel)?
                .comparison
        } else {
            workspace
                .backend()
                .compare(workspace, &self.comparison.base, cancel)?
        };
        ensure!(!cancel.is_cancelled(), "round recording cancelled");
        ensure!(
            observed.base == self.comparison.base
                && observed.head == self.comparison.head
                && observed.changes == self.comparison.changes,
            "The files changed. Close this, refresh and look at them first."
        );
        if store.session(DEFAULT_SESSION)?.is_none() {
            store.open_session(DEFAULT_SESSION, &self.session_base)?;
        }
        self.outcome.comparison_digest = comparison_digest(&self.comparison);
        let round = store.record_round(DEFAULT_SESSION, &self.outcome)?;
        let base = reviewed
            .map(|files| {
                store.save_checkpoint(DEFAULT_SESSION, &files, FINISHED_REVIEW, storage.capture)
            })
            .transpose()?
            .map(|saved| saved.snapshot.id);
        Ok(Finished { round, base })
    }
}

fn comparison_digest(comparison: &Comparison) -> String {
    let mut hash = blake3::Hasher::new();
    let mut field = |bytes: &[u8]| {
        hash.update(&(bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    for change in &comparison.changes {
        field(change.path.as_os_str().as_encoded_bytes());
        field(
            change
                .renamed_from
                .as_ref()
                .map_or(&[], |path| path.as_os_str().as_encoded_bytes()),
        );
        field(format!("{:?}:{:?}", change.kind, change.provenance).as_bytes());
        for version in [&change.base, &change.index, &change.working] {
            match version {
                None => field(b"absent"),
                Some(version) => {
                    field(format!("{:?}", version.mode).as_bytes());
                    match &version.content {
                        Content::Text(bytes) | Content::Binary(bytes) => {
                            field(if matches!(version.content, Content::Text(_)) {
                                b"text"
                            } else {
                                b"binary"
                            });
                            field(bytes);
                        }
                        Content::Symlink(path) => {
                            field(b"symlink");
                            field(path.as_os_str().as_encoded_bytes());
                        }
                        other => field(format!("{other:?}").as_bytes()),
                    }
                }
            }
        }
    }
    hash.finalize().to_hex().to_string()
}

impl App {
    pub(super) fn round_available(&self, command: Command) -> Option<bool> {
        if matches!(self.modal, Some(Modal::Round(_))) {
            return match command {
                Command::Choose | Command::RoundVerdict => Some(self.round_ticket.is_none()),
                Command::Close | Command::Help | Command::Cancel | Command::Quit => None,
                _ => Some(false),
            };
        }
        match command {
            Command::ReviewRound => Some(
                self.repository.is_some()
                    && self.explore.mode == MajorMode::Review
                    && !self.historical()
                    && self.round_ticket.is_none()
                    && matches!(self.modal, None | Some(Modal::Prompt(_))),
            ),
            Command::RoundVerdict => Some(false),
            _ => None,
        }
    }

    pub(super) fn open_round(&mut self) {
        self.modal = Some(Modal::Round(Box::new(Dialog {
            summary: Prompt::default(),
            verdict: if self.round_fully_reviewed() {
                Verdict::Reviewed
            } else {
                Verdict::RequestChanges
            },
            generation: self.repository_version,
            session_version: self.directives.version.unwrap_or(0),
        })));
        self.round_notice = None;
    }

    pub(super) fn round_action(&mut self, action: &Invocation) -> Option<Update> {
        if action.command == Command::ReviewRound {
            self.open_round();
            return Some(Update::Redraw);
        }
        let Some(Modal::Round(dialog)) = &mut self.modal else {
            return None;
        };
        if action.command == Command::RoundVerdict {
            dialog.verdict = match dialog.verdict {
                Verdict::Reviewed => Verdict::RequestChanges,
                Verdict::RequestChanges => Verdict::Reviewed,
            };
            return Some(Update::Redraw);
        }
        if action.command != Command::Choose {
            return None;
        }
        let verdict = dialog.verdict;
        let summary = dialog.summary.text.clone();
        let version = dialog.session_version;
        if dialog.generation != self.repository_version
            || version != self.directives.version.unwrap_or(0)
        {
            self.round_notice = Some("The review changed. Close this and open it again.".into());
            return Some(Update::Redraw);
        }
        if verdict == Verdict::Reviewed && !self.round_fully_reviewed() {
            self.round_notice = Some(
                "Accept every change and settle every open comment before you approve.".into(),
            );
            return Some(Update::Redraw);
        }
        let view = self.repository.as_ref()?;
        let progress = self.review.progress();
        let outcome = RoundOutcome {
            baseline: view.comparison.base.clone(),
            revision: view.comparison.head.clone(),
            checkpoint: view.checkpoint.as_ref().map(|checkpoint| checkpoint.id),
            comparison_digest: String::new(),
            session_version: version,
            iteration: view
                .latest_delivery
                .as_ref()
                .map(|delivery| delivery.iteration),
            verdict,
            summary,
            files: progress.files,
            reviewed_files: progress.reviewed_files,
            hunks: progress.hunks,
            reviewed_hunks: progress.reviewed_hunks,
            unavailable_files: progress.unavailable_files,
            open_directives: self
                .directives
                .entries
                .iter()
                .filter(|entry| entry.actionable())
                .count(),
            accepted: {
                let mut ids = self
                    .directives
                    .marks
                    .iter()
                    .filter(|mark| mark.state == crate::store::ReviewState::Accepted)
                    .map(|mark| mark.hunk_id.as_str())
                    .collect::<std::collections::HashSet<_>>();
                (0..view.review.files.len())
                    .flat_map(|file| view.review.mark_ids(file))
                    .filter(|id| ids.remove(id.as_str()))
                    .collect()
            },
        };
        self.round_notice = Some("Checking that the files are the same…".into());
        Some(Update::Round(Box::new(Request {
            comparison: Arc::clone(&view.comparison),
            session_base: view.git_base.clone(),
            outcome,
        })))
    }

    fn round_fully_reviewed(&self) -> bool {
        let progress = self.review.progress();
        self.repository.as_ref().is_some_and(|view| {
            !view.comparison.workspace.is_directory() || view.checkpoint.is_some()
        }) && progress.files == progress.reviewed_files
            && progress.hunks == progress.reviewed_hunks
            && progress.unavailable_files == 0
            && !self
                .directives
                .entries
                .iter()
                .any(|entry| entry.actionable())
    }

    pub(super) fn round_key(&mut self, key: KeyEvent) -> Option<Update> {
        let Some(Modal::Round(dialog)) = &mut self.modal else {
            return None;
        };
        if self.round_ticket.is_some() {
            return Some(Update::Unchanged);
        }
        if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            return Some(self.invoke(Invocation::plain(Command::RoundVerdict)));
        }
        if key.code == KeyCode::Char('a') && key.modifiers == KeyModifiers::CONTROL {
            return Some(self.accept_all_and_finish());
        }
        if key.code == KeyCode::Enter {
            return Some(self.invoke(Invocation::plain(Command::Choose)));
        }
        dialog.summary.edit(key).then_some(Update::Redraw)
    }

    pub(crate) fn finish_round(
        &mut self,
        ticket: crate::domain::Ticket,
        result: std::io::Result<Finished>,
    ) -> Option<RepositoryRequest> {
        self.round_ticket = None;
        if ticket.workspace.session != self.repository_version.session {
            return None;
        }
        let request = result.as_ref().ok().map(|finished| {
            finished
                .base
                .map_or(RepositoryRequest::Refresh, RepositoryRequest::Checkpoint)
        });
        self.round_notice = Some(match result {
            Ok(Finished {
                round,
                base: Some(_),
            }) => format!("Review {round} is finished. You see what changes from now on."),
            Ok(Finished { round, .. }) => format!("Review {round} is finished."),
            Err(error) => error.to_string(),
        });
        if request.is_some() {
            // What was accepted belongs to the finished review.
            self.undo = super::undo::State::default();
        }
        if request.is_some() && matches!(self.modal, Some(Modal::Round(_))) {
            self.modal = None;
        }
        request
    }
}
