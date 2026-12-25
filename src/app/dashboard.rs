// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{App, HitMap, Modal, Prompt, Update, explore::MajorMode};
use crate::{
    config::{
        Command, Entry,
        dashboard::{Input, Slot, Widget},
        invocation::{Argument, Invocation},
    },
    domain::Ticket,
    store::{Store, WorkspaceSessionEntry},
    vcs::{Workspace, display_path, display_text},
};

const MAX_RESPONSE_ROWS: usize = 64;

#[derive(Clone, Debug)]
pub(crate) struct Item {
    id: String,
    pub text: String,
    pub action: Option<Action>,
}

#[derive(Clone, Debug)]
pub(crate) enum Action {
    Dismiss,
    Invoke(Invocation),
    OpenWorkspace(Workspace, Option<Command>),
    /// Open a worktree at what waits there.
    Need(std::path::PathBuf),
}

pub(crate) struct Panel {
    id: String,
    pub title: String,
    pub items: Vec<Item>,
    pub error: Option<String>,
}

#[derive(Default)]
pub(crate) struct Dashboard {
    pub ticket: Option<Ticket>,
    pub notice: Option<String>,
    pub(super) offered: bool,
    pub profile: String,
    profile_override: Option<String>,
    pub panels: Vec<Panel>,
    pub selected: usize,
    pub query: Prompt,
    pub editing: bool,
    pub work: Option<String>,
    destination: Option<(Workspace, Command)>,
}

pub(crate) struct Job {
    profile: String,
    slots: Vec<Slot>,
    widgets: BTreeMap<String, Entry<Widget>>,
    data: Data,
    only: Option<String>,
}

struct WorktreeRow {
    id: String,
    name: String,
    path: String,
    branch: Option<String>,
    available: bool,
    active: bool,
    action: Option<Action>,
    status: Option<String>,
}

struct Data {
    registry: Option<Workspace>,
    worktrees: Vec<WorktreeRow>,
    attention: Vec<Item>,
    review: Value,
    review_label: String,
    workflow: Vec<Item>,
    task: Value,
    agent: Value,
    status: Value,
}

pub(crate) struct ResultView {
    profile: String,
    only: Option<String>,
    panels: Vec<Panel>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Element {
    Text {
        id: String,
        text: String,
    },
    Counter {
        id: String,
        label: String,
        value: i64,
    },
    Row {
        id: String,
        label: String,
        command: String,
    },
}

impl Element {
    fn item(self, default: &Option<Action>) -> Result<Item> {
        let (id, text, action) = match self {
            Self::Text { id, text } => (id, text, default.clone()),
            Self::Counter { id, label, value } => {
                (id, format!("{label} · {value}"), default.clone())
            }
            Self::Row { id, label, command } => (
                id,
                label,
                Some(Action::Invoke(Invocation::parse(&command)?)),
            ),
        };
        ensure!(
            !id.is_empty() && id.len() <= 96 && !id.chars().any(char::is_control),
            "widget row ID must use 1–96 bytes of printable text"
        );
        ensure!(
            !text.is_empty() && text.len() <= 1024,
            "widget row text must use 1–1024 bytes"
        );
        Ok(Item {
            id,
            text: display_text(&text),
            action,
        })
    }
}

impl Job {
    pub(crate) fn run(self, cancel: &CancellationToken) -> Result<ResultView> {
        let visible_slots = self
            .slots
            .iter()
            .filter(|slot| slot.visible && self.only.as_ref().is_none_or(|id| id == &slot.widget));
        let needs_sessions = visible_slots.clone().any(|slot| {
            slot.widget == "sessions"
                || self
                    .widgets
                    .get(&slot.widget)
                    .is_some_and(|widget| widget.value.inputs.contains(&Input::Sessions))
        });
        let registry = self.data.registry.as_ref().filter(|_| needs_sessions);
        let sessions = registry.map_or_else(
            || Ok(Vec::new()),
            |origin| {
                Store::existing(origin).and_then(|store| {
                    store.map_or_else(|| Ok(Vec::new()), |store| store.workspace_sessions())
                })
            },
        );
        let mut panels = Vec::new();
        for slot in visible_slots {
            if cancel.is_cancelled() {
                return Err(std::io::Error::from(std::io::ErrorKind::Interrupted).into());
            }
            let title = match slot.widget.as_str() {
                "worktrees" => "Worktrees",
                "sessions" => "Saved layouts",
                "review" => "Where you were",
                "attention" => "Needs you",
                "workflow" => "This worktree",
                id => self
                    .widgets
                    .get(id)
                    .map_or(id, |widget| widget.value.title.as_str()),
            };
            let mut panel = Panel {
                id: slot.widget.clone(),
                title: title.into(),
                items: Vec::new(),
                error: None,
            };
            let elements = self.render(slot, &sessions, cancel);
            match elements {
                Ok(items) => {
                    if items.is_empty() && slot.hide_empty {
                        continue;
                    }
                    panel.items = items.into_iter().take(slot.rows).collect();
                }
                Err(error) => panel.error = Some(display_text(&error.to_string())),
            }
            panels.push(panel);
        }
        Ok(ResultView {
            profile: self.profile,
            only: self.only,
            panels,
        })
    }

