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
    store::{AgentBinding, DEFAULT_SESSION, QueueReceipt, SentReview, Store},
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
    /// Why the agent will not notice the review.
    pub(crate) silent: Option<String>,
    asked: bool,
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
            silent: None,
            asked: false,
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
        entries: Vec<SentReview>,
        selected: usize,
        /// The details of the selected review are shown.
        open: bool,
    },
    Waiting,
}

/// Starts the message about a review whose agent was not told.
pub(super) const NOT_DELIVERED: &str = "Review not delivered: ";

/// Where a sent review is.
pub(crate) enum Delivery<'a> {
    Received,
    Reading,
    Told,
    Waiting,
    Unknown,
    Failed(&'a str),
}

pub(crate) fn delivery(review: &SentReview) -> Delivery<'_> {
    if review.receipt.acknowledged {
        return Delivery::Received;
    }
    if review.receipt.consumer.is_some() {
        return Delivery::Reading;
    }
    match &review.notification {
        None => Delivery::Waiting,
        Some((state, detail)) => match state.as_str() {
            "failed" => Delivery::Failed(detail.as_deref().unwrap_or("The agent was not told.")),
            "requested" => Delivery::Told,
            _ => Delivery::Unknown,
        },
    }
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
    /// Tell the agent again about a review that is already saved.
    Retry {
        workspace: Workspace,
        binding: Box<AgentBinding>,
        delivery: String,
    },
}

pub(crate) enum Response {
    Contents(Box<Preview>),
    Changed(Box<DraftForm>, Box<Preview>),
    Preview(Box<DraftForm>, Box<Preview>),
    /// The sent reviews come along when the agent was not told.
    Published(QueueReceipt, Option<Result<(), String>>, Vec<SentReview>),
    Queue(Vec<SentReview>, Option<String>),
}

