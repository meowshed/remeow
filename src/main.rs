// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

mod adapter_cli;
mod agent_cli;
mod comments_cli;
mod handoff_cli;
mod setup_cli;
mod state_cli;

use std::{
    fs::File,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

use clap::{Parser, Subcommand};
use remeow::config::{Options, Sources, workspace_root};
use remeow::packet::{
    PROTECTION_SCHEMA, PROTECTION_SCHEMA_VERSION, REFERENCE_SCHEMA, REFERENCE_SCHEMA_VERSION,
    ReviewPacket, SCHEMA, SCHEMA_VERSION,
};
use tokio_util::sync::CancellationToken;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Name an independent persistent reviewer view.
    #[arg(long, global = true)]
    view: Option<String>,
    /// Path to a user config.star file.
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// Open PATH explicitly as a filesystem review workspace.
    #[arg(long, global = true)]
    directory: Option<PathBuf>,
    /// Select a Git worktree explicitly for this invocation.
    #[arg(long, global = true, conflicts_with = "directory")]
    workspace: Option<PathBuf>,
    /// Select a repository backend. Auto prefers Jujutsu in a colocated worktree.
    #[arg(
        long = "vcs",
        global = true,
        env = "REMEOW_VCS",
        default_value = "auto"
    )]
    backend: String,
    /// Load .remeow/config.star from this invocation's worktree.
    #[arg(long, global = true)]
    trust_workspace_config: bool,
    /// Override the configured Leader key.
    #[arg(long, global = true)]
    leader: Option<String>,
    /// Choose the key set: vim or classic.
    #[arg(long, global = true, value_name = "SET")]
    keys: Option<remeow::config::KeySet>,
    /// Keep terminal mouse capture disabled.
    #[arg(long, global = true)]
    no_mouse: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Preview or execute a user-scripted delivery.
    Adapter(adapter_cli::AdapterArgs),
    /// Inspect or connect a concrete agent instance.
    Agent(agent_cli::AgentArgs),
    /// Install or diagnose integration pieces for supported agents.
    Agents(setup_cli::SetupArgs),
    /// Read and post review thread messages for a bound agent.
    Comments(comments_cli::CommentArgs),
    /// Preview, publish or consume a durable review handoff.
    Handoff(handoff_cli::HandoffArgs),
    /// Capture and inspect durable worktree review state.
    State(state_cli::StateArgs),
    /// Validate or inspect the effective Starlark configuration.
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Inspect or approve a configured repository backend.
    Vcs {
        #[command(subcommand)]
        action: VcsAction,
    },
    /// Manage shared local reviewer services.
    Daemon {
        #[command(subcommand)]
        action: DaemonAction,
    },
    /// Inspect portable review packets without a terminal UI.
    Packet {
        #[command(subcommand)]
        action: PacketAction,
    },
}

#[derive(Subcommand)]
enum DaemonAction {
    /// Start the shared daemon.
    Start,
    /// Show the daemon and current subscriptions.
    Status,
    /// Stop the shared daemon.
    Stop,
    #[command(hide = true)]
    Serve {
        #[arg(long)]
        idle: bool,
    },
}

#[derive(Subcommand)]
enum ConfigAction {
    Check,
    Show,
    /// Print the path to the user-owned configuration for the current project.
    ProjectPath,
    /// Review and remember trust for the current .remeow contents.
    Trust,
    /// Forget remembered trust for this project and its linked worktrees.
    Untrust,
}

#[derive(Subcommand)]
enum VcsAction {
    /// Validate the provider and inspect its workspace-scoped read profiles.
    Doctor {
        backend: String,
        /// Apply the approval token printed by a previous inspection.
        #[arg(long)]
        approve: Option<String>,
    },
}

