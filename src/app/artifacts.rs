// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{collections::BTreeMap, io, path::PathBuf};

use tempfile::TempPath;

use super::{App, Modal, Update, conversations};
use crate::{
    adapter::artifact::View,
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    domain::Ticket,
    store::Artifact,
};

#[derive(Debug, Eq, PartialEq)]
pub enum Dialog {
    List {
        entries: Vec<Artifact>,
        selected: usize,
    },
    Detail {
        id: i64,
    },
}

#[derive(Default)]
pub(crate) struct Artifacts {
    pub ticket: Option<Ticket>,
    pub open_ticket: Option<Ticket>,
    pub detail: Option<View>,
    pub notice: Option<String>,
    back: Option<conversations::Dialog>,
    exports: BTreeMap<(PathBuf, i64), TempPath>,
}

impl App {
    pub(super) fn artifacts_available(&self, command: Command) -> Option<bool> {
        match &self.modal {
            Some(Modal::Artifacts(Dialog::List { entries, .. })) => Some(match command {
                Command::Choose => !entries.is_empty(),
                Command::Artifact
                | Command::ReviewUp
                | Command::ReviewDown
                | Command::Close
                | Command::Help => true,
                _ => false,
            }),
            Some(Modal::Artifacts(Dialog::Detail { .. })) => Some(match command {
                Command::Choose => {
                    self.artifacts.detail.is_some() && self.artifacts.open_ticket.is_none()
                }
                Command::Close | Command::Refresh | Command::Help => true,
                _ => false,
            }),
            Some(Modal::Conversation(conversations::Dialog::Thread { room, draft, .. }))
                if matches!(command, Command::Artifacts | Command::Artifact) =>
            {
                Some(
                    draft.is_none()
                        && room.as_ref().is_some_and(|room| {
                            room.lines.iter().any(|line| !line.artifacts.is_empty())
                        }),
                )
            }
            _ if command == Command::Artifact => Some(
                self.repository.is_some() && matches!(self.modal, None | Some(Modal::Prompt(_))),
            ),
            _ if command == Command::Artifacts => Some(false),
            _ => None,
        }
    }

    pub(super) fn artifacts_action(&mut self, action: &Invocation) -> Option<Update> {
        match action.command {
            Command::Artifacts => {
                if let Some(Modal::Conversation(conversations::Dialog::Thread {
                    room: Some(room),
                    ..
                })) = &self.modal
                {
                    let entries = room
                        .lines
                        .iter()
                        .flat_map(|line| line.artifacts.iter().cloned())
                        .collect();
                    self.keep_conversation();
                    self.modal = Some(Modal::Artifacts(Dialog::List {
                        entries,
                        selected: 0,
                    }));
                    return Some(Update::Redraw);
                }
                None
            }
            Command::Artifact => {
                let Argument::Number(number) = action.argument else {
                    return None;
                };
                let id = i64::try_from(number).ok().filter(|id| *id > 0)?;
                self.keep_conversation();
                Some(self.show_artifact(id))
            }
            Command::Choose => match &self.modal {
                Some(Modal::Artifacts(Dialog::List { entries, selected })) => {
                    Some(self.show_artifact(entries.get(*selected)?.id))
                }
                Some(Modal::Artifacts(Dialog::Detail { id })) => {
                    let workspace = self.repository.as_ref()?.comparison.workspace.clone();
                    Some(Update::OpenArtifact(workspace, *id))
                }
                _ => None,
            },
            Command::Refresh => {
                let Some(Modal::Artifacts(Dialog::Detail { id })) = &self.modal else {
                    return None;
                };
                Some(self.show_artifact(*id))
            }
            Command::ReviewUp | Command::ReviewDown => {
                let Some(Modal::Artifacts(Dialog::List { selected, entries })) = &mut self.modal
                else {
                    return None;
                };
                let step = if action.command == Command::ReviewUp {
                    -1
                } else {
                    1
                };
                *selected = selected
                    .saturating_add_signed(step)
                    .min(entries.len().saturating_sub(1));
                Some(Update::Redraw)
            }
            _ => None,
        }
    }

    pub(super) fn close_artifacts(&mut self) -> bool {
        if matches!(self.modal, Some(Modal::Artifacts(_))) {
            self.modal = self.artifacts.back.take().map(Modal::Conversation);
            self.artifacts.detail = None;
            self.artifacts.ticket = None;
            true
        } else {
            false
        }
    }

    fn keep_conversation(&mut self) {
        if !matches!(self.modal, Some(Modal::Artifacts(_))) {
            self.artifacts.back = match self.modal.take() {
                Some(Modal::Conversation(dialog)) => Some(dialog),
                _ => None,
            };
        }
    }

    fn show_artifact(&mut self, id: i64) -> Update {
        self.modal = Some(Modal::Artifacts(Dialog::Detail { id }));
        self.artifacts.notice = Some("Reading the file…".into());
        self.artifacts.detail = None;
        Update::InspectArtifact(id)
    }

    pub(crate) fn artifact_read(&mut self, ticket: Ticket, outcome: io::Result<View>) {
        if self.artifacts.ticket != Some(ticket) {
            return;
        }
        self.artifacts.ticket = None;
        match outcome {
            Ok(view) => {
                self.artifacts.notice = view.notice.clone();
                self.artifacts.detail = Some(view);
            }
            Err(error) => {
                self.artifacts.notice = Some(format!("The file cannot be read: {error}"));
            }
        }
    }

    pub(crate) fn artifact_opened(
        &mut self,
        ticket: Ticket,
        workspace: PathBuf,
        id: i64,
        outcome: io::Result<Option<TempPath>>,
    ) {
        if self.artifacts.open_ticket != Some(ticket) {
            return;
        }
        self.artifacts.open_ticket = None;
        self.artifacts.notice = match outcome {
            Ok(lease) => {
                if let Some(lease) = lease {
                    self.artifacts.exports.insert((workspace, id), lease);
                }
                Some("Opened in another program.".into())
            }
            Err(error) => Some(format!("The file could not be opened: {error}")),
        };
    }
}
