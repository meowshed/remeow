// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

mod storage;

use std::{collections::HashSet, io, sync::Arc};

use crate::{
    packet::{DirectiveKind, Location, Side},
    store::{DirectiveStatus, ReviewMark, ReviewState},
};
use anyhow::{Context, Result};
pub(crate) use storage::{
    Candidate, Entry, Kept, ProjectedThread, Response, State, project_threads, thread_candidates,
};
pub use storage::{Capture, Draft, History, Request};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio_util::sync::CancellationToken;

use super::{App, HitMap, Modal, Pane, Update, explore::MajorMode};
use crate::{
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    domain::Ticket,
    review::{Cursor, Motion, Review, Row, Side as ReviewSide},
};

impl Draft {
    pub(crate) fn paste(&mut self, value: &str) {
        self.choosing = false;
        self.editor.paste(&mut self.instruction, value);
    }

    fn turn_kind(&mut self, step: usize) {
        let all = DirectiveKind::ALL;
        let index = all.iter().position(|kind| *kind == self.kind).unwrap_or(0);
        self.kind = all[(index + step) % all.len()];
    }
}

impl App {
    pub(crate) fn expire_review_marks(&self) -> Option<Request> {
        if matches!(
            self.watch_status(),
            Some(
                super::watch::Status::Changed(_)
                    | super::watch::Status::Records
                    | super::watch::Status::Unknown
            )
        ) {
            return None;
        }
        let version = self.directives.version?;
        let review = &self.repository.as_ref()?.review;
        let mut ids: HashSet<_> = self
            .directives
            .marks
            .iter()
            .filter(|mark| {
                mark.state == ReviewState::Accepted && mark.hunk_id.starts_with(&review.mark_scope)
            })
            .map(|mark| mark.hunk_id.as_str())
            .collect();
        if ids.is_empty() {
            return None;
        }
        for index in 0..review.files.len() {
            if let Some(prefix) = review.unavailable_mark_prefix(index) {
                ids.retain(|id| !id.starts_with(&prefix));
            } else {
                for id in review.mark_ids(index) {
                    ids.remove(id.as_str());
                }
            }
            if ids.is_empty() {
                return None;
            }
        }
        Some(Request::Expire {
            ids: ids.into_iter().map(str::to_owned).collect(),
            version,
        })
    }

    pub(crate) fn install_shared_review(&mut self, ticket: Ticket, state: State) -> bool {
        if ticket.workspace == self.repository_version
            && let Some(view) = &self.repository
            && state.version > self.directives.version
        {
            let review = Arc::clone(&view.review);
            self.install_directives(state, &review);
            true
        } else {
            false
        }
    }

    pub(super) fn install_directives(&mut self, mut state: State, review: &Review) {
        if let Some(drafts) = state.drafts.take() {
            self.drafts = drafts;
        }
        if self.directives.version > state.version && state.notice.is_none() {
            return;
        }
        if state.version.is_some() {
            self.review.restore_review_marks(
                review,
                &state.marks,
                |cursor| blocks_acceptance(&state.entries, review, cursor),
                self.review_height(),
            );
        }
        self.directives = state;
        self.refresh_risk_filter();
    }

    pub(crate) fn finish_directive(
        &mut self,
        ticket: Ticket,
        outcome: io::Result<Response>,
        draft: Option<Box<Draft>>,
    ) -> bool {
        if ticket.workspace.session != self.repository_version.session {
            return false;
        }
        let saved = draft.is_some();
        if matches!(outcome, Ok(Response::State(_))) {
            self.undo.saved();
        }
        match outcome {
            Ok(Response::State(state)) if ticket.workspace == self.repository_version => {
                if let Some(view) = &self.repository {
                    let review = Arc::clone(&view.review);
                    self.install_directives(state, &review);
                }
                if saved && self.exact_visual() {
                    self.clear_exact_selection();
                }
                if std::mem::take(&mut self.finish_after_accept) && self.modal.is_none() {
                    self.open_round();
                }
            }
            Ok(Response::History(history)) => {
                if matches!(&self.modal, Some(Modal::DirectiveHistoryLoading(id)) if history.thread.directive_id.as_ref() == Some(id))
                {
                    if ticket.workspace == self.repository_version {
                        self.modal = Some(Modal::DirectiveHistory {
                            history,
                            offset: 0,
                            candidate: 0,
                        });
                    } else {
                        self.modal = None;
                        self.directives.notice =
                            Some("The files changed. Open the comment again.".into());
                    }
                }
            }
            Ok(_) => return true,
            Err(error) => {
                if matches!(&self.modal, Some(Modal::DirectiveHistoryLoading(_))) {
                    self.modal = None;
                }
                self.directive_write_failed(error, draft);
            }
        }
        false
    }

