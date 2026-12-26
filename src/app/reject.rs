// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{io, path::PathBuf, sync::Arc};

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio_util::sync::CancellationToken;

use super::{App, Modal, Pane, Update, explore::MajorMode};
use crate::{
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    domain::Ticket,
    review::{Cursor, File, Row, protection, reject, stage},
    store::{DEFAULT_SESSION, Mutation, Store, StoredProtection},
    vcs::{Baseline, Workspace},
};

#[derive(Debug, Eq, PartialEq)]
pub enum Dialog {
    Loading,
    Patch {
        offset: usize,
    },
    History {
        records: Vec<Mutation>,
        offset: usize,
    },
    Exported(PathBuf),
    Unavailable(String),
    CheckingStage,
    Stage {
        plan: Arc<stage::Plan>,
        offset: usize,
    },
    Staged,
    StageError(String),
}

#[derive(Clone)]
pub struct Request(Operation);

#[derive(Clone)]
enum Operation {
    Preview(Box<Selection>),
    Export(Arc<reject::Plan>, PathBuf),
    History(Workspace),
    Restore(Workspace, Box<StoredProtection>),
    PreviewStage(Box<Selection>, String),
    Stage(Arc<stage::Plan>),
}

#[derive(Clone)]
struct Selection {
    workspace: Workspace,
    base: Baseline,
    file: Arc<File>,
    index: usize,
    iteration: bool,
}

impl std::fmt::Debug for Request {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            Operation::Preview(request) => out
                .debug_tuple("RejectPreview")
                .field(&request.file.path)
                .finish(),
            Operation::Export(_, path) => out.debug_tuple("RejectExport").field(path).finish(),
            Operation::History(workspace) => out
                .debug_tuple("UndoHistory")
                .field(&workspace.root)
                .finish(),
            Operation::Restore(_, saved) => out
                .debug_tuple("RestoreRegion")
                .field(&saved.region.id)
                .finish(),
            Operation::PreviewStage(_, mark) => {
                out.debug_tuple("PreviewStage").field(mark).finish()
            }
            Operation::Stage(plan) => out.debug_tuple("Stage").field(&plan.path).finish(),
        }
    }
}

impl PartialEq for Request {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Operation::Preview(a), Operation::Preview(b)) => same_selection(a, b),
            (Operation::PreviewStage(a, am), Operation::PreviewStage(b, bm)) => {
                am == bm && same_selection(a, b)
            }
            (Operation::Stage(a), Operation::Stage(b)) => a == b,
            (Operation::Export(a, ap), Operation::Export(b, bp)) => a == b && ap == bp,
            (Operation::History(a), Operation::History(b)) => a == b,
            (Operation::Restore(a, ap), Operation::Restore(b, bp)) => a == b && ap == bp,
            _ => false,
        }
    }
}
impl Eq for Request {}

fn same_selection(a: &Selection, b: &Selection) -> bool {
    a.workspace == b.workspace
        && a.base == b.base
        && Arc::ptr_eq(&a.file, &b.file)
        && a.index == b.index
        && a.iteration == b.iteration
}

pub(crate) enum Response {
    Preview(Arc<reject::Plan>),
    Exported(PathBuf),
    History(Vec<Mutation>),
    StagePreview(Arc<stage::Plan>),
    Staged,
}

impl Request {
    pub(super) fn restore(workspace: Workspace, saved: StoredProtection) -> Self {
        Self(Operation::Restore(workspace, Box::new(saved)))
    }

    pub(crate) fn run(self, cancel: &CancellationToken) -> Result<Response> {
        match self.0 {
            Operation::Preview(selection) => reject::prepare(
                &selection.workspace,
                &selection.base,
                &selection.file,
                selection.index,
                selection.iteration,
                cancel,
            )
            .map(|plan| Response::Preview(Arc::new(plan))),
            Operation::Export(plan, path) => plan.export(&path).map(Response::Exported),
            Operation::Restore(workspace, saved) => protection::restore(&workspace, &saved)
                .map(|plan| Response::Preview(Arc::new(plan))),
            Operation::PreviewStage(selection, mark) => stage::prepare(
                &selection.workspace,
                &selection.file,
                selection.index,
                mark,
                cancel,
            )
            .map(|plan| Response::StagePreview(Arc::new(plan))),
            Operation::Stage(plan) => plan.apply(cancel).map(|()| Response::Staged),
            Operation::History(workspace) => {
                let records = Store::existing(&workspace)?
                    .map(|store| store.mutations(DEFAULT_SESSION))
                    .transpose()?
                    .unwrap_or_default();
                Ok(Response::History(records))
            }
        }
    }
}

