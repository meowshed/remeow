// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{io, path::PathBuf};

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio_util::sync::CancellationToken;

use super::{App, Modal, RepositoryRequest, Update, handoff, launch};
use crate::{
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    domain::Ticket,
    handoff::Draft as HandoffDraft,
    packet::{Intent, Pin},
    store::{DEFAULT_SESSION, Store},
    tracker::LinkedTask,
    vcs::{
        Workspace, WorkspaceId,
        git::{GitBackend, WorktreePlan},
    },
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Form {
    pub fields: [String; 4],
    pub selected: usize,
    pub(crate) goal_editor: super::composer::Composer,
    pub with_task: bool,
    pub(crate) dirty: bool,
    pub(crate) issue: Option<Box<LinkedTask>>,
}

impl Form {
    fn new(app: &App, workspace: &Workspace, with_task: bool, branch: Option<&str>) -> Self {
        let defaults = &app.settings.agent_defaults;
        let parent = defaults
            .worktree_directory
            .as_deref()
            .or_else(|| workspace.root.parent())
            .unwrap_or(&workspace.root);
        let place = |branch: &str| parent.join(branch.replace('/', "-"));
        let refs = app.repository.as_ref().map_or(&[][..], |view| &view.refs);
        let branch = branch.map(str::to_owned).unwrap_or_else(|| {
            let prefix = defaults.worktree_prefix.as_deref().unwrap_or("task-");
            // The first number that neither a branch nor a folder has.
            (1..)
                .map(|number| format!("{prefix}{number}"))
                .find(|name| !refs.contains(name) && place(name).symlink_metadata().is_err())
                .expect("there is always a next number")
        });
        let path = place(&branch);
        let base = defaults
            .worktree_base
            .as_deref()
            .unwrap_or("HEAD")
            .to_owned();
        Self {
            fields: [branch, path.to_string_lossy().into(), base, String::new()],
            selected: usize::from(with_task) * 3,
            goal_editor: Default::default(),
            with_task,
            dirty: false,
            issue: None,
        }
    }

    fn count(&self) -> usize {
        if self.with_task { 4 } else { 3 }
    }

    fn append(&mut self, text: &str) {
        if self.selected == 3 {
            self.goal_editor.paste(&mut self.fields[3], text);
            self.dirty = true;
            return;
        }
        let field = &mut self.fields[self.selected];
        for ch in text.chars().filter(|ch| !ch.is_control()) {
            if field.len() + ch.len_utf8() > 4096 {
                break;
            }
            field.push(ch);
            self.dirty = true;
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Preview {
    pub plan: WorktreePlan,
    pub form: Form,
    pub pins: Vec<Pin>,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Dialog {
    Draft(Form),
    Preview(Box<Preview>),
    Existing(Workspace),
    Waiting { creating: bool },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Request {
    Preview { source: Workspace, form: Box<Form> },
    Create(Box<Preview>),
}

pub(crate) enum Response {
    Preview(Box<Preview>),
    Created(
        Workspace,
        Option<HandoffDraft>,
        bool,
        Option<(Box<LinkedTask>, String)>,
        Option<String>,
    ),
    Existing(Workspace),
}

#[derive(Debug)]
pub(crate) struct PendingTask {
    pub root: PathBuf,
    pub draft: HandoffDraft,
    workspace_id: Option<WorkspaceId>,
    auto_launch: bool,
    auto_send: bool,
    /// The form that sends it takes it over.
    once: bool,
}

impl Request {
    pub(crate) fn form(&self) -> Form {
        match self {
            Self::Preview { form, .. } => (**form).clone(),
            Self::Create(preview) => preview.form.clone(),
        }
    }

    pub(crate) fn run(self, cancel: &CancellationToken) -> Result<Response> {
        anyhow::ensure!(!cancel.is_cancelled(), "worktree request cancelled");
        match self {
            Self::Preview { source, form } => {
                if let Some(issue) = &form.issue
                    && let Some(existing) = super::tracker::find_checkout(&source, &issue.task.key)?
                {
                    return Ok(Response::Existing(existing));
                }
                let plan = GitBackend.preview_worktree(
                    &source,
                    &PathBuf::from(&form.fields[1]),
                    &form.fields[0],
                    &form.fields[2],
                )?;
                let pins = if form.with_task {
                    Store::existing(&source)?
                        .map(|store| store.session(DEFAULT_SESSION))
                        .transpose()?
                        .flatten()
                        .map_or_else(Vec::new, |session| session.state.pins)
                } else {
                    Vec::new()
                };
                Ok(Response::Preview(Box::new(Preview {
                    plan,
                    form: *form,
                    pins,
                })))
            }
            Self::Create(preview) => {
                if let Some(issue) = &preview.form.issue
                    && let Some(existing) =
                        super::tracker::find_checkout(preview.plan.source(), &issue.task.key)?
                {
                    return Ok(Response::Existing(existing));
                }
                let Preview { plan, form, pins } = *preview;
                let workspace = GitBackend.create_worktree(&plan)?;
                let linked_issue = form.issue.is_some();
                let retry = form.issue.and_then(|issue| {
                    Store::open(&workspace)
                        .and_then(|mut store| store.link_task(&issue, None))
                        .err()
                        .map(|error| (issue, format!("{error:#}")))
                });
                let draft = form.with_task.then(|| {
                    let mut draft = HandoffDraft::new(Intent::Task);
                    draft.instruction = form.fields[3].clone();
                    draft.carried_pins = pins;
                    draft
                });
                let recovery_error = draft.as_ref().and_then(|draft| {
                    match super::composer::retain_created_task(&workspace, draft) {
                        Ok(()) => {
                            if let Some(retained) = &form.goal_editor.retained {
                                let _ = retained.remove(plan.source());
                            }
                            None
                        }
                        Err(error) => Some(format!("Task draft is still in memory: {error:#}")),
                    }
                });
                if draft.is_none()
                    && let Some(retained) = &form.goal_editor.retained
                {
                    let _ = retained.remove(plan.source());
                }
                Ok(Response::Created(
                    workspace,
                    draft,
                    linked_issue,
                    retry,
                    recovery_error,
                ))
            }
        }
    }
}

impl App {
    pub(super) fn worktree_task_available(&self, command: Command) -> Option<bool> {
        let pending = self.worktree_task_ticket.is_some();
        match &self.modal {
            Some(Modal::WorktreeTask(Dialog::Draft(_))) => Some(
                !pending
                    && matches!(
                        command,
                        Command::Close | Command::Choose | Command::WorktreeField
                    ),
            ),
            Some(Modal::WorktreeTask(Dialog::Preview(_) | Dialog::Existing(..))) => {
                Some(!pending && matches!(command, Command::Close | Command::Choose))
            }
            Some(Modal::WorktreeTask(Dialog::Waiting { creating })) => {
                Some(!creating && command == Command::Close)
            }
            _ => match command {
                Command::NewWorktree | Command::NewTaskWorktree | Command::SendAgentTask => Some(
                    !pending
                        && self.repository.as_ref().is_some_and(|view| {
                            command == Command::SendAgentTask || view.comparison.workspace.is_git()
                        })
                        && (matches!(
                            self.modal,
                            None | Some(Modal::Prompt(_) | Modal::Worktrees(_))
                        ) || (command == Command::SendAgentTask
                            && matches!(
                                self.modal,
                                Some(Modal::Conversation(super::conversations::Dialog::Thread {
                                    draft: None,
                                    ..
                                }))
                            ))),
                ),
                Command::WorktreeField => Some(false),
                _ => None,
            },
        }
    }

    pub(super) fn worktree_task_action(&mut self, action: &Invocation) -> Option<Update> {
        let view = self.repository.as_ref()?;
        let source = &view.comparison.workspace;
        let request = match action.command {
            Command::NewWorktree | Command::NewTaskWorktree => {
                let branch = match &action.argument {
                    Argument::Text(branch) => Some(branch.as_str()),
                    _ => None,
                };
                let draft = Form::new(
                    self,
                    source,
                    action.command == Command::NewTaskWorktree,
                    branch,
                );
                self.worktree_task_notice = None;
                self.modal = Some(Modal::WorktreeTask(Dialog::Draft(draft)));
                return Some(Update::Redraw);
            }
            Command::SendAgentTask => {
                let destination = match (&action.argument, &self.modal) {
                    (Argument::Text(value), _) => self.worktree_number(value),
                    (_, Some(Modal::Worktrees(picker))) => picker.number(),
                    _ => None,
                };
                if let Some(number) = destination {
                    let selected = view
                        .worktrees
                        .get(number.checked_sub(1)?)
                        .filter(|entry| entry.available)?;
                    if selected.root != source.root {
                        let root = selected.root.clone();
                        let mut draft = HandoffDraft::new(Intent::Task);
                        draft.source_context = Some(source.clone());
                        self.set_pending_task(root, draft);
                        self.modal = None;
                        return Some(Update::Repository(RepositoryRequest::Worktree(number)));
                    }
                }
                let root = source.root.clone();
                if self
                    .pending_task
                    .as_ref()
                    .is_none_or(|task| task.root != root)
                {
                    self.set_pending_task(root, HandoffDraft::new(Intent::Task));
                }
                if let Some(task) = &mut self.pending_task {
                    task.auto_launch = true;
                    task.auto_send = true;
                }
                self.continue_task();
                return Some(Update::Redraw);
            }
            Command::WorktreeField => {
                let Some(Modal::WorktreeTask(Dialog::Draft(form))) = &mut self.modal else {
                    return None;
                };
                let Argument::Number(row) = action.argument else {
                    return None;
                };
                form.selected = row.saturating_sub(1).min(form.count().saturating_sub(1));
                return Some(Update::Redraw);
            }
            Command::Choose => match &self.modal {
                Some(Modal::WorktreeTask(Dialog::Draft(form))) => Request::Preview {
                    source: source.clone(),
                    form: Box::new(form.clone()),
                },
                Some(Modal::WorktreeTask(Dialog::Preview(preview))) => {
                    Request::Create(preview.clone())
                }
                Some(Modal::WorktreeTask(Dialog::Existing(workspace))) => {
                    let workspace = workspace.clone();
                    self.modal = None;
                    return Some(Update::Repository(RepositoryRequest::CreatedWorktree(
                        Box::new(workspace),
                    )));
                }
                _ => return None,
            },
            _ => return None,
        };
        self.worktree_task_notice = None;
        self.modal = Some(Modal::WorktreeTask(Dialog::Waiting {
            creating: matches!(request, Request::Create(_)),
        }));
        Some(Update::WorktreeTask(Box::new(request)))
    }

    pub(crate) fn finish_worktree_task(
        &mut self,
        ticket: Ticket,
        outcome: io::Result<Response>,
        form: Option<Form>,
    ) -> Option<RepositoryRequest> {
        self.worktree_task_ticket = None;
        if ticket.workspace.session != self.repository_version.session
            || !matches!(
                self.modal,
                Some(Modal::WorktreeTask(Dialog::Waiting { .. }))
            )
        {
            return None;
        }
        match outcome {
            Ok(Response::Preview(preview)) => {
                self.modal = Some(Modal::WorktreeTask(Dialog::Preview(preview)))
            }
            Ok(Response::Existing(workspace)) => {
                self.modal = Some(Modal::WorktreeTask(Dialog::Existing(workspace)));
            }
            Ok(Response::Created(workspace, task, linked_issue, retry, recovery_error)) => {
                if let Some(task) = task {
                    self.set_pending_task(workspace.root.clone(), task);
                    if let Some(task) = &mut self.pending_task {
                        task.workspace_id = Some(workspace.id.clone());
                    }
                }
                self.modal = None;
                self.worktree_task_notice = Some(if let Some((issue, error)) = retry {
                    self.tracker.retry = Some((workspace.clone(), issue));
                    format!(
                        "Worktree created, but its issue is not saved. :worktree_issue tries again. {error}"
                    )
                } else if linked_issue {
                    "Worktree created. :worktree_issue shows its issue.".into()
                } else {
                    "Worktree created".into()
                });
                if let Some(error) = recovery_error {
                    self.worktree_task_notice = Some(format!(
                        "{} · {error}",
                        self.worktree_task_notice
                            .as_deref()
                            .unwrap_or("Worktree created")
                    ));
                }
                return Some(RepositoryRequest::CreatedWorktree(Box::new(workspace)));
            }
            Err(error) => {
                self.modal = form.map(|form| Modal::WorktreeTask(Dialog::Draft(form)));
                self.worktree_task_notice = Some(error.to_string());
            }
        }
        None
    }

    fn set_pending_task(&mut self, root: PathBuf, draft: HandoffDraft) {
        let workspace_id = self
            .repository
            .as_ref()
            .filter(|view| view.comparison.workspace.root == root)
            .map(|view| view.comparison.workspace.id.clone());
        self.pending_task = Some(PendingTask {
            root,
            draft,
            workspace_id,
            auto_launch: true,
            auto_send: true,
            once: false,
        });
    }

    /// A task that waits for the agent that is being started here.
    pub(super) fn task_after_start(&mut self, root: PathBuf, instruction: String) {
        let mut draft = HandoffDraft::new(crate::packet::Intent::Task);
        draft.instruction = instruction;
        self.set_pending_task(root, draft);
        if let Some(task) = &mut self.pending_task {
            task.auto_launch = false;
            task.once = true;
        }
    }

    pub(super) fn open_issue_worktree(&mut self, workspace: &Workspace, issue: LinkedTask) {
        let prefix = self
            .settings
            .agent_defaults
            .worktree_prefix
            .as_deref()
            .unwrap_or("issue-");
        let branch = format!("{prefix}{}", issue.task.branch_suffix());
        let mut form = Form::new(self, workspace, false, Some(&branch));
        form.issue = Some(Box::new(issue));
        self.worktree_task_notice = None;
        self.modal = Some(Modal::WorktreeTask(Dialog::Draft(form)));
    }

    pub(super) fn start_tracker_handoff(&mut self, root: PathBuf, draft: HandoffDraft) {
        self.set_pending_task(root, draft);
        self.modal = None;
        self.continue_task();
    }

    pub(crate) fn continue_task(&mut self) {
        let bound = self.current_agent().is_some();
        let Some(view) = &self.repository else { return };
        let workspace = &view.comparison.workspace;
        let Some(task) = &mut self.pending_task else {
            return;
        };
        if task.root != workspace.root
            || task
                .workspace_id
                .as_ref()
                .is_some_and(|id| id != &workspace.id)
        {
            return;
        }
        if task.workspace_id.is_none() {
            task.workspace_id = Some(workspace.id.clone());
        }
        if bound && task.auto_send {
            task.auto_launch = false;
            task.auto_send = false;
            self.modal = Some(Modal::Handoff(handoff::Dialog::Draft(Box::new(
                task.draft.clone().into(),
            ))));
            if task.once {
                self.pending_task = None;
            }
            self.recover_draft();
        } else if !bound && task.auto_launch {
            task.auto_launch = false;
            self.open_task_launcher();
        }
    }

    fn open_task_launcher(&mut self) {
        self.open_launch(None);
        if matches!(&self.modal, Some(Modal::Launch(launch::Dialog::Start(form))) if form.choices.is_empty())
        {
            self.launch_notice = Some("Start or connect an agent to send the task.".into());
        }
    }

    pub(super) fn worktree_task_text(&mut self, key: KeyEvent) -> Option<Update> {
        let Some(Modal::WorktreeTask(Dialog::Draft(form))) = &mut self.modal else {
            return None;
        };
        if form.selected == 3 && !matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            if key.code == KeyCode::Char('s') && key.modifiers == KeyModifiers::CONTROL {
                return Some(self.invoke(Invocation::plain(Command::Choose)));
            }
            if form.goal_editor.edit(&mut form.fields[3], key) {
                form.dirty = true;
                return Some(Update::Redraw);
            }
        }
        match key.code {
            KeyCode::BackTab => form.selected = (form.selected + form.count() - 1) % form.count(),
            KeyCode::Tab => form.selected = (form.selected + 1) % form.count(),
            KeyCode::Char('u') if key.modifiers == KeyModifiers::CONTROL => {
                form.fields[form.selected].clear()
            }
            KeyCode::Backspace => {
                form.dirty |= form.fields[form.selected].pop().is_some();
            }
            KeyCode::Char(ch)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                    && !ch.is_control() =>
            {
                form.append(ch.encode_utf8(&mut [0; 4]));
            }
            _ => return None,
        }
        Some(Update::Redraw)
    }

    pub(super) fn worktree_task_paste(&mut self, text: &str) -> bool {
        if let Some(Modal::WorktreeTask(Dialog::Draft(form))) = &mut self.modal {
            form.append(text);
            true
        } else {
            false
        }
    }

    pub(super) fn cancel_worktree_task(&mut self) -> bool {
        match &self.modal {
            Some(Modal::WorktreeTask(Dialog::Waiting { creating: true })) => true,
            Some(Modal::WorktreeTask(Dialog::Preview(preview))) => {
                self.modal = Some(Modal::WorktreeTask(Dialog::Draft(preview.form.clone())));
                true
            }
            Some(Modal::WorktreeTask(Dialog::Existing(..))) => {
                self.open_worktree_picker();
                true
            }
            _ => false,
        }
    }
}