#[derive(Subcommand)]
enum PacketAction {
    /// Print the supported JSON Schema to stdout.
    Schema {
        /// Select the version written by the packet producer.
        #[arg(long, default_value_t = SCHEMA_VERSION)]
        version: u32,
    },
    /// Validate a JSON packet read from a file or stdin.
    Check { file: Option<PathBuf> },
    /// Render a JSON packet read from a file or stdin as Markdown.
    Markdown { file: Option<PathBuf> },
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Some(path) = &cli.workspace
        && let Err(error) = std::env::set_current_dir(path)
    {
        eprintln!(
            "remeow: cannot enter workspace {}: {error}",
            remeow::vcs::display_path(path)
        );
        return ExitCode::FAILURE;
    }
    let options = Options {
        view: cli.view,
        explicit_workspace: cli.workspace.is_some(),
        user_config: cli.config,
        directory: cli.directory,
        backend: match cli.backend.parse() {
            Ok(choice) => choice,
            Err(error) => clap::Error::raw(clap::error::ErrorKind::InvalidValue, error).exit(),
        },
        trust_workspace_config: cli.trust_workspace_config,
        leader: cli.leader,
        keys: cli.keys,
        remembered_keys: remeow::config::KeySet::remembered(),
        no_mouse: cli.no_mouse,
    };
    let result = match cli.command {
        Some(Command::Adapter(args)) => adapter_cli::run(args, options).await,
        Some(Command::Agent(args)) => agent_cli::run(args, options),
        Some(Command::Agents(args)) => return setup_cli::run(args).await,
        Some(Command::Comments(args)) => return comments_cli::run(args, options),
        Some(Command::Handoff(args)) => return handoff_cli::run(args, options),
        Some(Command::State(args)) => state_cli::run(args, options),
        Some(Command::Config { action }) => config(options, action),
        Some(Command::Vcs {
            action: VcsAction::Doctor { backend, approve },
        }) => std::env::current_dir()
            .map_err(anyhow::Error::from)
            .and_then(|cwd| {
                let result = Sources::vcs_doctor(
                    options,
                    &cwd,
                    &backend,
                    approve.as_deref(),
                    &CancellationToken::new(),
                )?;
                writeln!(
                    io::stdout().lock(),
                    "{}",
                    serde_json::to_string_pretty(&result)?
                )?;
                Ok(())
            }),
        Some(Command::Packet { action }) => packet(action),
        Some(Command::Daemon { action }) => match action {
            DaemonAction::Start => remeow::daemon::start(),
            DaemonAction::Status => remeow::daemon::status(),
            DaemonAction::Stop => remeow::daemon::stop(),
            DaemonAction::Serve { idle } => remeow::daemon::serve(idle).await,
        },
        None => remeow::run_with_config(options).await.map_err(Into::into),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("remeow: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn packet(action: PacketAction) -> anyhow::Result<()> {
    let read = |file: Option<PathBuf>| match file {
        Some(path) if path.as_os_str() != "-" => ReviewPacket::read_json(File::open(path)?),
        _ => ReviewPacket::read_json(io::stdin().lock()),
    };
    let mut output = io::stdout().lock();
    match action {
        PacketAction::Schema { version } => {
            let schema = match version {
                SCHEMA_VERSION => SCHEMA,
                PROTECTION_SCHEMA_VERSION => PROTECTION_SCHEMA,
                REFERENCE_SCHEMA_VERSION => REFERENCE_SCHEMA,
                _ => anyhow::bail!("unsupported packet schema version {version}"),
            };
            output.write_all(schema.as_bytes())?;
        }
        PacketAction::Check { file } => {
            read(file)?;
            writeln!(output, "Review packet is valid")?;
        }
        PacketAction::Markdown { file } => {
            let packet = read(file)?;
            output.write_all(packet.to_markdown().as_bytes())?;
        }
    }
    Ok(())
}

fn config(options: Options, action: ConfigAction) -> anyhow::Result<()> {
    let directory = std::env::current_dir()?;
    let root = if let Some(path) = &options.directory {
        path.canonicalize()?
    } else {
        workspace_root(&directory).unwrap_or(directory)
    };
    let plain = options.directory.is_some();
    let sources = Sources::new(options, &root)?;
    if matches!(action, ConfigAction::ProjectPath) {
        let path = sources.project_config_path(&root)?.ok_or_else(|| {
            anyhow::anyhow!("set XDG_CONFIG_HOME or HOME to locate project configuration")
        })?;
        writeln!(io::stdout().lock(), "{}", remeow::vcs::display_path(&path))?;
        return Ok(());
    }
    match action {
        ConfigAction::Trust => {
            let review = sources.review_trust(&root, plain, &CancellationToken::new())?;
            let mut output = io::stdout().lock();
            write!(output, "{review}")?;
            review.decide(true)?;
            writeln!(
                output,
                "Trusted. ReMeow will ask again when a file in .remeow changes."
            )?;
            return Ok(());
        }
        ConfigAction::Untrust => {
            println!(
                "{}",
                if sources.forget_trust(&root, plain)? {
                    "Removed remembered trust"
                } else {
                    "No remembered trust for this project"
                }
            );
            return Ok(());
        }
        _ => {}
    }
    let settings = sources.load(&root, &CancellationToken::new())?;
    if sources.needs_trust(&root, plain) {
        eprintln!("remeow: {}", remeow::config::UNTRUSTED_NOTICE);
    }
    match action {
        ConfigAction::Check => println!("Configuration is valid"),
        ConfigAction::Show => println!("{}", serde_json::to_string_pretty(&settings.redacted())?),
        ConfigAction::ProjectPath | ConfigAction::Trust | ConfigAction::Untrust => {
            unreachable!("handled without loading configuration")
        }
    }
    Ok(())
}