    fn render(
        &self,
        slot: &Slot,
        sessions: &Result<Vec<WorkspaceSessionEntry>>,
        cancel: &CancellationToken,
    ) -> Result<Vec<Item>> {
        let default = slot
            .default_action
            .as_deref()
            .map(Invocation::parse)
            .transpose()?
            .map(Action::Invoke);
        let built_in = match slot.widget.as_str() {
            "worktrees" => Some(
                self.data
                    .worktrees
                    .iter()
                    .map(|row| Item {
                        id: row.id.clone(),
                        text: format!(
                            "{}{}{}{}",
                            row.branch.as_deref().unwrap_or(&row.name),
                            if row.available {
                                format!(" · {}", row.name)
                            } else {
                                " · folder is missing".into()
                            },
                            if row.active { " (here)" } else { "" },
                            row.status
                                .as_ref()
                                .map_or_else(String::new, |label| format!(" · {label}")),
                        ),
                        action: row.action.clone(),
                    })
                    .collect::<Vec<_>>(),
            ),
            "sessions" => {
                let entries = sessions
                    .as_ref()
                    .map_err(|error| anyhow::anyhow!("{error:#}"))?;
                Some(
                    entries
                        .iter()
                        .map(|session| {
                            let id = format!("#{}", session.id);
                            Item {
                                id: id.clone(),
                                text: session
                                    .name
                                    .as_deref()
                                    .map_or_else(|| format!("Layout {}", session.id), display_text),
                                action: Some(Action::Invoke(Invocation {
                                    command: Command::ResumeWorkspace,
                                    argument: Argument::Text(id),
                                })),
                            }
                        })
                        .collect(),
                )
            }
            "attention" => Some(self.data.attention.clone()),
            "workflow" => Some(self.data.workflow.clone()),
            "review" => Some(vec![Item {
                id: "current".into(),
                text: self.data.review_label.clone(),
                action: Some(Action::Dismiss),
            }]),
            _ => None,
        };
        if let Some(mut rows) = built_in {
            for row in &mut rows {
                if row.action.is_none() {
                    row.action.clone_from(&default);
                }
            }
            return Ok(rows);
        }

        let entry = self
            .widgets
            .get(&slot.widget)
            .context("start page widget is not configured")?;
        let source = entry
            .origin
            .source
            .as_ref()
            .context("start page widget has no configuration origin")?;
        let mut inputs = serde_json::Map::new();
        for input in &entry.value.inputs {
            let value = match input {
                Input::Worktrees => Value::Array(self.data.worktrees.iter().map(|row| json!({
                    "id": row.id, "name": row.name, "path": row.path, "branch": row.branch,
                    "available": row.available, "active": row.active,
                })).collect()),
                Input::Sessions => Value::Array(sessions.as_ref().map_err(|error| anyhow::anyhow!("{error:#}"))?
                    .iter().map(|entry| json!({"id": entry.id, "name": entry.name})).collect()),
                Input::Review => self.data.review.clone(),
                Input::Task => self.data.task.clone(),
                Input::Agent => self.data.agent.clone(),
                Input::Status => self.data.status.clone(),
            };
            inputs.insert(input.key().into(), value);
        }
        let context = json!({"id": slot.widget, "profile": self.profile, "rows": slot.rows});
        entry.origin.verify()?;
        let (value, _) = crate::config::load::prepare_adapter(
            source,
            &entry.value.module,
            "render",
            &Value::Object(inputs),
            &context,
            cancel,
        )?;
        let elements: Vec<Element> =
            serde_json::from_value(value).context("invalid start page widget output")?;
        ensure!(
            elements.len() <= MAX_RESPONSE_ROWS,
            "too many start page widget rows"
        );
        let mut ids = BTreeSet::new();
        elements
            .into_iter()
            .map(|element| {
                let row = element.item(&default)?;
                ensure!(
                    ids.insert(row.id.clone()),
                    "duplicate widget row ID {:?}",
                    row.id
                );
                Ok(row)
            })
            .collect()
    }
}

impl Dashboard {
    pub(crate) fn visible(&self) -> impl Iterator<Item = (usize, &Panel, &Item)> {
        let query = self.query.text.to_lowercase();
        self.panels
            .iter()
            .flat_map(|panel| panel.items.iter().map(move |item| (panel, item)))
            .enumerate()
            .filter_map(move |(index, (panel, item))| {
                (query.is_empty()
                    || super::search::fuzzy_score(&item.text.to_lowercase(), &query).is_some())
                .then_some((index, panel, item))
            })
    }

