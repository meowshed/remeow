use std::{
    env,
    io::{self, Write},
};

use anyhow::{Context, Result};
use clap::{Args, Subcommand};
use remeow::{
    config::{Options, Sources},
    store::Store,
    vcs::{
        VcsBackend, display_path,
        git::GitBackend,
        snapshot::{CaptureRequest, SnapshotChange, delta},
    },
};
use tokio_util::sync::CancellationToken;

#[derive(Args)]
pub(crate) struct StateArgs {
    /// Select a named review session in this worktree.
    #[arg(long, default_value = "default")]
    session: String,
    #[command(subcommand)]
    action: StateAction,
}

#[derive(Subcommand)]
enum StateAction {
    /// Report session state, retained snapshots and storage use.
    Status,
    /// Capture the current working tree without starting a handoff.
    Capture {
        /// Select the initial immutable baseline (default HEAD).
        #[arg(long)]
        base: Option<String>,
    },
    /// Compare a retained snapshot with the current working tree.
    Diff {
        /// Snapshot ID. Defaults to the latest successful handoff.
        id: Option<i64>,
    },
    /// Protect a retained snapshot from automatic pruning.
    Pin { id: i64 },
    /// Remove explicit retention protection.
    Unpin { id: i64 },
    /// Prune eligible history to the specified limits.
    Prune {
        #[arg(long)]
        snapshots: Option<u32>,
        #[arg(long)]
        blob_bytes: Option<u64>,
    },
}

pub(crate) fn run(args: StateArgs, options: Options) -> Result<()> {
    let backend = GitBackend;
    let workspace = backend
        .discover(&env::current_dir()?)?
        .context("no Git worktree found")?;
    let cancel = CancellationToken::new();
    let settings = Sources::new(options, &workspace.root)?.load(&workspace.root, &cancel)?;
    let mut budget = settings.storage.retention;
    if let StateAction::Prune {
        snapshots,
        blob_bytes,
    } = &args.action
    {
        budget.snapshots = snapshots.unwrap_or(budget.snapshots);
        budget.blob_bytes = blob_bytes.unwrap_or(budget.blob_bytes);
    }
    let mut store = Store::open_with_retention(&workspace, budget)?;
    let session_id = args.session.as_str();
    let mut output = io::stdout().lock();
    match args.action {
        StateAction::Status => {
            if let Some(session) = store.session(session_id)? {
                writeln!(
                    output,
                    "Session {:?}, base {:?}",
                    session.id, session.baseline.label
                )?;
                for snapshot in store.snapshots(session_id)? {
                    let pinned = if snapshot.pinned { " (pinned)" } else { "" };
                    writeln!(output, "Snapshot {}{}", snapshot.id, pinned)?;
                }
                for pending in store.pending_packets(session_id)? {
                    let state = pending.latest_attempt.as_ref().map(|attempt| attempt.state);
                    writeln!(
                        output,
                        "Pending packet {:?} for snapshot {} ({state:?})",
                        pending.packet.content().packet_id,
                        pending.snapshot_id
                    )?;
                }
                for mutation in store.mutations(session_id)? {
                    writeln!(output, "Mutation {:?}: {:?}", mutation.id, mutation.state)?;
                }
                match store.previous_iteration(session_id)? {
                    Some(id) => writeln!(output, "Previous successful iteration: {id}")?,
                    None => writeln!(output, "No successful handoff yet")?,
                }
            } else {
                writeln!(output, "No saved session {:?}", session_id)?;
            }
            storage_stats(&store, &mut output)?;
        }
        StateAction::Capture { base } => {
            if base.is_some() || store.session(session_id)?.is_none() {
                let base = backend.resolve_base(&workspace, base.as_deref().unwrap_or("HEAD"))?;
                store.open_session(session_id, &base)?;
            }
            let capture = store.capture(&backend, session_id, settings.storage.capture, &cancel)?;
            writeln!(output, "Captured snapshot {}", capture.snapshot.id)?;
            for id in capture.pruned {
                writeln!(output, "Pruned snapshot {id}")?;
            }
        }
        StateAction::Diff { id } => {
            let Some(id) = id.or(store.previous_iteration(session_id)?) else {
                writeln!(
                    output,
                    "No successful handoff yet. Supply a retained snapshot ID to compare."
                )?;
                return Ok(());
            };
            let saved = store.snapshot(session_id, id)?;
            let retained_paths = saved.manifest.keys().cloned().collect();
            let current = store.observe(
                &backend,
                &CaptureRequest {
                    baseline: None,
                    retained_paths: &retained_paths,
                    limits: settings.storage.capture,
                },
                &cancel,
            )?;
            let changes = delta(&saved.manifest, &current);
            if changes.is_empty() {
                writeln!(output, "No changes since snapshot {id}")?;
            }
            for (path, change) in changes {
                let label = match change {
                    SnapshotChange::Added => "A",
                    SnapshotChange::Deleted => "D",
                    SnapshotChange::Modified => "M",
                };
                writeln!(output, "{label} {}", display_path(path))?;
            }
        }
        StateAction::Pin { id } => store.set_pinned(session_id, id, true)?,
        StateAction::Unpin { id } => store.set_pinned(session_id, id, false)?,
        StateAction::Prune { .. } => {
            for id in store.prune()? {
                writeln!(output, "Pruned snapshot {id}")?;
            }
            storage_stats(&store, &mut output)?;
        }
    }
    Ok(())
}

fn storage_stats(store: &Store, output: &mut impl Write) -> Result<()> {
    let stats = store.stats()?;
    writeln!(
        output,
        "{} snapshots, {} manifest entries, {} unique blobs ({} bytes)",
        stats.snapshots, stats.manifest_rows, stats.unique_blobs, stats.blob_bytes,
    )?;
    Ok(())
}
