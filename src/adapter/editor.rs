// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{collections::BTreeMap, io};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{Effect, Profile, Target};
use crate::{
    app::explore::EditorRequest,
    config::{EditorAdapter, Entry, Purpose, Settings, load::prepare_adapter},
};

pub(crate) enum Opened {
    Foreground(Box<Foreground>),
    Detached {
        destination: String,
        completed: bool,
        draft: bool,
    },
}

pub(crate) struct Foreground {
    pub request: EditorRequest,
    profile: Profile,
}

impl Foreground {
    pub fn run(&self) -> io::Result<()> {
        self.request.validate()?;
        self.profile
            .check_executable(&CancellationToken::new())
            .map_err(io::Error::other)?;
        let status = self.profile.command().status()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!("editor exited with {status}")))
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Foreground,
    Detached,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    mode: Mode,
    profile: String,
    destination: String,
    #[serde(default)]
    args: BTreeMap<String, Value>,
    #[serde(default = "super::timeout")]
    timeout_ms: u32,
    #[serde(default)]
    wait_for_editor: bool,
}

pub(crate) async fn open(
    request: EditorRequest,
    settings: Settings,
    cancel: CancellationToken,
) -> Result<Opened> {
    let prepare_cancel = cancel.clone();
    let (request, recipe, profile) = tokio::task::spawn_blocking(move || {
        let entry = settings
            .editor
            .as_ref()
            .context("no editor adapter configured")?;
        let (recipe, profile) = prepare(&request, &settings, entry, &prepare_cancel)?;
        Ok::<_, anyhow::Error>((request, recipe, profile))
    })
    .await??;
    match recipe.mode {
        Mode::Foreground => Ok(Opened::Foreground(Box::new(Foreground {
            request,
            profile,
        }))),
        Mode::Detached => {
            Effect::Run(profile).run(String::new(), &cancel).await?;
            Ok(Opened::Detached {
                destination: recipe.destination,
                completed: recipe.wait_for_editor,
                draft: request.draft,
            })
        }
    }
}

fn prepare(
    request: &EditorRequest,
    settings: &Settings,
    editor: &Entry<EditorAdapter>,
    cancel: &CancellationToken,
) -> Result<(Recipe, Profile)> {
    request.validate()?;
    let root = request
        .workspace
        .root
        .to_str()
        .context("editor adapter needs a UTF-8 worktree path")?;
    let absolute = request.workspace.root.join(&request.path);
    let absolute = absolute
        .to_str()
        .context("editor adapter needs a UTF-8 source path")?;
    let line = request.line.saturating_add(1);
    let location = json!({
        "version": super::API_VERSION, "worktree": root,
        "path": absolute, "relative_path": request.path,
        "line": line, "column": request.byte + 1,
    });
    let target = Target {
        id: "current-source".into(),
        kind: "source".into(),
        fields: BTreeMap::from([
            ("worktree".into(), root.into()),
            ("path".into(), absolute.into()),
            ("line".into(), line.to_string()),
        ]),
    };
    let context = json!({"target": target});
    editor.origin.verify()?;
    let source = editor
        .origin
        .source
        .as_ref()
        .context("editor config needs a source")?;
    let (recipe, _) = prepare_adapter(
        source,
        &editor.value.module,
        &editor.value.entry,
        &location,
        &context,
        cancel,
    )?;
    let mut recipe: Recipe =
        serde_json::from_value(recipe).context("invalid editor launch plan")?;
    ensure!(
        !recipe.destination.trim().is_empty()
            && recipe.destination.len() <= 160
            && !recipe.destination.chars().any(char::is_control),
        "Invalid editor destination"
    );
    ensure!(
        editor.value.profiles.contains(&recipe.profile),
        "editor profile is outside its allowlist"
    );
    let entry = settings
        .command_profiles
        .get(&recipe.profile)
        .context("unknown editor profile")?;
    ensure!(
        entry.value.purpose == Purpose::Editor,
        "profile does not authorize an editor"
    );
    let profile = Profile::resolve(
        &recipe.profile,
        entry,
        &target,
        std::mem::take(&mut recipe.args),
        recipe.timeout_ms,
        &request.workspace.root,
        cancel,
    )?;
    Ok((recipe, profile))
}
