// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{io, path::PathBuf};

use anyhow::{Context, Result, ensure};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{App, Modal, Update};
use crate::{
    agent::Observation,
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    store::{AgentBinding, DEFAULT_SESSION, Store},
    vcs::{Baseline, Workspace},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Preview {
    pub(super) workspace: Workspace,
    pub(super) base: Baseline,
    pub observation: Observation,
    pub previous: Option<AgentBinding>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Request {
    Preview {
        current: Workspace,
        current_base: Baseline,
        selected: Option<PathBuf>,
        path: PathBuf,
    },
    Connect(Box<Preview>),
    Disconnect {
        workspace: Workspace,
        id: i64,
    },
}

pub(crate) enum Response {
    Preview(Box<Preview>),
    Saved(String),
}

impl Request {
    pub(crate) fn run(self) -> Result<Response> {
        match self {
            Self::Preview {
                current,
                current_base,
                selected,
                path,
            } => {
                let path = current.root.join(path);
                let observation = Observation::from_file(&path)?;
                let root = observation
                    .workspace
                    .canonicalize()
                    .context("resolve observed worktree")?;
                let backend = current.backend();
                if let Some(selected) = selected {
                    ensure!(selected == root, "agent target belongs to another worktree");
                }
                if current.is_git() {
                    ensure!(
                        backend
                            .workspaces(&current)?
                            .iter()
                            .any(|entry| entry.available && entry.root == root),
                        "select an available worktree from this repository"
                    );
                } else {
                    ensure!(
                        current.root == root,
                        "agent target belongs to another directory"
                    );
                }
                let workspace = backend
                    .discover(&root)?
                    .context("selected workspace is unavailable")?;
                let observation = observation.in_workspace(&workspace)?;
                let base = if workspace == current {
                    current_base
                } else {
                    backend.resolve_base(&workspace, "HEAD")?
                };
                let previous = saved_agent(&workspace)?;
                Ok(Response::Preview(Box::new(Preview {
                    workspace,
                    base,
                    observation,
                    previous,
                })))
            }
            Self::Connect(preview) => {
                let mut store = Store::open(&preview.workspace)?;
                if store.session(DEFAULT_SESSION)?.is_none() {
                    store.open_session(DEFAULT_SESSION, &preview.base)?;
                }
                let saved = store.confirm_agent(
                    DEFAULT_SESSION,
                    &preview.observation,
                    preview.previous.as_ref().map(|binding| binding.id),
                )?;
                Ok(Response::Saved(format!(
                    "Connected {}",
                    saved.observation.label
                )))
            }
            Self::Disconnect { workspace, id } => {
                Store::open(&workspace)?.disconnect_agent(DEFAULT_SESSION, id)?;
                Ok(Response::Saved("Agent disconnected".into()))
            }
        }
    }
}

pub(crate) fn saved_agent(workspace: &Workspace) -> Result<Option<AgentBinding>> {
    match Store::existing(workspace)? {
        Some(store) => store.active_agent(DEFAULT_SESSION),
        None => Ok(None),
    }
}

impl App {
    pub(super) fn binding_available(&self, command: Command) -> Option<bool> {
        if matches!(command, Command::Close | Command::Help) {
            return None;
        }
        let can_update = self.binding_ticket.is_none()
            && self.launch_ticket.is_none()
            && self.repository.is_some();
        match &self.modal {
            Some(Modal::AgentTarget { path, selected }) => Some(
                can_update
                    && ((command == Command::Choose && !path.is_empty())
                        || (command == Command::Worktrees
                            && selected.is_none()
                            && self
                                .repository
                                .as_ref()
                                .is_some_and(|view| view.comparison.workspace.is_git()))),
            ),
            Some(Modal::AgentPreview(_)) => Some(can_update && command == Command::Choose),
            Some(Modal::AgentStatus { .. }) => Some(
                can_update
                    && match command {
                        Command::AgentConnect
                        | Command::NewAgent
                        | Command::Choose
                        | Command::ReviewUp
                        | Command::ReviewDown => true,
                        Command::AgentDisconnect | Command::OpenAgentTerminal => {
                            self.current_agent().is_some()
                        }
                        _ => false,
                    },
            ),
            Some(Modal::AgentPending) => Some(false),
            _ => match command {
                Command::AgentConnect | Command::AgentStatus => Some(can_update),
                Command::AgentDisconnect => Some(can_update && self.current_agent().is_some()),
                _ => None,
            },
        }
    }

    pub(crate) fn current_agent(&self) -> Option<&AgentBinding> {
        self.repository.as_ref()?.binding.as_ref()
    }

    pub(super) fn binding_text(&mut self, key: KeyEvent) -> Option<Update> {
        if matches!(
            self.modal,
            Some(
                Modal::AgentTarget { selected: None, .. }
                    | Modal::Launch(super::launch::Dialog::DiscoverSelect { worktree: None, .. })
            )
        ) && key.code == KeyCode::Char('w')
            && key.modifiers == KeyModifiers::CONTROL
        {
            return Some(self.invoke(Invocation::plain(Command::Worktrees)));
        }
        let Some(Modal::AgentTarget { path, .. }) = &mut self.modal else {
            return None;
        };
        match key.code {
            KeyCode::Enter => return None,
            KeyCode::Backspace => {
                path.pop();
            }
            KeyCode::Char(ch)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                    && !ch.is_control()
                    && path.len() + ch.len_utf8() <= 4096 =>
            {
                path.push(ch);
            }
            _ => return Some(Update::Unchanged),
        }
        Some(Update::Redraw)
    }

    pub(super) fn binding_action(&mut self, action: &Invocation) -> Option<Update> {
        if let Some(Modal::AgentStatus { selected }) = &self.modal {
            let rows = self.agent_rows();
            let selected = (*selected).min(rows.len() - 1);
            let next = match action.command {
                Command::Choose => return Some(self.run_agent_row(rows[selected])),
                Command::ReviewUp => Some(selected.saturating_sub(1)),
                Command::ReviewDown => Some((selected + 1).min(rows.len() - 1)),
                _ => None,
            };
            if let Some(selected) = next {
                self.modal = Some(Modal::AgentStatus { selected });
                return Some(Update::Redraw);
            }
        }
        let view = self.repository.as_ref()?;
        let request = match action.command {
            Command::AgentConnect => {
                let selected = match &self.modal {
                    Some(Modal::Worktrees(picker)) => Some(
                        view.worktrees
                            .get(picker.number()?.checked_sub(1)?)?
                            .root
                            .clone(),
                    ),
                    _ => None,
                };
                if let Argument::Text(path) = &action.argument {
                    Request::Preview {
                        current: view.comparison.workspace.clone(),
                        current_base: view.comparison.base.clone(),
                        selected,
                        path: path.into(),
                    }
                } else {
                    self.open_discovery(selected);
                    return Some(Update::Redraw);
                }
            }
            Command::AgentStatus => {
                self.modal = Some(Modal::AgentStatus { selected: 0 });
                return Some(Update::Redraw);
            }
            Command::AgentDisconnect => Request::Disconnect {
                workspace: view.comparison.workspace.clone(),
                id: self.current_agent()?.id,
            },
            Command::Choose => match &self.modal {
                Some(Modal::AgentTarget { .. }) => {
                    let Some(Modal::AgentTarget { selected, path }) = self.modal.take() else {
                        unreachable!("agent target entry")
                    };
                    Request::Preview {
                        current: view.comparison.workspace.clone(),
                        current_base: view.comparison.base.clone(),
                        selected,
                        path: path.into(),
                    }
                }
                Some(Modal::AgentPreview(_)) => {
                    let Some(Modal::AgentPreview(preview)) = self.modal.take() else {
                        unreachable!("agent target preview")
                    };
                    Request::Connect(preview)
                }
                _ => return None,
            },
            _ => return None,
        };
        self.binding_notice = None;
        self.modal = Some(Modal::AgentPending);
        Some(Update::Agent(Box::new(request)))
    }

    pub(crate) fn finish_binding(&mut self, result: io::Result<Response>) -> bool {
        self.binding_ticket = None;
        let pending = matches!(self.modal, Some(Modal::AgentPending));
        match result {
            Ok(Response::Preview(preview)) if pending => {
                self.modal = Some(Modal::AgentPreview(preview));
                false
            }
            Ok(Response::Preview(_)) => false,
            Ok(Response::Saved(notice)) => {
                if pending && self.return_to_conversation() {
                    self.chat.notice = Some(notice.clone());
                } else if pending {
                    self.modal = None;
                }
                self.launch_notice = None;
                self.binding_notice = Some(notice);
                true
            }
            Err(error) => {
                let notice = format!("Agent binding: {error}");
                if pending && self.return_to_conversation() {
                    self.chat.notice = Some(notice.clone());
                } else if pending {
                    self.modal = None;
                }
                self.binding_notice = Some(notice);
                false
            }
        }
    }
}
