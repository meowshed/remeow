// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Prepare a user-scripted delivery and execute it against an explicit approval.

pub(crate) mod artifact;
pub(crate) mod checks;
pub(crate) mod editor;
mod effects;
pub mod lifecycle;
pub(crate) mod profile;
mod reader;
pub mod setup;
pub(crate) mod tracker;
pub(crate) mod vcs;

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::PathBuf,
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::{
    agent::Observation,
    config::{Purpose, Settings, Sources, load::prepare_adapter},
    packet::ReviewPacket,
    store::{AgentBinding, DEFAULT_SESSION, Store},
    vcs::Workspace,
};
use effects::{Effect, PublishFile};
use profile::Profile;

pub const API_VERSION: i32 = 1;
/// Takes the place of a delivery when a wake profile only has to say whether the
/// agent listens.
const CHECK: &str = "check";
const MAX_TARGET_BYTES: usize = 64 * 1024;
const MAX_TARGETS: usize = 64;
const MAX_STEPS: usize = 8;
const MAX_PAYLOAD_BYTES: usize = 192 * 1024;
const MAX_TOTAL_PAYLOAD_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub id: String,
    pub kind: String,
    pub fields: BTreeMap<String, String>,
}

pub struct HostRequest {
    pub workspace: Workspace,
    pub binding: i64,
    pub observation: Option<PathBuf>,
    pub delivery: Option<String>,
}

impl HostRequest {
    pub async fn run(self, settings: Settings, cancel: CancellationToken) -> Result<()> {
        let prepare_cancel = cancel.clone();
        let profile = tokio::task::spawn_blocking(move || {
            let store = Store::open(&self.workspace)?;
            let bound = if let Some(path) = self.observation {
                let observed = Observation::from_file(&path)?;
                store.verify_active_agent(DEFAULT_SESSION, self.binding, &observed)?
            } else {
                let active = store.active_agent(DEFAULT_SESSION)?.context("session has no bound agent")?;
                if self.delivery.is_some() {
                    ensure!(provider_wake(&settings, &active.observation.adapter), "this adapter requires a fresh observation document for wake");
                } else {
                    ensure!(provider_focus(&settings, &active.observation.adapter), "this adapter requires a fresh observation document for focus");
                }
                // The declared provider profile must independently verify the native identity.
                // The binding is its expected identity, not proof of liveness.
                store.verify_active_agent(DEFAULT_SESSION, self.binding, &active.observation)?
            };
            let (purpose, action, name, arguments) = if let Some(delivery) = self.delivery {
                let chat = delivery != CHECK
                    && store.verify_pending_wake(DEFAULT_SESSION, bound.id, &delivery)?;
                (
                    Purpose::Wake,
                    "wake",
                    wake_profile(&settings, &bound.observation.adapter, chat)
                        .context("this adapter has no wake profile for the delivery; the receiver can poll its queue")?,
                    BTreeMap::from([("delivery".into(), json!(delivery))]),
                )
            } else {
                let name = settings.adapters.get(&bound.observation.adapter)
                    .and_then(|entry| entry.value.lifecycle.as_ref()?.focus_profile.clone())
                    .unwrap_or_else(|| format!("{}-focus", bound.observation.adapter));
                (Purpose::Focus, "focus", name, BTreeMap::new())
            };
            let entry = settings
                .command_profiles
                .get(&name)
                .with_context(|| format!("configure command profile {name:?}"))?;
            ensure!(
                entry.value.purpose == purpose,
                "profile does not authorize agent {action}"
            );
            let native = match purpose {
                Purpose::Focus => provider_focus(&settings, &bound.observation.adapter),
                _ => provider_wake(&settings, &bound.observation.adapter),
            };
            let timeout = if native {
                15_000
            } else {
                5_000
            };
            Profile::resolve(
                &name,
                entry,
                &bound.observation.target,
                arguments,
                timeout,
                &self.workspace.root,
                &prepare_cancel,
            )
        })
        .await??;
        Effect::Run(profile).run(String::new(), &cancel).await?;
        Ok(())
    }
}

pub(crate) fn provider_focus(settings: &Settings, adapter: &str) -> bool {
    settings
        .adapters
        .get(adapter)
        .and_then(|entry| entry.value.lifecycle.as_ref())
        .is_some_and(|lifecycle| lifecycle.focus_from_binding && lifecycle.focus_profile.is_some())
}

pub(crate) fn provider_wake(settings: &Settings, adapter: &str) -> bool {
    settings
        .adapters
        .get(adapter)
        .and_then(|entry| entry.value.lifecycle.as_ref())
        .is_some_and(|lifecycle| lifecycle.wake_from_binding)
}

