// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    env,
    io::{self, Write},
    process::ExitCode,
};

use anyhow::Result;
use clap::{Args, Subcommand};
use remeow::adapter::setup::{Preset, Scope, Setup};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

#[derive(Args)]
pub(crate) struct SetupArgs {
    /// Emit one versioned JSON result.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// List current setup and ownership records for supported presets.
    List {
        #[arg(long, value_enum, default_value = "user")]
        scope: Scope,
    },
    /// Install or reconcile the ReMeow pieces of an installed agent.
    Install {
        #[arg(value_enum)]
        preset: Preset,
        #[arg(long, value_enum)]
        scope: Scope,
        #[arg(long)]
        dry_run: bool,
        /// OpenCode loopback endpoint used by its pickup command.
        #[arg(long, default_value = "http://127.0.0.1:4096")]
        server: String,
    },
    /// Inspect provider tooling, setup ownership and the current binding.
    Doctor {
        #[arg(value_enum)]
        preset: Preset,
        #[arg(long, value_enum, default_value = "user")]
        scope: Scope,
    },
    /// Remove unchanged material owned by ReMeow.
    Uninstall {
        #[arg(value_enum)]
        preset: Preset,
        #[arg(long, value_enum)]
        scope: Scope,
        #[arg(long)]
        dry_run: bool,
    },
}

pub(crate) async fn run(args: SetupArgs) -> ExitCode {
    let json = args.json;
    let result = execute(args.action).await.and_then(|(result, ok)| {
        let mut output = io::stdout().lock();
        if json {
            serde_json::to_writer(&mut output, &result)?;
            writeln!(output)?;
        } else {
            print_text(&mut output, &result)?;
        }
        Ok(ok)
    });
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!(
                "remeow agents: {}",
                remeow::vcs::display_text(&format!("{error:#}"))
            );
            if json {
                let report = json!({"version":1,"result":"error","message":format!("{error:#}")});
                let _ = writeln!(io::stdout().lock(), "{report}");
            }
            ExitCode::FAILURE
        }
    }
}

async fn execute(action: Action) -> Result<(Value, bool)> {
    let cwd = env::current_dir()?;
    match action {
        Action::List { scope } => {
            let entries = [Preset::Codex, Preset::Opencode]
                .into_iter()
                .map(|preset| Setup::new(preset, scope, &cwd)?.installed())
                .collect::<Result<Vec<_>>>()?;
            Ok((json!({"version":1,"result":"list","entries":entries}), true))
        }
        Action::Install {
            preset,
            scope,
            dry_run,
            server,
        } => Setup::new(preset, scope, &cwd)?.install(&server, dry_run),
        Action::Doctor { preset, scope } => {
            Setup::new(preset, scope, &cwd)?
                .doctor(&CancellationToken::new())
                .await
        }
        Action::Uninstall {
            preset,
            scope,
            dry_run,
        } => Setup::new(preset, scope, &cwd)?.uninstall(dry_run),
    }
}

fn print_text(output: &mut impl Write, value: &Value) -> Result<()> {
    let safe = |value: &Value| remeow::vcs::display_text(value.as_str().unwrap_or_default());
    if let Some(entries) = value["entries"].as_array() {
        for entry in entries {
            let status = if entry["pending"] == true {
                "interrupted"
            } else if entry["installed"] == true {
                "installed"
            } else {
                "available"
            };
            writeln!(
                output,
                "{} · {status} · {}",
                safe(&entry["preset"]),
                safe(&entry["root"])
            )?;
        }
        return Ok(());
    }
    writeln!(
        output,
        "{} · {} · {}",
        safe(&value["preset"]),
        safe(&value["result"]),
        safe(&value["root"])
    )?;
    if let Some(steps) = value["steps"].as_array() {
        for step in steps {
            writeln!(output, "{} {}", safe(&step["action"]), safe(&step["path"]))?;
        }
    }
    if let Some(probes) = value["probes"].as_array() {
        for probe in probes {
            writeln!(
                output,
                "{} · {} {}",
                safe(&probe["name"]),
                safe(&probe["status"]),
                probe
                    .get("path")
                    .or_else(|| probe.get("version"))
                    .or_else(|| probe.get("detail"))
                    .map_or_else(String::new, safe)
            )?;
        }
        writeln!(output, "{}", safe(&value["next"]))?;
    }
    Ok(())
}
