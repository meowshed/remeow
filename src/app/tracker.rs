// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::io;

use anyhow::{Context, Result, ensure};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio_util::sync::CancellationToken;

use super::{App, Modal, Update};
use crate::{
    config::{
        Command, Settings,
        invocation::{Argument, Invocation},
    },
    domain::Ticket,
    store::{GENERAL_THREAD, Store},
    tracker::{Key, LinkedTask, Page, Query, Selection, now},
    vcs::{VcsBackend, Workspace, git::GitBackend},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Intent {
    Create,
    Link,
    Inspect,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Input {
    pub fields: [String; 3],
    pub selected: usize,
    pub intent: Intent,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Results {
    pub input: Input,
    pub page: Page,
    pub selected: usize,
    pub notice: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Dialog {
    Input(Input, Option<String>),
    Results(Results),
    Waiting(Box<Dialog>, bool),
    Detail {
        task: LinkedTask,
        intent: Intent,
        include_description: bool,
        offset: usize,
        notice: Option<String>,
        back: Option<Box<Dialog>>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Operation {
    Fetch {
        provider: String,
        project: String,
        input: String,
        selected: Option<Key>,
        refresh: bool,
    },
    Link {
        task: LinkedTask,
        expected: Option<Key>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Request {
    pub(crate) workspace: Workspace,
    pub(crate) operation: Operation,
}

pub(crate) enum Response {
    Page {
        query: Query,
        page: Page,
        notice: Option<String>,
    },
    Link {
        task: LinkedTask,
        notice: Option<String>,
    },
}

#[derive(Default)]
pub(crate) struct State {
    pub ticket: Option<Ticket>,
    pub retry: Option<(Workspace, Box<LinkedTask>)>,
}

impl Request {
    pub(crate) fn effect(&self) -> bool {
        matches!(
            self.operation,
            Operation::Link { .. } | Operation::Fetch { refresh: true, .. }
        )
    }

    pub(crate) async fn run(
        self,
        settings: Settings,
        cancel: CancellationToken,
    ) -> Result<Response> {
        let workspace = self.workspace;
        let operation = self.operation;
        let token = cancel.clone();
        let initial = workspace.clone();
        let query = tokio::task::spawn_blocking(move || {
            ensure!(!token.is_cancelled(), "issue lookup cancelled");
            ensure!(
                initial.backend().discover(&initial.root)?.as_ref() == Some(&initial),
                "tracker worktree identity changed"
            );
            match operation {
                Operation::Link { task, expected } => {
                    let mut store = Store::open(&initial)?;
                    store.link_task(&task, expected.as_ref())?;
                    Ok(Prepared::Linked(
                        store.linked_task()?.context("linked issue is missing")?,
                    ))
                }
                Operation::Fetch {
                    provider,
                    project,
                    input,
                    selected,
                    refresh,
                } => {
                    let query = if let Some(key) = selected {
                        Query::for_key(&key)
                    } else {
                        let detected = if initial.is_git()
                            && provider == "github"
                            && project.trim().is_empty()
                            && !input.trim().starts_with("https://")
                        {
                            GitBackend.github_project(&initial)?.unwrap_or_default()
                        } else {
                            String::new()
                        };
                        let project = if project.trim().is_empty() {
                            detected.as_str()
                        } else {
                            &project
                        };
                        Query::from_input(&provider, project, &input)?
                    };
                    Ok(Prepared::Lookup(query, refresh))
                }
            }
        })
        .await??;
        let (query, refresh) = match query {
            Prepared::Lookup(query, refresh) => (query, refresh),
            Prepared::Linked(task) => return Ok(Response::Link { task, notice: None }),
        };
        let observed = crate::adapter::tracker::fetch(&workspace, &query, settings, &cancel).await;
        tokio::task::spawn_blocking(move || {
            ensure!(!cancel.is_cancelled(), "issue lookup cancelled");
            let fresh = observed.is_ok();
            let (page, notice) = match observed {
                Ok(tasks) => {
                    let page = Page { tasks, fetched_at: now() };
                    let notice = Store::open(&workspace).and_then(|mut store| store.cache_tasks(&query, &page))
                        .err().map(|error| format!("The results could not be saved: {error:#}"));
                    (page, notice)
                }
                Err(error) => {
                    let cached = Store::existing(&workspace)?
                        .map(|store| -> Result<_> {
                            if refresh {
                                Ok(store.linked_task()?.filter(|linked|
                                    matches!(&query.selection, Selection::View(issue) if issue == &linked.task.key.issue)
                                        && linked.task.key.project == query.project
                                        && linked.task.key.provider == query.provider
                                ).map(|linked| Page { tasks: vec![linked.task], fetched_at: linked.fetched_at }))
                            } else {
                                store.track_cache(&query)
                            }
                        }).transpose()?.flatten();
                    let page = cached.ok_or_else(|| error.context("The issue tracker cannot be reached"))?;
                    (page, Some("The tracker cannot be reached. This is the saved copy.".into()))
                }
            };
            if refresh {
                let mut store = Store::open(&workspace)?;
                let linked = page.into_detail()?;
                ensure!(
                    store.linked_task()?.is_some_and(|task| task.task.key == linked.task.key),
                    "The issue of this worktree changed. Open it again."
                );
                if fresh {
                    store.refresh_task(&linked)?;
                }
                return Ok(Response::Link {
                    task: store.linked_task()?.context("linked issue is missing")?,
                    notice,
                });
            }
            Ok(Response::Page { query, page, notice })
        }).await?
    }
}

enum Prepared {
    Linked(LinkedTask),
    Lookup(Query, bool),
}

pub(super) fn find_checkout(workspace: &Workspace, key: &Key) -> Result<Option<Workspace>> {
    for entry in GitBackend
        .workspaces(workspace)?
        .into_iter()
        .filter(|entry| entry.available)
    {
        let Some(other) = GitBackend.discover(&entry.root)? else {
            continue;
        };
        if let Some(store) = Store::existing(&other)?
            && store
                .linked_task()?
                .is_some_and(|linked| &linked.task.key == key)
        {
            return Ok(Some(other));
        }
    }
    Ok(None)
}

impl App {
    pub(super) fn tracker_available(&self, command: Command) -> Option<bool> {
        if let Some(Modal::Tracker(dialog)) = &self.modal {
            let available = match dialog.as_ref() {
                Dialog::Input(..) => matches!(command, Command::Choose | Command::TrackerField),
                Dialog::Results(results) => {
                    matches!(
                        command,
                        Command::ReviewUp | Command::ReviewDown | Command::Refresh
                    ) || (command == Command::Choose && !results.page.tasks.is_empty())
                }
                Dialog::Detail { intent, .. } => match command {
                    Command::ReviewDown | Command::ReviewUp => true,
                    Command::Choose => *intent != Intent::Inspect,
                    Command::Refresh => *intent == Intent::Inspect,
                    Command::Pin | Command::Send => *intent == Intent::Inspect,
                    _ => false,
                },
                Dialog::Waiting(..) => false,
            };
            let closing = !matches!(dialog.as_ref(), Dialog::Waiting(_, true));
            return Some(
                available || (closing && matches!(command, Command::Close | Command::Help)),
            );
        }
        let view = self.repository.as_ref();
        let general = matches!(
            &self.modal,
            Some(Modal::Conversation(super::conversations::Dialog::Thread {
                id: GENERAL_THREAD,
                draft: None,
                ..
            }))
        );
        let allowed = matches!(
            &self.modal,
            None | Some(Modal::Prompt(_) | Modal::Worktrees(_))
        ) || general;
        match command {
            Command::NewIssueWorktree => {
                Some(allowed && view.is_some_and(|view| view.comparison.workspace.is_git()))
            }
            Command::LinkIssue => Some(allowed && view.is_some()),
            Command::WorktreeIssue => Some(
                allowed
                    && view.is_some_and(|view| {
                        view.linked_task.is_some()
                            || self.tracker.retry.as_ref().is_some_and(|(workspace, _)| {
                                workspace.id == view.comparison.workspace.id
                            })
                    }),
            ),
            _ => None,
        }
    }

    pub(super) fn tracker_action(&mut self, action: &Invocation) -> Option<Update> {
        let command = action.command;
        let workspace = self.repository.as_ref()?.comparison.workspace.clone();
        match command {
            Command::NewIssueWorktree | Command::LinkIssue => {
                let input = match &action.argument {
                    Argument::Text(value) => value,
                    _ => "",
                };
                self.modal = Some(Modal::Tracker(Box::new(Dialog::Input(
                    Input {
                        fields: ["github".into(), String::new(), input.into()],
                        selected: 2,
                        intent: if command == Command::NewIssueWorktree {
                            Intent::Create
                        } else {
                            Intent::Link
                        },
                    },
                    None,
                ))));
                if input.is_empty() {
                    return Some(Update::Redraw);
                }
                return self.tracker_action(&Invocation::plain(Command::Choose));
            }
            Command::WorktreeIssue => {
                let retry = self
                    .tracker
                    .retry
                    .as_ref()
                    .filter(|(candidate, _)| candidate.id == workspace.id);
                let task = retry
                    .map(|(_, task)| task.as_ref().clone())
                    .or_else(|| self.repository.as_ref()?.linked_task.clone())?;
                self.modal = Some(Modal::Tracker(Box::new(Dialog::Detail {
                    task,
                    intent: if retry.is_some() {
                        Intent::Link
                    } else {
                        Intent::Inspect
                    },
                    include_description: false,
                    offset: 0,
                    notice: retry.map(|_| {
                        "The issue is not saved for this worktree yet. Enter tries again.".into()
                    }),
                    back: None,
                })));
                return Some(Update::Redraw);
            }
            _ => {}
        }
        let Some(Modal::Tracker(dialog)) = self.modal.as_mut() else {
            return None;
        };
        if let (Command::TrackerField, Argument::Number(index), Dialog::Input(input, _)) =
            (command, &action.argument, dialog.as_mut())
        {
            input.selected = index.saturating_sub(1).min(input.fields.len() - 1);
            return Some(Update::Redraw);
        }
        let operation = match (command, dialog.as_mut()) {
            (Command::Choose, Dialog::Input(input, _))
            | (Command::Refresh, Dialog::Results(Results { input, .. })) => Operation::Fetch {
                provider: input.fields[0].trim().into(),
                project: input.fields[1].clone(),
                input: input.fields[2].clone(),
                selected: None,
                refresh: false,
            },
            (Command::Choose, Dialog::Results(results)) => {
                let selected = match action.argument {
                    Argument::Number(index) => index.checked_sub(1)?,
                    _ => results.selected,
                };
                let task = results.page.tasks.get(selected)?;
                results.selected = selected;
                Operation::Fetch {
                    provider: String::new(),
                    project: String::new(),
                    input: String::new(),
                    selected: Some(task.key.clone()),
                    refresh: false,
                }
            }
            (Command::ReviewUp | Command::ReviewDown, Dialog::Results(results)) => {
                results.selected = move_row(results.selected, results.page.tasks.len(), command);
                return Some(Update::Redraw);
            }
            (Command::ReviewUp | Command::ReviewDown, Dialog::Detail { task, offset, .. }) => {
                *offset = move_row(*offset, task.task.description.lines().count(), command);
                return Some(Update::Redraw);
            }
            (
                Command::Pin,
                Dialog::Detail {
                    include_description,
                    ..
                },
            ) => {
                *include_description = !*include_description;
                return Some(Update::Redraw);
            }
            (
                Command::Send,
                Dialog::Detail {
                    task,
                    include_description,
                    ..
                },
            ) => {
                let mut draft = crate::handoff::Draft::new(crate::packet::Intent::Task);
                draft.instruction = task.task.instruction(*include_description);
                self.start_tracker_handoff(workspace.root, draft);
                return Some(Update::Redraw);
            }
            (
                Command::Choose,
                Dialog::Detail {
                    task,
                    intent: Intent::Create,
                    ..
                },
            ) => {
                let task = task.clone();
                self.open_issue_worktree(&workspace, task);
                return Some(Update::Redraw);
            }
            (Command::Choose, Dialog::Detail { task, .. }) => Operation::Link {
                task: task.clone(),
                expected: self
                    .repository
                    .as_ref()?
                    .linked_task
                    .as_ref()
                    .map(|linked| linked.task.key.clone()),
            },
            (Command::Refresh, Dialog::Detail { task, .. }) => Operation::Fetch {
                provider: String::new(),
                project: String::new(),
                input: String::new(),
                selected: Some(task.task.key.clone()),
                refresh: true,
            },
            _ => return None,
        };
        let request = Request {
            workspace,
            operation,
        };
        self.modal = Some(Modal::Tracker(Box::new(Dialog::Waiting(
            dialog.clone(),
            request.effect(),
        ))));
        Some(Update::Tracker(Box::new(request)))
    }

    pub(crate) fn finish_tracker(&mut self, ticket: Option<Ticket>, outcome: io::Result<Response>) {
        if ticket.is_some_and(|ticket| self.tracker.ticket != Some(ticket)) {
            return;
        }
        self.tracker.ticket = None;
        if ticket.is_some_and(|ticket| ticket.workspace.session != self.repository_version.session)
            || !matches!(&self.modal, Some(Modal::Tracker(dialog)) if matches!(dialog.as_ref(), Dialog::Waiting(..)))
        {
            return;
        }
        let Some(Modal::Tracker(waiting)) = self.modal.take() else {
            return;
        };
        let Dialog::Waiting(previous, _) = *waiting else {
            return;
        };
        let dialog = match outcome {
            Ok(Response::Page {
                query,
                page,
                notice,
            }) => {
                let mut input = match previous.as_ref() {
                    Dialog::Input(input, _) | Dialog::Results(Results { input, .. }) => {
                        input.clone()
                    }
                    _ => return,
                };
                input.fields[0] = query.provider;
                input.fields[1] = query.project;
                match query.selection {
                    Selection::List(_) => Dialog::Results(Results {
                        input,
                        page,
                        selected: 0,
                        notice,
                    }),
                    Selection::View(_) => match page.into_detail() {
                        Ok(task) => {
                            let mut dialog = detail(task, input.intent, notice);
                            if let Dialog::Detail { back, .. } = &mut dialog {
                                *back = Some(previous);
                            }
                            dialog
                        }
                        Err(error) => Dialog::Input(input, Some(error.to_string())),
                    },
                }
            }
            Ok(Response::Link { task, notice }) => {
                if let Some(view) = &mut self.repository {
                    view.linked_task = Some(task.clone());
                }
                self.tracker.retry = None;
                detail(task, Intent::Inspect, notice)
            }
            Err(error) => {
                let notice = Some(error.to_string());
                match *previous {
                    Dialog::Input(input, _) => Dialog::Input(input, notice),
                    Dialog::Results(mut rows) => {
                        rows.notice = notice;
                        Dialog::Results(rows)
                    }
                    mut dialog @ Dialog::Detail { .. } => {
                        if let Dialog::Detail {
                            notice: current, ..
                        } = &mut dialog
                        {
                            *current = notice;
                        }
                        dialog
                    }
                    _ => return,
                }
            }
        };
        self.modal = Some(Modal::Tracker(Box::new(dialog)));
        self.hits = super::HitMap::default();
    }

    pub(super) fn cancel_tracker(&mut self) -> bool {
        let Some(Modal::Tracker(dialog)) = self.modal.as_mut() else {
            return false;
        };
        match dialog.as_mut() {
            Dialog::Results(results) => {
                **dialog = Dialog::Input(results.input.clone(), None);
                true
            }
            Dialog::Detail { back, .. } if back.is_some() => {
                *dialog = back.take().expect("checked previous tracker dialog");
                true
            }
            Dialog::Waiting(_, true) => true,
            _ => false,
        }
    }

    pub(super) fn tracker_text(&mut self, key: KeyEvent) -> Option<Update> {
        let Some(Modal::Tracker(dialog)) = self.modal.as_mut() else {
            return None;
        };
        let Dialog::Input(input, _) = dialog.as_mut() else {
            return None;
        };
        match key.code {
            KeyCode::BackTab => input.selected = (input.selected + 2) % 3,
            KeyCode::Tab => input.selected = (input.selected + 1) % 3,
            KeyCode::Char('u') if key.modifiers == KeyModifiers::CONTROL => {
                input.fields[input.selected].clear()
            }
            KeyCode::Backspace => {
                input.fields[input.selected].pop();
            }
            KeyCode::Char(ch)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                    && !ch.is_control() =>
            {
                append(
                    &mut input.fields[input.selected],
                    ch.encode_utf8(&mut [0; 4]),
                );
            }
            _ => return None,
        }
        Some(Update::Redraw)
    }

    pub(super) fn tracker_paste(&mut self, text: &str) -> bool {
        let Some(Modal::Tracker(dialog)) = self.modal.as_mut() else {
            return false;
        };
        let Dialog::Input(input, _) = dialog.as_mut() else {
            return false;
        };
        append(&mut input.fields[input.selected], text);
        true
    }
}

fn detail(task: LinkedTask, intent: Intent, notice: Option<String>) -> Dialog {
    Dialog::Detail {
        task,
        intent,
        include_description: false,
        offset: 0,
        notice,
        back: None,
    }
}

fn move_row(current: usize, total: usize, command: Command) -> usize {
    if command == Command::ReviewUp {
        current.saturating_sub(1)
    } else {
        (current + 1).min(total.saturating_sub(1))
    }
}

fn append(field: &mut String, text: &str) {
    for ch in text.chars().filter(|ch| !ch.is_control()) {
        if field.len() + ch.len_utf8() > 512 {
            break;
        }
        field.push(ch);
    }
}