/// Whether publishing to this binding will also request a native notification.
pub(crate) fn notifies(settings: &Settings, observation: &Observation, chat: bool) -> bool {
    wake_profile(settings, &observation.adapter, chat).is_some()
        && (provider_wake(settings, &observation.adapter)
            || observation.target.fields.contains_key("observation_file"))
}

pub(crate) fn wake_profile(settings: &Settings, adapter: &str, chat: bool) -> Option<String> {
    let configured = settings.adapters.get(adapter).and_then(|entry| {
        let lifecycle = entry.value.lifecycle.as_ref()?;
        if chat {
            lifecycle.chat_wake_profile.clone()
        } else {
            lifecycle.review_wake_profile.clone()
        }
    });
    configured.or_else(|| {
        let legacy = format!("{adapter}-wake");
        (chat && settings.command_profiles.contains_key(&legacy)).then_some(legacy)
    })
}

fn observation_file(workspace: &Workspace, binding: &AgentBinding) -> Option<PathBuf> {
    let path = binding.observation.target.fields.get("observation_file")?;
    Some(workspace.root.join(path))
}

/// Ask the helper of the agent whether a review would reach the session. It gets
/// the word `check` in place of a delivery and tells the agent nothing. The error
/// says why not. None when nobody can answer this.
pub(crate) async fn check_agent(
    workspace: Workspace,
    binding: &AgentBinding,
    settings: Settings,
    cancel: CancellationToken,
) -> Option<Result<(), String>> {
    if !notifies(&settings, &binding.observation, false) {
        return None;
    }
    let request = HostRequest {
        observation: observation_file(&workspace, binding),
        workspace,
        binding: binding.id,
        delivery: Some(CHECK.into()),
    };
    let result = request.run(settings, cancel).await;
    Some(result.map_err(|error| format!("{error:#}")))
}

/// None when nothing is configured to tell the agent. An error says why it was
/// not told. The delivery is saved in every case.
pub(crate) async fn notify_queued(
    workspace: Workspace,
    binding: &AgentBinding,
    delivery: String,
    chat: bool,
    settings: Settings,
    cancel: CancellationToken,
) -> Option<Result<(), String>> {
    let lifecycle = settings
        .adapters
        .get(&binding.observation.adapter)?
        .value
        .lifecycle
        .as_ref()?;
    if chat {
        lifecycle.chat_wake_profile.as_ref()?;
    } else {
        lifecycle.review_wake_profile.as_ref()?;
    }
    let recipient = binding.id;
    let ticket = tokio::task::spawn_blocking({
        let workspace = workspace.clone();
        let delivery = delivery.clone();
        move || {
            Store::open(&workspace)?.begin_notification(DEFAULT_SESSION, recipient, &delivery, chat)
        }
    })
    .await;
    let ticket = match ticket {
        Ok(Ok(Some(ticket))) => ticket,
        Ok(Ok(None)) => return Some(Ok(())),
        Ok(Err(error)) => return Some(Err(format!("{error:#}"))),
        Err(error) => return Some(Err(error.to_string())),
    };
    let observation = observation_file(&workspace, binding);
    let result = if observation.is_some() || provider_wake(&settings, &binding.observation.adapter)
    {
        HostRequest {
            observation,
            workspace: workspace.clone(),
            binding: recipient,
            delivery: Some(delivery),
        }
        .run(settings, cancel)
        .await
    } else {
        Err(anyhow::anyhow!(
            "reconnect the agent to enable notification"
        ))
    };
    let failure = result.err().map(|error| format!("{error:#}"));
    let saved = tokio::task::spawn_blocking({
        let failure = failure.clone();
        move || {
            Store::open(&workspace)
                .and_then(|store| store.finish_notification(ticket, failure.as_deref()))
                .map_err(|error| format!("{error:#}"))
        }
    })
    .await;
    Some(match (failure, saved) {
        (Some(error), _) | (None, Ok(Err(error))) => Err(error),
        (None, Err(error)) => Err(error.to_string()),
        (None, Ok(Ok(()))) => Ok(()),
    })
}

/// What the reviewer reads after a message was sent.
pub(crate) fn told(result: Option<Result<(), String>>) -> String {
    match result {
        Some(Ok(())) => "Sent. The agent was told.".into(),
        Some(Err(error)) => format!("Not delivered: {error}. The message is saved."),
        None => "Saved. Ask the agent to check ReMeow.".into(),
    }
}

pub fn read_targets(input: impl Read) -> Result<Vec<Target>> {
    let mut bytes = Vec::new();
    input
        .take(MAX_TARGET_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= MAX_TARGET_BYTES,
        "target document exceeds 64 KiB"
    );
    let targets: Vec<_> = serde_json::from_slice(&bytes).context("decode target list")?;
    validate_targets(&targets)?;
    Ok(targets)
}

