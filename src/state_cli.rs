use std::{
    env,
    io::{self, Write},
};

use anyhow::{Context, Result};
use clap::{Args, Subcommand};
use remeow::{
    config::{Options, Sources},
    store::Store,
    vcs::{ChangeKind, VcsBackend, checkpoint, display_path, git::GitBackend},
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
        /// Display name for the durable checkpoint.
        #[arg(long)]
        name: Option<String>,
    },
    /// Compare a retained snapshot with the current working tree.
    Diff {
        /// Snapshot ID. Defaults to the latest successful handoff.
        id: Option<i64>,
    },
    /// Show the scope and coverage stored with a checkpoint.
    Scope { id: i64 },
    /// List file observations from configured foreground editor windows.
    EditorWindows,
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
                    if let Some(metadata) = store.checkpoint_metadata(session_id, snapshot.id)? {
                        writeln!(
                            output,
                            "Snapshot {}{} · {} · {} included, {} excluded",
                            snapshot.id,
                            pinned,
                            metadata.label,
                            metadata.coverage.included,
                            metadata.coverage.excluded
                        )?;
                    } else {
                        writeln!(output, "Snapshot {}{}", snapshot.id, pinned)?;
                    }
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
        StateAction::Capture { base, name } => {
            if base.is_some() || store.session(session_id)?.is_none() {
                let base = backend.resolve_base(&workspace, base.as_deref().unwrap_or("HEAD"))?;
                store.open_session(session_id, &base)?;
            }
            let observation = checkpoint::capture(
                &workspace,
                &settings.storage.scope,
                settings.storage.capture,
                &cancel,
            )?;
            let capture = store.save_checkpoint(
                session_id,
                &observation,
                name.as_deref().unwrap_or("Manual checkpoint"),
                settings.storage.capture,
            )?;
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
            let comparison = store.compare_checkpoint(
                session_id,
                id,
                &settings.storage.scope,
                settings.storage.capture,
                &cancel,
            )?;
            let changes = comparison.comparison.changes;
            if changes.is_empty() {
                writeln!(output, "No changes since snapshot {id}")?;
            }
            for change in changes {
                if let Some(source) = change.renamed_from {
                    writeln!(
                        output,
                        "R {} → {}",
                        display_path(&source),
                        display_path(&change.path)
                    )?;
                    continue;
                }
                let label = match change.kind {
                    ChangeKind::Added => "A",
                    ChangeKind::Deleted => "D",
                    ChangeKind::Modified => "M",
                    _ => "?",
                };
                writeln!(output, "{label} {}", display_path(&change.path))?;
            }
        }
        StateAction::Scope { id } => {
            store.snapshot_info(session_id, id)?;
            let metadata = store
                .checkpoint_metadata(session_id, id)?
                .context("this snapshot predates recorded checkpoint scope")?;
            writeln!(
                output,
                "{} · {} included, {} excluded",
                metadata.label, metadata.coverage.included, metadata.coverage.excluded
            )?;
            for path in metadata.policy.scope.include {
                writeln!(
                    output,
                    "Include {}",
                    display_path(std::path::Path::new(&path))
                )?;
            }
            for path in metadata.policy.scope.exclude {
                writeln!(
                    output,
                    "Exclude {}",
                    display_path(std::path::Path::new(&path))
                )?;
            }
            for path in metadata.coverage.examples {
                writeln!(output, "Excluded {}", path.display())?;
            }
        }
        StateAction::EditorWindows => {
            for window in store.editor_windows(session_id)? {
                writeln!(
                    output,
                    "Observed {} during editor window · #{} → #{}",
                    display_path(&window.path),
                    window.before,
                    window.after
                )?;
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