    pub(crate) fn directive_write_failed(&mut self, error: io::Error, draft: Option<Box<Draft>>) {
        self.undo.failed();
        self.finish_after_accept = false;
        self.directives.notice = Some(error.to_string());
        if let Some(view) = &self.repository {
            self.review.restore_review_marks(
                &view.review,
                &self.directives.marks,
                |cursor| blocks_acceptance(&self.directives.entries, &view.review, cursor),
                self.review_height(),
            );
        }
        if let Some(draft) = draft {
            self.keep_comment(Kept::of(&draft));
            if self.modal.is_none() {
                self.modal = Some(Modal::DirectiveDraft(draft));
            } else {
                self.draft_retry = Some(draft);
            }
        }
    }

    pub(crate) fn directive_entries(
        &self,
        matching: Option<&Location>,
    ) -> impl Iterator<Item = &Entry> {
        self.directives.entries.iter().filter(move |entry| {
            matching.is_none_or(|location| {
                entry
                    .attached
                    .as_ref()
                    .is_some_and(|entry| intersects(entry, location))
            })
        })
    }

    fn selected_directive(&self, argument: &Argument) -> Option<&Entry> {
        if let Argument::Text(id) = argument {
            return self
                .directives
                .entries
                .iter()
                .find(|entry| entry.saved.directive.id == *id);
        }
        let Some(Modal::Directives {
            ref matching,
            selected,
        }) = self.modal
        else {
            return None;
        };
        self.directive_entries(matching.as_ref().map(|capture| &capture.location))
            .nth(selected)
    }

    pub(super) fn directive_available(&self, command: Command) -> Option<bool> {
        match self.modal {
            Some(Modal::DirectiveDraft(ref draft)) => {
                return Some(match command {
                    Command::Choose => !draft.instruction.trim().is_empty(),
                    Command::DirectiveKindNext | Command::Help => true,
                    _ => false,
                });
            }
            Some(Modal::Directives { ref matching, .. }) => {
                return Some(match command {
                    Command::Choose => {
                        matching.is_some() || self.selected_directive(&Argument::None).is_some()
                    }
                    Command::Directive
                    | Command::DirectiveResolve
                    | Command::DirectiveReattach
                    | Command::DirectiveThread => {
                        self.selected_directive(&Argument::None).is_some()
                    }
                    Command::ReviewUp | Command::ReviewDown | Command::Close | Command::Help => {
                        true
                    }
                    _ => false,
                });
            }
            Some(Modal::AcceptSection { ref ids, .. }) => {
                return Some(match command {
                    Command::Choose => !ids.is_empty(),
                    Command::Close | Command::Help => true,
                    Command::ReviewUp | Command::ReviewDown => true,
                    _ => false,
                });
            }
            Some(Modal::DirectiveHistoryLoading(_)) => {
                return Some(matches!(command, Command::Close | Command::Help));
            }
            Some(Modal::DirectiveHistory {
                ref history,
                candidate,
                ..
            }) => {
                return Some(
                    (command == Command::Compare && history.candidates.len() > 1)
                        || (command == Command::DirectiveReattach
                            && history.version.is_some()
                            && history
                                .candidates
                                .get(candidate)
                                .is_some_and(|item| item.current))
                        || matches!(
                            command,
                            Command::Close
                                | Command::Help
                                | Command::ReviewUp
                                | Command::ReviewDown
                                | Command::Choose
                        ),
                );
            }
            Some(Modal::Prompt(_)) | None => {}
            _ => return None,
        }
        match command {
            Command::Directive => Some(
                self.repository.is_some()
                    && (self.focus == Pane::Main
                        || (self.focus == Pane::Context && self.auxiliary.context.is_some())),
            ),
            Command::AskRevert => Some(
                self.explore.mode == MajorMode::Review
                    && self.focus == Pane::Main
                    && !self.historical()
                    && self.repository.as_ref().is_some_and(|view| {
                        self.review.at_file()
                            || !self.review.selected_hunks(&view.review).is_empty()
                    }),
            ),
            Command::DirectiveResolve | Command::DirectiveReattach | Command::DirectiveThread => {
                Some(!self.directives.entries.is_empty())
            }
            Command::DirectiveKindNext => Some(false),
            Command::AcceptAll | Command::ShowAccepted => Some(
                self.repository
                    .as_ref()
                    .is_some_and(|view| !view.review.files.is_empty()),
            ),
            Command::ReviewReopen => Some(
                self.explore.mode == MajorMode::Review
                    && self.focus == Pane::Main
                    && !self.review.is_empty()
                    && self.review.accepted(self.review.cursor()),
            ),
            _ => None,
        }
    }