    fn set_panels(&mut self, result: ResultView, slots: &[Slot]) {
        let focused = self
            .panels
            .iter()
            .flat_map(|panel| panel.items.iter().map(|item| (&panel.id, &item.id)))
            .nth(self.selected)
            .map(|(panel, item)| (panel.clone(), item.clone()));
        if let Some(id) = &result.only {
            self.panels.retain(|panel| &panel.id != id);
            self.panels.extend(result.panels);
            self.panels.sort_by_key(|panel| {
                slots
                    .iter()
                    .position(|slot| slot.widget == panel.id)
                    .unwrap_or(usize::MAX)
            });
        } else {
            self.panels = result.panels;
        }
        self.selected = focused
            .and_then(|(panel_id, item_id)| {
                self.visible()
                    .find(|(_, panel, item)| panel.id == panel_id && item.id == item_id)
                    .map(|(index, _, _)| index)
            })
            .or_else(|| self.visible().next().map(|(index, _, _)| index))
            .unwrap_or_default();
    }

    fn move_by(&mut self, amount: isize) {
        let rows: Vec<_> = self.visible().map(|(index, _, _)| index).collect();
        if !rows.is_empty() {
            let position = rows
                .iter()
                .position(|index| *index == self.selected)
                .unwrap_or_default();
            self.selected = rows[position.saturating_add_signed(amount).min(rows.len() - 1)];
        }
    }
}

impl App {
    pub(crate) fn dashboard_startup(&mut self) -> bool {
        if self.repository.is_none() || self.dashboard.offered {
            return false;
        }
        self.dashboard.offered = true;
        if self.settings.dashboard.startup && self.modal.is_none() {
            self.modal = Some(Modal::Dashboard);
            return true;
        }
        false
    }

    pub(super) fn dashboard_available(&self, command: Command) -> Option<bool> {
        if matches!(self.modal, Some(Modal::Dashboard)) {
            return Some(match command {
                Command::Choose | Command::DashboardRow => {
                    self.dashboard.visible().next().is_some()
                }
                Command::Dashboard
                | Command::DashboardProfile
                | Command::DashboardRefresh
                | Command::ReviewUp
                | Command::ReviewDown
                | Command::ReviewHalfUp
                | Command::ReviewHalfDown
                | Command::ReloadConfig
                | Command::Close
                | Command::Help
                | Command::Prompt
                | Command::Refresh => true,
                _ => false,
            });
        }
        match command {
            Command::Dashboard | Command::DashboardProfile | Command::DashboardRefresh => Some(
                self.repository.is_some()
                    && (self.modal.is_none() || matches!(self.modal, Some(Modal::Prompt(_)))),
            ),
            Command::DashboardRow => Some(false),
            _ => None,
        }
    }

