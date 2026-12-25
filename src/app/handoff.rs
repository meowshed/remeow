// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::io;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio_util::sync::CancellationToken;

use super::{App, Modal, Update, explore::MajorMode};
use crate::{
    adapter::notify_queued,
    config::{
        Command, Settings,
        invocation::{Argument, Invocation},
    },
    handoff::{self, Draft, Preview},
    packet::Intent,
    store::{DEFAULT_SESSION, QueueReceipt, Store},
    vcs::Workspace,
};

/// The rows of the form that Tab goes through.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Field {
    #[default]
    Message,
    Comments,
    Pins,
    References,
    Exact,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DraftForm {
    pub(crate) draft: Draft,
    pub(crate) editor: super::composer::Composer,
    pub(crate) field: Field,
    /// What the form shows. Only this is sent.
    pub(crate) plan: Option<Box<Preview>>,
    /// What the form showed before it changed, until the reviewer checked it.
    pub(crate) earlier: Option<Box<Preview>>,
    pub(crate) problem: Option<String>,
    /// The repository or the choices may have changed since the last look.
    outdated: bool,
}

impl DraftForm {
    fn show(&mut self, plan: Box<Preview>) {
        self.problem = None;
        if let Some(shown) = self.plan.take()
            && shown.contents != plan.contents
            && self.earlier.is_none()
        {
            self.earlier = Some(shown);
        }
        if self
            .earlier
            .as_ref()
            .is_some_and(|earlier| earlier.contents == plan.contents)
        {
            self.earlier = None;
        }
        self.plan = Some(plan);
    }

    fn next_field(&mut self, back: bool) {
        let content = self.plan.as_ref().map(|plan| plan.packet.content());
        let has = |on: bool, count: Option<usize>| !on || count.is_some_and(|count| count > 0);
        let fields: Vec<_> = [
            (Field::Message, true),
            (Field::Exact, true),
            (
                Field::Comments,
                has(
                    self.draft.directives,
                    content.map(|content| content.directives.len()),
                ),
            ),
            (
                Field::Pins,
                has(self.draft.pins, content.map(|content| content.pins.len())),
            ),
            (
                Field::References,
                has(
                    self.draft.references,
                    content.map(|content| content.references.len()),
                ),
            ),
        ]
        .into_iter()
        .filter_map(|(field, shown)| shown.then_some(field))
        .collect();
        let at = fields.iter().position(|field| *field == self.field);
        let step = if back { fields.len() - 1 } else { 1 };
        self.field = fields[at.map_or(0, |at| (at + step) % fields.len())];
    }
}

impl From<Draft> for DraftForm {
    fn from(draft: Draft) -> Self {
        Self {
            draft,
            editor: Default::default(),
            field: Field::Message,
            plan: None,
            earlier: None,
            problem: None,
            outdated: true,
        }
    }
}

impl std::ops::Deref for DraftForm {
    type Target = Draft;
    fn deref(&self) -> &Draft {
        &self.draft
    }
}

