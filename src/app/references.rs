// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::io;

use super::{
    App, Modal, Update,
    explore::{Navigation, Request, SourceRequest},
};
use crate::{
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    domain::Ticket,
    packet::{CheckedInput, Reference},
    store::{DEFAULT_SESSION, Store},
    vcs::{Revision, VcsBackend, Workspace, git::GitBackend},
};

#[derive(Default)]
pub(crate) struct References {
    pub ticket: Option<Ticket>,
    pub entries: Vec<Reference>,
    pub selected: usize,
    pub notice: Option<String>,
}

pub(crate) fn read(workspace: &Workspace) -> anyhow::Result<Vec<Reference>> {
    let Some(store) = Store::existing(workspace)? else {
        return Ok(Vec::new());
    };
    store.references(DEFAULT_SESSION)
}

impl App {
    pub(super) fn references_available(&self, command: Command) -> Option<bool> {
        if matches!(self.modal, Some(Modal::References)) {
            return Some(match command {
                Command::ShowReference
                | Command::Refresh
                | Command::References
                | Command::Close
                | Command::Help
                | Command::Prompt
                | Command::ReviewUp
                | Command::ReviewDown
                | Command::ReviewHalfUp
                | Command::ReviewHalfDown => true,
                Command::Choose => self
                    .references
                    .entries
                    .get(self.references.selected)
                    .is_some(),
                _ => false,
            });
        }
        (command == Command::References).then_some(
            self.repository.is_some() && matches!(self.modal, None | Some(Modal::Prompt(_))),
        )
    }

    pub(super) fn references_action(&mut self, action: &Invocation) -> Option<Update> {
        if action.command == Command::References {
            if matches!(self.modal, Some(Modal::References)) {
                self.modal = None;
                return Some(Update::Redraw);
            }
            self.references.entries.clear();
            self.references.selected = 0;
            self.modal = Some(Modal::References);
            return Some(Update::References);
        }
        if !matches!(self.modal, Some(Modal::References)) {
            return None;
        }
        match action.command {
            Command::Refresh => Some(Update::References),
            Command::ShowReference => {
                let Argument::Number(number) = action.argument else {
                    return Some(Update::Unchanged);
                };
                if number > 0 && number <= self.references.entries.len() {
                    self.references.selected = number - 1;
                }
                Some(Update::Redraw)
            }
            Command::ReviewUp
            | Command::ReviewDown
            | Command::ReviewHalfUp
            | Command::ReviewHalfDown => {
                let step = match action.command {
                    Command::ReviewUp => -1,
                    Command::ReviewDown => 1,
                    Command::ReviewHalfUp => -5,
                    Command::ReviewHalfDown => 5,
                    _ => unreachable!(),
                };
                self.references.selected = self
                    .references
                    .selected
                    .saturating_add_signed(step)
                    .min(self.references.entries.len().saturating_sub(1));
                Some(Update::Redraw)
            }
            Command::Choose => {
                let entry = self.references.entries.get(self.references.selected)?;
                if let Some(path) = entry.path.as_ref().and_then(|path| path.to_native().ok()) {
                    let source = SourceRequest {
                        path,
                        line: 0,
                        byte: 0,
                        navigation: Navigation::New,
                        expected: None,
                        selection_end: None,
                    };
                    let request = match &entry.checked_input {
                        Some(CheckedInput::Commit { sha }) => Request::OpenChecked(
                            source,
                            Revision {
                                backend: GitBackend.id(),
                                id: sha.clone(),
                            },
                        ),
                        Some(CheckedInput::Checkpoint { id }) => Request::OpenSnapshot(source, *id),
                        _ => Request::Open(source),
                    };
                    self.modal = None;
                    Some(Update::Explore(request))
                } else {
                    entry.url.clone().map(Update::OpenLink)
                }
            }
            _ => None,
        }
    }

    pub(crate) fn references_finished(
        &mut self,
        ticket: Ticket,
        result: io::Result<Vec<Reference>>,
    ) {
        if self.references.ticket != Some(ticket) {
            return;
        }
        self.references.ticket = None;
        match result {
            Ok(entries) => {
                let selection = self.references.entries.get(self.references.selected);
                self.references.selected = selection
                    .and_then(|entry| {
                        entries
                            .iter()
                            .position(|saved| saved.id == entry.id && saved.kind == entry.kind)
                    })
                    .unwrap_or_default();
                self.references.entries = entries;
                self.references.notice = None;
            }
            Err(error) => {
                self.references.notice = Some(format!("The links could not be read: {error}"));
            }
        }
    }
}
