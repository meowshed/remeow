use std::{path::PathBuf, process::ExitCode};

use clap::{Parser, Subcommand};
use remeow::config::{Options, Sources, workspace_root};
use tokio_util::sync::CancellationToken;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Path to a user config.star file.
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// Load .remeow/config.star from this invocation's worktree.
    #[arg(long, global = true)]
    trust_workspace_config: bool,
    /// Override the configured Leader key.
    #[arg(long, global = true)]
    leader: Option<String>,
    /// Keep terminal mouse capture disabled.
    #[arg(long, global = true)]
    no_mouse: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Validate or inspect the effective Starlark configuration.
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
}

#[derive(Subcommand)]
enum ConfigAction {
    Check,
    Show,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let options = Options {
        user_config: cli.config,
        trust_workspace_config: cli.trust_workspace_config,
        leader: cli.leader,
        no_mouse: cli.no_mouse,
    };
    let result = match cli.command {
        Some(Command::Config { action }) => config(options, action),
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

fn config(options: Options, action: ConfigAction) -> anyhow::Result<()> {
    let directory = std::env::current_dir()?;
    let root = workspace_root(&directory).unwrap_or(directory);
    let sources = Sources::new(options, &root)?;
    let settings = sources.load(&root, &CancellationToken::new())?;
    match action {
        ConfigAction::Check => println!("Configuration is valid"),
        ConfigAction::Show => println!("{}", serde_json::to_string_pretty(&settings.redacted())?),
    }
    Ok(())
}