impl App {
    pub(super) fn reject_available(&self, command: Command) -> Option<bool> {
        let pending = self.reject_ticket.is_some();
        let can_start = !pending && matches!(self.modal, None | Some(Modal::Prompt(_)));
        if let Some(Modal::Reject(dialog)) = &self.modal {
            return Some(
                matches!(
                    command,
                    Command::Close
                        | Command::Help
                        | Command::Prompt
                        | Command::ReviewUp
                        | Command::ReviewDown
                ) || (command == Command::ExportReject
                    && self.reject_preview.is_some()
                    && !pending)
                    || (command == Command::Choose
                        && matches!(dialog, Dialog::Stage { .. })
                        && !pending),
            );
        }
        match command {
            Command::Reject if !matches!(self.modal, Some(Modal::Basket { .. })) => Some(
                can_start
                    && self.repository.is_some()
                    && self.explore.mode == MajorMode::Review
                    && self.focus == Pane::Main
                    && self.review.cursor().row.gap().is_none(),
            ),
            Command::UndoReject => Some(can_start && self.repository.is_some()),
            Command::ExportReject => Some(!pending && self.reject_preview.is_some()),
            Command::StageAccepted => Some(
                can_start
                    && self.focus == Pane::Main
                    && self.explore.mode == MajorMode::Review
                    && self.repository.as_ref().is_some_and(|view| {
                        view.comparison.workspace.is_git()
                            && view.review.generation == self.repository_version
                            && (self.undo.accepted().is_some()
                                || self.review.cursor().row.hunk().is_some()
                                    && self.review.accepted(self.review.cursor()))
                    }),
            ),
            _ => None,
        }
    }

    /// The accepted change at the cursor, or the one that was accepted last and
    /// left the screen.
    fn stage_target(&self) -> Cursor {
        let cursor = self.review.cursor();
        if cursor.row.hunk().is_some() && self.review.accepted(cursor) {
            return cursor;
        }
        let last = self.undo.accepted().zip(self.repository.as_ref());
        last.and_then(|(id, view)| {
            (0..view.review.files.len()).find_map(|file| {
                let hunk = view.review.mark_ids(file).position(|mark| mark == id)?;
                Some(Cursor {
                    file,
                    row: Row::Hunk(hunk),
                })
            })
        })
        .unwrap_or(cursor)
    }

    /// Git changes only after its own key. Enter stands on Cancel.
    pub(super) fn stage_key(&mut self, key: KeyEvent) -> Option<Update> {
        if self.chord.is_some()
            || key.modifiers != KeyModifiers::NONE
            || !matches!(self.modal, Some(Modal::Reject(Dialog::Stage { .. })))
        {
            return None;
        }
        let command = match key.code {
            KeyCode::Char('s') => Command::Choose,
            KeyCode::Enter => Command::Close,
            _ => return None,
        };
        Some(self.invoke(Invocation::plain(command)))
    }

