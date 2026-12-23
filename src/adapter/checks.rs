// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{collections::BTreeMap, time::Duration};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::json;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use super::{
    API_VERSION, Outcome,
    effects::run_bounded,
    reader::{Capability, Lookup},
};
use crate::{
    checks::{self, CheckRun, Endpoint, MAX_RUNS, Query, State},
    config::Settings,
    vcs::{Workspace, git::GitBackend},
};

pub(crate) async fn fetch(
    workspace: Workspace,
    provider: String,
    endpoint: Endpoint,
    settings: Settings,
    cancel: CancellationToken,
) -> Result<Vec<CheckRun>> {
    endpoint.check()?;
    let project = if provider == "github" {
        ensure!(workspace.is_git(), "GitHub checks need a Git worktree");
        let target = workspace.clone();
        tokio::task::spawn_blocking(move || GitBackend.github_project(&target))
            .await??
            .context("GitHub checks need a github.com origin")?
    } else {
        String::new()
    };
    let query = Query {
        provider,
        project,
        endpoint,
    };
    let results = if query.provider == "github" {
        github(&workspace, &query, &cancel).await?
    } else {
        let request = Lookup {
            workspace,
            provider: query.provider.clone(),
            capability: Capability::Checks,
            request: json!({"version": API_VERSION, "provider": query.provider,
                            "project": query.project, "endpoint": query.endpoint}),
            fields: BTreeMap::from([("endpoint".into(), serde_json::to_string(&query.endpoint)?)]),
            limit: MAX_RUNS,
        };
        serde_json::from_value(request.run(settings, &cancel).await?)
            .context("checks decode must return a check-run array")?
    };
    checks::checked(&query, results)
}

#[derive(Deserialize)]
struct GitHubResponse {
    check_runs: Vec<GitHubCheck>,
}

#[derive(Deserialize)]
struct GitHubCheck {
    id: u64,
    name: String,
    head_sha: String,
    status: String,
    conclusion: Option<String>,
    started_at: Option<String>,
    completed_at: Option<String>,
    html_url: Option<String>,
    output: Option<GitHubOutput>,
}

#[derive(Deserialize)]
struct GitHubOutput {
    summary: Option<String>,
}

async fn github(
    workspace: &Workspace,
    query: &Query,
    cancel: &CancellationToken,
) -> Result<Vec<CheckRun>> {
    let Endpoint::Commit { sha } = &query.endpoint else {
        anyhow::bail!("GitHub checks are available for published Git commits");
    };
    let mut command = super::profile::named_command("gh")?;
    command
        .current_dir(&workspace.root)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("GH_NO_EXTENSION_UPDATE_NOTIFIER", "1")
        .args([
            "api",
            "--hostname",
            "github.com",
            "--method",
            "GET",
            &format!(
                "repos/{}/commits/{sha}/check-runs?per_page={MAX_RUNS}",
                query.project
            ),
        ]);
    let Outcome::ProcessExited { stdout, .. } = run_bounded(
        command,
        String::new(),
        Duration::from_secs(12),
        512 * 1024,
        cancel,
    )
    .await
    .context("GitHub check lookup failed")?
    else {
        unreachable!("GitHub check lookup runs a command")
    };
    let response: GitHubResponse = serde_json::from_str(&stdout)?;
    Ok(response
        .check_runs
        .into_iter()
        .map(|run| CheckRun {
            id: run.id.to_string(),
            provider: query.provider.clone(),
            project: query.project.clone(),
            name: run.name,
            endpoint: Endpoint::Commit { sha: run.head_sha },
            state: match run.status.as_str() {
                "queued" | "requested" | "pending" | "waiting" => State::Queued,
                "in_progress" => State::Running,
                "completed" => State::Completed,
                _ => State::Unavailable,
            },
            conclusion: run.conclusion,
            started_at: run.started_at,
            completed_at: run.completed_at,
            url: run.html_url,
            summary: run
                .output
                .and_then(|output| output.summary)
                .map(|mut summary| {
                    summary.truncate(summary.floor_char_boundary(4096));
                    summary
                }),
            location: None,
        })
        .collect())
}

pub(crate) async fn open_link(url: &str, cancel: &CancellationToken) -> std::io::Result<()> {
    use std::io;
    if !checks::valid_link(url) {
        return Err(io::Error::other("expected an HTTPS check URL"));
    }
    let launcher = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "linux") {
        "xdg-open"
    } else {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "open the displayed URL in a browser",
        ));
    };
    let mut command =
        Command::new(super::profile::resolve_executable(launcher).map_err(io::Error::other)?);
    command.arg(url);
    run_bounded(command, String::new(), Duration::from_secs(8), 4096, cancel)
        .await
        .map_err(io::Error::other)?;
    Ok(())
}
