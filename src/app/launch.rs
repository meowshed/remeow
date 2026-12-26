// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{io, path::PathBuf};

use anyhow::{Context, Result, ensure};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio_util::sync::CancellationToken;

use super::{App, Modal, Update, binding};
use crate::{
    adapter::lifecycle::{Operation, Preview, Request as LifecycleRequest},
    agent::Observation,
    config::{
        Command, Sources,
        invocation::{Argument, Invocation},
    },
    domain::Ticket,
    store::{AgentBinding, Store},
    vcs::{Baseline, Workspace},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Choice {
    pub adapter: String,
    pub agent: String,
    pub model: Option<String>,
}

/// The rows of the start form, in the order they are drawn.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StartField {
    Agent,
    Model,
    Place,
    Task,
    Command,
}

/// What the agent window offers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AgentRow {
    Open,
    Start,
    Use,
    Disconnect,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StartForm {
    pub(crate) choices: Vec<Choice>,
    pub(crate) selected: usize,
    pub(crate) field: StartField,
    pub(crate) task: String,
    pub(crate) editor: super::composer::Composer,
    /// The task of a new worktree is already written.
    pub(crate) with_task: bool,
    pub(crate) other_place: bool,
}

impl StartForm {
    pub(crate) fn choice(&self) -> Option<&Choice> {
        self.choices.get(self.selected)
    }

    /// How many agents there are to choose from.
    pub(crate) fn agents(&self) -> usize {
        self.starts(|a, b| a.adapter == b.adapter && a.agent == b.agent)
            .len()
    }

    pub(crate) fn models(&self) -> usize {
        self.choice().map_or(0, |choice| {
            self.choices
                .iter()
                .filter(|other| other.adapter == choice.adapter && other.agent == choice.agent)
                .count()
        })
    }

    /// The first choice of every group.
    fn starts(&self, same: impl Fn(&Choice, &Choice) -> bool) -> Vec<usize> {
        (0..self.choices.len())
            .filter(|index| {
                !self.choices[..*index]
                    .iter()
                    .any(|before| same(before, &self.choices[*index]))
            })
            .collect()
    }

    /// Take the next agent or the next model of the same agent.
    fn change(&mut self, back: bool) {
        let Some(choice) = self.choice() else {
            return;
        };
        let same = |other: &Choice| other.adapter == choice.adapter && other.agent == choice.agent;
        let options: Vec<usize> = if self.field == StartField::Agent {
            self.starts(|a, b| a.adapter == b.adapter && a.agent == b.agent)
        } else {
            (0..self.choices.len())
                .filter(|index| same(&self.choices[*index]))
                .collect()
        };
        let at = options
            .iter()
            .position(|index| match self.field {
                StartField::Agent => same(&self.choices[*index]),
                _ => *index == self.selected,
            })
            .unwrap_or(0);
        let step = if back { options.len() - 1 } else { 1 };
        self.selected = options[(at + step) % options.len()];
    }

