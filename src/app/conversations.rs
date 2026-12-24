// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{io, path::PathBuf};

use anyhow::Context;
use tokio_util::sync::CancellationToken;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{App, Modal, Update};
use crate::{
    adapter::{HostRequest, notify_queued, wake_profile},
    config::{
        Command, Settings,
        invocation::{Argument, Invocation},
    },
    domain::Ticket,
    packet::MAX_INSTRUCTION_BYTES,
    store::{
        Activity, AgentBinding, Conversation, ConversationPreview, DEFAULT_SESSION, GENERAL_THREAD,
        MessageDraft, Store,
    },
    vcs::Workspace,
};

#[derive(Debug, Eq, PartialEq)]
pub enum Dialog {
    List {
        entries: Option<Vec<ConversationPreview>>,
        selected: usize,
    },
    Thread {
        id: i64,
        room: Option<Box<Conversation>>,
        offset_from_bottom: usize,
        draft: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum View {
    Status,
    List,
    Thread { id: i64, seen: Option<i64> },
}

#[derive(Debug, Default, Eq, PartialEq)]
pub struct Status {
    pub unread: usize,
    pub activity: Activity,
    pub binding: Option<i64>,
}

#[derive(Debug, Default)]
pub struct State {
    pub status: Status,
    pub notice: Option<String>,
    pub effect: Option<Ticket>,
    pub poll: Option<Ticket>,
}

pub struct Reading {
    pub(crate) review: Option<super::directives::State>,
    pub status: Status,
    pub list: Option<Vec<ConversationPreview>>,
    pub room: Option<Conversation>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Request {
    Send {
        workspace: Workspace,
        thread: i64,
        binding: Box<AgentBinding>,
        body: String,
    },
    Retry {
        workspace: Workspace,
        message: i64,
    },
    Focus {
        workspace: Workspace,
        binding: i64,
        observation: PathBuf,
    },
}

#[derive(Debug)]
pub struct Response {
    pub notice: String,
    pub sent: bool,
}

impl Request {
    pub async fn run(
        self,
        settings: Settings,
        cancel: CancellationToken,
    ) -> anyhow::Result<Response> {
        let (notice, sent) = match self {
            Self::Send {
                workspace,
                thread,
                binding,
                body,
            } => {
                let sender_workspace = workspace.clone();
                let recipient = binding.clone();
                let receipt = tokio::task::spawn_blocking(move || {
                    Store::open(&workspace)?.send_message(
                        DEFAULT_SESSION,
                        &binding,
                        thread,
                        &MessageDraft {
                            body,
                            reply_to: None,
                            delivery_id: None,
                        },
                    )
                })
                .await??;
                let notice = notify_queued(
                    sender_workspace,
                    &recipient,
                    receipt.delivery_id.clone(),
                    true,
                    settings,
                    cancel,
                )
                .await
                .unwrap_or_else(|| "Queued for pickup".into());
                (
                    format!(
                        "{notice} · {} · binding #{}",
                        receipt.delivery_id, receipt.binding,
                    ),
                    true,
                )
            }
            Self::Retry { workspace, message } => {
                (retry(workspace, message, settings, cancel).await?, false)
            }
            Self::Focus {
                workspace,
                binding,
                observation,
            } => {
                HostRequest {
                    workspace,
                    binding,
                    observation,
                    delivery: None,
                }
                .run(settings, cancel)
                .await?;
                ("Opened agent terminal".into(), false)
            }
        };
        Ok(Response { notice, sent })
    }
}

async fn retry(
    workspace: Workspace,
    message: i64,
    settings: Settings,
    cancel: CancellationToken,
) -> anyhow::Result<String> {
    let (receipt, binding) = tokio::task::spawn_blocking({
        let workspace = workspace.clone();
        move || -> anyhow::Result<_> {
            let store = Store::open(&workspace)?;
            Ok((
                store.retry_message(DEFAULT_SESSION, message)?,
                store.active_agent(DEFAULT_SESSION)?,
            ))
        }
    })
    .await??;
    let state = if receipt.acknowledged {
        "Acknowledged"
    } else {
        let binding = binding
            .filter(|binding| binding.id == receipt.binding)
            .context("Original target unavailable; message remains queued for that binding")?;
        if wake_profile(&settings, &binding.observation.adapter, true).is_some() {
            let path = binding
                .observation
                .target
                .fields
                .get("observation_file")
                .context("agent target needs an observation_file for wake")?;
            HostRequest {
                observation: workspace.root.join(path),
                workspace,
                binding: binding.id,
                delivery: Some(receipt.delivery_id.clone()),
            }
            .run(settings, cancel)
            .await?;
            "Wake requested · waiting for acknowledgement"
        } else {
            "Queued for pickup · use the receiver to replay"
        }
    };
    Ok(format!(
        "{} · {state} · binding #{}",
        receipt.delivery_id, receipt.binding
    ))
}

pub fn read(workspace: &Workspace, view: View) -> anyhow::Result<Reading> {
    let store = if view == View::Status {
        Store::existing(workspace)?
    } else {
        Some(Store::open(workspace)?)
    };
    let mut reading = Reading {
        review: None,
        status: Status::default(),
        list: None,
        room: None,
        error: None,
    };
    let Some(mut store) = store else {
        return Ok(reading);
    };
    let session = DEFAULT_SESSION;
    match view {
        View::Status => {}
        View::List => reading.list = Some(store.conversations(session)?),
        View::Thread { id, seen } => {
            if let Some(seen) = seen
                && store
                    .reviewer_read_position(session, id)?
                    .is_none_or(|marker| marker < seen)
            {
                store.mark_thread_read(session, id, seen)?;
            }
            match store.conversation(session, id) {
                Ok(room) => reading.room = Some(room),
                Err(error) => reading.error = Some(error.to_string()),
            }
        }
    }
    reading.status = Status {
        unread: store.unread_messages(session)?,
        activity: store.agent_activity(session)?,
        binding: store.active_agent(session)?.map(|binding| binding.id),
    };
    Ok(reading)
}

impl App {
    pub fn conversation_poll(&self) -> Option<(Workspace, View)> {
        let view = match &self.modal {
            Some(Modal::Conversation(Dialog::List { .. })) => View::List,
            Some(Modal::Conversation(Dialog::Thread {
                id,
                room,
                offset_from_bottom,
                ..
            })) => View::Thread {
                id: *id,
                seen: (*offset_from_bottom == 0 && self.height >= 8)
                    .then(|| room.as_ref()?.lines.last().map(|line| line.message.id))
                    .flatten(),
            },
            _ => View::Status,
        };
        let repository = self.repository.as_ref()?;
        (repository.review.generation.session == self.repository_version.session)
            .then(|| (repository.comparison.workspace.clone(), view))
    }

    pub fn conversation_read(&mut self, result: io::Result<Reading>) -> bool {
        let reading = match result {
            Ok(reading) => reading,
            Err(error) => {
                return matches!(self.modal, Some(Modal::Conversation(_)))
                    && self.conversation_notice(error.to_string());
            }
        };
        let mut changed = self.chat.status != reading.status;
        self.chat.status = reading.status;
        match &mut self.modal {
            Some(Modal::Conversation(Dialog::List { entries, selected })) => {
                if let Some(list) = reading.list
                    && entries.as_ref() != Some(&list)
                {
                    let id = entries
                        .as_ref()
                        .and_then(|entries| entries.get(*selected))
                        .map(|entry| entry.thread.id);
                    *selected = id
                        .and_then(|id| list.iter().position(|entry| entry.thread.id == id))
                        .unwrap_or(0);
                    *entries = Some(list);
                    changed = true;
                }
            }
            Some(Modal::Conversation(Dialog::Thread { id, room, .. })) => {
                if let Some(new) = reading.room
                    && new.thread.id == *id
                    && room.as_deref() != Some(&new)
                {
                    *room = Some(Box::new(new));
                    changed = true;
                }
                if let Some(error) = reading.error {
                    changed |= self.conversation_notice(error);
                }
            }
            _ => {}
        }
        changed
    }

    pub fn conversation_finish(&mut self, ticket: Ticket, result: io::Result<Response>) {
        self.chat.effect = None;
        if ticket.workspace.session != self.repository_version.session {
            return;
        }
        match result {
            Ok(response) => {
                if response.sent
                    && let Some(Modal::Conversation(Dialog::Thread {
                        draft,
                        offset_from_bottom,
                        ..
                    })) = &mut self.modal
                {
                    *draft = None;
                    *offset_from_bottom = 0;
                }
                self.conversation_notice(response.notice);
            }
            Err(error) => {
                self.conversation_notice(error.to_string());
            }
        }
    }

    fn conversation_notice(&mut self, notice: String) -> bool {
        if self.chat.notice.as_ref() == Some(&notice) {
            return false;
        }
        self.chat.notice = Some(notice);
        true
    }

    pub(super) fn conversation_available(&self, command: Command) -> Option<bool> {
        let pending = self.chat.effect.is_some();
        let scroll = matches!(command, Command::ReviewUp | Command::ReviewDown);
        match &self.modal {
            Some(Modal::Conversation(Dialog::List { entries, .. })) => Some(
                scroll
                    || matches!(
                        command,
                        Command::Close | Command::Prompt | Command::OpenThread
                    )
                    || (command == Command::Choose
                        && entries.as_ref().is_some_and(|entries| !entries.is_empty())),
            ),
            Some(Modal::Conversation(Dialog::Thread { room, draft, .. })) => Some(
                scroll
                    || (command == Command::Refresh
                        && !pending
                        && draft.is_none()
                        && room.as_ref().is_some_and(|room| {
                            room.lines.iter().any(|line| {
                                line.receipt
                                    .as_ref()
                                    .is_some_and(|receipt| !receipt.acknowledged)
                            })
                        }))
                    || matches!(
                        command,
                        Command::Close | Command::Prompt | Command::Threads | Command::OpenThread
                    )
                    || (command == Command::OpenAgentTerminal
                        && self.current_agent().is_some()
                        && !pending)
                    || (command == Command::AgentConnect
                        && self.current_agent().is_none()
                        && !pending)
                    || (command == Command::Directive
                        && room.is_some()
                        && draft.is_none()
                        && !pending)
                    || (command == Command::RetryMessage
                        && room.is_some()
                        && !pending
                        && draft.is_none())
                    || (command == Command::Choose
                        && draft.is_some()
                        && !pending
                        && self.current_agent().is_some()),
            ),
            _ => match command {
                Command::OpenAgentTerminal => Some(self.current_agent().is_some() && !pending),
                Command::Threads | Command::OpenThread => {
                    Some(self.repository.is_some() && !pending)
                }
                Command::RetryMessage => Some(self.repository.is_some() && !pending),
                _ => None,
            },
        }
    }

    pub(super) fn conversation_action(&mut self, action: &Invocation) -> Option<Update> {
        let command = action.command;
        let workspace = &self.repository.as_ref()?.comparison.workspace;
        let binding = self.current_agent().cloned();
        let request = match command {
            Command::Threads => {
                self.chat.notice = None;
                self.modal = Some(Modal::Conversation(Dialog::List {
                    entries: None,
                    selected: 0,
                }));
                return Some(Update::ConversationRefresh);
            }
            Command::OpenThread => {
                let id = match &action.argument {
                    Argument::Text(value) if value != "general" => match value.parse::<i64>() {
                        Ok(id) if id > 0 => id,
                        _ => {
                            self.conversation_notice(
                                "Use :thread general or a positive thread ID".into(),
                            );
                            return Some(Update::Redraw);
                        }
                    },
                    _ => GENERAL_THREAD,
                };
                return Some(self.open_conversation(id));
            }
            Command::OpenAgentTerminal => {
                let binding = binding?;
                let path = match &action.argument {
                    Argument::Text(path) => Some(PathBuf::from(path)),
                    _ => binding
                        .observation
                        .target
                        .fields
                        .get("observation_file")
                        .map(PathBuf::from),
                };
                let Some(path) = path else {
                    self.conversation_notice("Use :open_agent_terminal TARGET_FILE".into());
                    return Some(Update::Redraw);
                };
                Request::Focus {
                    workspace: workspace.clone(),
                    binding: binding.id,
                    observation: workspace.root.join(path),
                }
            }
            Command::RetryMessage => {
                let id = match &action.argument {
                    Argument::Text(value) => {
                        value.strip_prefix("chat-").unwrap_or(value).parse().ok()
                    }
                    _ => None,
                };
                let Some(message) = id else {
                    self.conversation_notice("Use :retry_message chat-ID".into());
                    return Some(Update::Redraw);
                };
                Request::Retry {
                    workspace: workspace.clone(),
                    message,
                }
            }
            _ => match &mut self.modal {
                Some(Modal::DirectiveHistory { history, .. }) if command == Command::Choose => {
                    let id = history.thread.id;
                    return Some(self.open_conversation(id));
                }
                Some(Modal::Conversation(Dialog::List { entries, selected })) => {
                    let entries = entries.as_ref()?;
                    match command {
                        Command::ReviewUp => *selected = selected.saturating_sub(1),
                        Command::ReviewDown => {
                            *selected = (*selected + 1).min(entries.len().saturating_sub(1))
                        }
                        Command::Choose => {
                            let id = entries.get(*selected)?.thread.id;
                            return Some(self.open_conversation(id));
                        }
                        _ => return None,
                    }
                    return Some(Update::Redraw);
                }
                Some(Modal::Conversation(Dialog::Thread {
                    id,
                    room,
                    draft,
                    offset_from_bottom,
                })) => match command {
                    Command::Refresh => {
                        let message = room
                            .as_ref()?
                            .lines
                            .iter()
                            .rev()
                            .filter_map(|line| line.receipt.as_ref())
                            .find(|receipt| !receipt.acknowledged)?
                            .message_id;
                        Request::Retry {
                            workspace: workspace.clone(),
                            message,
                        }
                    }
                    Command::ReviewUp => {
                        let max = room.as_ref().map_or(0, |room| {
                            room.lines
                                .iter()
                                .map(|line| line.message.body.len() + 1)
                                .sum()
                        });
                        *offset_from_bottom = offset_from_bottom.saturating_add(1).min(max);
                        return Some(Update::Redraw);
                    }
                    Command::ReviewDown => {
                        *offset_from_bottom = offset_from_bottom.saturating_sub(1);
                        return Some(Update::Redraw);
                    }
                    Command::Directive => {
                        *draft = Some(String::new());
                        self.chat.notice = None;
                        return Some(Update::Redraw);
                    }
                    Command::Choose => {
                        let body = draft.as_ref()?;
                        if body.trim().is_empty() {
                            self.conversation_notice("Enter a message before sending".into());
                            return Some(Update::Redraw);
                        }
                        Request::Send {
                            workspace: workspace.clone(),
                            thread: *id,
                            binding: Box::new(binding?),
                            body: body.clone(),
                        }
                    }
                    _ => return None,
                },
                _ => return None,
            },
        };
        Some(Update::Conversation(Box::new(request)))
    }

    pub fn open_conversation(&mut self, id: i64) -> Update {
        self.chat.notice = None;
        self.modal = Some(Modal::Conversation(Dialog::Thread {
            id,
            room: None,
            draft: None,
            offset_from_bottom: 0,
        }));
        Update::ConversationRefresh
    }

    pub(crate) fn conversation_paste(&mut self, value: &str) -> bool {
        let Some(Modal::Conversation(Dialog::Thread {
            draft: Some(draft), ..
        })) = &mut self.modal
        else {
            return false;
        };
        if self.chat.effect.is_none() {
            for ch in value
                .chars()
                .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
            {
                if draft.len() + ch.len_utf8() > MAX_INSTRUCTION_BYTES {
                    break;
                }
                draft.push(ch);
            }
        }
        true
    }

    pub(super) fn conversation_text(&mut self, key: KeyEvent) -> Option<Update> {
        let Some(Modal::Conversation(Dialog::Thread {
            draft: Some(draft), ..
        })) = &mut self.modal
        else {
            return None;
        };
        if self.chat.effect.is_some() {
            return Some(Update::Unchanged);
        }
        match key.code {
            KeyCode::Enter if key.modifiers == KeyModifiers::ALT => {
                self.conversation_paste("\n");
            }
            KeyCode::Backspace => {
                draft.pop();
            }
            KeyCode::Char(ch)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                    && !ch.is_control() =>
            {
                self.conversation_paste(ch.encode_utf8(&mut [0; 4]));
            }
            _ => return None,
        }
        Some(Update::Redraw)
    }

    pub(super) fn cancel_conversation_draft(&mut self) -> bool {
        if let Some(Modal::Conversation(Dialog::Thread { draft, .. })) = &mut self.modal
            && draft.is_some()
        {
            if self.chat.effect.is_none() {
                *draft = None;
            }
            return true;
        }
        false
    }
}
