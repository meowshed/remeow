// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{io, path::PathBuf};

use anyhow::{Context, Result, ensure};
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

#[derive(Debug, Eq, PartialEq)]
pub enum Dialog {
    Select {
        choices: Vec<Choice>,
        selected: usize,
    },
    Preparing(Choice),
    Preview(Box<Plan>),
    Starting(Choice),
    DiscoverSelect {
        worktree: Option<PathBuf>,
        adapters: Vec<String>,
        selected: usize,
    },
    DiscoverPreparing(DiscoveryChoice),
    DiscoverPreview(Box<DiscoveryPlan>),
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
    pub preview: Preview,
    previous: Option<AgentBinding>,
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
    Start(Box<Plan>),
    Discover {
        current: Workspace,
        base: Baseline,
        selection: DiscoveryChoice,
    },
    DiscoverStart(Box<DiscoveryPlan>),
    Forget {
        workspace: Workspace,
        token: String,
    },
}

pub(crate) enum Response {
    Preview(Box<Plan>),
    Ready(Box<binding::Preview>),
    DiscoverPreview(Box<DiscoveryPlan>),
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

impl Request {
    pub(crate) async fn run(self, sources: Sources, cancel: CancellationToken) -> Result<Response> {
        match self {
            Self::Discover { current, base, selection } => tokio::task::spawn_blocking(move || {
                let root = selection.worktree.as_ref().unwrap_or(&current.root);
                let (workspace, base) = if root == &current.root {
                    (current, base)
                } else {
                    let backend = current.backend();
                    ensure!(current.is_git() && backend.workspaces(&current)?.iter().any(|entry| entry.available && &entry.root == root), "Select an available worktree from this repository");
                    let workspace = backend.discover(root)?.context("Selected worktree is unavailable")?;
                    let base = backend.resolve_base(&workspace, "HEAD")?;
                    (workspace, base)
                };
                let previous = binding::saved_agent(&workspace)?;
                let preview = discovery_request(workspace.clone(), &selection, sources).preview(&cancel)?;
                Ok(Response::DiscoverPreview(Box::new(DiscoveryPlan { workspace, base, selection, preview, previous })))
            }).await?,
            Self::DiscoverStart(plan) => {
                let request = discovery_request(plan.workspace.clone(), &plan.selection, sources);
                let receipt = request.execute(&plan.preview.approval, &cancel).await?;
                Ok(Response::Discovered { plan, observations: receipt.observations })
            }
            Self::Preview {
                workspace,
                base,
                selection,
            } => {
                tokio::task::spawn_blocking(move || {
                    let previous = binding::saved_agent(&workspace)?;
                    if let Some(attempt) = Store::existing(&workspace)?.map(|store| store.pending_launch()).transpose()?.flatten() {
                        ensure!(previous.as_ref().map(|binding| binding.id) == attempt.previous, "Binding changed; inspect existing agent before a new launch");
                        let observation = attempt.target.context("Launch outcome unknown. Inspect or bind the existing agent, or :forget_launch confirm after checking the terminal")?;
                        return Ok(Response::Ready(Box::new(binding::Preview { workspace, base, observation, previous })));
                    }
                    let preview =
                        launch_request(workspace.clone(), &selection, sources).preview(&cancel)?;
                    Ok(Response::Preview(Box::new(Plan {
                        workspace,
                        base,
                        selection: *selection,
                        preview,
                        previous,
                    })))
                })
                .await?
            }
            Self::Start(plan) => {
                let workspace = plan.workspace.clone();
                let active =
                    tokio::task::spawn_blocking(move || binding::saved_agent(&workspace)).await??;
                ensure!(
                    active == plan.previous,
                    "the current binding changed; preview the launch again"
                );
                let request = launch_request(plan.workspace.clone(), &plan.selection, sources);
                let token = format!("{}-{}", plan.preview.approval, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
                let workspace = plan.workspace.clone();
                let expected = plan.previous.as_ref().map(|binding| binding.id);
                let launch_token = token.clone();
                tokio::task::spawn_blocking(move || Store::open(&workspace)?.begin_launch(&launch_token, expected)).await??;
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
                let workspace = plan.workspace.clone();
                let target = observation.clone();
                tokio::task::spawn_blocking(move || Store::open(&workspace)?.observe_launch(&token, &target)).await??;
                Ok(Response::Ready(Box::new(binding::Preview {
                    workspace: plan.workspace,
                    base: plan.base,
                    observation,
                    previous: plan.previous,
                })))
            }
            Self::Forget { workspace, token } => {
                tokio::task::spawn_blocking(move || Store::open(&workspace)?.forget_launch(&token)).await??;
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
            Some(Modal::Launch(Dialog::DiscoverPreview(_))) => {
                Some(!pending && matches!(command, Command::Choose | Command::Close))
            }
            Some(Modal::Launch(Dialog::DiscoverResults { observations, .. })) => Some(
                !pending
                    && (matches!(
                        command,
                        Command::ReviewUp | Command::ReviewDown | Command::Close
                    ) || (!observations.is_empty()
                        && matches!(command, Command::Choose | Command::ChooseAgent))),
            ),
            Some(Modal::Launch(Dialog::DiscoverPreparing(_) | Dialog::DiscoverRunning(_))) => {
                Some(command == Command::Close)
            }
            Some(Modal::Launch(Dialog::Select { choices, .. })) => Some(
                matches!(
                    command,
                    Command::Close | Command::ReviewUp | Command::ReviewDown
                ) || (!choices.is_empty()
                    && matches!(command, Command::Choose | Command::ChooseAgent)),
            ),
            Some(Modal::Launch(Dialog::Preview(_))) => {
                Some(!pending && matches!(command, Command::Choose | Command::Close))
            }
            Some(Modal::Launch(Dialog::Preparing(_))) => Some(command == Command::Close),
            Some(Modal::Launch(Dialog::Starting(_))) => Some(false),
            _ => match command {
                Command::NewAgent => Some(
                    !pending
                        && self.repository.is_some()
                        && matches!(
                            self.modal,
                            None | Some(
                                Modal::Prompt(_)
                                    | Modal::AgentStatus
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
                Dialog::DiscoverSelect { .. }
                    | Dialog::DiscoverPreview(_)
                    | Dialog::DiscoverResults { .. }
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
            Command::ReviewUp | Command::ReviewDown => {
                let Some(Modal::Launch(Dialog::Select { choices, selected })) = &mut self.modal
                else {
                    return None;
                };
                let delta = if command == Command::ReviewDown {
                    1
                } else {
                    -1
                };
                *selected = selected
                    .saturating_add_signed(delta)
                    .min(choices.len().saturating_sub(1));
                return Some(Update::Redraw);
            }
            Command::Choose | Command::ChooseAgent => match &self.modal {
                Some(Modal::Launch(Dialog::Select { choices, selected })) => {
                    let index = if let Argument::Number(index) = &action.argument {
                        index.checked_sub(1)?
                    } else {
                        *selected
                    };
                    let selection = choices.get(index)?.clone();
                    self.modal = Some(Modal::Launch(Dialog::Preparing(selection.clone())));
                    Request::Preview {
                        workspace: view.comparison.workspace.clone(),
                        base: view.git_base.clone(),
                        selection: Box::new(selection),
                    }
                }
                Some(Modal::Launch(Dialog::Preview(plan))) => {
                    let plan = plan.clone();
                    self.modal = Some(Modal::Launch(Dialog::Starting(plan.selection.clone())));
                    Request::Start(plan)
                }
                _ => return None,
            },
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
                    self.modal = Some(Modal::Launch(Dialog::DiscoverPreparing(selection.clone())));
                    Request::Discover {
                        current,
                        base,
                        selection,
                    }
                }
                _ => return None,
            },
            Some(Modal::Launch(Dialog::DiscoverPreview(plan))) if command == Command::Choose => {
                let plan = plan.clone();
                self.modal = Some(Modal::Launch(Dialog::DiscoverRunning(
                    plan.selection.clone(),
                )));
                Request::DiscoverStart(plan)
            }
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
                    self.modal = Some(Modal::AgentPreview(Box::new(binding::Preview {
                        workspace: plan.workspace.clone(),
                        base: plan.base.clone(),
                        observation,
                        previous: plan.previous.clone(),
                    })));
                    return Some(Update::Redraw);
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
            self.launch_notice = Some("Resume previously launched agent".into());
            return;
        }
        let choices = self.launch_choices();
        let selected = choice
            .and_then(|choice| choices.iter().position(|candidate| candidate == choice))
            .unwrap_or(0);
        self.modal = Some(Modal::Launch(Dialog::Select { choices, selected }));
        self.launch_notice = self.repository.as_ref().and_then(|view| view.pending_launch.as_ref()).map(|_| "Launch outcome unknown. Inspect or bind the existing agent, or :forget_launch confirm after checking the terminal".into());
    }

    pub(super) fn cancel_launch(&mut self) -> bool {
        match &self.modal {
            Some(Modal::Launch(Dialog::Starting(_))) => true,
            Some(Modal::Launch(
                Dialog::DiscoverPreview(plan) | Dialog::DiscoverResults { plan, .. },
            )) => {
                let worktree = plan.selection.worktree.clone();
                self.open_discovery(worktree);
                true
            }
            Some(Modal::Launch(Dialog::Preview(plan))) => {
                let choice = plan.selection.clone();
                self.open_launch(Some(&choice));
                true
            }
            _ => false,
        }
    }

    pub(crate) fn launch_error(&mut self, error: io::Error) {
        if let Some(Modal::Launch(
            Dialog::DiscoverPreparing(choice) | Dialog::DiscoverRunning(choice),
        )) = &self.modal
        {
            let worktree = choice.worktree.clone();
            self.open_discovery(worktree);
            self.launch_notice = Some(error.to_string());
            return;
        }
        let choice = match &self.modal {
            Some(Modal::Launch(Dialog::Preparing(choice) | Dialog::Starting(choice))) => {
                Some(choice.clone())
            }
            _ => None,
        };
        self.open_launch(choice.as_ref());
        self.launch_notice = Some(error.to_string());
    }

    pub(crate) fn finish_launch(&mut self, ticket: Ticket, outcome: io::Result<Response>) {
        self.launch_ticket = None;
        if ticket.workspace.session != self.repository_version.session {
            return;
        }
        if !matches!(self.modal, Some(Modal::Launch(_))) {
            match outcome {
                Ok(Response::Forgotten) => {
                    self.launch_notice = Some("Previous launch recovery cleared".into())
                }
                Err(error) if self.modal.is_none() => self.launch_notice = Some(error.to_string()),
                _ => {}
            }
            return;
        }
        match outcome {
            Ok(Response::DiscoverPreview(plan)) => {
                self.modal = Some(Modal::Launch(Dialog::DiscoverPreview(plan)))
            }
            Ok(Response::Discovered { plan, observations }) => {
                self.modal = Some(Modal::Launch(Dialog::DiscoverResults {
                    plan,
                    observations,
                    selected: 0,
                }))
            }
            Ok(Response::Preview(plan)) => self.modal = Some(Modal::Launch(Dialog::Preview(plan))),
            Ok(Response::Ready(receipt)) => self.modal = Some(Modal::AgentPreview(receipt)),
            Ok(Response::Forgotten) => {
                self.modal = None;
                self.launch_notice = Some("Previous launch recovery cleared".into());
            }
            Err(error) => self.launch_error(error),
        }
    }
}