#[derive(Clone)]
pub struct Request {
    pub id: String,
    pub sources: Sources,
    pub workspace: PathBuf,
    pub packet: ReviewPacket,
    pub targets: Vec<Target>,
}

#[derive(Serialize)]
pub struct Preview {
    pub api_version: i32,
    pub adapter: String,
    pub script: String,
    pub packet_id: String,
    pub approval: String,
    pub steps: Vec<StepPreview>,
}

#[derive(Serialize)]
pub struct StepPreview {
    pub label: String,
    pub recipient: Target,
    pub payload: String,
    pub payload_bytes: usize,
    pub operation: OperationPreview,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OperationPreview {
    RunProfile {
        profile: String,
        executable: String,
        args: Vec<String>,
        environment_names: Vec<String>,
        timeout_ms: u32,
    },
    PublishFile {
        path: String,
    },
}

#[derive(Serialize)]
pub struct Execution {
    pub receipts: Vec<Receipt>,
    pub failure: Option<Failure>,
}

#[derive(Serialize)]
pub struct Receipt {
    pub step: usize,
    pub target: String,
    pub outcome: Outcome,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    ProcessExited { stdout: String, stderr: String },
    FilePublished { path: String },
}

#[derive(Serialize)]
pub struct Failure {
    pub step: usize,
    pub target: String,
    pub message: String,
}

struct Plan {
    preview: Preview,
    effects: Vec<Effect>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScriptPlan {
    steps: Vec<ScriptStep>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum ScriptStep {
    RunProfile {
        target: String,
        label: String,
        profile: String,
        #[serde(default)]
        args: BTreeMap<String, Value>,
        stdin: String,
        #[serde(default = "timeout")]
        timeout_ms: u32,
    },
    PublishFile {
        target: String,
        label: String,
        payload: String,
    },
}

fn timeout() -> u32 {
    5000
}

impl Request {
    pub fn preview(&self, cancel: &CancellationToken) -> Result<Preview> {
        Ok(self.prepare(cancel)?.preview)
    }

    /// Re-evaluate the exact invocation and compare its approval before any
    /// delivery step. A failed operation stops the sequence.
    pub async fn execute(&self, approval: &str, cancel: &CancellationToken) -> Result<Execution> {
        let request = self.clone();
        let token = cancel.clone();
        let plan = tokio::task::spawn_blocking(move || request.prepare(&token)).await??;
        ensure!(
            plan.preview.approval == approval,
            "delivery plan changed or approval does not match; inspect a new preview"
        );
        let mut execution = Execution {
            receipts: Vec::new(),
            failure: None,
        };
        for (index, (step, effect)) in plan.preview.steps.into_iter().zip(plan.effects).enumerate()
        {
            let number = index + 1;
            match effect.run(step.payload, cancel).await {
                Ok(outcome) => execution.receipts.push(Receipt {
                    step: number,
                    target: step.recipient.id,
                    outcome,
                }),
                Err(error) => {
                    execution.failure = Some(Failure {
                        step: number,
                        target: step.recipient.id,
                        message: format!("{error:#}"),
                    });
                    break;
                }
            }
        }
        Ok(execution)
    }

    fn prepare(&self, cancel: &CancellationToken) -> Result<Plan> {
        ensure!(
            self.workspace.is_absolute(),
            "adapter workspace must be absolute"
        );
        ensure!(!cancel.is_cancelled(), "adapter preparation cancelled");
        validate_targets(&self.targets)?;
        let settings = self.sources.load(&self.workspace, cancel)?;
        let adapter = settings.adapters.get(&self.id).with_context(|| {
            format!(
                "adapter {:?} is not registered in trusted configuration",
                self.id
            )
        })?;
        ensure!(
            adapter.value.review_delivery,
            "adapter does not accept review packet delivery"
        );
        adapter.origin.verify()?;
        let source = adapter
            .origin
            .source
            .as_ref()
            .context("adapter has no source origin")?;
        let script = source.with_file_name(&adapter.value.module);
        let packet = serde_json::to_value(&self.packet)?;
        let context = json!({"api_version": API_VERSION, "targets": self.targets});
        let (output, modules) = prepare_adapter(
            source,
            &adapter.value.module,
            &adapter.value.entry,
            &packet,
            &context,
            cancel,
        )
        .with_context(|| format!("prepare adapter {:?}", self.id))?;
        let output: ScriptPlan =
            serde_json::from_value(output).context("decode adapter delivery plan")?;
        ensure!(
            !output.steps.is_empty() && output.steps.len() <= MAX_STEPS,
            "delivery plan requires 1 to {MAX_STEPS} steps"
        );

        let mut preview = Preview {
            api_version: API_VERSION,
            adapter: self.id.clone(),
            script: crate::vcs::display_path(&script),
            packet_id: self.packet.content().packet_id.clone(),
            approval: String::new(),
            steps: Vec::new(),
        };
        let mut effects = Vec::new();
        let mut bytes = 0;
        for draft in output.steps {
            ensure!(!cancel.is_cancelled(), "adapter preparation cancelled");
            let (id, label, payload) = draft.display();
            bytes += payload.len();
            ensure!(
                payload.len() <= MAX_PAYLOAD_BYTES && bytes <= MAX_TOTAL_PAYLOAD_BYTES,
                "adapter payload exceeds the delivery byte budget"
            );
            ensure!(
                !label.trim().is_empty()
                    && label.len() <= 256
                    && !label.chars().any(char::is_control),
                "invalid step label"
            );
            let recipient = self
                .targets
                .iter()
                .find(|target| target.id == id)
                .with_context(|| format!("target {id:?} is missing from this invocation"))?;
            let payload_bytes = payload.len();
            let (effect, operation, label, payload) = match draft {
                ScriptStep::RunProfile {
                    label,
                    profile,
                    args,
                    stdin,
                    timeout_ms,
                    ..
                } => {
                    ensure!(
                        adapter.value.profiles.contains(&profile),
                        "profile {profile:?} is outside the adapter allowlist"
                    );
                    let entry = settings
                        .command_profiles
                        .get(&profile)
                        .context("missing command profile")?;
                    ensure!(
                        entry.value.purpose == Purpose::Delivery,
                        "profile does not authorize delivery"
                    );
                    let resolved = Profile::resolve(
                        &profile,
                        entry,
                        recipient,
                        args,
                        timeout_ms,
                        &self.workspace,
                        cancel,
                    )?;
                    let operation = resolved.preview();
                    (Effect::Run(resolved), operation, label, stdin)
                }
                ScriptStep::PublishFile { label, payload, .. } => {
                    let file = PublishFile::resolve(recipient)?;
                    let operation = file.preview();
                    (Effect::Publish(file), operation, label, payload)
                }
            };
            preview.steps.push(StepPreview {
                label,
                recipient: recipient.clone(),
                payload,
                payload_bytes,
                operation,
            });
            effects.push(effect);
        }
        let identities = effects.iter().map(Effect::identity).collect::<Vec<_>>();
        let modules = modules
            .into_iter()
            .map(|(path, digest)| (path.into_os_string(), digest))
            .collect::<Vec<_>>();
        let approval = json!({
            "preview": preview,
            "packet": packet,
            "context": context,
            "workspace": self.workspace.as_os_str(),
            "source": source.as_os_str(),
            "entry": adapter.value.entry,
            "module": adapter.value.module.as_os_str(),
            "allowlist": adapter.value.profiles,
            "modules": modules,
            "effects": identities,
        });
        preview.approval = blake3::hash(&serde_json::to_vec(&approval)?)
            .to_hex()
            .to_string();
        Ok(Plan { preview, effects })
    }
}

impl ScriptStep {
    fn display(&self) -> (&str, &str, &str) {
        match self {
            Self::RunProfile {
                target,
                label,
                stdin,
                ..
            } => (target, label, stdin),
            Self::PublishFile {
                target,
                label,
                payload,
            } => (target, label, payload),
        }
    }
}

pub(crate) fn validate_targets(targets: &[Target]) -> Result<()> {
    ensure!(targets.len() <= MAX_TARGETS, "too many candidate targets");
    let mut ids = BTreeSet::new();
    for target in targets {
        ensure!(
            valid_name(&target.id) && valid_name(&target.kind),
            "invalid target ID or kind"
        );
        ensure!(
            ids.insert(&target.id),
            "duplicate target ID {:?}",
            target.id
        );
        ensure!(
            !target.fields.is_empty() && target.fields.len() <= 16,
            "target needs 1 to 16 fields"
        );
        for (key, value) in &target.fields {
            ensure!(
                valid_name(key)
                    && !value.is_empty()
                    && value.len() <= 4096
                    && !value.chars().any(char::is_control),
                "invalid target field {key:?}"
            );
        }
    }
    ensure!(
        serde_json::to_vec(targets)?.len() <= MAX_TARGET_BYTES,
        "target document exceeds 64 KiB"
    );
    Ok(())
}

pub(super) fn valid_name(name: &str) -> bool {
    name.len() <= 128
        && name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}