    pub(super) fn dashboard_action(&mut self, action: &Invocation) -> Option<Update> {
        let text = match &action.argument {
            Argument::Text(text) => Some(text.as_str()),
            _ => None,
        };
        match action.command {
            Command::Dashboard => {
                if matches!(self.modal, Some(Modal::Dashboard)) {
                    self.modal = None;
                    return Some(Update::Redraw);
                }
                self.modal = Some(Modal::Dashboard);
                self.dashboard.work = None;
                self.live_status.look_at_worktrees();
                return Some(Update::DashboardRefresh);
            }
            Command::DashboardProfile => {
                let profiles = &self.settings.dashboard.profiles;
                let id = text.or_else(|| {
                    profiles
                        .keys()
                        .find(|id| id.as_str() > self.dashboard.profile.as_str())
                        .or_else(|| profiles.keys().next())
                        .map(String::as_str)
                })?;
                if !profiles.contains_key(id) {
                    self.dashboard.notice =
                        Some(format!("There is no start page with the name {id}."));
                    self.modal = Some(Modal::Dashboard);
                    return Some(Update::Redraw);
                }
                self.dashboard.profile_override = Some(id.into());
                self.dashboard.work = None;
                self.modal = Some(Modal::Dashboard);
                return Some(Update::DashboardRefresh);
            }
            Command::DashboardRefresh => {
                self.modal = Some(Modal::Dashboard);
                self.dashboard.work = text.map(str::to_owned);
                return Some(Update::DashboardRefresh);
            }
            _ => {}
        }
        if !matches!(self.modal, Some(Modal::Dashboard)) {
            return None;
        }
        match action.command {
            Command::Refresh => Some(Update::DashboardRefresh),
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
                self.dashboard.move_by(step);
                Some(Update::Redraw)
            }
            Command::Choose | Command::DashboardRow => {
                let row = match action.argument {
                    Argument::Number(number) => number.checked_sub(1)?,
                    _ => self.dashboard.selected,
                };
                let (index, _, item) = self
                    .dashboard
                    .visible()
                    .find(|(index, _, _)| *index == row)?;
                let action = item.action.clone();
                self.dashboard.selected = index;
                let Some(action) = action else {
                    return Some(Update::Redraw);
                };
                self.modal = None;
                Some(match action {
                    Action::Dismiss => Update::Redraw,
                    Action::Need(root) => self.open_need(root),
                    Action::OpenWorkspace(workspace, destination) => {
                        if self
                            .repository
                            .as_ref()
                            .is_some_and(|view| view.comparison.workspace == workspace)
                        {
                            destination.map_or(Update::Redraw, |command| {
                                self.invoke(Invocation::plain(command))
                            })
                        } else if self.sessions.attached_workspaces().contains(&workspace) {
                            self.dashboard.destination =
                                destination.map(|command| (workspace.clone(), command));
                            Update::Repository(super::RepositoryRequest::CreatedWorktree(Box::new(
                                workspace,
                            )))
                        } else {
                            self.modal = Some(Modal::Dashboard);
                            self.dashboard.notice =
                                Some("The worktrees changed. Try it again.".into());
                            Update::Redraw
                        }
                    }
                    Action::Invoke(action)
                        if self.action_available(&action)
                            && !matches!(
                                action.command,
                                Command::Dashboard
                                    | Command::DashboardRow
                                    | Command::DashboardRefresh
                            ) =>
                    {
                        self.invoke(action)
                    }
                    Action::Invoke(_) => {
                        self.modal = Some(Modal::Dashboard);
                        self.dashboard.notice = Some("This cannot be done now.".into());
                        Update::Redraw
                    }
                })
            }
            _ => None,
        }
    }

