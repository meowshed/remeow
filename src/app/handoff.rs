// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::io;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio_util::sync::CancellationToken;

use super::{App, Modal, Update, explore::MajorMode};
use crate::{
    adapter::notify_queued,
    config::{Command, Settings, invocation::Invocation},
    handoff::{self, Draft, Preview},
    packet::Intent,
    store::{AgentBinding, DEFAULT_SESSION, QueueReceipt, Store},
    vcs::Workspace,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DraftForm {
    pub(crate) draft: Draft,
    pub(crate) editor: super::composer::Composer,
}

impl From<Draft> for DraftForm {
    fn from(draft: Draft) -> Self {
        Self {
            draft,
            editor: Default::default(),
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
    Queue {
        entries: Vec<QueueReceipt>,
        offset: usize,
    },
    Waiting,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Request {
    Preview {
        workspace: Workspace,
        draft: Box<DraftForm>,
    },
    Publish {
        workspace: Workspace,
        draft: Box<DraftForm>,
        approval: String,
        binding: Box<AgentBinding>,
    },
    Queue(Workspace),
}

pub(crate) enum Response {
    Preview(Box<DraftForm>, Box<Preview>),
    Published(QueueReceipt, Option<String>),
    Queue(Vec<QueueReceipt>),
}

impl Request {
    pub(crate) fn draft(&self) -> Option<Box<DraftForm>> {
        match self {
            Self::Preview { draft, .. } | Self::Publish { draft, .. } => Some(draft.clone()),
            Self::Queue(_) => None,
        }
    }

    pub(crate) async fn run(
        self,
        settings: Settings,
        cancel: CancellationToken,
    ) -> anyhow::Result<Response> {
        let storage = settings.storage.clone();
        match self {
            Self::Preview { workspace, draft } => {
                tokio::task::spawn_blocking(move || {
                    let plan =
                        handoff::preview(&workspace, DEFAULT_SESSION, &draft, storage, &cancel)?;
                    Ok(Response::Preview(draft, Box::new(plan)))
                })
                .await?
            }
            Self::Publish {
                workspace,
                draft,
                approval,
                binding,
            } => {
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

pub(crate) fn preview_rows(plan: &Preview, width: u16) -> Vec<String> {
    use crate::vcs::{display_path, display_text};
    let target = &plan.binding.observation;
    let description = format!(
        "Recipient {}\nInstance {}\nWorkspace {}\n\n{}",
        display_text(&target.label),
        display_text(&target.instance),
        display_path(&target.workspace),
        plan.packet
            .to_markdown()
            .lines()
            .map(display_text)
            .collect::<Vec<_>>()
            .join("\n")
    );
    super::layout::wrap_cells(&description, width)
}

impl App {
    pub(super) fn handoff_available(&self, command: Command) -> Option<bool> {
        let pending = self.handoff_ticket.is_some();
        match self.modal.as_ref() {
            Some(Modal::Handoff(Dialog::Draft(_))) => Some(
                !pending
                    && matches!(
                        command,
                        Command::Choose
                            | Command::SendPins
                            | Command::SendDirectives
                            | Command::SendReferences
                    ),
            ),
            Some(Modal::Handoff(Dialog::Preview { .. })) => Some(
                !pending
                    && matches!(
                        command,
                        Command::Choose | Command::ReviewUp | Command::ReviewDown
                    ),
            ),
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
                    self.handoff_notice = Some("Connect an agent before sending review".into());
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
                return Some(Update::Redraw);
            }
            Command::ReviewUp | Command::ReviewDown => {
                let down = action.command == Command::ReviewDown;
                match &mut self.modal {
                    Some(Modal::Handoff(Dialog::Preview { offset, plan, .. })) => {
                        let columns =
                            crate::ui::popup::content_width(self.width, crate::ui::popup::MEDIUM);
                        let lines = preview_rows(plan, columns).len();
                        let body = usize::from(self.height.min(22).saturating_sub(4));
                        let max = u16::try_from(lines.saturating_sub(body)).unwrap_or(u16::MAX);
                        *offset = (*offset).min(max);
                        *offset = if down {
                            offset.saturating_add(1).min(max)
                        } else {
                            offset.saturating_sub(1)
                        };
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
            Command::Choose if matches!(self.modal, Some(Modal::Handoff(_))) => {
                match self.modal.take() {
                    Some(Modal::Handoff(Dialog::Draft(draft))) => Request::Preview {
                        workspace: workspace.clone(),
                        draft,
                    },
                    Some(Modal::Handoff(Dialog::Preview { draft, plan, .. })) => Request::Publish {
                        workspace: workspace.clone(),
                        draft,
                        approval: plan.approval,
                        binding: Box::new(plan.binding),
                    },
                    _ => return None,
                }
            }
            _ => return None,
        };
        self.handoff_notice = None;
        self.modal = Some(Modal::Handoff(Dialog::Waiting));
        Some(Update::Handoff(Box::new(request)))
    }

    pub(super) fn handoff_text(&mut self, key: KeyEvent) -> Option<Update> {
        if matches!(
            self.modal,
            Some(Modal::Handoff(Dialog::Draft(_) | Dialog::Preview { .. }))
        ) && key.code == KeyCode::Char('s')
            && key.modifiers == KeyModifiers::CONTROL
        {
            return Some(self.invoke(Invocation::plain(Command::Choose)));
        }
        let Some(Modal::Handoff(Dialog::Draft(draft))) = &mut self.modal else {
            return None;
        };
        draft
            .editor
            .edit(&mut draft.draft.instruction, key)
            .then_some(Update::Redraw)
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
                    self.modal = draft.map(|draft| Modal::Handoff(Dialog::Draft(draft)));
                }
                self.handoff_notice = Some(error.to_string());
            }
            _ => {}
        }
        false
    }
}

pub(super) fn paste(draft: &mut DraftForm, value: &str) {
    draft.editor.paste(&mut draft.draft.instruction, value);
}
