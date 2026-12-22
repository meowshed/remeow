use std::{
    env,
    fs::File,
    io::{self, Write},
    path::PathBuf,
};

use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use remeow::{
    adapter::{HostRequest, Request, lifecycle, read_targets},
    config::{Options, Sources, workspace_root},
    packet::ReviewPacket,
    vcs::discover_workspace_with,
};
use tokio_util::sync::CancellationToken;

#[derive(Args)]
pub(crate) struct AdapterArgs {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Evaluate the routing script and print the exact plan and approval token.
    Preview(Inputs),
    /// List configured agents, models and host capabilities.
    List,
    /// Preview or explicitly approve a provider-discovery operation.
    Discover(LifecycleInputs),
    /// Preview or explicitly approve launching one agent in this worktree.
    Launch(LifecycleInputs),
    /// Request pickup of an existing delivery through the bound adapter's wake profile.
    Wake {
        delivery: String,
        #[arg(long)]
        binding: i64,
        #[arg(long)]
        observed: PathBuf,
    },
    /// Recompute and execute an explicitly approved plan.
    Execute {
        #[command(flatten)]
        inputs: Inputs,
        /// Approval token from the preview of this invocation.
        #[arg(long)]
        approve: String,
    },
}

#[derive(Args)]
struct Inputs {
    /// Registered adapter ID.
    adapter: String,
    /// Review packet JSON file, or - for stdin.
    #[arg(long)]
    packet: PathBuf,
    /// JSON array of concrete caller-supplied recipients.
    #[arg(long)]
    targets: PathBuf,
}

#[derive(Args)]
struct LifecycleInputs {
    /// Registered adapter ID. The project default is used when omitted.
    adapter: Option<String>,
    /// Configured agent ID.
    #[arg(long)]
    agent: Option<String>,
    /// Configured model ID.
    #[arg(long)]
    model: Option<String>,
    /// Approval token for exactly the previewed lifecycle operation.
    #[arg(long)]
    approve: Option<String>,
}

pub(crate) async fn run(args: AdapterArgs, options: Options) -> Result<()> {
    let (inputs, approval) = match args.action {
        Action::List => {
            let catalogue = tokio::task::spawn_blocking(move || {
                let root = if let Some(directory) = &options.directory {
                    directory.canonicalize()?
                } else {
                    workspace_root(&env::current_dir()?)?
                };
                let settings =
                    Sources::new(options, &root)?.load(&root, &CancellationToken::new())?;
                Ok::<_, anyhow::Error>(lifecycle::Catalogue::from_settings(&settings))
            })
            .await??;
            return print_json(&catalogue);
        }
        Action::Discover(inputs) => {
            return run_lifecycle(inputs, lifecycle::Operation::Discover, options).await;
        }
        Action::Launch(inputs) => {
            return run_lifecycle(inputs, lifecycle::Operation::Launch, options).await;
        }
        Action::Wake {
            delivery,
            binding,
            observed,
        } => {
            let directory = env::current_dir()?;
            let (request, settings) = tokio::task::spawn_blocking(move || {
                let workspace = discover_workspace_with(
                    &directory,
                    options.directory.as_deref(),
                    options.backend,
                )?;
                let settings = Sources::new(options, &workspace.root)?
                    .load(&workspace.root, &CancellationToken::new())?;
                Ok::<_, anyhow::Error>((
                    HostRequest {
                        workspace,
                        binding,
                        observation: directory.join(observed),
                        delivery: Some(delivery),
                    },
                    settings,
                ))
            })
            .await??;
            let delivery = request.delivery.clone();
            request.run(settings, CancellationToken::new()).await?;
            return print_json(
                &serde_json::json!({"version": 1, "delivery_id": delivery, "status": "wake_requested"}),
            );
        }
        Action::Preview(inputs) => (inputs, None),
        Action::Execute { inputs, approve } => (inputs, Some(approve)),
    };
    let cancel = CancellationToken::new();
    let request = tokio::task::spawn_blocking(move || {
        let root = if let Some(directory) = &options.directory {
            directory.canonicalize()?
        } else {
            workspace_root(&env::current_dir()?)?
        };
        let sources = Sources::new(options, &root)?;
        let packet = if inputs.packet.as_os_str() == "-" {
            ReviewPacket::read_json(io::stdin().lock())?
        } else {
            ReviewPacket::read_json(File::open(&inputs.packet).context("open review packet")?)?
        };
        let targets = read_targets(File::open(inputs.targets).context("open target list")?)?;
        Ok::<_, anyhow::Error>(Request {
            id: inputs.adapter,
            workspace: root,
            sources,
            packet,
            targets,
        })
    })
    .await??;
    match approval {
        None => {
            let plan = tokio::task::spawn_blocking(move || request.preview(&cancel)).await??;
            print_json(&plan)?;
        }
        Some(approval) => {
            let signal_token = cancel.clone();
            let signal = tokio::spawn(async move {
                if tokio::signal::ctrl_c().await.is_ok() {
                    signal_token.cancel();
                }
            });
            let execution = request.execute(&approval, &cancel).await;
            signal.abort();
            let execution = execution?;
            print_json(&execution)?;
            ensure!(
                execution.failure.is_none(),
                "delivery stopped; see the step outcome"
            );
        }
    }
    Ok(())
}

async fn run_lifecycle(
    inputs: LifecycleInputs,
    operation: lifecycle::Operation,
    options: Options,
) -> Result<()> {
    let directory = env::current_dir()?;
    let approval = inputs.approve.clone();
    let request = tokio::task::spawn_blocking(move || {
        ensure!(
            operation == lifecycle::Operation::Launch || inputs.model.is_none(),
            "model selection applies to launch"
        );
        let workspace =
            discover_workspace_with(&directory, options.directory.as_deref(), options.backend)?;
        let sources = Sources::new(options, &workspace.root)?;
        Ok::<_, anyhow::Error>(lifecycle::Request {
            workspace,
            sources,
            operation,
            adapter: inputs.adapter,
            agent: inputs.agent,
            model: inputs.model,
        })
    })
    .await??;
    let cancel = CancellationToken::new();
    if let Some(approval) = approval {
        let signal_token = cancel.clone();
        let signal = tokio::spawn(async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                signal_token.cancel();
            }
        });
        let receipt = request.execute(&approval, &cancel).await;
        signal.abort();
        print_json(&receipt?)
    } else {
        let preview = tokio::task::spawn_blocking(move || request.preview(&cancel)).await??;
        print_json(&preview)
    }
}

fn print_json(value: &impl serde::Serialize) -> Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer_pretty(&mut out, value)?;
    writeln!(out)?;
    Ok(())
}