    pub(super) fn directive_text(&mut self, key: KeyEvent) -> Option<Update> {
        let Some(Modal::DirectiveDraft(draft)) = &mut self.modal else {
            return None;
        };
        if key.code == KeyCode::Char('s') && key.modifiers == KeyModifiers::CONTROL {
            return Some(self.invoke(Invocation::plain(Command::Choose)));
        }
        let plain = key.modifiers.is_empty();
        if key.code == KeyCode::Enter && plain {
            if draft.instruction.trim().is_empty() {
                self.composer_notice = Some("Write a comment first.".into());
                return Some(Update::Redraw);
            }
            return Some(self.invoke(Invocation::plain(Command::Choose)));
        }
        if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            draft.choosing = !draft.choosing;
            return Some(Update::Redraw);
        }
        // Whoever types wants to write.
        if draft.choosing
            && (plain || key.modifiers == KeyModifiers::SHIFT)
            && matches!(key.code, KeyCode::Char(ch) if ch != ' ')
        {
            draft.choosing = false;
        }
        if draft.choosing && plain {
            match key.code {
                KeyCode::Right | KeyCode::Char(' ') => draft.turn_kind(1),
                KeyCode::Left => draft.turn_kind(DirectiveKind::ALL.len() - 1),
                KeyCode::Up => draft.choosing = false,
                _ => return Some(Update::Unchanged),
            }
            return Some(Update::Redraw);
        }
        draft
            .editor
            .edit(&mut draft.instruction, key)
            .then_some(Update::Redraw)
    }

    pub(super) fn directive_capture(&self) -> Result<Capture> {
        self.capture_here(false)
    }

    /// The place at the cursor, or the whole change around it.
    fn capture_here(&self, change: bool) -> Result<Capture> {
        let view = self.repository.as_ref().context("Open a worktree first")?;
        if self.focus == Pane::Context {
            use super::auxiliary::ContextSource;
            let source = self
                .auxiliary
                .context
                .as_ref()
                .context("Open a context source")?;
            let (first, last) = self
                .exact_line_selection()
                .unwrap_or((self.auxiliary.context_line, self.auxiliary.context_line));
            let range = crate::packet::LineRange {
                start: u32::try_from(first + 1)?,
                end: u32::try_from(last + 1)?,
            };
            let (text, syntax, side, revision) = match source {
                ContextSource::Explore(doc) => (
                    doc.text(),
                    doc.syntax.clone(),
                    Side::Current,
                    &view.comparison.head,
                ),
                ContextSource::Review { file, side } => {
                    let (packet_side, revision) = match side {
                        ReviewSide::Current => {
                            if view.comparison.historical() {
                                (Side::Revision, &view.comparison.target)
                            } else {
                                (Side::Current, &view.comparison.head)
                            }
                        }
                        ReviewSide::Base => (
                            if view.checkpoint.is_some() {
                                Side::PreviousSnapshot
                            } else {
                                Side::Baseline
                            },
                            &view.comparison.base.revision,
                        ),
                    };
                    (
                        file.source_text(*side)
                            .context("Context source unavailable")?,
                        file.read_syntax(*side, &CancellationToken::new()),
                        packet_side,
                        revision,
                    )
                }
            };
            return Capture::new(
                source.path(),
                side,
                revision.as_ref().map_or("empty", |rev| &rev.id),
                text,
                range,
            )
            .map(|capture| capture.with_syntax(text, syntax.as_deref()));
        }
        if self.explore.mode == MajorMode::Explore {
            let (path, text, range) = self
                .explore_directive_source()
                .context("Open a source file first")?;
            let revision = view.comparison.head.as_ref().map_or("empty", |rev| &rev.id);
            let syntax = self
                .explore
                .document
                .as_ref()
                .and_then(|document| document.syntax.as_deref());
            return Capture::new(path, Side::Current, revision, text, range)
                .map(|capture| capture.with_syntax(text, syntax));
        }
        let (file, side, range) = if let Some((file, side, range)) = change
            .then(|| self.review.change_range(&view.review))
            .flatten()
            .or_else(|| self.review.source_range(&view.review))
        {
            (file, side, Some(range))
        } else if let Some((file, range)) = self.review.hidden_range(&view.review) {
            (file, ReviewSide::Current, Some(range))
        } else {
            let file = view
                .review
                .files
                .get(self.review.cursor().file)
                .context("Nothing to comment on here")?;
            let file: &crate::review::File = file;
            let side = if file.kind == crate::vcs::ChangeKind::Deleted {
                ReviewSide::Base
            } else {
                ReviewSide::Current
            };
            (file, side, None)
        };
        let (side, revision, path) = match side {
            ReviewSide::Current => {
                if view.comparison.historical() {
                    (Side::Revision, &view.comparison.target, file.path.as_path())
                } else {
                    (Side::Current, &view.comparison.head, file.path.as_path())
                }
            }
            ReviewSide::Base => (
                if view.checkpoint.is_some() {
                    Side::PreviousSnapshot
                } else {
                    Side::Baseline
                },
                &view.comparison.base.revision,
                file.renamed_from.as_deref().unwrap_or(&file.path),
            ),
        };
        let revision_side = if matches!(side, Side::Current | Side::Revision) {
            ReviewSide::Current
        } else {
            ReviewSide::Base
        };
        let text = file.source_text(revision_side);
        let Some(range) = range else {
            return Capture::file(
                path,
                side,
                revision.as_ref().map_or("empty", |rev| &rev.id),
                text,
            );
        };
        let text = text.context("The source for this line is unavailable")?;
        Capture::new(
            path,
            side,
            revision.as_ref().map_or("empty", |rev| &rev.id),
            text,
            range,
        )
        .map(|capture| {
            let syntax = file.read_syntax(revision_side, &CancellationToken::new());
            capture.with_syntax(text, syntax.as_deref())
        })
    }

    /// Continue what is on this line, or start a comment.
    pub(super) fn comment_here(&mut self) -> Update {
        match self.directive_capture() {
            Ok(capture) => self.open_comment(capture, ""),
            Err(error) => self.directives.notice = Some(error.to_string()),
        }
        Update::Redraw
    }

    pub(super) fn new_directive_here(&mut self) -> Update {
        match self.directive_capture() {
            Ok(capture) => {
                self.modal = Some(Modal::DirectiveDraft(Box::new(Draft::new(capture))));
            }
            Err(error) => self.directives.notice = Some(error.to_string()),
        }
        Update::Redraw
    }

    /// Continue the draft or the unsent comment of this place, or start one.
    fn open_comment(&mut self, capture: Capture, text: &str) {
        let place = &capture.location;
        // A line belongs to every comment around it. A larger place has to be
        // the same one, so that a selection can always get its own comment.
        let line = place.range.is_some_and(|range| range.start == range.end);
        let here =
            |other: &Location| intersects(other, place) && (line || other.range == place.range);
        if let Some(kept) = self
            .drafts
            .iter()
            .find(|kept| kept.attached.as_ref().is_some_and(here))
        {
            self.modal = Some(Modal::DirectiveDraft(Box::new(kept.draft.clone())));
            self.composer_notice = Some("Your draft is back.".into());
            return;
        }
        let mut unsent = self.directives.entries.iter().filter(|entry| {
            entry.saved.status == DirectiveStatus::Open && entry.attached.as_ref().is_some_and(here)
        });
        self.composer_notice = None;
        self.modal = Some(match (unsent.next(), unsent.next()) {
            (Some(entry), None) => {
                self.composer_notice = Some(
                    "You are changing your comment here. :thread_new writes another one.".into(),
                );
                Modal::DirectiveDraft(Box::new(Draft::edit(entry)))
            }
            (Some(_), Some(_)) => Modal::Directives {
                selected: 0,
                matching: Some(Box::new(capture)),
            },
            (None, _) => {
                let mut draft = Draft::new(capture);
                draft.instruction = text.into();
                Modal::DirectiveDraft(Box::new(draft))
            }
        });
    }

    /// Remember a kept comment for its line. The store already has it.
    pub(super) fn keep_comment(&mut self, kept: Option<Kept>) {
        if let Some(kept) = kept {
            self.drafts
                .retain(|other| other.retained.key != kept.retained.key);
            self.drafts.push(kept);
        }
    }

    /// Another comment for the lines that already have some.
    pub(super) fn new_comment_here(&mut self) -> Option<Update> {
        let Some(Modal::Directives {
            matching: Some(capture),
            ..
        }) = self.modal.take_if(|modal| {
            matches!(
                modal,
                Modal::Directives {
                    matching: Some(_),
                    ..
                }
            )
        })
        else {
            return None;
        };
        self.modal = Some(Modal::DirectiveDraft(Box::new(Draft::new(*capture))));
        Some(Update::Redraw)
    }

    pub(super) fn directive_action(&mut self, action: &Invocation) -> Option<Update> {
        let command = action.command;
        let update = match command {
            Command::DirectiveThread => {
                let id = self
                    .selected_directive(&action.argument)?
                    .saved
                    .directive
                    .id
                    .clone();
                self.modal = Some(Modal::DirectiveHistoryLoading(id.clone()));
                Update::Directive(Request::ReadThread(id))
            }
            Command::Directive => {
                if matches!(action.argument, Argument::None)
                    && let Some(draft) = self.draft_retry.take()
                {
                    self.modal = Some(Modal::DirectiveDraft(draft));
                } else if let Some(entry) = self.selected_directive(&action.argument) {
                    self.modal = Some(Modal::DirectiveDraft(Box::new(Draft::edit(entry))));
                } else {
                    let capture = match self.directive_capture() {
                        Ok(capture) => capture,
                        Err(error) => {
                            self.directives.notice = Some(error.to_string());
                            return Some(Update::Redraw);
                        }
                    };
                    if let Some((id, version)) = self.reattach_directive.take() {
                        return Some(Update::Directive(Request::Reattach {
                            id,
                            version,
                            capture: Box::new(capture),
                        }));
                    }
                    self.open_comment(capture, "");
                }
                Update::Redraw
            }
            // In the list of pins the same key removes one.
            Command::AskRevert if !matches!(self.modal, Some(Modal::Basket { .. })) => {
                let selecting = self.mode == super::Mode::Visual;
                match self.capture_here(!selecting) {
                    Ok(capture) => self.open_comment(capture, "Revert this change."),
                    Err(error) => self.directives.notice = Some(error.to_string()),
                }
                Update::Redraw
            }
            Command::DirectiveResolve => {
                let id = self
                    .selected_directive(&action.argument)?
                    .saved
                    .directive
                    .id
                    .clone();
                self.resolve_directive(&id)?
            }
            Command::DirectiveReattach => {
                if let Some(Modal::DirectiveHistory {
                    history, candidate, ..
                }) = &self.modal
                {
                    let id = history.thread.directive_id.as_ref()?.clone();
                    let version = history.version?;
                    let candidate = history.candidates.get(*candidate)?.clone();
                    self.modal = None;
                    return Some(Update::Directive(Request::ReattachCandidate {
                        id,
                        version,
                        candidate: Box::new(candidate),
                    }));
                }
                let entry = self.selected_directive(&action.argument)?;
                let (id, version) = (
                    entry.saved.directive.id.clone(),
                    entry.saved.delivery_version,
                );
                if matches!(action.argument, Argument::Text(_)) {
                    let capture = match self.directive_capture() {
                        Ok(capture) => capture,
                        Err(error) => {
                            self.directives.notice = Some(error.to_string());
                            return Some(Update::Redraw);
                        }
                    };
                    Update::Directive(Request::Reattach {
                        id,
                        version,
                        capture: Box::new(capture),
                    })
                } else {
                    self.reattach_directive = Some((id, version));
                    self.modal = None;
                    self.directives.notice = Some("Choose the new lines and press c.".into());
                    Update::Redraw
                }
            }
            Command::DirectiveKindNext => {
                let Some(Modal::DirectiveDraft(draft)) = &mut self.modal else {
                    return None;
                };
                match action.argument {
                    Argument::Number(number) => {
                        draft.kind = *DirectiveKind::ALL.get(number.checked_sub(1)?)?;
                    }
                    _ => draft.turn_kind(1),
                }
                Update::Redraw
            }
            Command::Choose
                if matches!(
                    self.modal,
                    Some(
                        Modal::DirectiveDraft(_)
                            | Modal::AcceptSection { .. }
                            | Modal::Directives { .. }
                    )
                ) =>
            {
                let entry = self.selected_directive(&Argument::None).map(Draft::edit);
                match self.modal.take() {
                    Some(Modal::DirectiveDraft(draft)) => {
                        if let Some(retained) = &draft.editor.retained {
                            self.drafts.retain(|kept| kept.retained.key != retained.key);
                        }
                        self.composer_notice = None;
                        Update::Directive(Request::Save(draft))
                    }
                    Some(Modal::AcceptSection {
                        ids,
                        skipped,
                        generation,
                        ..
                    }) if generation == self.repository_version => self.accept(ids, skipped, false),
                    Some(Modal::AcceptSection { .. }) => {
                        self.directives.notice =
                            Some("The files changed. Look at the section again.".into());
                        Update::Redraw
                    }
                    Some(Modal::Directives { matching, .. }) => {
                        self.modal = entry
                            .or_else(|| matching.map(|capture| Draft::new(*capture)))
                            .map(|draft| Modal::DirectiveDraft(Box::new(draft)));
                        Update::Redraw
                    }
                    _ => {
                        self.modal = entry.map(|draft| Modal::DirectiveDraft(Box::new(draft)));
                        Update::Redraw
                    }
                }
            }
            Command::ReviewUp | Command::ReviewDown
                if matches!(self.modal, Some(Modal::DirectiveHistory { .. })) =>
            {
                if let Some(Modal::DirectiveHistory {
                    history, offset, ..
                }) = &mut self.modal
                {
                    let lines = history
                        .messages
                        .iter()
                        .map(|message| 1 + message.body.lines().count())
                        .sum::<usize>();
                    *offset = if command == Command::ReviewDown {
                        offset.saturating_add(1).min(lines.saturating_sub(1))
                    } else {
                        offset.saturating_sub(1)
                    };
                }
                Update::Redraw
            }
            Command::Compare if matches!(self.modal, Some(Modal::DirectiveHistory { .. })) => {
                let Some(Modal::DirectiveHistory {
                    history, candidate, ..
                }) = &mut self.modal
                else {
                    unreachable!("directive history modal");
                };
                *candidate = (*candidate + 1) % history.candidates.len().max(1);
                Update::Redraw
            }
            Command::ReviewUp | Command::ReviewDown
                if matches!(self.modal, Some(Modal::Directives { .. })) =>
            {
                let Some(Modal::Directives { matching, selected }) = &self.modal else {
                    unreachable!()
                };
                let count = self
                    .directive_entries(matching.as_ref().map(|capture| &capture.location))
                    .count();
                let last = count.saturating_sub(1);
                let next = if command == Command::ReviewDown {
                    selected.saturating_add(1).min(last)
                } else {
                    selected.saturating_sub(1)
                };
                if let Some(Modal::Directives { selected, .. }) = &mut self.modal {
                    *selected = next;
                }
                Update::Redraw
            }
            Command::ReviewUp | Command::ReviewDown
                if matches!(self.modal, Some(Modal::AcceptSection { .. })) =>
            {
                if let Some(Modal::AcceptSection { section, .. }) = &mut self.modal {
                    if command == Command::ReviewUp {
                        section.offset = section.offset.saturating_sub(1);
                    } else {
                        section.offset =
                            (section.offset + 1).min(section.hunks.len().saturating_sub(1));
                    }
                }
                Update::Redraw
            }
            Command::ReviewAcceptHunk | Command::ReviewAcceptFile => {
                if self.focus != Pane::Main {
                    return None;
                }
                self.accept_here(command == Command::ReviewAcceptFile)?
            }
            Command::AcceptAll => self.ask_accept_all(),
            Command::ShowAccepted => {
                let height = self.review_height();
                let view = self.repository.as_ref()?;
                self.review.toggle_accepted(&view.review, height);
                self.explore.mode = MajorMode::Review;
                Update::Redraw
            }
            Command::ReviewReopen => {
                if self.explore.mode != MajorMode::Review || self.focus != Pane::Main {
                    return None;
                }
                let view = self.repository.as_ref()?;
                let whole_file = self.review.cursor().row.hunk().is_none();
                Update::Directive(Request::Mark {
                    ids: self.review.mark_targets(&view.review, whole_file),
                    accept: false,
                    skipped: 0,
                })
            }
            _ => return None,
        };
        self.hits = HitMap::default();
        Some(update)
    }

    /// Accept the change at the cursor or in the selection, or the whole file.
    /// Whole files have the same changes at their current lines.
    fn accept_here(&mut self, file: bool) -> Option<Update> {
        let reading = self.explore.mode == MajorMode::Explore;
        let view = self.repository.as_ref()?;
        let index = if reading {
            self.changes_in_document()?.0
        } else {
            self.review.cursor().file
        };
        let whole_file = file || !reading && self.review.at_file();
        if whole_file && self.file_needs_fix(index) {
            self.directives.notice = Some("Resolve the open Fix on this file first".into());
            return Some(Update::Redraw);
        }
        let targets: HashSet<_> = if reading && !whole_file {
            let (first, last) = self
                .exact_line_selection()
                .unwrap_or((self.explore.line, self.explore.line));
            let hunks = &view.review.files[index].hunks;
            view.review
                .mark_ids(index)
                .zip(hunks)
                .filter(|(_, hunk)| {
                    let end = hunk.current.end.max(hunk.current.start + 1) as usize;
                    hunk.current.start as usize <= last && first < end
                })
                .map(|(id, _)| id)
                .collect()
        } else if reading {
            view.review.mark_ids(index).collect()
        } else {
            self.review
                .mark_targets(&view.review, whole_file)
                .into_iter()
                .collect()
        };
        if targets.is_empty() {
            self.directives.notice = Some("There is no change on this line.".into());
            return Some(Update::Redraw);
        }
        let (ids, blocked) = self.acceptable(index, |id| targets.contains(id));
        if ids.is_empty() {
            let hunk = view
                .review
                .mark_ids(index)
                .position(|id| targets.contains(&id));
            let row = hunk
                .filter(|_| !view.review.files[index].hunks.is_empty())
                .map_or(Row::File, Row::Hunk);
            let cursor = Cursor { file: index, row };
            self.directives.blocking = blocking(&self.directives.entries, &view.review, cursor)
                .map(|entry| entry.saved.directive.id.clone());
            self.directives.notice = Some(BLOCKED.into());
            return Some(Update::Redraw);
        }
        let selecting = self.mode == super::Mode::Visual;
        if selecting {
            self.clear_exact_selection();
        }
        let at_cursor = !reading && !whole_file && !selecting;
        Some(self.accept(ids, blocked, at_cursor))
    }

    /// The changes of a file that no open Fix comment blocks, and how many it does.
    fn acceptable(&self, index: usize, wanted: impl Fn(&str) -> bool) -> (Vec<String>, usize) {
        let Some(view) = &self.repository else {
            return (Vec::new(), 0);
        };
        let summary = view.review.files[index].hunks.is_empty();
        let (blocked, ids): (Vec<_>, Vec<_>) = view
            .review
            .mark_ids(index)
            .enumerate()
            .filter(|(_, id)| wanted(id))
            .partition(|(hunk, _)| {
                self.needs_fix(Cursor {
                    file: index,
                    row: if summary { Row::File } else { Row::Hunk(*hunk) },
                })
            });
        (ids.into_iter().map(|(_, id)| id).collect(), blocked.len())
    }

    /// Every change that is left and can be accepted, by file.
    fn acceptable_everywhere(&self) -> (Vec<(usize, Vec<String>)>, usize) {
        let Some(view) = &self.repository else {
            return (Vec::new(), 0);
        };
        let known: HashSet<_> = self
            .directives
            .marks
            .iter()
            .filter(|mark| mark.state == ReviewState::Accepted)
            .map(|mark| mark.hunk_id.as_str())
            .collect();
        let mut files = Vec::new();
        let mut skipped = 0;
        for (index, file) in view.review.files.iter().enumerate() {
            let (ids, blocked) = self.acceptable(index, |id| !known.contains(id));
            if file.provenance.incomplete || self.file_needs_fix(index) {
                skipped += ids.len() + blocked;
                continue;
            }
            skipped += blocked;
            if !ids.is_empty() {
                files.push((index, ids));
            }
        }
        (files, skipped)
    }

    fn ask_accept_all(&mut self) -> Update {
        let (files, skipped) = self.acceptable_everywhere();
        let Some(view) = &self.repository else {
            return Update::Unchanged;
        };
        if files.is_empty() {
            self.directives.notice = Some(match skipped {
                0 => "Everything is accepted.".into(),
                _ => "Open Fix comments block what is left.".into(),
            });
            return Update::Redraw;
        }
        let rows = files
            .iter()
            .map(|(index, ids)| {
                let path = crate::vcs::display_path(&view.review.files[*index].path);
                match ids.len() {
                    1 => format!("{path} · 1 change"),
                    count => format!("{path} · {count} changes"),
                }
            })
            .collect();
        self.modal = Some(Modal::AcceptSection {
            ids: files.into_iter().flat_map(|(_, ids)| ids).collect(),
            skipped,
            generation: self.repository_version,
            path: std::path::PathBuf::new(),
            section: super::markdown::Acceptance {
                title: String::new(),
                hunks: rows,
                offset: 0,
                mixed: 0,
            },
        });
        Update::Redraw
    }

    /// Accept what is left from the window that ends a review. The window comes
    /// back with the result.
    pub(super) fn accept_all_and_finish(&mut self) -> Update {
        let (files, skipped) = self.acceptable_everywhere();
        let ids: Vec<_> = files.into_iter().flat_map(|(_, ids)| ids).collect();
        if ids.is_empty() {
            self.round_notice = Some(match skipped {
                0 => "Everything is accepted.".into(),
                _ => "Open Fix comments block what is left.".into(),
            });
            return Update::Redraw;
        }
        self.modal = None;
        self.finish_after_accept = true;
        self.accept(ids, skipped, false)
    }

    /// Show the marks at once. The answer of the store replaces them. The hunk
    /// at the cursor goes alone, and the cursor moves on to the next one.
    fn accept(&mut self, ids: Vec<String>, skipped: usize, at_cursor: bool) -> Update {
        let known: HashSet<_> = self
            .directives
            .marks
            .iter()
            .filter(|mark| mark.state == ReviewState::Accepted)
            .map(|mark| mark.hunk_id.as_str())
            .collect();
        let new: Vec<_> = ids
            .iter()
            .filter(|id| !known.contains(id.as_str()))
            .cloned()
            .collect();
        if new.is_empty() {
            self.directives.notice = Some("Already accepted".into());
            return Update::Redraw;
        }
        let height = self.review_height();
        let file = self.review.cursor().file;
        if at_cursor && let Some(view) = &self.repository {
            self.review.apply(&view.review, Motion::AcceptHunk, height);
        } else if let Some(view) = &self.repository {
            let mut marks = self.directives.marks.clone();
            marks.extend(new.iter().map(|id| ReviewMark {
                hunk_id: id.clone(),
                state: ReviewState::Accepted,
            }));
            self.review.restore_review_marks(
                &view.review,
                &marks,
                |cursor| blocks_acceptance(&self.directives.entries, &view.review, cursor),
                height,
            );
            self.review.fold_accepted_file(&view.review, file, height);
        }
        self.undo.push(super::undo::Step::Accept(new));
        Update::Directive(Request::Mark {
            ids,
            accept: true,
            skipped,
        })
    }

    pub(crate) fn has_open_directive(&self, cursor: Cursor) -> bool {
        self.repository.as_ref().is_some_and(|view| {
            let Some(file) = view.review.files.get(cursor.file) else {
                return false;
            };
            self.directives.entries.iter().any(|entry| {
                entry.actionable()
                    && self.anchor_in_comparison(entry.location())
                    && directive_near(entry, file, cursor.row)
            })
        })
    }

    pub(crate) fn needs_fix(&self, cursor: Cursor) -> bool {
        self.repository
            .as_ref()
            .is_some_and(|view| blocks_acceptance(&self.directives.entries, &view.review, cursor))
    }

    /// An open Fix on the whole file blocks accepting the file, not its changes.
    fn file_needs_fix(&self, index: usize) -> bool {
        self.repository
            .as_ref()
            .and_then(|view| view.review.files.get(index))
            .is_some_and(|file| {
                self.directives.entries.iter().any(|entry| {
                    entry.actionable()
                        && entry.saved.directive.kind == DirectiveKind::Fix
                        && entry
                            .attached
                            .as_ref()
                            .is_some_and(|location| location.range.is_none())
                        && directive_near(entry, file, Row::File)
                })
            })
    }
}

