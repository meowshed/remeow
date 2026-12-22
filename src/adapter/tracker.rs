use std::{collections::BTreeMap, time::Duration};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use super::{API_VERSION, Effect, Outcome, Profile, Target, effects::run_bounded};
use crate::{
    config::{Purpose, Settings, load::prepare_adapter},
    tracker::{Key, MAX_ITEMS, Query, Selection, Task, github_issue_url},
    vcs::Workspace,
};

pub(crate) async fn fetch(
    workspace: &Workspace,
    query: &Query,
    settings: Settings,
    cancel: &CancellationToken,
) -> Result<Vec<Task>> {
    let tasks = if query.provider == "github" {
        github(workspace, query, cancel).await?
    } else {
        custom(workspace, query, settings, cancel).await?
    };
    ensure!(tasks.len() <= MAX_ITEMS, "tracker returned too many issues");
    if matches!(query.selection, Selection::View(_)) {
        ensure!(
            tasks.len() == 1,
            "tracker did not return the requested issue"
        );
    }
    let mut keys = std::collections::BTreeSet::new();
    tasks
        .into_iter()
        .map(|task| {
            let task = task.checked()?;
            ensure!(
                task.key.provider == query.provider && task.key.project == query.project,
                "tracker response belongs to another provider or project"
            );
            if let Selection::View(issue) = &query.selection {
                ensure!(
                    &task.key.issue == issue,
                    "tracker returned a different issue"
                );
            }
            ensure!(
                keys.insert(task.key.issue.clone()),
                "tracker returned a duplicate issue"
            );
            Ok(task)
        })
        .collect()
}

#[derive(Deserialize)]
struct GitHubIssue {
    number: u64,
    title: String,
    url: String,
    state: String,
    #[serde(default)]
    body: String,
}

async fn github(
    workspace: &Workspace,
    query: &Query,
    cancel: &CancellationToken,
) -> Result<Vec<Task>> {
    let mut command = Command::new(super::profile::resolve_executable("gh")?);
    command
        .current_dir(&workspace.root)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("GH_NO_EXTENSION_UPDATE_NOTIFIER", "1")
        .arg("issue");
    match &query.selection {
        Selection::List(search) => {
            command.args([
                "list",
                "--state",
                "open",
                "--limit",
                &MAX_ITEMS.to_string(),
                "--json",
                "number,title,url,state",
            ]);
            if !search.is_empty() {
                command.arg(format!("--search={search} in:title"));
            }
        }
        Selection::View(issue) => {
            command.args(["view", issue, "--json", "number,title,url,state,body"]);
        }
    }
    command.args(["--repo", &format!("github.com/{}", query.project)]);
    let Outcome::ProcessExited { stdout, .. } = run_bounded(
        command,
        String::new(),
        Duration::from_secs(12),
        512 * 1024,
        cancel,
    )
    .await
    .context("GitHub issue lookup failed")?
    else {
        unreachable!("GitHub issue lookup runs a command")
    };
    let issues: Vec<GitHubIssue> = match query.selection {
        Selection::List(_) => serde_json::from_str(&stdout)?,
        Selection::View(_) => vec![serde_json::from_str(&stdout)?],
    };
    issues
        .into_iter()
        .map(|issue| {
            let (project, number) = github_issue_url(&issue.url)?;
            ensure!(
                issue.number.to_string() == number,
                "GitHub returned an inconsistent issue URL"
            );
            let url = format!("https://github.com/{project}/issues/{number}");
            Ok(Task {
                key: Key {
                    provider: "github".into(),
                    project,
                    issue: number,
                },
                title: issue.title,
                url,
                status: issue.state,
                description: issue.body,
                shortened: false,
            })
        })
        .collect()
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

async fn custom(
    workspace: &Workspace,
    query: &Query,
    settings: Settings,
    cancel: &CancellationToken,
) -> Result<Vec<Task>> {
    let workspace = workspace.clone();
    let query = query.clone();
    let token = cancel.clone();
    let (effect, declaration, request, context, modules) = tokio::task::spawn_blocking(move || {
        let entry = settings
            .adapters
            .get(&query.provider)
            .context("tracker adapter is unavailable")?;
        let tracker = entry
            .value
            .tracker
            .as_ref()
            .context("adapter does not support task tracking")?;
        let source = entry
            .origin
            .source
            .clone()
            .context("tracker requires a config source")?;
        let module = entry.value.module.clone();
        let path = workspace
            .root
            .to_str()
            .context("tracker adapter needs a UTF-8 worktree path")?;
        let request = json!({"version": API_VERSION, "provider": query.provider,
                             "project": query.project, "selection": query.selection});
        let context = json!({"worktree": path, "limit": MAX_ITEMS});
        let (recipe, modules) = prepare_adapter(
            &source,
            &module,
            &tracker.prepare,
            &request,
            &context,
            &token,
        )?;
        let recipe: Recipe = serde_json::from_value(recipe).context("invalid tracker recipe")?;
        ensure!(
            tracker.profiles.contains(&recipe.profile),
            "profile is outside the tracker allowlist"
        );
        let profile = settings
            .command_profiles
            .get(&recipe.profile)
            .context("missing tracker profile")?;
        ensure!(
            profile.value.purpose == Purpose::TrackerRead,
            "profile does not authorize tracker reads"
        );
        let target = Target {
            id: "tracker".into(),
            kind: "tracker".into(),
            fields: BTreeMap::from([("project".into(), query.project)]),
        };
        let effect = Effect::Run(Profile::resolve(
            &recipe.profile,
            profile,
            &target,
            recipe.args,
            recipe.timeout_ms,
            &workspace.root,
            &token,
        )?);
        Ok::<_, anyhow::Error>((
            effect,
            (source, module, tracker.decode.clone()),
            request,
            context,
            modules,
        ))
    })
    .await??;
    let Outcome::ProcessExited { stdout, .. } = effect.run(String::new(), cancel).await? else {
        unreachable!("tracker effects run command profiles")
    };
    let token = cancel.clone();
    tokio::task::spawn_blocking(move || {
        let (source, module, entry) = declaration;
        let output = json!({"request": request, "stdout": stdout});
        let (decoded, observed_modules) =
            prepare_adapter(&source, &module, &entry, &output, &context, &token)?;
        ensure!(
            modules == observed_modules,
            "tracker adapter changed during lookup"
        );
        serde_json::from_value(decoded).context("tracker decode must return a task array")
    })
    .await?
}
