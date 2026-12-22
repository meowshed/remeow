use std::io;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio_util::sync::CancellationToken;

use super::{App, Modal, Update, explore::MajorMode};
use crate::{
    config::{Command, Storage, invocation::Invocation},
    handoff::{self, Draft, Preview},
    packet::{Intent, MAX_INSTRUCTION_BYTES},
    store::{DEFAULT_SESSION, QueueReceipt, Store},
    vcs::Workspace,
};

#[derive(Debug, Eq, PartialEq)]
pub enum Dialog {
    Draft(Draft),
    Preview {
        draft: Draft,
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
        draft: Draft,
    },
    Publish {
        workspace: Workspace,
        draft: Draft,
        approval: String,
    },
    Queue(Workspace),
}

pub(crate) enum Response {
    Preview(Draft, Box<Preview>),
    Published(QueueReceipt),
    Queue(Vec<QueueReceipt>),
}

impl Request {
    pub(crate) fn draft(&self) -> Option<Draft> {
        match self {
            Self::Preview { draft, .. } | Self::Publish { draft, .. } => Some(draft.clone()),
            Self::Queue(_) => None,
        }
    }

    pub(crate) fn run(
        self,
        storage: Storage,
        cancel: &CancellationToken,
    ) -> anyhow::Result<Response> {
        match self {
            Self::Preview { workspace, draft } => {
                let plan = handoff::preview(&workspace, DEFAULT_SESSION, &draft, storage, cancel)?;
                Ok(Response::Preview(draft, Box::new(plan)))
            }
            Self::Publish {
                workspace,
                draft,
                approval,
            } => handoff::publish(
                &workspace,
                DEFAULT_SESSION,
                &draft,
                &approval,
                storage,
                cancel,
            )
            .map(Response::Published),
            Self::Queue(workspace) => Store::open(&workspace)?
                .queued_handoffs(DEFAULT_SESSION)
                .map(Response::Queue),
        }
    }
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
                self.modal = Some(Modal::Handoff(Dialog::Draft(Draft::new(intent))));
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
                        let columns = usize::from(self.width.min(86).saturating_sub(2).max(1));
                        let lines = plan
                            .packet
                            .to_markdown()
                            .lines()
                            .map(|line| line.chars().count().div_ceil(columns).max(1))
                            .sum::<usize>();
                        let lines = u16::try_from(lines).unwrap_or(u16::MAX);
                        *offset = if down {
                            offset.saturating_add(1).min(lines.saturating_sub(1))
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
        match key.code {
            KeyCode::Enter if key.modifiers == KeyModifiers::ALT => paste(draft, "\n"),
            KeyCode::Backspace => {
                draft.instruction.pop();
            }
            KeyCode::Char(ch)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                    && !ch.is_control() =>
            {
                paste(draft, ch.encode_utf8(&mut [0; 4]))
            }
            _ => return None,
        }
        Some(Update::Redraw)
    }

    pub(crate) fn finish_handoff(
        &mut self,
        result: io::Result<Response>,
        draft: Option<Draft>,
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
            Ok(Response::Published(receipt)) => {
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
                self.handoff_notice = Some(format!(
                    "Queued iteration {} · awaiting acknowledgement",
                    receipt.iteration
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

pub(super) fn paste(draft: &mut Draft, value: &str) {
    for ch in value
        .chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
    {
        if draft.instruction.len() + ch.len_utf8() > MAX_INSTRUCTION_BYTES {
            break;
        }
        draft.instruction.push(ch);
    }
}