impl std::ops::DerefMut for DraftForm {
    fn deref_mut(&mut self) -> &mut Draft {
        &mut self.draft
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum Dialog {
    Draft(Box<DraftForm>),
    Preview {
        draft: Box<DraftForm>,
        plan: Box<Preview>,
        offset: u16,
    },
    /// Sending needs an agent first.
    NoAgent {
        selected: usize,
    },
    Queue {
        entries: Vec<QueueReceipt>,
        offset: usize,
    },
    Waiting,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Request {
    /// What an open form would send.
    Contents {
        workspace: Workspace,
        draft: Box<DraftForm>,
    },
    Preview {
        workspace: Workspace,
        draft: Box<DraftForm>,
    },
    Send {
        workspace: Workspace,
        draft: Box<DraftForm>,
        /// The contents that the reviewer saw.
        seen: String,
    },
    Queue(Workspace),
}

pub(crate) enum Response {
    Contents(Box<Preview>),
    Changed(Box<DraftForm>, Box<Preview>),
    Preview(Box<DraftForm>, Box<Preview>),
    Published(QueueReceipt, Option<String>),
    Queue(Vec<QueueReceipt>),
}

impl Request {
    pub(crate) fn draft(&self) -> Option<Box<DraftForm>> {
        match self {
            Self::Preview { draft, .. } | Self::Send { draft, .. } => Some(draft.clone()),
            Self::Contents { .. } | Self::Queue(_) => None,
        }
    }

    pub(crate) async fn run(
        self,
        settings: Settings,
        cancel: CancellationToken,
    ) -> anyhow::Result<Response> {
        let storage = settings.storage.clone();
        match self {
            Self::Contents { workspace, draft } => {
                tokio::task::spawn_blocking(move || {
                    handoff::contents(&workspace, DEFAULT_SESSION, &draft, storage, &cancel)
                        .map(|plan| Response::Contents(Box::new(plan)))
                })
                .await?
            }
            Self::Preview { workspace, draft } => {
                tokio::task::spawn_blocking(move || {
                    let plan =
                        handoff::preview(&workspace, DEFAULT_SESSION, &draft, storage, &cancel)?;
                    Ok(Response::Preview(draft, Box::new(plan)))
                })
                .await?
            }
            Self::Send {
                workspace,
                draft,
                seen,
            } => {
                let plan = {
                    let (workspace, draft) = (workspace.clone(), draft.clone());
                    let (storage, cancel) = (storage.clone(), cancel.clone());
                    tokio::task::spawn_blocking(move || {
                        handoff::preview(&workspace, DEFAULT_SESSION, &draft, storage, &cancel)
                    })
                    .await??
                };
                if plan.contents != seen {
                    return Ok(Response::Changed(draft, Box::new(plan)));
                }
                let (approval, binding) = (plan.approval, plan.binding);
                let publish_workspace = workspace.clone();
                let publish_cancel = cancel.clone();
                let receipt = tokio::task::spawn_blocking(move || {
                    handoff::publish_retained(
                        &publish_workspace,
                        DEFAULT_SESSION,
                        &draft,
                        &approval,
                        storage,
                        &publish_cancel,
                        draft
                            .editor
                            .retained
                            .as_ref()
                            .map(|draft| (draft.key.as_str(), draft.payload.as_str())),
                    )
                })
                .await??;
                let notification = if receipt.binding_id == binding.id && !receipt.acknowledged {
                    notify_queued(
                        workspace,
                        &binding,
                        receipt.packet_id.clone(),
                        false,
                        settings,
                        cancel,
                    )
                    .await
                } else {
                    None
                };
                Ok(Response::Published(receipt, notification))
            }
            Self::Queue(workspace) => {
                tokio::task::spawn_blocking(move || {
                    Store::open(&workspace)?
                        .queued_handoffs(DEFAULT_SESSION)
                        .map(Response::Queue)
                })
                .await?
            }
        }
    }
}

/// The rows of the exact text.
pub(crate) fn exact_rows(plan: &Preview, width: u16) -> Vec<String> {
    let text = plan
        .packet
        .to_markdown()
        .lines()
        .map(crate::vcs::display_text)
        .collect::<Vec<_>>()
        .join("\n");
    super::layout::wrap_cells(&text, width)
}

impl App {
    pub(super) fn handoff_available(&self, command: Command) -> Option<bool> {
        let pending = self.handoff_ticket.is_some();
        match self.modal.as_ref() {
            Some(Modal::Handoff(Dialog::Draft(draft))) => Some(
                !pending
                    && match command {
                        Command::Choose => draft.plan.is_some() || draft.problem.is_some(),
                        Command::SendPins | Command::SendDirectives | Command::SendReferences => {
                            true
                        }
                        _ => false,
                    },
            ),
            Some(Modal::Handoff(Dialog::Preview { .. })) => {
                Some(matches!(command, Command::ReviewUp | Command::ReviewDown))
            }
            Some(Modal::Handoff(Dialog::NoAgent { .. })) => Some(matches!(
                command,
                Command::Choose | Command::ReviewUp | Command::ReviewDown
            )),
            Some(Modal::Handoff(Dialog::Queue { .. })) => Some(matches!(
                command,
                Command::ReviewUp | Command::ReviewDown | Command::UseCheckpoint
            )),
            Some(Modal::Handoff(Dialog::Waiting)) => Some(false),
            _ => match command {
                Command::Send | Command::Handoffs => Some(!pending && self.repository.is_some()),
                Command::SendPins | Command::SendDirectives | Command::SendReferences => {
                    Some(false)
                }
                _ => None,
            },
        }
    }

    pub(super) fn handoff_action(&mut self, action: &Invocation) -> Option<Update> {
        let view = self.repository.as_ref()?;
        let workspace = &view.comparison.workspace;
        let request = match action.command {
            Command::Send => {
                if self.current_agent().is_none() {
                    self.modal = Some(Modal::Handoff(Dialog::NoAgent { selected: 0 }));
                    return Some(Update::Redraw);
                }
                let intent = if self.explore.mode == MajorMode::Explore {
                    Intent::Task
                } else {
                    Intent::Revision
                };
                self.modal = Some(Modal::Handoff(Dialog::Draft(Box::new(
                    Draft::new(intent).into(),
                ))));
                return Some(Update::Redraw);
            }
            Command::Handoffs => Request::Queue(workspace.clone()),
            Command::SendPins | Command::SendDirectives | Command::SendReferences => {
                let Some(Modal::Handoff(Dialog::Draft(draft))) = &mut self.modal else {
                    return None;
                };
                match action.command {
                    Command::SendPins => draft.pins = !draft.pins,
                    Command::SendDirectives => draft.directives = !draft.directives,
                    Command::SendReferences => draft.references = !draft.references,
                    _ => unreachable!(),
                }
                // The reviewer changed this, so nothing is marked as changed.
                draft.plan = None;
                draft.earlier = None;
                draft.problem = None;
                draft.outdated = true;
                return Some(Update::Redraw);
            }
            Command::ReviewUp | Command::ReviewDown => {
                let down = action.command == Command::ReviewDown;
                match &mut self.modal {
                    Some(Modal::Handoff(Dialog::Preview { offset, plan, .. })) => {
                        let columns =
                            crate::ui::popup::content_width(self.width, crate::ui::popup::MEDIUM);
                        let lines = exact_rows(plan, columns).len();
                        // Two borders and three rows above the text.
                        let body = usize::from(self.height.min(22).saturating_sub(5));
                        let max = u16::try_from(lines.saturating_sub(body)).unwrap_or(u16::MAX);
                        *offset = (*offset).min(max);
                        *offset = if down {
                            offset.saturating_add(1).min(max)
                        } else {
                            offset.saturating_sub(1)
                        };
                    }
                    Some(Modal::Handoff(Dialog::NoAgent { selected })) => {
                        *selected = usize::from(down);
                    }
                    Some(Modal::Handoff(Dialog::Queue { entries, offset })) => {
                        *offset = if down {
                            offset
                                .saturating_add(1)
                                .min(entries.len().saturating_sub(1))
                        } else {
                            offset.saturating_sub(1)
                        };
                    }
                    _ => return None,
                }
                return Some(Update::Redraw);
            }
            Command::Choose => match &mut self.modal {
                Some(Modal::Handoff(Dialog::NoAgent { selected })) => {
                    let start = match action.argument {
                        Argument::Number(row) => row == 1,
                        _ => *selected == 0,
                    };
                    self.modal = None;
                    self.send_after_agent = true;
                    return Some(self.invoke(Invocation::plain(if start {
                        Command::NewAgent
                    } else {
                        Command::AgentConnect
                    })));
                }
                Some(Modal::Handoff(Dialog::Draft(draft))) => {
                    if draft.earlier.take().is_some() {
                        return Some(Update::Redraw);
                    }
                    let Some(plan) = &draft.plan else {
                        // Enter after a problem looks again.
                        draft.problem = None;
                        draft.outdated = true;
                        return Some(Update::Redraw);
                    };
                    Request::Send {
                        workspace: workspace.clone(),
                        seen: plan.contents.clone(),
                        draft: draft.clone(),
                    }
                }
                _ => return None,
            },
            _ => return None,
        };
        self.handoff_notice = None;
        self.modal = Some(Modal::Handoff(Dialog::Waiting));
        Some(Update::Handoff(Box::new(request)))
    }

    pub(super) fn handoff_text(&mut self, key: KeyEvent) -> Option<Update> {
        if let Some(Modal::Handoff(Dialog::Preview { plan, .. })) = &self.modal
            && key.code == KeyCode::Char('y')
            && key.modifiers.is_empty()
        {
            return Some(Update::Yank(plan.packet.to_markdown()));
        }
        let Some(Modal::Handoff(Dialog::Draft(draft))) = &mut self.modal else {
            return None;
        };
        let plain = key.modifiers.is_empty();
        match key.code {
            KeyCode::Char('s') if key.modifiers == KeyModifiers::CONTROL => {
                return Some(self.invoke(Invocation::plain(Command::Choose)));
            }
            KeyCode::Char('x') if key.modifiers == KeyModifiers::ALT => {
                return Some(self.exact_text());
            }
            KeyCode::Tab | KeyCode::BackTab => {
                draft.next_field(key.code == KeyCode::BackTab);
                return Some(Update::Redraw);
            }
            _ if draft.field == Field::Message => {}
            KeyCode::Enter if plain && draft.field == Field::Exact => {
                return Some(self.exact_text());
            }
            KeyCode::Down | KeyCode::Up if plain => {
                draft.next_field(key.code == KeyCode::Up);
                return Some(Update::Redraw);
            }
            KeyCode::Char(' ') if plain => {
                let command = match draft.field {
                    Field::Comments => Command::SendDirectives,
                    Field::Pins => Command::SendPins,
                    Field::References => Command::SendReferences,
                    Field::Message | Field::Exact => return Some(self.exact_text()),
                };
                return Some(self.invoke(Invocation::plain(command)));
            }
            // Letters belong to the message, so they go back to it.
            KeyCode::Char(_) if key.modifiers.difference(KeyModifiers::SHIFT).is_empty() => {
                draft.field = Field::Message;
            }
            _ => return None,
        }
        draft
            .editor
            .edit(&mut draft.draft.instruction, key)
            .then_some(Update::Redraw)
    }

    fn exact_text(&mut self) -> Update {
        let Some(view) = &self.repository else {
            return Update::Unchanged;
        };
        let Some(Modal::Handoff(Dialog::Draft(draft))) = &self.modal else {
            return Update::Unchanged;
        };
        if self.handoff_ticket.is_some() {
            return Update::Unchanged;
        }
        let request = Request::Preview {
            workspace: view.comparison.workspace.clone(),
            draft: draft.clone(),
        };
        self.modal = Some(Modal::Handoff(Dialog::Waiting));
        Update::Handoff(Box::new(request))
    }

    /// An open form looks again whenever something may have changed.
    pub(crate) fn handoff_contents(&mut self) -> Option<Request> {
        if self.handoff_check.is_some() {
            return None;
        }
        let workspace = &self.repository.as_ref()?.comparison.workspace;
        let Some(Modal::Handoff(Dialog::Draft(draft))) = &mut self.modal else {
            return None;
        };
        if !std::mem::take(&mut draft.outdated) {
            return None;
        }
        Some(Request::Contents {
            workspace: workspace.clone(),
            draft: draft.clone(),
        })
    }

    pub(super) fn handoff_outdated(&mut self) {
        if let Some(Modal::Handoff(Dialog::Draft(draft))) = &mut self.modal {
            draft.outdated = true;
        }
    }

    pub(crate) fn finish_handoff_contents(&mut self, result: io::Result<Response>) {
        self.handoff_check = None;
        let Some(Modal::Handoff(Dialog::Draft(draft))) = &mut self.modal else {
            return;
        };
        // The choices changed while this was on its way.
        if draft.outdated {
            return;
        }
        match result {
            Ok(Response::Contents(plan)) => draft.show(plan),
            Ok(_) => {}
            Err(error) => {
                draft.plan = None;
                draft.earlier = None;
                draft.problem = Some(error.to_string());
            }
        }
    }

    /// Return to sending after an agent was connected for it.
    pub(crate) fn continue_send(&mut self) {
        if self.send_after_agent && self.modal.is_none() && self.current_agent().is_some() {
            self.send_after_agent = false;
            self.invoke(Invocation::plain(Command::Send));
        }
    }

    pub(crate) fn finish_handoff(
        &mut self,
        result: io::Result<Response>,
        draft: Option<Box<DraftForm>>,
    ) -> bool {
        self.handoff_ticket = None;
        let waiting = matches!(self.modal, Some(Modal::Handoff(Dialog::Waiting)));
        match result {
            Ok(Response::Preview(draft, plan)) if waiting => {
                self.modal = Some(Modal::Handoff(Dialog::Preview {
                    draft,
                    plan,
                    offset: 0,
                }));
            }
            Ok(Response::Changed(mut draft, plan)) if waiting => {
                draft.show(plan);
                self.modal = Some(Modal::Handoff(Dialog::Draft(draft)));
            }
            Ok(Response::Queue(entries)) if waiting => {
                self.modal = Some(Modal::Handoff(Dialog::Queue { entries, offset: 0 }));
            }
            Ok(Response::Published(receipt, notification)) => {
                if draft
                    .as_ref()
                    .is_some_and(|draft| draft.intent == Intent::Task)
                    && self
                        .pending_task
                        .as_ref()
                        .is_some_and(|task| task.root == self.workspace)
                {
                    self.pending_task = None;
                }
                if waiting {
                    self.modal = None;
                }
                let state = if receipt.acknowledged {
                    "Acknowledged"
                } else {
                    "awaiting acknowledgement"
                };
                self.handoff_notice = Some(notification.map_or_else(
                    || {
                        if receipt.acknowledged {
                            format!("Queued iteration {} · {state}", receipt.iteration)
                        } else {
                            format!(
                                "Queued iteration {} · {state} · agent not notified, ask it to check ReMeow",
                                receipt.iteration
                            )
                        }
                    },
                    |notice| format!("{notice} · iteration {}", receipt.iteration),
                ));
                return true;
            }
            Err(error) => {
                if waiting {
                    self.modal = draft.map(|mut draft| {
                        draft.problem = Some(error.to_string());
                        Modal::Handoff(Dialog::Draft(draft))
                    });
                }
                if !matches!(self.modal, Some(Modal::Handoff(Dialog::Draft(_)))) {
                    self.handoff_notice = Some(error.to_string());
                }
            }
            _ => {}
        }
        false
    }
}

pub(super) fn paste(draft: &mut DraftForm, value: &str) {
    draft.editor.paste(&mut draft.draft.instruction, value);
}
