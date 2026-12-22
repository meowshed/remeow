use std::{io, path::PathBuf, sync::Arc};

use anyhow::Result;
use tokio_util::sync::CancellationToken;

use super::{App, Modal, Pane, Update, explore::MajorMode};
use crate::{
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    domain::Ticket,
    review::{File, Row, protection, reject},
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
}

#[derive(Clone)]
pub struct Request(Operation);

#[derive(Clone)]
enum Operation {
    Preview(Box<Selection>),
    Export(Arc<reject::Plan>, PathBuf),
    History(Workspace),
    Restore(Workspace, Box<StoredProtection>),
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
        }
    }
}

impl PartialEq for Request {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Operation::Preview(a), Operation::Preview(b)) => {
                a.workspace == b.workspace
                    && a.base == b.base
                    && Arc::ptr_eq(&a.file, &b.file)
                    && a.index == b.index
                    && a.iteration == b.iteration
            }
            (Operation::Export(a, ap), Operation::Export(b, bp)) => a == b && ap == bp,
            (Operation::History(a), Operation::History(b)) => a == b,
            (Operation::Restore(a, ap), Operation::Restore(b, bp)) => a == b && ap == bp,
            _ => false,
        }
    }
}
impl Eq for Request {}

pub(crate) enum Response {
    Preview(Arc<reject::Plan>),
    Exported(PathBuf),
    History(Vec<Mutation>),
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
        if matches!(self.modal, Some(Modal::Reject(_))) {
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
                    && !pending),
            );
        }
        match command {
            Command::Reject if !matches!(self.modal, Some(Modal::Basket { .. })) => Some(
                can_start
                    && self.repository.is_some()
                    && self.explore.mode == MajorMode::Review
                    && self.focus == Pane::Main,
            ),
            Command::UndoReject => Some(can_start && self.repository.is_some()),
            Command::ExportReject => Some(!pending && self.reject_preview.is_some()),
            _ => None,
        }
    }

    pub(super) fn reject_action(&mut self, action: &Invocation) -> Option<Update> {
        let view = self.repository.as_ref()?;
        let workspace = &view.comparison.workspace;
        let base = if workspace.is_git() {
            &view.git_base
        } else {
            &view.comparison.base
        };
        let request = match action.command {
            Command::Reject if !matches!(self.modal, Some(Modal::Basket { .. })) => {
                self.reject_preview = None;
                let cursor = self.review.cursor();
                let file = view.review.files.get(cursor.file);
                let index = match cursor.row {
                    Row::Hunk(index) | Row::Line(index, _) => Some(index),
                    _ => None,
                };
                let Some((file, index)) = file.zip(index) else {
                    self.modal = Some(Modal::Reject(Dialog::Unavailable(
                        "Select a regular text hunk".into(),
                    )));
                    return Some(Update::Redraw);
                };
                Operation::Preview(Box::new(Selection {
                    workspace: workspace.clone(),
                    base: base.clone(),
                    file: Arc::clone(file),
                    index,
                    iteration: view.checkpoint.is_some(),
                }))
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
                    _ => return None,
                }
                return Some(Update::Redraw);
            }
            _ => return None,
        };
        self.modal = Some(Modal::Reject(Dialog::Loading));
        Some(Update::Reject(Box::new(Request(request))))
    }

    pub(crate) fn reject_failed(&mut self, error: io::Error) {
        self.modal = Some(Modal::Reject(Dialog::Unavailable(error.to_string())));
    }

    pub(crate) fn finish_reject(&mut self, ticket: Ticket, outcome: io::Result<Response>) {
        self.reject_ticket = None;
        if !matches!(self.modal, Some(Modal::Reject(Dialog::Loading))) {
            return;
        }
        if ticket.workspace != self.repository_version {
            self.modal = None;
            return;
        }
        let dialog = match outcome {
            Ok(Response::Preview(plan)) => {
                self.reject_preview = Some(plan);
                Dialog::Patch { offset: 0 }
            }
            Ok(Response::Exported(path)) => Dialog::Exported(path),
            Ok(Response::History(records)) => Dialog::History { records, offset: 0 },
            Err(error) => Dialog::Unavailable(error.to_string()),
        };
        self.modal = Some(Modal::Reject(dialog));
    }
}
