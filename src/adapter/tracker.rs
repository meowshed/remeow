// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{collections::BTreeMap, time::Duration};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::{
    API_VERSION, Outcome,
    effects::run_bounded,
    reader::{Capability, Lookup},
};
use crate::{
    config::Settings,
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
    let mut command = super::profile::named_command("gh")?;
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

async fn custom(
    workspace: &Workspace,
    query: &Query,
    settings: Settings,
    cancel: &CancellationToken,
) -> Result<Vec<Task>> {
    let lookup = Lookup {
        workspace: workspace.clone(),
        provider: query.provider.clone(),
        capability: Capability::Tracker,
        request: json!({"version": API_VERSION, "provider": query.provider,
                        "project": query.project, "selection": query.selection}),
        fields: BTreeMap::from([("project".into(), query.project.clone())]),
        limit: MAX_ITEMS,
    };
    serde_json::from_value(lookup.run(settings, cancel).await?)
        .context("tracker decode must return a task array")
}