impl Request {
    pub(crate) fn draft(&self) -> Option<Box<DraftForm>> {
        match self {
            Self::Preview { draft, .. } | Self::Send { draft, .. } => Some(draft.clone()),
            Self::Contents { .. } | Self::Queue(_) | Self::Retry { .. } => None,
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
                        workspace.clone(),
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
                let sent = if matches!(notification, Some(Err(_))) {
                    tokio::task::spawn_blocking(move || {
                        Store::open(&workspace)?.sent_reviews(DEFAULT_SESSION)
                    })
                    .await?
                    // The review is sent in any case.
                    .unwrap_or_default()
                } else {
                    Vec::new()
                };
                Ok(Response::Published(receipt, notification, sent))
            }
            Self::Queue(workspace) => {
                tokio::task::spawn_blocking(move || {
                    Store::open(&workspace)?
                        .sent_reviews(DEFAULT_SESSION)
                        .map(|entries| Response::Queue(entries, None))
                })
                .await?
            }
            Self::Retry {
                workspace,
                binding,
                delivery,
            } => {
                // The result is in the store, where the window reads it.
                let _ = notify_queued(
                    workspace.clone(),
                    &binding,
                    delivery.clone(),
                    false,
                    settings,
                    cancel,
                )
                .await;
                tokio::task::spawn_blocking(move || {
                    Store::open(&workspace)?
                        .sent_reviews(DEFAULT_SESSION)
                        .map(|entries| Response::Queue(entries, Some(delivery)))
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
                Command::ReviewUp | Command::ReviewDown | Command::Choose | Command::UseCheckpoint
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
                    Some(Modal::Handoff(Dialog::Queue {
                        entries,
                        selected,
                        open: false,
                    })) => {
                        *selected = if down {
                            (*selected + 1).min(entries.len().saturating_sub(1))
                        } else {
                            selected.saturating_sub(1)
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
                    self.send_after_agent = Some(0);
                    return Some(self.invoke(Invocation::plain(if start {
                        Command::NewAgent
                    } else {
                        Command::AgentConnect
                    })));
                }
                Some(Modal::Handoff(Dialog::Queue {
                    entries,
                    selected,
                    open,
                })) => {
                    if let Argument::Number(row) = action.argument {
                        *selected = row.saturating_sub(1).min(entries.len().saturating_sub(1));
                    }
                    if !*open {
                        *open = !entries.is_empty();
                        return Some(Update::Redraw);
                    }
                    let review = entries.get(*selected)?;
                    let arrived =
                        matches!(delivery(review), Delivery::Received | Delivery::Reading);
                    let recipient = review.receipt.binding_id;
                    if arrived
                        || self
                            .current_agent()
                            .is_none_or(|agent| agent.id != recipient)
                    {
                        return self.changes_since_sent();
                    }
                    self.modal = None;
                    return Some(self.invoke(Invocation::plain(Command::OpenAgentTerminal)));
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
        if matches!(self.modal, Some(Modal::Handoff(Dialog::Queue { .. }))) {
            return self.sent_key(key);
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

    /// Letters that act on a sent review. They are shown on the buttons.
    fn sent_key(&mut self, key: KeyEvent) -> Option<Update> {
        if self.chord.is_some() || !key.modifiers.is_empty() {
            return None;
        }
        let Some(Modal::Handoff(Dialog::Queue {
            entries,
            selected,
            open,
        })) = &self.modal
        else {
            return None;
        };
        let review = entries.get(*selected)?;
        let arrived = matches!(delivery(review), Delivery::Received | Delivery::Reading);
        let agent = self.current_agent();
        let connected = agent.filter(|agent| agent.id == review.receipt.binding_id);
        match key.code {
            KeyCode::Char('v') => self.changes_since_sent(),
            KeyCode::Char('r') if *open && !arrived => {
                let binding = connected?;
                if !crate::adapter::notifies(&self.settings, &binding.observation, false) {
                    return None;
                }
                let request = Request::Retry {
                    workspace: self.repository.as_ref()?.comparison.workspace.clone(),
                    binding: Box::new(binding.clone()),
                    delivery: review.receipt.packet_id.clone(),
                };
                self.modal = Some(Modal::Handoff(Dialog::Waiting));
                Some(Update::Handoff(Box::new(request)))
            }
            KeyCode::Char('s') if *open && !arrived => {
                let current = connected.map(|agent| agent.id);
                let other = agent.is_some() && connected.is_none();
                self.modal = None;
                if other || current.is_none() {
                    return Some(self.invoke(Invocation::plain(Command::Send)));
                }
                self.send_after_agent = current;
                Some(self.invoke(Invocation::plain(Command::AgentConnect)))
            }
            _ => None,
        }
    }

    fn changes_since_sent(&mut self) -> Option<Update> {
        let Some(Modal::Handoff(Dialog::Queue {
            entries, selected, ..
        })) = &self.modal
        else {
            return None;
        };
        let snapshot = entries.get(*selected)?.receipt.snapshot_id;
        Some(self.invoke(Invocation {
            command: Command::UseCheckpoint,
            argument: Argument::Text(snapshot.to_string()),
        }))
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

    /// An open form asks once whether the agent listens. Sending does not wait.
    pub(crate) fn agent_check(&mut self) -> Option<(Workspace, AgentBinding)> {
        let agent = self.current_agent()?.clone();
        let workspace = &self.repository.as_ref()?.comparison.workspace;
        let Some(Modal::Handoff(Dialog::Draft(draft))) = &mut self.modal else {
            return None;
        };
        (!std::mem::replace(&mut draft.asked, true)).then(|| (workspace.clone(), agent))
    }

    pub(crate) fn agent_checked(&mut self, agent: i64, result: Option<Result<(), String>>) {
        if self.current_agent().is_none_or(|bound| bound.id != agent) {
            return;
        }
        if let Some(Modal::Handoff(Dialog::Draft(draft))) = &mut self.modal {
            draft.silent = result.and_then(Result::err);
        }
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
        let agent = self.current_agent().map(|agent| agent.id);
        if let Some(before) = self.send_after_agent
            && self.modal.is_none()
            && agent.is_some_and(|agent| agent != before)
        {
            self.send_after_agent = None;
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
            Ok(Response::Queue(entries, retried)) if waiting => {
                // A review that did not arrive is the reason to look here.
                let at = entries.iter().position(|review| match &retried {
                    Some(id) => &review.receipt.packet_id == id,
                    None => matches!(delivery(review), Delivery::Failed(_)),
                });
                self.modal = Some(Modal::Handoff(Dialog::Queue {
                    entries,
                    selected: at.unwrap_or(0),
                    open: retried.is_some(),
                }));
            }
            Ok(Response::Published(receipt, notification, sent)) => {
                // The refresh that follows takes a moment.
                if let Some(view) = self.repository.as_mut()
                    && view.previous_handoff != Some(receipt.snapshot_id)
                {
                    view.previous_handoff = Some(receipt.snapshot_id);
                    view.checkpoints.insert(
                        0,
                        super::repository::CheckpointChoice {
                            id: receipt.snapshot_id,
                            label: "Handoff".into(),
                        },
                    );
                }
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
                    // A review that did not arrive needs a decision now.
                    let at = sent
                        .iter()
                        .position(|review| review.receipt.packet_id == receipt.packet_id);
                    self.modal = at.map(|selected| {
                        Modal::Handoff(Dialog::Queue {
                            entries: sent,
                            selected,
                            open: true,
                        })
                    });
                }
                let name = self.current_agent().map_or_else(
                    || "the agent".into(),
                    |agent| crate::ui::short_agent_name(&agent.observation),
                );
                self.handoff_notice = Some(if receipt.acknowledged {
                    format!("Received by {name}.")
                } else {
                    match notification {
                        Some(Ok(())) => format!("Review sent to {name}."),
                        Some(Err(error)) => format!("{NOT_DELIVERED}{error}"),
                        None => format!("Review saved for {name}. Ask it to check ReMeow."),
                    }
                });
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
