// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{io, path::PathBuf};

use anyhow::Context;
use tokio_util::sync::CancellationToken;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{App, Modal, Update};
use crate::{
    adapter::{HostRequest, notify_queued},
    config::{
        Command, Settings,
        invocation::{Argument, Invocation},
    },
    domain::{Ticket, WorkspaceVersion},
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
        draft: Option<super::composer::Text>,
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

#[derive(Clone, Debug, Default)]
pub(crate) enum ListScope {
    #[default]
    All,
    AtSource(Vec<i64>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ThreadFilter {
    #[default]
    All,
    Open,
    Unread,
    Unbound,
}

impl ThreadFilter {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Open => "Open",
            Self::Unread => "Unread",
            Self::Unbound => "Unbound",
        }
    }
    fn next(self) -> Self {
        match self {
            Self::All => Self::Open,
            Self::Open => Self::Unread,
            Self::Unread => Self::Unbound,
            Self::Unbound => Self::All,
        }
    }
}

#[derive(Debug, Default)]
pub struct State {
    pub status: Status,
    pub notice: Option<String>,
    pub effect: Option<Ticket>,
    pub poll: Option<Ticket>,
    pub(crate) source_threads: Vec<super::directives::ProjectedThread>,
    pub(crate) thread_generation: Option<WorkspaceVersion>,
    pub(crate) scope: ListScope,
    pub(crate) filter: ThreadFilter,
    last_jump: Option<i64>,
    pub(crate) anchor_details: bool,
    pub(crate) action_index: Option<usize>,
    pub(crate) return_thread: Option<Box<Dialog>>,
    pub(crate) candidates: Vec<super::directives::Candidate>,
    pub(crate) candidate: usize,
}

pub struct Reading {
    pub(crate) review: Option<super::directives::State>,
    pub status: Status,
    pub list: Option<Vec<ConversationPreview>>,
    pub room: Option<Conversation>,
    pub(crate) projected: Option<Vec<super::directives::ProjectedThread>>,
    pub(crate) thread_generation: Option<WorkspaceVersion>,
    pub(crate) candidates: Option<(i64, Vec<super::directives::Candidate>)>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Request {
    Send {
        workspace: Workspace,
        thread: i64,
        binding: Box<AgentBinding>,
        body: String,
        retained: Option<super::composer::RetainedDraft>,
    },
    Retry {
        workspace: Workspace,
        message: i64,
    },
    Resolution {
        workspace: Workspace,
        id: i64,
        expected: crate::store::ThreadState,
        resolve: bool,
    },
    Reattach {
        workspace: Workspace,
        id: i64,
        expected: Box<crate::store::ThreadAnchor>,
        anchor: Box<crate::store::ThreadAnchor>,
    },
    Focus {
        workspace: Workspace,
        binding: i64,
        observation: Option<PathBuf>,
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
                retained,
            } => {
                let sender_workspace = workspace.clone();
                let recipient = binding.clone();
                let receipt = tokio::task::spawn_blocking(move || {
                    let mut store = Store::open(&workspace)?;
                    store.send_message_from_draft(
                        DEFAULT_SESSION,
                        &binding,
                        thread,
                        &MessageDraft {
                            body,
                            reply_to: None,
                            delivery_id: None,
                        },
                        retained
                            .as_ref()
                            .map(|draft| (draft.key.as_str(), draft.payload.as_str())),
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
            Self::Resolution {
                workspace,
                id,
                expected,
                resolve,
            } => {
                tokio::task::spawn_blocking(move || {
                    Store::open(&workspace)?.set_code_thread_state(
                        DEFAULT_SESSION,
                        id,
                        expected,
                        resolve,
                    )
                })
                .await??;
                (
                    if resolve {
                        "Thread resolved"
                    } else {
                        "Thread reopened"
                    }
                    .into(),
                    false,
                )
            }
            Self::Reattach {
                workspace,
                id,
                expected,
                anchor,
            } => {
                tokio::task::spawn_blocking(move || {
                    if anchor.location.side == crate::packet::Side::Current {
                        let path = anchor.location.path.to_native()?;
                        let content = workspace.source_text(&path)?;
                        anyhow::ensure!(
                            anchor
                                .evidence
                                .as_ref()
                                .is_some_and(|evidence| evidence.document
                                    == blake3::hash(&content).to_hex().as_str()),
                            "source changed; refresh and capture the anchor again"
                        );
                    }
                    Store::open(&workspace)?.reattach_code_thread(
                        DEFAULT_SESSION,
                        id,
                        &expected,
                        &anchor,
                    )
                })
                .await??;
                ("Thread reattached".into(), false)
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
        "Acknowledged".to_owned()
    } else {
        let binding = binding
            .filter(|binding| binding.id == receipt.binding)
            .context("Original target unavailable; message remains queued for that binding")?;
        notify_queued(
            workspace,
            &binding,
            receipt.delivery_id.clone(),
            true,
            settings,
            cancel,
        )
        .await
        .unwrap_or_else(|| "Queued for pickup · use the receiver to replay".into())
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
        projected: None,
        thread_generation: None,
        candidates: None,
        error: None,
    };
    let Some(mut store) = store else {
        return Ok(reading);
    };
    let session = DEFAULT_SESSION;
    match view {
        View::Status => {}
        View::List => {}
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
    reading.list = Some(store.conversations(session)?);
    reading.status = Status {
        unread: store.unread_messages(session)?,
        activity: store.agent_activity(session)?,
        binding: store.active_agent(session)?.map(|binding| binding.id),
    };
    Ok(reading)
}

impl App {
    pub(crate) fn review_packet_side(&self, side: crate::review::Side) -> crate::packet::Side {
        match side {
            crate::review::Side::Current
                if self
                    .repository
                    .as_ref()
                    .is_some_and(|view| view.comparison.historical()) =>
            {
                crate::packet::Side::Revision
            }
            crate::review::Side::Current => crate::packet::Side::Current,
            crate::review::Side::Base
                if self
                    .repository
                    .as_ref()
                    .is_some_and(|view| view.checkpoint.is_some()) =>
            {
                crate::packet::Side::PreviousSnapshot
            }
            crate::review::Side::Base => crate::packet::Side::Baseline,
        }
    }

    pub(crate) fn context_packet_side(&self, side: crate::review::Side) -> crate::packet::Side {
        if matches!(
            self.auxiliary.context,
            Some(super::auxiliary::ContextSource::Explore(_))
        ) {
            crate::packet::Side::Current
        } else {
            self.review_packet_side(side)
        }
    }

    pub(super) fn anchor_in_comparison(&self, location: &crate::packet::Location) -> bool {
        if location.side == crate::packet::Side::Current {
            return !self.historical();
        }
        if location.side != crate::packet::Side::Revision {
            return true;
        }
        self.repository
            .as_ref()
            .and_then(|view| view.comparison.target.as_ref())
            .is_some_and(|revision| {
                location
                    .source_generation
                    .split_once(':')
                    .is_some_and(|(id, _)| id == revision.id)
            })
    }

    fn threads_at<'a>(
        &'a self,
        path: &'a std::path::Path,
        side: crate::packet::Side,
        line: usize,
        identity: Option<blake3::Hash>,
    ) -> impl Iterator<Item = &'a super::directives::ProjectedThread> + 'a {
        self.chat.source_threads.iter().filter(move |thread| {
            identity.is_some()
                && thread.identity == identity
                && thread.path.as_deref() == Some(path)
                && thread.attached.as_ref().is_some_and(|location| {
                    location.side == side
                        && self.anchor_in_comparison(location)
                        && location.range.is_some_and(|range| {
                            (range.start as usize..=range.end as usize).contains(&(line + 1))
                        })
                })
        })
    }

    pub(crate) fn thread_marker(
        &self,
        path: &std::path::Path,
        side: crate::review::Side,
        line: usize,
        identity: Option<blake3::Hash>,
    ) -> Option<char> {
        self.thread_marker_on(path, self.review_packet_side(side), line, identity)
    }

    pub(crate) fn thread_marker_on(
        &self,
        path: &std::path::Path,
        side: crate::packet::Side,
        line: usize,
        identity: Option<blake3::Hash>,
    ) -> Option<char> {
        let mut marker = None;
        let drafted = self.drafts.iter().any(|kept| {
            kept.attached.as_ref().is_some_and(|location| {
                location.side == side
                    && location.path.to_native().is_ok_and(|other| other == path)
                    && location.range.is_some_and(|range| {
                        (range.start as usize..=range.end as usize).contains(&(line + 1))
                    })
                    && identity.is_some()
                    && location
                        .source_generation
                        .rsplit_once(':')
                        .and_then(|(_, digest)| blake3::Hash::from_hex(digest).ok())
                        == identity
                    && self.anchor_in_comparison(location)
            })
        });
        for thread in self.threads_at(path, side, line, identity) {
            if thread.preview.unread > 0 {
                return Some(if self.settings.theme.ascii_glyphs {
                    '*'
                } else {
                    '●'
                });
            }
            if drafted {
                continue;
            }
            if thread.preview.thread.state == crate::store::ThreadState::Open {
                marker = Some(if self.settings.theme.ascii_glyphs {
                    'o'
                } else {
                    '○'
                });
            } else if marker.is_none() {
                marker = Some(if self.settings.theme.ascii_glyphs {
                    'v'
                } else {
                    '✓'
                });
            }
        }
        if drafted {
            // The same in every set of glyphs.
            return Some('~');
        }
        marker
    }

    pub(super) fn caret_thread_ids(&self) -> Vec<i64> {
        let Some((key, identity, side)) = self.thread_site() else {
            return Vec::new();
        };
        self.threads_at(&key.path, side, key.line, Some(identity))
            .map(|thread| thread.preview.thread.id)
            .collect()
    }

    fn filtered_threads(&self, list: Vec<ConversationPreview>) -> Vec<ConversationPreview> {
        list.into_iter()
            .filter(|preview| {
                if let ListScope::AtSource(ids) = &self.chat.scope {
                    return ids.contains(&preview.thread.id);
                }
                if preview.thread.id == GENERAL_THREAD {
                    return true;
                }
                match self.chat.filter {
                    ThreadFilter::All => true,
                    ThreadFilter::Open => preview.thread.state == crate::store::ThreadState::Open,
                    ThreadFilter::Unread => preview.unread > 0,
                    ThreadFilter::Unbound => self.chat.source_threads.iter().any(|entry| {
                        entry.preview.thread.id == preview.thread.id && entry.attached.is_none()
                    }),
                }
            })
            .collect()
    }

    fn show_local_threads(&mut self) -> Update {
        let ids = self.caret_thread_ids();
        if ids.is_empty() {
            return self.new_directive_here();
        }
        self.chat.scope = ListScope::AtSource(ids);
        self.chat.filter = ThreadFilter::All;
        let list = self.filtered_threads(
            self.chat
                .source_threads
                .iter()
                .map(|thread| thread.preview.clone())
                .collect(),
        );
        self.modal = Some(Modal::Conversation(Dialog::List {
            entries: Some(list),
            selected: 0,
        }));
        Update::ConversationRefresh
    }

    fn selected_thread_id(&self) -> Option<i64> {
        match &self.modal {
            Some(Modal::Conversation(Dialog::List {
                entries: Some(entries),
                selected,
            })) => Some(entries.get(*selected)?.thread.id),
            Some(Modal::Conversation(Dialog::Thread { id, .. })) => Some(*id),
            _ => self.caret_thread_ids().first().copied(),
        }
    }

    fn resolve_thread(&mut self, id: i64) -> Update {
        let Some(thread) = self
            .chat
            .source_threads
            .iter()
            .find(|thread| thread.preview.thread.id == id)
            .map(|thread| thread.preview.thread.clone())
        else {
            self.conversation_notice("Thread is not loaded".into());
            return Update::Redraw;
        };
        if id == GENERAL_THREAD {
            self.conversation_notice("General stays open".into());
            return Update::Redraw;
        }
        if let Some(directive) = thread.directive_id {
            return self.resolve_directive(&directive).unwrap_or_else(|| {
                self.conversation_notice("Directive is not loaded".into());
                Update::Redraw
            });
        }
        let Some(view) = &self.repository else {
            return Update::Unchanged;
        };
        let resolve = thread.state == crate::store::ThreadState::Open;
        if resolve {
            self.undo.push(super::undo::Step::ResolveThread(id));
        }
        Update::Conversation(Box::new(Request::Resolution {
            workspace: view.comparison.workspace.clone(),
            id,
            expected: thread.state,
            resolve,
        }))
    }

    fn reattach_thread(&mut self, id: i64) -> Update {
        let Some(thread) = self
            .chat
            .source_threads
            .iter()
            .find(|thread| thread.preview.thread.id == id)
            .map(|thread| thread.preview.thread.clone())
        else {
            self.conversation_notice("Thread is not loaded".into());
            return Update::Redraw;
        };
        let Some(expected) = thread.confirmed_anchor else {
            self.conversation_notice("Select a code thread".into());
            return Update::Redraw;
        };
        let capture = match self.directive_capture() {
            Ok(capture) => capture,
            Err(error) => {
                self.conversation_notice(error.to_string());
                return Update::Redraw;
            }
        };
        if let Some(directive) = thread.directive_id {
            let Some(entry) = self
                .directives
                .entries
                .iter()
                .find(|entry| entry.saved.directive.id == directive)
            else {
                self.conversation_notice("Directive is not loaded".into());
                return Update::Redraw;
            };
            return Update::Directive(super::directives::Request::Reattach {
                id: directive,
                version: entry.saved.delivery_version,
                capture: Box::new(capture),
            });
        }
        let Some(view) = &self.repository else {
            return Update::Unchanged;
        };
        Update::Conversation(Box::new(Request::Reattach {
            workspace: view.comparison.workspace.clone(),
            id,
            expected: Box::new(expected),
            anchor: Box::new(capture.thread_anchor()),
        }))
    }

    fn show_thread_anchor(&mut self, id: i64) -> Update {
        if matches!(self.modal, Some(Modal::Conversation(Dialog::Thread { id: current, .. })) if current == id)
        {
            self.chat.anchor_details = !self.chat.anchor_details;
        } else {
            self.open_conversation(id);
            self.chat.anchor_details = true;
        }
        Update::ConversationRefresh
    }

    fn open_anchor_candidate(&mut self, index: usize) -> Update {
        let Some(id) = self.selected_thread_id() else {
            return Update::Unchanged;
        };
        let Some(candidate) = self.chat.candidates.get(index) else {
            return Update::Unchanged;
        };
        if !candidate.current {
            self.conversation_notice(
                "Historical candidates require the original comparison".into(),
            );
            return Update::Redraw;
        }
        let Ok(path) = candidate.path.to_native() else {
            return Update::Unchanged;
        };
        let location = super::search::Location::Live {
            path,
            line: Some(candidate.range.start.saturating_sub(1) as usize),
            byte: 0,
            identity: Some(candidate.identity()),
        };
        self.chat.last_jump = Some(id);
        self.modal = None;
        self.open_search_hit(
            super::search::Hit {
                location,
                snippet: String::new(),
            },
            false,
        )
    }

    fn thread_argument(&self, argument: &Argument) -> Option<i64> {
        match argument {
            Argument::Text(id) => id.parse().ok(),
            _ => self.selected_thread_id(),
        }
    }

    fn thread_source(&mut self, id: i64) -> Update {
        use super::search::{Hit, Location};
        use crate::review::{Cursor, Side};
        let Some(thread) = self
            .chat
            .source_threads
            .iter()
            .find(|thread| thread.preview.thread.id == id)
        else {
            self.conversation_notice("Thread source is not loaded".into());
            return Update::Redraw;
        };
        let (Some(anchor), Some(path)) = (&thread.attached, &thread.path) else {
            self.conversation_notice("Thread anchor needs reattachment".into());
            return Update::Redraw;
        };
        if !self.anchor_in_comparison(anchor) {
            self.conversation_notice("Open the historical revision to inspect this thread".into());
            return Update::Redraw;
        }
        let line = anchor
            .range
            .map_or(0, |range| range.start.saturating_sub(1) as usize);
        let side = if matches!(
            anchor.side,
            crate::packet::Side::Current | crate::packet::Side::Revision
        ) {
            Side::Current
        } else {
            Side::Base
        };
        let view = self.repository.as_ref().expect("attached thread workspace");
        let file = view.review.files.iter().enumerate().find(|(_, file)| {
            file.source_identity(side) == thread.identity
                && if side == Side::Base {
                    file.renamed_from.as_ref().unwrap_or(&file.path) == path
                } else {
                    &file.path == path
                }
        });
        let location = if let Some((index, file)) = file
            && let Some(row) = file.row_for_source(side, line as u32)
        {
            Location::Diff {
                file: std::sync::Arc::clone(file),
                side,
                line,
                byte: 0,
                cursor: Cursor { file: index, row },
                version: view.review.generation,
            }
        } else if anchor.side == crate::packet::Side::Current {
            Location::Live {
                path: path.clone(),
                line: Some(line),
                byte: 0,
                identity: thread.identity,
            }
        } else {
            self.conversation_notice("Historical source is unavailable in this comparison".into());
            return Update::Redraw;
        };
        self.modal = None;
        self.chat.last_jump = Some(id);
        self.open_search_hit(
            Hit {
                location,
                snippet: String::new(),
            },
            false,
        )
    }

    fn jump_thread(&mut self, backwards: bool, unread: bool) -> Update {
        let mut threads: Vec<_> = self
            .chat
            .source_threads
            .iter()
            .filter(|thread| {
                thread
                    .attached
                    .as_ref()
                    .is_some_and(|anchor| self.anchor_in_comparison(anchor))
                    && if unread {
                        thread.preview.unread > 0
                    } else {
                        thread.preview.thread.state == crate::store::ThreadState::Open
                    }
            })
            .collect();
        threads.sort_by_key(|thread| {
            (
                thread.path.clone(),
                thread
                    .attached
                    .as_ref()
                    .and_then(|location| location.range)
                    .map(|range| range.start),
                thread.preview.thread.id,
            )
        });
        if threads.is_empty() {
            self.conversation_notice("No attached threads match".into());
            return Update::Redraw;
        }
        let current = self
            .thread_site()
            .map(|(key, _, _)| (key.path, key.line + 1));
        let last = self.chat.last_jump.and_then(|id| {
            threads.iter().position(|thread| {
                thread.preview.thread.id == id
                    && current.as_ref().is_some_and(|(path, line)| {
                        thread.path.as_ref() == Some(path)
                            && thread
                                .attached
                                .as_ref()
                                .and_then(|location| location.range)
                                .is_some_and(|range| range.start as usize == *line)
                    })
            })
        });
        let index = if let Some(last) = last {
            if backwards {
                (last + threads.len() - 1) % threads.len()
            } else {
                (last + 1) % threads.len()
            }
        } else if let Some((path, line)) = current {
            let after = threads.partition_point(|thread| {
                thread.path.as_ref().is_some_and(|target| {
                    target < &path
                        || (target == &path
                            && thread
                                .attached
                                .as_ref()
                                .and_then(|location| location.range)
                                .is_some_and(|range| range.start as usize <= line))
                })
            });
            if backwards {
                let before = threads.partition_point(|thread| {
                    thread.path.as_ref().is_some_and(|target| {
                        target < &path
                            || (target == &path
                                && thread
                                    .attached
                                    .as_ref()
                                    .and_then(|location| location.range)
                                    .is_some_and(|range| (range.start as usize) < line))
                    })
                });
                (before + threads.len() - 1) % threads.len()
            } else {
                after % threads.len()
            }
        } else if backwards {
            threads.len() - 1
        } else {
            0
        };
        let id = threads[index].preview.thread.id;
        self.thread_source(id)
    }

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
                seen: (*offset_from_bottom == 0 && self.height >= 8 && !self.chat.anchor_details)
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
        if let Some(projected) = reading.projected
            && self
                .repository
                .as_ref()
                .is_some_and(|view| Some(view.review.generation) == reading.thread_generation)
        {
            changed |= self.chat.source_threads != projected
                || self.chat.thread_generation != reading.thread_generation;
            self.chat.source_threads = projected;
            self.chat.thread_generation = reading.thread_generation;
        }
        if let Some((id, candidates)) = reading.candidates
            && matches!(self.modal, Some(Modal::Conversation(Dialog::Thread { id: current, .. })) if current == id)
            && self.chat.candidates != candidates
        {
            self.chat.candidates = candidates;
            self.chat.candidate = self
                .chat
                .candidate
                .min(self.chat.candidates.len().saturating_sub(1));
            changed = true;
        }
        let list = reading.list.map(|list| self.filtered_threads(list));
        match &mut self.modal {
            Some(Modal::Conversation(Dialog::List { entries, selected })) => {
                if let Some(list) = list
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
                    if room.is_none() && new.lines.is_empty() {
                        self.chat.action_index = Some(0);
                    }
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
                    self.chat.action_index = None;
                }
                self.conversation_notice(response.notice);
            }
            Err(error) => {
                self.undo.failed();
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

    pub(crate) fn conversation_actions(&self) -> Vec<(&'static str, Invocation)> {
        let Some(Modal::Conversation(Dialog::Thread {
            id,
            room,
            draft: None,
            ..
        })) = &self.modal
        else {
            return Vec::new();
        };
        let mut actions = Vec::new();
        let mut add = |label, command| {
            if self.command_available(command) {
                actions.push((label, Invocation::plain(command)));
            }
        };
        if self.current_agent().is_none() {
            add("Connect agent", Command::AgentConnect);
        } else {
            add("Open agent terminal", Command::OpenAgentTerminal);
        }
        if *id == GENERAL_THREAD {
            if self
                .repository
                .as_ref()
                .is_some_and(|view| view.linked_task.is_some())
            {
                add("Open linked issue", Command::WorktreeIssue);
            } else {
                add("Link issue to worktree", Command::LinkIssue);
            }
            add("New worktree from issue", Command::NewIssueWorktree);
            add("Start new agent in this checkout", Command::NewAgent);
            add("Send agent task", Command::SendAgentTask);
        } else {
            add("Show source", Command::ThreadSource);
            add("Anchor", Command::ThreadAnchor);
            add("Resolve/reopen thread", Command::ThreadResolve);
            add("Reattach thread", Command::ThreadReattach);
        }
        if room.as_ref().is_some_and(|room| {
            room.lines.iter().any(|line| {
                line.receipt
                    .as_ref()
                    .is_some_and(|receipt| !receipt.acknowledged)
            })
        }) {
            add("Retry pending message", Command::Refresh);
        }
        add("Compose", Command::Directive);
        actions
    }

    pub(super) fn conversation_available(&self, command: Command) -> Option<bool> {
        let pending = self.chat.effect.is_some();
        let scroll = matches!(command, Command::ReviewUp | Command::ReviewDown);
        let in_conversation = matches!(self.modal, Some(Modal::Conversation(_)));
        if in_conversation
            && matches!(
                command,
                Command::ThreadSource
                    | Command::ThreadResolve
                    | Command::ThreadReattach
                    | Command::ThreadAnchor
                    | Command::DirectiveResolve
                    | Command::DirectiveReattach
                    | Command::LanguageHover
            )
        {
            let composing = matches!(
                self.modal,
                Some(Modal::Conversation(Dialog::Thread { draft: Some(_), .. }))
            );
            return Some(
                !pending
                    && !composing
                    && self
                        .selected_thread_id()
                        .is_some_and(|id| id != GENERAL_THREAD),
            );
        }
        if in_conversation && self.chat.anchor_details && command == Command::ThreadCandidate {
            return Some(!self.chat.candidates.is_empty());
        }
        match &self.modal {
            Some(Modal::Conversation(Dialog::List { entries, .. })) => Some(
                scroll
                    || matches!(
                        command,
                        Command::Close
                            | Command::Prompt
                            | Command::OpenThread
                            | Command::ThreadFilter
                            | Command::Compare
                            | Command::ThreadSource
                            | Command::ThreadResolve
                            | Command::ThreadReattach
                    )
                    || (matches!(command, Command::ThreadNew | Command::Directive)
                        && matches!(self.chat.scope, ListScope::AtSource(_)))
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
                        Command::Close
                            | Command::Prompt
                            | Command::Threads
                            | Command::OpenThread
                            | Command::ThreadSource
                            | Command::ThreadResolve
                            | Command::ThreadReattach
                    )
                    || (command == Command::OpenAgentTerminal
                        && self.current_agent().is_some()
                        && !pending)
                    || (command == Command::AgentConnect
                        && self.current_agent().is_none()
                        && self.launch_ticket.is_none()
                        && self.binding_ticket.is_none()
                        && !pending)
                    || (command == Command::Directive
                        && room.is_some()
                        && draft.is_none()
                        && !pending)
                    || (command == Command::RetryMessage
                        && room.is_some()
                        && !pending
                        && draft.is_none())
                    || (draft.is_none()
                        && !pending
                        && !self.chat.anchor_details
                        && (command == Command::Compare
                            || (command == Command::Choose && self.chat.action_index.is_some())))
                    || (command == Command::Choose
                        && self.chat.anchor_details
                        && !self.chat.candidates.is_empty())
                    || (command == Command::Choose
                        && draft.is_some()
                        && !pending
                        && self.current_agent().is_some()),
            ),
            _ => match command {
                Command::OpenAgentTerminal => Some(self.current_agent().is_some() && !pending),
                Command::SourceThreads
                | Command::ThreadNew
                | Command::ThreadNext
                | Command::ThreadPrevious
                | Command::ThreadUnreadNext
                | Command::ThreadUnreadPrevious
                | Command::ThreadSource
                | Command::ThreadResolve
                | Command::ThreadReattach
                | Command::ThreadAnchor => Some(self.repository.is_some() && !pending),
                Command::Threads | Command::OpenThread => {
                    Some(self.repository.is_some() && !pending)
                }
                Command::RetryMessage => Some(self.repository.is_some() && !pending),
                _ => None,
            },
        }
    }

    pub(super) fn conversation_action(&mut self, action: &Invocation) -> Option<Update> {
        let command = if matches!(self.modal, Some(Modal::Conversation(_))) {
            match action.command {
                Command::DirectiveResolve => Command::ThreadResolve,
                Command::DirectiveReattach => Command::ThreadReattach,
                Command::LanguageHover => Command::ThreadAnchor,
                other => other,
            }
        } else {
            action.command
        };
        if self.chat.anchor_details
            && matches!(self.modal, Some(Modal::Conversation(Dialog::Thread { .. })))
        {
            match command {
                Command::ReviewUp => {
                    self.chat.candidate = self.chat.candidate.saturating_sub(1);
                    return Some(Update::Redraw);
                }
                Command::ReviewDown => {
                    self.chat.candidate =
                        (self.chat.candidate + 1).min(self.chat.candidates.len().saturating_sub(1));
                    return Some(Update::Redraw);
                }
                Command::Choose if !self.chat.candidates.is_empty() => {
                    return Some(self.open_anchor_candidate(self.chat.candidate));
                }
                Command::Close | Command::Cancel => {
                    self.chat.anchor_details = false;
                    return Some(Update::Redraw);
                }
                _ => {}
            }
        }
        if !self.chat.anchor_details
            && matches!(
                self.modal,
                Some(Modal::Conversation(Dialog::Thread { draft: None, .. }))
            )
        {
            if command == Command::Compare {
                self.chat.action_index = if self.chat.action_index.is_some() {
                    None
                } else {
                    Some(0)
                };
                return Some(Update::Redraw);
            }
            if let Some(selected) = self.chat.action_index {
                let actions = self.conversation_actions();
                let selected = selected.min(actions.len().saturating_sub(1));
                match command {
                    Command::ReviewUp | Command::ReviewDown => {
                        let delta = if command == Command::ReviewUp { -1 } else { 1 };
                        self.chat.action_index = Some(
                            selected
                                .saturating_add_signed(delta)
                                .min(actions.len().saturating_sub(1)),
                        );
                        return Some(Update::Redraw);
                    }
                    Command::Choose => {
                        let (_, selected) = actions.get(selected)?.clone();
                        return Some(self.invoke_once(selected));
                    }
                    _ => {}
                }
            }
        }
        match command {
            Command::SourceThreads => return Some(self.show_local_threads()),
            Command::ThreadNew => return Some(self.new_directive_here()),
            Command::Directive
                if matches!(self.modal, Some(Modal::Conversation(Dialog::List { .. })))
                    && matches!(self.chat.scope, ListScope::AtSource(_)) =>
            {
                return Some(self.new_directive_here());
            }
            Command::ThreadNext
            | Command::ThreadPrevious
            | Command::ThreadUnreadNext
            | Command::ThreadUnreadPrevious => {
                return Some(self.jump_thread(
                    matches!(
                        command,
                        Command::ThreadPrevious | Command::ThreadUnreadPrevious
                    ),
                    matches!(
                        command,
                        Command::ThreadUnreadNext | Command::ThreadUnreadPrevious
                    ),
                ));
            }
            Command::ThreadResolve => {
                let id = self.thread_argument(&action.argument)?;
                return Some(self.resolve_thread(id));
            }
            Command::ThreadReattach => {
                let id = self
                    .thread_argument(&action.argument)
                    .or(self.chat.last_jump)?;
                return Some(self.reattach_thread(id));
            }
            Command::ThreadAnchor => {
                let id = self.thread_argument(&action.argument)?;
                return Some(self.show_thread_anchor(id));
            }
            Command::ThreadCandidate => {
                let Argument::Number(index) = action.argument else {
                    return Some(Update::Unchanged);
                };
                return Some(self.open_anchor_candidate(index.saturating_sub(1)));
            }
            Command::ThreadSource => {
                let id = self.thread_argument(&action.argument)?;
                return Some(self.thread_source(id));
            }
            Command::ThreadFilter | Command::Compare
                if matches!(self.modal, Some(Modal::Conversation(Dialog::List { .. }))) =>
            {
                self.chat.scope = ListScope::All;
                self.chat.filter = self.chat.filter.next();
                let list = self.filtered_threads(
                    self.chat
                        .source_threads
                        .iter()
                        .map(|thread| thread.preview.clone())
                        .collect(),
                );
                self.modal = Some(Modal::Conversation(Dialog::List {
                    entries: Some(list),
                    selected: 0,
                }));
                return Some(Update::ConversationRefresh);
            }
            _ => {}
        }
        let workspace = &self.repository.as_ref()?.comparison.workspace;
        let binding = self.current_agent().cloned();
        let request = match command {
            Command::Threads => {
                self.chat.scope = ListScope::All;
                self.chat.filter = ThreadFilter::All;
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
                if path.is_none()
                    && !crate::adapter::provider_focus(&self.settings, &binding.observation.adapter)
                {
                    self.conversation_notice(
                        "Use :open_agent_terminal TARGET_FILE or configure provider focus".into(),
                    );
                    return Some(Update::Redraw);
                }
                Request::Focus {
                    workspace: workspace.clone(),
                    binding: binding.id,
                    observation: path.map(|path| workspace.root.join(path)),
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
                        *draft = Some(super::composer::Text::default());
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
                            body: body.body.clone(),
                            retained: body.editor.retained.clone(),
                        }
                    }
                    _ => return None,
                },
                _ => return None,
            },
        };
        Some(Update::Conversation(Box::new(request)))
    }

    pub(super) fn save_agent_dialog_origin(&mut self) {
        if matches!(self.modal, Some(Modal::Conversation(Dialog::Thread { .. }))) {
            let Some(Modal::Conversation(dialog)) = self.modal.take() else {
                unreachable!()
            };
            self.chat.return_thread = Some(Box::new(dialog));
        }
    }

    pub(super) fn return_to_conversation(&mut self) -> bool {
        let Some(dialog) = self.chat.return_thread.take() else {
            return false;
        };
        self.modal = Some(Modal::Conversation(*dialog));
        true
    }

    pub fn open_conversation(&mut self, id: i64) -> Update {
        self.chat.anchor_details = false;
        self.chat.action_index = None;
        self.chat.return_thread = None;
        self.chat.candidates.clear();
        self.chat.candidate = 0;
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
            draft.editor.paste(&mut draft.body, value);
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
        if key.code == KeyCode::Char('s') && key.modifiers == KeyModifiers::CONTROL {
            return Some(self.invoke(Invocation::plain(Command::Choose)));
        }
        draft
            .editor
            .edit(&mut draft.body, key)
            .then_some(Update::Redraw)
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
