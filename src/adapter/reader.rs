// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{Effect, Outcome, Profile, Target};
use crate::{
    config::{Purpose, Settings, load::prepare_adapter},
    vcs::Workspace,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    profile: String,
    #[serde(default)]
    args: BTreeMap<String, Value>,
    #[serde(default = "super::timeout")]
    timeout_ms: u32,
}

pub(super) enum Capability {
    Tracker,
    Checks,
}

pub(super) struct Lookup {
    pub workspace: Workspace,
    pub provider: String,
    pub capability: Capability,
    pub request: Value,
    pub fields: BTreeMap<String, String>,
    pub limit: usize,
}

impl Lookup {
    pub async fn run(self, settings: Settings, cancel: &CancellationToken) -> Result<Value> {
        let token = cancel.clone();
        let request = self.request;
        let (effect, declaration, context, modules, request) =
            tokio::task::spawn_blocking(move || {
                let entry = settings
                    .adapters
                    .get(&self.provider)
                    .context("read adapter is unavailable")?;
                let (kind, purpose, read) = match self.capability {
                    Capability::Tracker => ("tracker", Purpose::TrackerRead, &entry.value.tracker),
                    Capability::Checks => ("checks", Purpose::CheckRead, &entry.value.checks),
                };
                let read = read
                    .as_ref()
                    .with_context(|| format!("adapter does not support {kind}"))?;
                entry.origin.verify()?;
                let source = entry
                    .origin
                    .source
                    .clone()
                    .context("read adapter requires a config source")?;
                let module = entry.value.module.clone();
                let path = self
                    .workspace
                    .root
                    .to_str()
                    .context("read adapter needs a UTF-8 worktree path")?;
                let context = json!({"worktree": path, "limit": self.limit});
                let (recipe, modules) =
                    prepare_adapter(&source, &module, &read.prepare, &request, &context, &token)?;
                let recipe: Recipe = serde_json::from_value(recipe)
                    .with_context(|| format!("invalid {kind} recipe"))?;
                ensure!(
                    read.profiles.contains(&recipe.profile),
                    "profile is outside the {kind} allowlist"
                );
                let profile = settings
                    .command_profiles
                    .get(&recipe.profile)
                    .context("missing read profile")?;
                ensure!(
                    profile.value.purpose == purpose,
                    "profile does not authorize {kind} reads"
                );
                let target = Target {
                    id: kind.into(),
                    kind: kind.into(),
                    fields: self.fields,
                };
                let effect = Effect::Run(Profile::resolve(
                    &recipe.profile,
                    profile,
                    &target,
                    recipe.args,
                    recipe.timeout_ms,
                    &self.workspace.root,
                    &token,
                )?);
                Ok::<_, anyhow::Error>((
                    effect,
                    (source, module, read.decode.clone()),
                    context,
                    modules,
                    request,
                ))
            })
            .await??;
        let Outcome::ProcessExited { stdout, .. } = effect.run(String::new(), cancel).await? else {
            unreachable!("read effects run command profiles")
        };
        let token = cancel.clone();
        tokio::task::spawn_blocking(move || {
            let (source, module, entry) = declaration;
            let output = json!({"request": request, "stdout": stdout});
            let (decoded, observed_modules) =
                prepare_adapter(&source, &module, &entry, &output, &context, &token)?;
            ensure!(
                modules == observed_modules,
                "read adapter changed during lookup"
            );
            Ok(decoded)
        })
        .await?
    }
}