/// The message leads to the comment.
pub(crate) const BLOCKED: &str = "An open Fix comment blocks this change.";

pub(crate) fn blocks_acceptance(entries: &[Entry], review: &Review, cursor: Cursor) -> bool {
    blocking(entries, review, cursor).is_some()
}

fn blocking<'a>(entries: &'a [Entry], review: &Review, cursor: Cursor) -> Option<&'a Entry> {
    let file = review.files.get(cursor.file)?;
    entries.iter().find(|entry| {
        entry.actionable()
            && entry.location().side != Side::Revision
            && entry.saved.directive.kind == DirectiveKind::Fix
            && directive_near(entry, file, cursor.row)
    })
}

fn directive_near(entry: &Entry, file: &crate::review::File, row: Row) -> bool {
    let anchor = entry.location();
    let Ok(path) = anchor.path.to_native() else {
        return false;
    };
    if path != file.path && file.renamed_from.as_ref() != Some(&path) {
        return false;
    }
    if entry.attached.is_none() {
        return true;
    }
    let Some(index) = row.hunk() else { return true };
    let Some(range) = anchor.range else {
        // A comment on the whole file says nothing about a single change.
        return false;
    };
    let hunk = &file.hunks[index];
    let lines = if matches!(anchor.side, Side::Current | Side::Revision) {
        &hunk.current
    } else {
        &hunk.base
    };
    range.start.saturating_sub(1) < lines.end && lines.start < range.end
}

fn intersects(left: &Location, right: &Location) -> bool {
    left.path == right.path
        && left.side == right.side
        && (left.side != Side::Revision || left.source_generation == right.source_generation)
        && match (left.range, right.range) {
            (Some(left), Some(right)) => left.start <= right.end && right.start <= left.end,
            (None, None) => true,
            _ => false,
        }
}
