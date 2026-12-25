// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    env,
    io::{self, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use remeow::{
    agent::Observation,
    config::{Options, Sources},
    store::{Activity, ActivityReport, CommentAccess, DEFAULT_SESSION, Store},
};
use tokio_util::sync::CancellationToken;

#[derive(Args)]
pub(crate) struct AgentArgs {
    /// Name of the review in this worktree.
    #[arg(long, global = true, default_value = DEFAULT_SESSION)]
    session: String,
    /// Select an existing worktree of the current repository.
    #[arg(long, global = true)]
    worktree: Option<PathBuf>,
    /// Print machine-readable results.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Connect a running agent from a target file (or - for stdin).
    Connect { target: PathBuf },
    /// Show the connected agent and what it does.
    Status,
    /// Check that a running agent is the connected one.
    Verify {
        binding: i64,
        #[arg(long)]
        observed: PathBuf,
    },
    /// Report what the connected agent does now.
    Activity {
        binding: i64,
        #[arg(long)]
        observed: PathBuf,
        #[arg(long)]
        state: Activity,
        #[arg(long)]
        sequence: i64,
        /// Unix seconds when the agent was in this state.
        #[arg(long)]
        observed_at: i64,
        #[arg(long, default_value_t = 10)]
        ttl: u16,
        /// What the agent does, or why it needs you.
        #[arg(long)]
        detail: Option<String>,
    },
    /// Disconnect the agent if this ID is still the active one.
    Disconnect { binding: i64 },
}

pub(crate) fn run(args: AgentArgs, options: Options) -> Result<()> {
    let (current, _) =
        Sources::session_workspace(options, &env::current_dir()?, &CancellationToken::new())?;
    let backend = current.backend();
    let workspace = if let Some(path) = args.worktree {
        let root = path.canonicalize().context("resolve selected worktree")?;
        ensure!(
            backend
                .workspaces(&current)?
                .iter()
                .any(|entry| entry.available && entry.root == root),
            "select an available worktree from this repository"
        );
        backend
            .discover(&root)?
            .context("selected worktree is no longer available")?
    } else {
        current
    };
    let mut store = Store::open(&workspace)?;
    let session = args.session.as_str();
    let (binding, availability) = match args.action {
        Action::Connect { target } => {
            let observation = read_target(&target)?;
            if store.session(session)?.is_none() {
                let base = workspace.backend().resolve_base(&workspace, "HEAD")?;
                store.open_session(session, &base)?;
            }
            (Some(store.connect_agent(session, &observation)?), "unknown")
        }
        Action::Status => {
            let binding = store.active_agent(session)?;
            let availability = if binding.is_some() {
                "unknown"
            } else {
                "disconnected"
            };
            (binding, availability)
        }
        Action::Verify { binding, observed } => (
            Some(store.verify_active_agent(session, binding, &read_target(&observed)?)?),
            "matched",
        ),
        Action::Activity {
            binding,
            observed,
            state,
            sequence,
            observed_at,
            ttl,
            detail,
        } => {
            let observed = read_target(&observed)?;
            let access = CommentAccess {
                session,
                binding,
                observed: &observed,
            };
            store.report_agent_activity_detail(
                &access,
                ActivityReport {
                    sequence,
                    state,
                    observed_at,
                    ttl,
                },
                detail.as_deref(),
            )?;
            (store.active_agent(session)?, "matched")
        }
        Action::Disconnect { binding } => {
            store.disconnect_agent(session, binding)?;
            (None, "disconnected")
        }
    };
    let activity = store.agent_activity(session)?;
    let mut output = io::stdout().lock();
    if args.json {
        let response = serde_json::json!({
            "version": 1,
            "availability": availability,
            "activity": activity,
            "binding": binding
        });
        writeln!(output, "{response}")?;
    } else if let Some(binding) = binding {
        writeln!(
            output,
            "{} · connection {} · {availability} · {}",
            binding.observation.label,
            binding.id,
            activity.name()
        )?;
    } else {
        writeln!(output, "No agent connected")?;
    }
    Ok(())
}

pub(crate) fn read_target(path: &Path) -> Result<Observation> {
    if path.as_os_str() == "-" {
        Observation::read(io::stdin().lock())
    } else {
        Observation::from_file(path)
    }
}