    pub(super) fn reject_action(&mut self, action: &Invocation) -> Option<Update> {
        let view = self.repository.as_ref()?;
        let workspace = &view.comparison.workspace;
        let base = if workspace.is_directory() {
            &view.comparison.base
        } else {
            &view.git_base
        };
        let request = match action.command {
            Command::Reject | Command::StageAccepted
                if !matches!(self.modal, Some(Modal::Basket { .. })) =>
            {
                self.reject_preview = None;
                let cursor = if action.command == Command::StageAccepted {
                    self.stage_target()
                } else {
                    self.review.cursor()
                };
                let file = view.review.files.get(cursor.file);
                let index = match cursor.row {
                    Row::Hunk(index) | Row::Line(index, _) => Some(index),
                    _ => None,
                };
                let Some((file, index)) = file.zip(index) else {
                    self.modal = Some(Modal::Reject(Dialog::Unavailable(
                        "Put the cursor on a changed line first.".into(),
                    )));
                    return Some(Update::Redraw);
                };
                let selection = Box::new(Selection {
                    workspace: workspace.clone(),
                    base: base.clone(),
                    file: Arc::clone(file),
                    index,
                    iteration: view.checkpoint.is_some(),
                });
                if action.command == Command::StageAccepted {
                    let mark = view.review.mark_ids(cursor.file).nth(index)?;
                    Operation::PreviewStage(selection, mark)
                } else {
                    Operation::Preview(selection)
                }
            }
            Command::Choose => {
                let Some(Modal::Reject(Dialog::Stage { plan, .. })) = &self.modal else {
                    return None;
                };
                Operation::Stage(Arc::clone(plan))
            }
            Command::ExportReject => {
                let Argument::Text(path) = &action.argument else {
                    return None;
                };
                Operation::Export(self.reject_preview.as_ref()?.clone(), path.into())
            }
            Command::UndoReject => Operation::History(workspace.clone()),
            Command::ReviewDown | Command::ReviewUp => {
                let delta = if action.command == Command::ReviewDown {
                    1
                } else {
                    -1
                };
                match &mut self.modal {
                    Some(Modal::Reject(Dialog::Patch { offset })) => {
                        let count = self
                            .reject_preview
                            .as_ref()
                            .map_or(0, |plan| plan.patch.lines().count());
                        *offset = offset
                            .saturating_add_signed(delta)
                            .min(count.saturating_sub(1));
                    }
                    Some(Modal::Reject(Dialog::History { records, offset })) => {
                        *offset = offset
                            .saturating_add_signed(delta)
                            .min(records.len().saturating_sub(1));
                    }
                    Some(Modal::Reject(Dialog::Stage { plan, offset })) => {
                        *offset = offset
                            .saturating_add_signed(delta)
                            .min(plan.preview.lines().count().saturating_sub(1));
                    }
                    _ => return None,
                }
                return Some(Update::Redraw);
            }
            _ => return None,
        };
        self.modal = Some(Modal::Reject(
            if matches!(request, Operation::PreviewStage(..) | Operation::Stage(_)) {
                Dialog::CheckingStage
            } else {
                Dialog::Loading
            },
        ));
        Some(Update::Reject(Box::new(Request(request))))
    }

    pub(crate) fn reject_failed(&mut self, error: io::Error) {
        let dialog = if matches!(self.modal, Some(Modal::Reject(Dialog::CheckingStage))) {
            Dialog::StageError(error.to_string())
        } else {
            Dialog::Unavailable(error.to_string())
        };
        self.modal = Some(Modal::Reject(dialog));
    }

    pub(crate) fn finish_reject(&mut self, ticket: Ticket, outcome: io::Result<Response>) -> bool {
        self.reject_ticket = None;
        let staged = matches!(outcome, Ok(Response::Staged))
            && ticket.workspace.session == self.repository_version.session;
        let stage_dialog = matches!(self.modal, Some(Modal::Reject(Dialog::CheckingStage)));
        if !stage_dialog && !matches!(self.modal, Some(Modal::Reject(Dialog::Loading))) {
            return staged;
        }
        if ticket.workspace != self.repository_version {
            self.modal = None;
            return staged;
        }
        let dialog = match outcome {
            Ok(Response::Preview(plan)) => {
                self.reject_preview = Some(plan);
                Dialog::Patch { offset: 0 }
            }
            Ok(Response::Exported(path)) => Dialog::Exported(path),
            Ok(Response::History(records)) => Dialog::History { records, offset: 0 },
            Ok(Response::StagePreview(plan)) => Dialog::Stage { plan, offset: 0 },
            Ok(Response::Staged) => Dialog::Staged,
            Err(error) if stage_dialog => Dialog::StageError(error.to_string()),
            Err(error) => Dialog::Unavailable(error.to_string()),
        };
        self.modal = Some(Modal::Reject(dialog));
        staged
    }
}
