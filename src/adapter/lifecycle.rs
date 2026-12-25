// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{API_VERSION, Effect, OperationPreview, Outcome, Profile, Target, validate_targets};
use crate::{
    agent::Observation,
    config::{AgentDefaults, AgentDefinition, Purpose, Settings, Sources, load::prepare_adapter},
    vcs::Workspace,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    Discover,
    Launch,
}

#[derive(Clone)]
pub struct Request {
    pub workspace: Workspace,
    pub sources: Sources,
    pub operation: Operation,
    pub adapter: Option<String>,
    pub agent: Option<String>,
    pub model: Option<String>,
}

#[derive(Serialize)]
pub struct Catalogue {
    pub version: i32,
    pub defaults: AgentDefaults,
    pub adapters: Vec<Capabilities>,
}

#[derive(Serialize)]
pub struct Capabilities {
    pub id: String,
    pub agents: BTreeMap<String, AgentDefinition>,
    pub discover: bool,
    pub launch: bool,
    pub focus: bool,
    pub chat_wake: bool,
    pub review_wake: bool,
    pub review_delivery: bool,
}

impl Catalogue {
    pub fn from_settings(settings: &Settings) -> Self {
        let adapters = settings
            .adapters
            .iter()
            .map(|(id, entry)| {
                let adapter = &entry.value;
                let lifecycle = adapter.lifecycle.as_ref();
                Capabilities {
                    id: id.clone(),
                    agents: adapter.agents.clone(),
                    discover: lifecycle.is_some_and(|entry| entry.discover.is_some()),
                    launch: lifecycle.is_some_and(|entry| entry.launch.is_some()),
                    focus: lifecycle.is_some_and(|entry| entry.focus_profile.is_some()),
                    chat_wake: lifecycle.is_some_and(|entry| entry.chat_wake_profile.is_some()),
                    review_wake: lifecycle.is_some_and(|entry| entry.review_wake_profile.is_some()),
                    review_delivery: adapter.review_delivery,
                }
            })
            .collect();
        Self {
            version: API_VERSION,
            defaults: settings.agent_defaults.clone(),
            adapters,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Preview {
    pub version: i32,
    pub adapter: String,
    pub worktree: std::path::PathBuf,
    pub operation: Operation,
    pub agent: Option<String>,
    pub model: Option<String>,
    pub profile: OperationPreview,
    pub approval: String,
}

struct Plan {
    preview: Preview,
    effect: Effect,
    providers: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    profile: String,
    #[serde(default)]
    args: BTreeMap<String, Value>,
    #[serde(default = "super::timeout")]
    timeout_ms: u32,
}

#[derive(Serialize)]
pub struct Receipt {
    pub version: i32,
    pub operation: Operation,
    pub observations: Vec<Observation>,
}

impl Request {
    pub fn preview(&self, cancel: &CancellationToken) -> Result<Preview> {
        Ok(self.prepare(cancel)?.preview)
    }

    pub async fn execute(&self, approval: &str, cancel: &CancellationToken) -> Result<Receipt> {
        let request = self.clone();
        let token = cancel.clone();
        let plan = tokio::task::spawn_blocking(move || request.prepare(&token)).await??;
        ensure!(
            plan.preview.approval == approval,
            "lifecycle plan changed; preview the requested operation again"
        );
        let Outcome::ProcessExited { stdout, .. } = plan.effect.run(String::new(), cancel).await?
        else {
            unreachable!("lifecycle effects run command profiles");
        };
        let observations = match self.operation {
            Operation::Discover => serde_json::from_str::<Vec<Observation>>(&stdout)
                .context("discovery profile must return a JSON array of concrete observations")?,
            Operation::Launch => vec![
                serde_json::from_str::<Observation>(&stdout)
                    .context("launch profile must return one concrete observation")?,
            ],
        };
        validate_targets(
            &observations
                .iter()
                .map(|observed| observed.target.clone())
                .collect::<Vec<_>>(),
        )?;
        let observations = observations
            .into_iter()
            .map(|observed| {
                ensure!(
                    observed.adapter == plan.preview.adapter,
                    "observation belongs to another adapter"
                );
                ensure!(
                    plan.providers.contains(&observed.provider),
                    "observation belongs to an undeclared provider"
                );
                observed.in_workspace(&self.workspace)
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Receipt {
            version: API_VERSION,
            operation: self.operation,
            observations,
        })
    }

    fn prepare(&self, cancel: &CancellationToken) -> Result<Plan> {
        ensure!(
            self.workspace
                .backend()
                .discover(&self.workspace.root)?
                .as_ref()
                == Some(&self.workspace),
            "launch or discovery worktree identity changed"
        );
        ensure!(
            self.operation == Operation::Launch || self.model.is_none(),
            "model selection applies to launch"
        );
        let settings =
            self.sources
                .load_for(&self.workspace.root, !self.workspace.is_git(), cancel)?;
        let defaults = &settings.agent_defaults;
        let id = self
            .adapter
            .as_ref()
            .or(defaults.adapter.as_ref())
            .context("choose an adapter from remeow adapter list")?;
        let adapter = settings
            .adapters
            .get(id)
            .with_context(|| format!("unknown adapter {id:?}"))?;
        let lifecycle = adapter
            .value
            .lifecycle
            .as_ref()
            .context("adapter supports delivery only; supply an explicit target")?;
        adapter.origin.verify()?;
        let source = adapter
            .origin
            .source
            .as_ref()
            .context("adapter requires a config source")?;
        let (entry, purpose) = match self.operation {
            Operation::Discover => (
                lifecycle
                    .discover
                    .as_ref()
                    .context("this adapter requires an explicit target observation")?,
                Purpose::Discover,
            ),
            Operation::Launch => (
                lifecycle
                    .launch
                    .as_ref()
                    .context("this adapter cannot launch agents")?,
                Purpose::Launch,
            ),
        };
        let use_defaults = defaults.adapter.as_ref() == Some(id);
        let mut agent_id = self.agent.clone();
        let mut selected_model = None;
        let mut providers: Vec<_> = adapter
            .value
            .agents
            .values()
            .map(|agent| agent.provider.clone())
            .collect();
        if self.operation == Operation::Launch || agent_id.is_some() {
            if use_defaults && agent_id.is_none() {
                agent_id.clone_from(&defaults.agent);
            }
            if agent_id.is_none() && adapter.value.agents.len() == 1 {
                agent_id = adapter.value.agents.keys().next().cloned();
            }
            let agent_id = agent_id.as_ref().context("select an agent with --agent")?;
            let agent = adapter
                .value
                .agents
                .get(agent_id)
                .with_context(|| format!("unknown agent {agent_id:?} for {id:?}"))?;
            providers = vec![agent.provider.clone()];
            if self.operation == Operation::Launch {
                selected_model = self
                    .model
                    .clone()
                    .or_else(|| {
                        if use_defaults && defaults.agent.as_ref() == Some(agent_id) {
                            defaults.model.clone()
                        } else {
                            None
                        }
                    })
                    .or_else(|| agent.default_model.clone());
                if let Some(model) = &selected_model {
                    ensure!(
                        !agent.models.is_empty(),
                        "this agent does not offer model selection"
                    );
                    ensure!(
                        agent.models.contains(model),
                        "unknown model {model:?} for {agent_id:?}"
                    );
                }
            }
        }
        let workspace_path = self
            .workspace
            .root
            .to_str()
            .context("lifecycle needs a UTF-8 worktree path")?;
        let payload = json!({
            "version": API_VERSION, "operation": self.operation, "adapter": id,
            "agent": agent_id, "model": selected_model,
        });
        let context = json!({ "worktree": workspace_path });
        let (recipe, modules) = prepare_adapter(
            source,
            &adapter.value.module,
            entry,
            &payload,
            &context,
            cancel,
        )?;
        let recipe: Recipe = serde_json::from_value(recipe).context("invalid lifecycle recipe")?;
        ensure!(
            lifecycle.profiles.contains(&recipe.profile),
            "profile is outside the lifecycle allowlist"
        );
        let profile_config = settings
            .command_profiles
            .get(&recipe.profile)
            .context("missing lifecycle profile")?;
        ensure!(
            profile_config.value.purpose == purpose,
            "profile does not authorize this lifecycle operation"
        );
        let target = Target {
            id: "worktree".into(),
            kind: "workspace".into(),
            fields: BTreeMap::from([("path".into(), workspace_path.into())]),
        };
        let profile = Profile::resolve(
            &recipe.profile,
            profile_config,
            &target,
            recipe.args,
            recipe.timeout_ms,
            &self.workspace.root,
            cancel,
        )?;
        let mut preview = Preview {
            version: API_VERSION,
            adapter: id.clone(),
            worktree: self.workspace.root.clone(),
            operation: self.operation,
            agent: agent_id,
            model: selected_model,
            profile: profile.preview(),
            approval: String::new(),
        };
        let modules = modules.into_iter().collect::<Vec<_>>();
        let approval = json!({
            "preview": preview, "request": payload, "modules": modules, "function": entry,
            "recipients": providers, "identity": profile.identity(),
            "worktree_identity": self.workspace.id.identity.as_os_str(),
        });
        preview.approval = blake3::hash(&serde_json::to_vec(&approval)?)
            .to_hex()
            .to_string();
        Ok(Plan {
            preview,
            effect: Effect::Run(profile),
            providers,
        })
    }
}