    fn next_field(&mut self, back: bool) {
        let fields: Vec<_> = [
            (StartField::Agent, self.agents() > 1),
            (StartField::Model, self.models() > 1),
            (StartField::Place, self.other_place),
            (StartField::Task, self.with_task),
            (StartField::Command, true),
        ]
        .into_iter()
        .filter_map(|(field, shown)| shown.then_some(field))
        .collect();
        let at = fields.iter().position(|field| *field == self.field);
        let step = if back { fields.len() - 1 } else { 1 };
        self.field = fields[at.map_or(0, |at| (at + step) % fields.len())];
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum Dialog {
    Start(Box<StartForm>),
    Preparing(Box<StartForm>),
    /// The exact command, for reading only.
    Preview {
        form: Box<StartForm>,
        plan: Box<Plan>,
    },
    Starting(Box<StartForm>),
    DiscoverSelect {
        worktree: Option<PathBuf>,
        adapters: Vec<String>,
        selected: usize,
    },
    DiscoverRunning(DiscoveryChoice),
    DiscoverResults {
        plan: Box<DiscoveryPlan>,
        observations: Vec<Observation>,
        selected: usize,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoveryChoice {
    pub worktree: Option<PathBuf>,
    pub adapter: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoveryPlan {
    workspace: Workspace,
    base: Baseline,
    pub selection: DiscoveryChoice,
    pub(crate) previous: Option<AgentBinding>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Plan {
    workspace: Workspace,
    base: Baseline,
    pub selection: Choice,
    pub preview: Preview,
    pub previous: Option<AgentBinding>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Request {
    Preview {
        workspace: Workspace,
        base: Baseline,
        selection: Box<Choice>,
    },
    /// Start the agent and connect it. This is one approval.
    Start {
        workspace: Workspace,
        base: Baseline,
        selection: Box<Choice>,
    },
    Discover {
        current: Workspace,
        base: Baseline,
        selection: DiscoveryChoice,
    },
    Forget {
        workspace: Workspace,
        token: String,
    },
}

pub(crate) enum Response {
    Preview(Box<Plan>),
    Connected(String),
    /// The result is not clear, so the reviewer decides. The text says why.
    Ready(Box<binding::Preview>, String),
    Discovered {
        plan: Box<DiscoveryPlan>,
        observations: Vec<Observation>,
    },
    Forgotten,
}

fn launch_request(workspace: Workspace, selection: &Choice, sources: Sources) -> LifecycleRequest {
    LifecycleRequest {
        workspace,
        sources,
        operation: Operation::Launch,
        adapter: Some(selection.adapter.clone()),
        agent: Some(selection.agent.clone()),
        model: selection.model.clone(),
    }
}

fn discovery_request(
    workspace: Workspace,
    choice: &DiscoveryChoice,
    sources: Sources,
) -> LifecycleRequest {
    LifecycleRequest {
        workspace,
        sources,
        operation: Operation::Discover,
        adapter: Some(choice.adapter.clone()),
        agent: None,
        model: None,
    }
}

enum Prepared {
    Plan(Box<Plan>),
    /// An earlier start returned an agent that was never connected.
    Started(Box<binding::Preview>),
}

fn started_before(ready: Box<binding::Preview>) -> Response {
    Response::Ready(
        ready,
        "This agent was started before and is not connected yet.".into(),
    )
}

fn prepare(
    workspace: Workspace,
    base: Baseline,
    selection: Choice,
    sources: Sources,
    cancel: &CancellationToken,
) -> Result<Prepared> {
    let previous = binding::saved_agent(&workspace)?;
    if let Some(attempt) = Store::existing(&workspace)?
        .map(|store| store.pending_launch())
        .transpose()?
        .flatten()
    {
        ensure!(
            previous.as_ref().map(|binding| binding.id) == attempt.previous,
            "The agent changed. Look at it before starting another."
        );
        let observation = attempt.target.context("It is not known whether the agent started. Look at its terminal, then connect it or run :forget_launch confirm")?;
        return Ok(Prepared::Started(Box::new(binding::Preview {
            workspace,
            base,
            observation,
            previous,
        })));
    }
    let preview = launch_request(workspace.clone(), &selection, sources).preview(cancel)?;
    Ok(Prepared::Plan(Box::new(Plan {
        workspace,
        base,
        selection,
        preview,
        previous,
    })))
}

/// Run the launcher and connect the session it returns. When the connection
/// changed meanwhile, the reviewer decides.
async fn start(plan: Plan, sources: Sources, cancel: CancellationToken) -> Result<Response> {
    let request = launch_request(plan.workspace.clone(), &plan.selection, sources);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let token = format!("{}-{nanos}", plan.preview.approval);
    let expected = plan.previous.as_ref().map(|binding| binding.id);
    tokio::task::spawn_blocking({
        let (workspace, token) = (plan.workspace.clone(), token.clone());
        move || Store::open(&workspace)?.begin_launch(&token, expected)
    })
    .await??;
    let mut receipt = request.execute(&plan.preview.approval, &cancel).await?;
    let observation = receipt
        .observations
        .pop()
        .context("launch returned no concrete agent instance")?;
    ensure!(
        plan.previous
            .as_ref()
            .is_none_or(|binding| !binding.observation.same_instance(&observation)),
        "the launch returned the already bound instance"
    );
    tokio::task::spawn_blocking(move || {
        // Another connection ends the record of this start. The agent runs
        // anyway, so the reviewer decides about it.
        let recorded = Store::open(&plan.workspace)?.observe_launch(&token, &observation);
        let mut ready = Box::new(binding::Preview {
            workspace: plan.workspace,
            base: plan.base,
            observation,
            previous: plan.previous,
        });
        match recorded.and_then(|()| binding::Request::Connect(ready.clone()).run()) {
            Ok(binding::Response::Saved(notice)) => Ok(Response::Connected(notice)),
            Ok(binding::Response::Preview(_)) => unreachable!("connecting has no preview"),
            Err(error) => {
                let now = binding::saved_agent(&ready.workspace)?;
                let reason = if now == ready.previous {
                    format!("The agent runs and is not connected: {error:#}.")
                } else {
                    "The connection changed while this agent started.".into()
                };
                ready.previous = now;
                Ok(Response::Ready(ready, reason))
            }
        }
    })
    .await?
}

impl Request {
    pub(crate) async fn run(self, sources: Sources, cancel: CancellationToken) -> Result<Response> {
        match self {
            Self::Discover {
                current,
                base,
                selection,
            } => {
                tokio::task::spawn_blocking(move || {
                    let root = selection.worktree.as_ref().unwrap_or(&current.root);
                    let (workspace, base) = if root == &current.root {
                        (current, base)
                    } else {
                        let backend = current.backend();
                        ensure!(
                            current.is_git()
                                && backend
                                    .workspaces(&current)?
                                    .iter()
                                    .any(|entry| entry.available && &entry.root == root),
                            "Select an available worktree from this repository"
                        );
                        let workspace = backend
                            .discover(root)?
                            .context("Selected worktree is unavailable")?;
                        let base = backend.resolve_base(&workspace, "HEAD")?;
                        (workspace, base)
                    };
                    let previous = binding::saved_agent(&workspace)?;
                    let request = discovery_request(workspace.clone(), &selection, sources);
                    let preview = request.preview(&cancel)?;
                    let approval = preview.approval;
                    let receipt = tokio::runtime::Handle::current()
                        .block_on(request.execute(&approval, &cancel))?;
                    let plan = Box::new(DiscoveryPlan {
                        workspace,
                        base,
                        selection,
                        previous,
                    });
                    Ok(Response::Discovered {
                        plan,
                        observations: receipt.observations,
                    })
                })
                .await?
            }
            Self::Preview {
                workspace,
                base,
                selection,
            } => {
                tokio::task::spawn_blocking(move || {
                    Ok(
                        match prepare(workspace, base, *selection, sources, &cancel)? {
                            Prepared::Plan(plan) => Response::Preview(plan),
                            Prepared::Started(ready) => started_before(ready),
                        },
                    )
                })
                .await?
            }
            Self::Start {
                workspace,
                base,
                selection,
            } => {
                let prepared = tokio::task::spawn_blocking({
                    let (sources, cancel) = (sources.clone(), cancel.clone());
                    move || prepare(workspace, base, *selection, sources, &cancel)
                })
                .await??;
                match prepared {
                    Prepared::Plan(plan) => start(*plan, sources, cancel).await,
                    Prepared::Started(ready) => Ok(started_before(ready)),
                }
            }
            Self::Forget { workspace, token } => {
                tokio::task::spawn_blocking(move || Store::open(&workspace)?.forget_launch(&token))
                    .await??;
                Ok(Response::Forgotten)
            }
        }
    }
}

impl App {
    fn launch_choices(&self) -> Vec<Choice> {
        let defaults = &self.settings.agent_defaults;
        let mut choices = Vec::new();
        for (adapter_id, entry) in &self.settings.adapters {
            if !entry
                .value
                .lifecycle
                .as_ref()
                .is_some_and(|lifecycle| lifecycle.launch.is_some())
            {
                continue;
            }
            for (agent_id, agent) in &entry.value.agents {
                if agent.models.is_empty() {
                    choices.push((
                        false,
                        Choice {
                            adapter: adapter_id.clone(),
                            agent: agent_id.clone(),
                            model: None,
                        },
                    ));
                    continue;
                }
                let preferred = if defaults.adapter.as_ref() == Some(adapter_id)
                    && defaults.agent.as_ref() == Some(agent_id)
                {
                    defaults.model.as_ref().or(agent.default_model.as_ref())
                } else {
                    agent.default_model.as_ref()
                };
                for model in &agent.models {
                    choices.push((
                        preferred == Some(model),
                        Choice {
                            adapter: adapter_id.clone(),
                            agent: agent_id.clone(),
                            model: Some(model.clone()),
                        },
                    ));
                }
            }
        }
        choices.sort_by_key(|(preferred, choice)| {
            (
                defaults.adapter.as_ref() != Some(&choice.adapter),
                defaults.agent.as_ref() != Some(&choice.agent),
                !preferred,
            )
        });
        choices.into_iter().map(|(_, choice)| choice).collect()
    }

    pub(super) fn launch_available(&self, command: Command) -> Option<bool> {
        let pending = self.launch_ticket.is_some();
        match &self.modal {
            Some(Modal::Launch(Dialog::DiscoverSelect { worktree, .. })) => Some(
                !pending
                    && (matches!(
                        command,
                        Command::Close
                            | Command::ReviewUp
                            | Command::ReviewDown
                            | Command::Choose
                            | Command::ChooseAgent
                    ) || (command == Command::Worktrees
                        && worktree.is_none()
                        && self
                            .repository
                            .as_ref()
                            .is_some_and(|view| view.comparison.workspace.is_git()))),
            ),
            Some(Modal::Launch(Dialog::DiscoverResults { observations, .. })) => Some(
                !pending
                    && (matches!(
                        command,
                        Command::ReviewUp | Command::ReviewDown | Command::Close
                    ) || (!observations.is_empty()
                        && matches!(command, Command::Choose | Command::ChooseAgent))),
            ),
            Some(Modal::Launch(Dialog::DiscoverRunning(_))) => Some(command == Command::Close),
            Some(Modal::Launch(Dialog::Start(form))) => Some(match command {
                Command::Close => true,
                Command::Choose | Command::ChooseAgent => !pending && form.choice().is_some(),
                _ => false,
            }),
            Some(Modal::Launch(
                Dialog::Preview { .. } | Dialog::Preparing(_) | Dialog::Starting(_),
            )) => Some(command == Command::Close),
            _ => match command {
                Command::NewAgent => Some(
                    !pending
                        && self.repository.is_some()
                        && matches!(
                            self.modal,
                            None | Some(
                                Modal::Prompt(_)
                                    | Modal::AgentStatus { .. }
                                    | Modal::Conversation(super::conversations::Dialog::Thread {
                                        draft: None,
                                        ..
                                    })
                            )
                        ),
                ),
                Command::ForgetLaunch => Some(
                    !pending
                        && self
                            .repository
                            .as_ref()
                            .is_some_and(|view| view.pending_launch.is_some())
                        && matches!(self.modal, None | Some(Modal::Prompt(_))),
                ),
                Command::ChooseAgent => Some(false),
                _ => None,
            },
        }
    }

    pub(super) fn launch_action(&mut self, action: &Invocation) -> Option<Update> {
        if matches!(
            self.modal,
            Some(Modal::Launch(
                Dialog::DiscoverSelect { .. } | Dialog::DiscoverResults { .. }
            ))
        ) {
            return self.discovery_action(action);
        }
        let view = self.repository.as_ref()?;
        let command = action.command;
        let request = match command {
            Command::ForgetLaunch => {
                if !matches!(&action.argument, Argument::Text(text) if text == "confirm") {
                    self.launch_notice = Some("Inspect the agent terminal, then use :forget_launch confirm to permit a new launch".into());
                    return Some(Update::Redraw);
                }
                Request::Forget {
                    workspace: view.comparison.workspace.clone(),
                    token: view.pending_launch.as_ref()?.token.clone(),
                }
            }
            Command::NewAgent => {
                self.open_launch(None);
                return Some(Update::Redraw);
            }
            Command::ChooseAgent => {
                let Argument::Number(row) = action.argument else {
                    return None;
                };
                let Some(Modal::Launch(Dialog::Start(form))) = &mut self.modal else {
                    return None;
                };
                form.field = match row {
                    1 => StartField::Agent,
                    2 => StartField::Model,
                    3 => StartField::Place,
                    4 => StartField::Task,
                    _ => return None,
                };
                return Some(match form.field {
                    StartField::Task => Update::Redraw,
                    StartField::Place => self.start_elsewhere(),
                    _ => {
                        form.change(false);
                        Update::Redraw
                    }
                });
            }
            Command::Choose => return self.start_agent(),
            _ => return None,
        };
        self.launch_notice = None;
        Some(Update::Launch(Box::new(request)))
    }

    pub(super) fn open_discovery(&mut self, worktree: Option<PathBuf>) {
        self.save_agent_dialog_origin();
        let mut adapters: Vec<_> = self
            .settings
            .adapters
            .iter()
            .filter(|(_, entry)| {
                entry
                    .value
                    .lifecycle
                    .as_ref()
                    .is_some_and(|lifecycle| lifecycle.discover.is_some())
            })
            .map(|(id, _)| id.clone())
            .collect();
        adapters.sort_by_key(|id| self.settings.agent_defaults.adapter.as_ref() != Some(id));
        self.modal = Some(Modal::Launch(Dialog::DiscoverSelect {
            worktree,
            adapters,
            selected: 0,
        }));
        self.launch_notice = None;
    }

    fn discovery_action(&mut self, action: &Invocation) -> Option<Update> {
        let view = self.repository.as_ref()?;
        let command = action.command;
        let index = |selected: usize| match action.argument {
            Argument::Number(index) => index.checked_sub(1),
            _ => Some(selected),
        };
        let delta = if command == Command::ReviewDown {
            1
        } else {
            -1
        };
        let request = match &mut self.modal {
            Some(Modal::Launch(Dialog::DiscoverSelect {
                worktree,
                adapters,
                selected,
            })) => match command {
                Command::ReviewUp | Command::ReviewDown => {
                    *selected = selected.saturating_add_signed(delta).min(adapters.len());
                    return Some(Update::Redraw);
                }
                Command::Choose | Command::ChooseAgent => {
                    let index = index(*selected)?;
                    if index == adapters.len() {
                        self.modal = Some(Modal::AgentTarget {
                            selected: worktree.clone(),
                            path: String::new(),
                        });
                        return Some(Update::Redraw);
                    }
                    let selection = DiscoveryChoice {
                        worktree: worktree.clone(),
                        adapter: adapters.get(index)?.clone(),
                    };
                    let current = view.comparison.workspace.clone();
                    let base = view.comparison.base.clone();
                    self.modal = Some(Modal::Launch(Dialog::DiscoverRunning(selection.clone())));
                    Request::Discover {
                        current,
                        base,
                        selection,
                    }
                }
                _ => return None,
            },
            Some(Modal::Launch(Dialog::DiscoverResults {
                plan,
                observations,
                selected,
            })) => match command {
                Command::ReviewUp | Command::ReviewDown => {
                    *selected = selected
                        .saturating_add_signed(delta)
                        .min(observations.len().saturating_sub(1));
                    return Some(Update::Redraw);
                }
                Command::Choose | Command::ChooseAgent => {
                    let observation = observations.get(index(*selected)?)?.clone();
                    // Choosing the session is the approval.
                    let request = binding::Request::Connect(Box::new(binding::Preview {
                        workspace: plan.workspace.clone(),
                        base: plan.base.clone(),
                        observation,
                        previous: plan.previous.clone(),
                    }));
                    self.binding_notice = None;
                    self.modal = Some(Modal::AgentPending);
                    return Some(Update::Agent(Box::new(request)));
                }
                _ => return None,
            },
            _ => return None,
        };
        self.launch_notice = None;
        Some(Update::Launch(Box::new(request)))
    }

    pub(super) fn open_launch(&mut self, choice: Option<&Choice>) {
        self.save_agent_dialog_origin();
        if let Some(view) = &self.repository
            && let Some(attempt) = &view.pending_launch
            && let Some(observation) = &attempt.target
            && view.binding.as_ref().map(|binding| binding.id) == attempt.previous
        {
            self.modal = Some(Modal::AgentPreview(Box::new(binding::Preview {
                workspace: view.comparison.workspace.clone(),
                base: view.git_base.clone(),
                observation: observation.clone(),
                previous: view.binding.clone(),
            })));
            self.launch_notice =
                Some("This agent was started before and is not connected yet.".into());
            return;
        }
        let choices = self.launch_choices();
        let selected = choice
            .and_then(|choice| choices.iter().position(|candidate| candidate == choice))
            .unwrap_or(0);
        let (with_task, other_place) = self.repository.as_ref().map_or((false, false), |view| {
            let workspace = &view.comparison.workspace;
            (
                self.pending_task
                    .as_ref()
                    .is_none_or(|task| task.root != workspace.root),
                workspace.is_git(),
            )
        });
        self.modal = Some(Modal::Launch(Dialog::Start(Box::new(StartForm {
            choices,
            selected,
            field: if with_task {
                StartField::Task
            } else {
                StartField::Agent
            },
            task: String::new(),
            editor: Default::default(),
            with_task,
            other_place: other_place && with_task,
        }))));
        self.launch_notice = self.repository.as_ref().and_then(|view| view.pending_launch.as_ref()).map(|_| "It is not known whether the agent started. Look at its terminal, then connect it or run :forget_launch confirm".into());
    }

    pub(super) fn cancel_launch(&mut self) -> bool {
        let previous = match self.modal.take() {
            Some(Modal::Launch(Dialog::DiscoverResults { plan, .. })) => {
                self.open_discovery(plan.selection.worktree);
                return true;
            }
            Some(Modal::Launch(Dialog::Preview { form, .. } | Dialog::Preparing(form))) => {
                self.modal = Some(Modal::Launch(Dialog::Start(form)));
                return true;
            }
            Some(Modal::Launch(Dialog::Starting(form))) => {
                self.launch_notice = Some(format!(
                    "Starting {}…",
                    form.choice().map_or("an agent", |choice| &choice.agent)
                ));
                // The answer arrives in the message line.
                return true;
            }
            previous => previous,
        };
        self.modal = previous;
        false
    }

    pub(crate) fn agent_rows(&self) -> Vec<AgentRow> {
        let connected = self.current_agent().is_some();
        [
            (AgentRow::Open, connected),
            (AgentRow::Start, true),
            (AgentRow::Use, true),
            (AgentRow::Disconnect, connected),
        ]
        .into_iter()
        .filter_map(|(row, shown)| shown.then_some(row))
        .collect()
    }

    pub(super) fn run_agent_row(&mut self, row: AgentRow) -> Update {
        self.invoke(Invocation::plain(match row {
            AgentRow::Open => Command::OpenAgentTerminal,
            AgentRow::Start => Command::NewAgent,
            AgentRow::Use => Command::AgentConnect,
            AgentRow::Disconnect => Command::AgentDisconnect,
        }))
    }

    /// Keys of the agent window and of the start form.
    pub(super) fn launch_text(&mut self, key: KeyEvent) -> Option<Update> {
        let plain = key.modifiers.is_empty();
        if matches!(self.modal, Some(Modal::AgentStatus { .. })) {
            if self.chord.is_some() || !plain {
                return None;
            }
            let row = match key.code {
                KeyCode::Char('o') => AgentRow::Open,
                KeyCode::Char('n') => AgentRow::Start,
                KeyCode::Char('u') => AgentRow::Use,
                KeyCode::Char('d') => AgentRow::Disconnect,
                _ => return None,
            };
            return self
                .agent_rows()
                .contains(&row)
                .then(|| self.run_agent_row(row));
        }
        let Some(Modal::Launch(Dialog::Start(form))) = &mut self.modal else {
            return None;
        };
        if form.choices.is_empty() {
            if plain && key.code == KeyCode::Char('u') {
                self.modal = None;
                return Some(self.invoke(Invocation::plain(Command::AgentConnect)));
            }
            return None;
        }
        let choosing = matches!(form.field, StartField::Agent | StartField::Model);
        match key.code {
            KeyCode::Char('s') if key.modifiers == KeyModifiers::CONTROL => {
                form.field = StartField::Agent;
                return self.start_agent();
            }
            KeyCode::Char('x') if key.modifiers == KeyModifiers::ALT => {
                return self.exact_command();
            }
            KeyCode::Tab | KeyCode::BackTab => {
                form.next_field(key.code == KeyCode::BackTab);
                return Some(Update::Redraw);
            }
            _ if form.field == StartField::Task => {
                return form
                    .editor
                    .edit(&mut form.task, key)
                    .then_some(Update::Redraw);
            }
            KeyCode::Down | KeyCode::Up if plain => {
                form.next_field(key.code == KeyCode::Up);
            }
            KeyCode::Left | KeyCode::Right | KeyCode::Char(' ') if plain && choosing => {
                form.change(key.code == KeyCode::Left);
            }
            KeyCode::Enter | KeyCode::Esc => return None,
            // Letters belong to the task.
            KeyCode::Char(_)
                if form.with_task && key.modifiers.difference(KeyModifiers::SHIFT).is_empty() =>
            {
                form.field = StartField::Task;
                form.editor.edit(&mut form.task, key);
            }
            _ => return None,
        }
        Some(Update::Redraw)
    }

    fn start_elsewhere(&mut self) -> Update {
        self.modal = None;
        self.invoke(Invocation::plain(Command::NewTaskWorktree))
    }

    fn exact_command(&mut self) -> Option<Update> {
        if self.launch_ticket.is_some() {
            return Some(Update::Unchanged);
        }
        let view = self.repository.as_ref()?;
        let Some(Modal::Launch(Dialog::Start(form))) = &self.modal else {
            return None;
        };
        let request = Request::Preview {
            workspace: view.comparison.workspace.clone(),
            base: view.git_base.clone(),
            selection: Box::new(form.choice()?.clone()),
        };
        self.launch_notice = None;
        let form = form.clone();
        self.modal = Some(Modal::Launch(Dialog::Preparing(form)));
        Some(Update::Launch(Box::new(request)))
    }

    /// Enter in the form. Start approves the command and the connection.
    fn start_agent(&mut self) -> Option<Update> {
        let Some(Modal::Launch(Dialog::Start(form))) = &self.modal else {
            return None;
        };
        match form.field {
            StartField::Command => return self.exact_command(),
            StartField::Place if form.other_place => return Some(self.start_elsewhere()),
            _ => {}
        }
        if form.with_task && !form.task.trim().is_empty() {
            // The text stays in the store until the agent is connected.
            if let Err(error) = self.retain_current_draft() {
                self.launch_notice = Some(format!("The task cannot be kept: {error:#}"));
                return Some(Update::Redraw);
            }
        }
        let view = self.repository.as_ref()?;
        let Some(Modal::Launch(Dialog::Start(form))) = &self.modal else {
            return None;
        };
        let request = Request::Start {
            workspace: view.comparison.workspace.clone(),
            base: view.git_base.clone(),
            selection: Box::new(form.choice()?.clone()),
        };
        let form = form.clone();
        self.composer_notice = None;
        self.launch_notice = None;
        if form.with_task && !form.task.trim().is_empty() {
            let root = view.comparison.workspace.root.clone();
            self.start_draft.clone_from(&form.editor.retained);
            self.task_after_start(root, form.task.clone());
        }
        self.modal = Some(Modal::Launch(Dialog::Starting(form)));
        Some(Update::Launch(Box::new(request)))
    }

    pub(crate) fn launch_error(&mut self, error: io::Error) {
        // The text of the form is still there, so the task does not wait alone.
        if self.start_draft.take().is_some() {
            self.pending_task = None;
        }
        match self.modal.take() {
            Some(Modal::Launch(Dialog::DiscoverRunning(choice))) => {
                self.open_discovery(choice.worktree);
            }
            Some(Modal::Launch(Dialog::Preparing(form) | Dialog::Starting(form))) => {
                self.modal = Some(Modal::Launch(Dialog::Start(form)));
            }
            other => self.modal = other,
        }
        self.launch_notice = Some(error.to_string());
    }

    fn agent_started(&mut self, notice: String) {
        if let Some(draft) = self.start_draft.take()
            && let Some(view) = &self.repository
        {
            let _ = draft.remove(&view.comparison.workspace);
        }
        if matches!(self.modal, Some(Modal::Launch(Dialog::Starting(_)))) {
            self.modal = None;
            if self.return_to_conversation() {
                self.chat.notice = Some(notice.clone());
            }
        }
        self.launch_notice = Some(notice);
    }

    pub(crate) fn finish_launch(&mut self, ticket: Ticket, outcome: io::Result<Response>) {
        self.launch_ticket = None;
        if ticket.workspace.session != self.repository_version.session {
            return;
        }
        match outcome {
            Ok(Response::Connected(notice)) => self.agent_started(notice),
            Ok(Response::Forgotten) => {
                self.launch_notice = Some("Previous launch recovery cleared".into());
            }
            // The answer to a question that nobody asks any more.
            Ok(Response::Discovered { .. }) if !matches!(self.modal, Some(Modal::Launch(_))) => {}
            Ok(_) if !matches!(self.modal, None | Some(Modal::Launch(_))) => {
                self.launch_notice = Some(
                    "The agent was started and is not connected yet. :new_agent goes on.".into(),
                );
            }
            Ok(Response::Ready(ready, reason)) => {
                self.modal = Some(Modal::AgentPreview(ready));
                self.launch_notice = Some(reason);
            }
            Ok(Response::Discovered { plan, observations }) => {
                if matches!(self.modal, Some(Modal::Launch(Dialog::DiscoverRunning(_)))) {
                    self.modal = Some(Modal::Launch(Dialog::DiscoverResults {
                        plan,
                        observations,
                        selected: 0,
                    }));
                }
            }
            Ok(Response::Preview(plan)) => {
                if let Some(Modal::Launch(Dialog::Preparing(form))) = self.modal.take() {
                    self.modal = Some(Modal::Launch(Dialog::Preview { form, plan }));
                }
            }
            Err(error) => self.launch_error(error),
        }
    }
}