    pub(super) fn dashboard_text(&mut self, key: KeyEvent) -> Option<Update> {
        if !matches!(self.modal, Some(Modal::Dashboard)) {
            return None;
        }
        match key.code {
            KeyCode::Esc if self.dashboard.editing => self.dashboard.editing = false,
            KeyCode::Char('p')
                if !self.dashboard.editing
                    && key.modifiers == KeyModifiers::NONE
                    && self.settings.dashboard.profiles.len() > 1 =>
            {
                return Some(self.invoke(Invocation::plain(Command::DashboardProfile)));
            }
            KeyCode::Char('r')
                if !self.dashboard.editing && key.modifiers == KeyModifiers::NONE =>
            {
                return Some(self.invoke(Invocation::plain(Command::DashboardRefresh)));
            }
            KeyCode::Char('/')
                if !self.dashboard.editing && key.modifiers == KeyModifiers::NONE =>
            {
                self.dashboard.editing = true
            }
            _ if self.dashboard.editing && self.dashboard.query.edit(key) => {
                self.dashboard.move_by(0)
            }
            _ => return None,
        }
        self.hits = HitMap::default();
        Some(Update::Redraw)
    }

    pub(super) fn dashboard_paste(&mut self, text: &str) -> Option<Update> {
        if !matches!(self.modal, Some(Modal::Dashboard)) || !self.dashboard.editing {
            return None;
        }
        self.dashboard.query.paste(text);
        self.dashboard.move_by(0);
        self.hits = HitMap::default();
        Some(Update::Redraw)
    }

    pub(crate) fn dashboard_arrived(&mut self, success: bool) -> Option<Update> {
        let (expected, command) = self.dashboard.destination.take()?;
        let view = self.repository.as_ref()?;
        if !success || view.comparison.workspace != expected {
            return None;
        }
        let action = Invocation::plain(command);
        self.action_available(&action).then(|| self.invoke(action))
    }

    pub(super) fn workspace_badge(&self, workspace: &Workspace) -> Option<String> {
        let status = self.live_status.badge(workspace);
        let checks = self.checks.workspace_badge(workspace);
        match (status, checks) {
            (Some(status), Some(checks)) => Some(format!("{status} · {checks}")),
            (status, checks) => status.or(checks),
        }
    }

