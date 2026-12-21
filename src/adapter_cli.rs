use std::{
    env,
    fs::File,
    io::{self, Write},
    path::PathBuf,
};

use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use remeow::{
    adapter::{Request, read_targets},
    config::{Options, Sources, workspace_root},
    packet::ReviewPacket,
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

pub(crate) async fn run(args: AdapterArgs, options: Options) -> Result<()> {
    let (inputs, approval) = match args.action {
        Action::Preview(inputs) => (inputs, None),
        Action::Execute { inputs, approve } => (inputs, Some(approve)),
    };
    let cancel = CancellationToken::new();
    let request = tokio::task::spawn_blocking(move || {
        let root = workspace_root(&env::current_dir()?)?;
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

fn print_json(value: &impl serde::Serialize) -> Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer_pretty(&mut out, value)?;
    writeln!(out)?;
    Ok(())
}