    pub(crate) fn dashboard_job(&mut self) -> Option<Job> {
        self.live_status.dashboard_dirty = false;
        let settings = &self.settings.dashboard;
        let requested = self
            .dashboard
            .profile_override
            .as_deref()
            .unwrap_or(&settings.profile);
        self.dashboard.profile = if settings.profiles.contains_key(requested) {
            requested.to_owned()
        } else {
            settings.profiles.keys().next()?.clone()
        };
        let slots = settings.profiles.get(&self.dashboard.profile)?.clone();
        let only = self.dashboard.work.take();
        if let Some(id) = &only
            && !slots.iter().any(|slot| slot.widget == *id && slot.visible)
        {
            self.dashboard.notice = Some(format!("{id} is not on this start page."));
            return None;
        }
        let view = self.repository.as_ref()?;
        let attached = self.sessions.attached_workspaces();
        let mut worktrees = view
            .worktrees
            .iter()
            .map(|worktree| {
                let available = worktree.available;
                let current = worktree.root == view.comparison.workspace.root;
                let path = display_path(&worktree.root);
                let name = worktree.root.file_name().map_or_else(
                    || path.clone(),
                    |name| display_path(std::path::Path::new(name)),
                );
                let rank = self
                    .navigation
                    .entries
                    .iter()
                    .position(|saved| saved.is_path(&worktree.root))
                    .unwrap_or(usize::MAX);
                let branch = worktree.branch.as_deref().map(|branch| {
                    display_text(branch.strip_prefix("refs/heads/").unwrap_or(branch))
                });
                let action = worktree
                    .root
                    .to_str()
                    .filter(|_| available && !current)
                    .map(|path| {
                        Action::Invoke(Invocation {
                            command: Command::Worktree,
                            argument: Argument::Text(path.into()),
                        })
                    });
                (
                    (rank, !current),
                    WorktreeRow {
                        id: path.clone(),
                        path,
                        branch,
                        name,
                        available,
                        active: current,
                        action,
                        status: if current {
                            self.workspace_badge(&view.comparison.workspace)
                        } else {
                            attached
                                .iter()
                                .find(|workspace| workspace.root == worktree.root)
                                .and_then(|workspace| self.workspace_badge(workspace))
                        },
                    },
                )
            })
            .collect::<Vec<_>>();
        for workspace in &attached {
            if view
                .worktrees
                .iter()
                .any(|tree| tree.root == workspace.root)
            {
                continue;
            }
            let path = display_path(&workspace.root);
            let name = workspace.root.file_name().map_or_else(
                || path.clone(),
                |name| display_path(std::path::Path::new(name)),
            );
            worktrees.push((
                (usize::MAX, true),
                WorktreeRow {
                    id: path.clone(),
                    name,
                    path,
                    branch: None,
                    available: true,
                    active: false,
                    action: Some(Action::OpenWorkspace(workspace.clone(), None)),
                    status: self.workspace_badge(workspace),
                },
            ));
        }
        worktrees.sort_by_key(|(rank, _)| *rank);
        let worktrees = worktrees
            .into_iter()
            .take(MAX_RESPONSE_ROWS)
            .map(|(_, item)| item)
            .collect();
        let file = if self.explore.mode == MajorMode::Explore {
            self.explore
                .document
                .as_ref()
                .map(|doc| (&doc.path, Some(self.explore.line + 1)))
        } else {
            view.review
                .files
                .get(self.review.cursor().file)
                .map(|file| (&file.path, None))
        };
        let review_label = file.map_or_else(
            || format!("Go on in {}", display_path(&view.comparison.workspace.root)),
            |(path, line)| {
                let location = display_path(path);
                line.map_or_else(
                    || format!("Go on with {location}"),
                    |line| format!("Go on with {location}:{line}"),
                )
            },
        );
        let mut workflow = Vec::new();
        let mut add = |id: &str, text: String, command: Command| {
            workflow.push(Item {
                id: id.into(),
                text,
                action: Some(Action::Invoke(Invocation::plain(command))),
            });
        };
        if let Some(task) = &view.linked_task {
            add(
                "task",
                format!(
                    "Issue #{} · {}",
                    task.task.key.issue,
                    display_text(&task.task.title)
                ),
                Command::WorktreeIssue,
            );
        }
        add(
            "review",
            format!("Review · {}", self.review_progress_label()),
            Command::ReviewInfo,
        );
        if let Some(binding) = &view.binding {
            add(
                "agent",
                format!(
                    "Agent · {} · {}",
                    display_text(&binding.observation.label),
                    self.live_status
                        .active_activity(
                            &view.comparison.workspace,
                            binding.id,
                            !self.settings.screen_reader
                        )
                        .unwrap_or_else(|| "unknown".into())
                ),
                Command::AgentStatus,
            );
        } else {
            add(
                "connect",
                "Use a running agent…".into(),
                Command::AgentConnect,
            );
        }
        add("launch", "Start an agent…".into(), Command::NewAgent);
        workflow.push(Item {
            id: "main-thread".into(),
            text: "Main thread".into(),
            action: Some(Action::Invoke(Invocation {
                command: Command::OpenThread,
                argument: Argument::Text("general".into()),
            })),
        });
        let mut add = |id: &str, text: String, command: Command| {
            workflow.push(Item {
                id: id.into(),
                text,
                action: Some(Action::Invoke(Invocation::plain(command))),
            });
        };
        if let Some(attempt) = &view.pending_launch {
            add(
                "pending-launch",
                if attempt.target.is_some() {
                    "Connect the last agent again…".into()
                } else {
                    "The start was interrupted. Use a running agent…".into()
                },
                if attempt.target.is_some() {
                    Command::NewAgent
                } else {
                    Command::AgentConnect
                },
            );
        }
        if let Some(delivery) = &view.latest_delivery {
            add(
                "delivery",
                format!(
                    "Sent review {} · {}",
                    delivery.iteration,
                    if delivery.acknowledged {
                        "Received"
                    } else {
                        "Not received yet"
                    }
                ),
                Command::Handoffs,
            );
        }
        add(
            "send",
            "Give the agent a task…".into(),
            Command::SendAgentTask,
        );
        if view.comparison.workspace.is_git() {
            add("worktree", "New worktree…".into(), Command::NewWorktree);
            add(
                "task-worktree",
                "New worktree with a task…".into(),
                Command::NewTaskWorktree,
            );
            add(
                "issue-worktree",
                "New worktree from an issue…".into(),
                Command::NewIssueWorktree,
            );
        }
        add(
            "checkpoint",
            "New checkpoint…".into(),
            Command::CreateCheckpoint,
        );
        if self.explore.mode == MajorMode::Review && !self.historical() {
            add("outcome", "Finish review…".into(), Command::ReviewRound);
        }
        if let Some((_, outcome)) = &view.latest_round {
            workflow.push(Item {
                id: "last-outcome".into(),
                text: format!(
                    "Last answer: {} · {}",
                    outcome.verdict.label(),
                    display_text(&outcome.summary)
                ),
                action: None,
            });
        }
        // The same worktrees as in "Needs you", and open ones of other projects.
        let needs = self.needs_rows();
        let mut attention: Vec<_> = needs
            .iter()
            .filter(|entry| entry.need().waits())
            .map(|entry| {
                let root = &entry.workspace.root;
                let name = root.file_name().map_or_else(
                    || display_path(root),
                    |name| display_path(std::path::Path::new(name)),
                );
                let unread = entry.overview.inbox.unread;
                let new = if unread > 0 {
                    format!(" · {unread} new")
                } else {
                    String::new()
                };
                Item {
                    id: display_path(root),
                    text: format!("{name} · {}{new}", entry.need().label()),
                    action: Some(Action::Need(root.clone())),
                }
            })
            .collect();
        attention.extend(
            self.live_status
                .attention(&view.comparison.workspace, &attached)
                .into_iter()
                .filter(|(workspace, _, _)| needs.iter().all(|entry| entry.workspace != *workspace))
                .map(|(workspace, text, command)| Item {
                    id: display_path(&workspace.root),
                    text,
                    action: Some(Action::OpenWorkspace(workspace, Some(command))),
                }),
        );
        self.dashboard.notice = Some("Reading…".into());
        Some(Job {
            profile: self.dashboard.profile.clone(),
            slots,
            widgets: self.settings.start_page_widgets.clone(),
            only,
            data: Data {
                registry: self.navigation.origin().cloned(),
                worktrees,
                attention,
                review: json!({"label": review_label, "base": view.git_base.label}),
                review_label,
                workflow,
                status: self
                    .live_status
                    .json(&view.comparison.workspace, &attached, &self.checks),
                task: view.linked_task.as_ref().map_or(Value::Null, |link| {
                    json!({
                        "id": link.task.key.issue, "project": link.task.key.project,
                        "title": link.task.title, "status": link.task.status, "url": link.task.url,
                        "fetched_at": link.fetched_at,
                    })
                }),
                agent: view.binding.as_ref().map_or(Value::Null, |binding| {
                    json!({
                        "label": binding.observation.label,
                        "instance": binding.observation.instance,
                        "unread": self.chat.status.unread,
                    })
                }),
            },
        })
    }

    pub(crate) fn dashboard_finished(
        &mut self,
        ticket: Ticket,
        result: std::io::Result<ResultView>,
    ) {
        if self.dashboard.ticket != Some(ticket) {
            return;
        }
        self.dashboard.ticket = None;
        match result {
            Ok(result) if result.profile == self.dashboard.profile => {
                if let Some(slots) = self.settings.dashboard.profiles.get(&result.profile) {
                    self.dashboard.set_panels(result, slots);
                }
                self.dashboard.notice = None;
            }
            Ok(_) => {}
            Err(error) => self.dashboard.notice = Some(error.to_string()),
        }
        self.hits = HitMap::default();
    }
}
