// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    env,
    fs::File,
    io::{self, Read, Write},
    path::PathBuf,
};

use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use remeow::{
    config::{Options, Sources},
    packet::{Reference, ReferenceKind, RepoPath},
    store::Store,
    vcs::{ChangeKind, checkpoint, counted, display_path},
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

#[derive(Args)]
pub(crate) struct StateArgs {
    /// Select a named review session in this worktree.
    #[arg(long, global = true, default_value = "default")]
    session: String,
    /// Print a versioned JSON result.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    action: StateAction,
}

#[derive(Subcommand)]
enum StateAction {
    /// Show the saved review, its checkpoints and the storage they use.
    Status,
    /// Read the review progress, comments and unread threads without the interface.
    Review {
        #[arg(long, conflicts_with = "checkpoint")]
        base: Option<String>,
        #[arg(long)]
        checkpoint: Option<i64>,
        /// Show the saved lines and the messages of one thread.
        #[arg(long)]
        thread: Option<i64>,
    },
    /// Save a checkpoint of the files without sending a review.
    Capture {
        /// Compare with this revision (default HEAD).
        #[arg(long)]
        base: Option<String>,
        /// Name of the checkpoint.
        #[arg(long)]
        name: Option<String>,
    },
    /// Compare a checkpoint with the files on disk.
    Diff {
        /// Checkpoint ID. Without it, the last sent review.
        id: Option<i64>,
    },
    /// Show which files a checkpoint includes.
    Scope { id: i64 },
    /// List file changes seen while an editor was open.
    EditorWindows,
    /// Keep a checkpoint when old ones are removed.
    Pin { id: i64 },
    /// Let a checkpoint be removed again.
    Unpin { id: i64 },
    /// Show or change the links of this review.
    References {
        #[command(subcommand)]
        action: ReferenceAction,
    },
    /// Remove old checkpoints down to these limits.
    Prune {
        #[arg(long)]
        snapshots: Option<u32>,
        #[arg(long)]
        blob_bytes: Option<u64>,
    },
}

#[derive(Subcommand)]
enum ReferenceAction {
    /// List the saved links.
    List,
    /// Add or replace one link from a JSON file (or - for stdin).
    Put { file: PathBuf },
    /// Remove one link by kind and ID.
    Remove { kind: String, id: String },
}

pub(crate) fn run(args: StateArgs, options: Options) -> Result<()> {
    let cancel = CancellationToken::new();
    let (workspace, settings) = Sources::session_workspace(options, &env::current_dir()?, &cancel)?;
    let backend = workspace.backend();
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
    let structured = args.json;
    let scope = store.packet_workspace();
    match args.action {
        StateAction::Status if structured => {
            let session = store.session(session_id)?;
            let baseline = session.as_ref().map(|session| &session.baseline);
            let iteration = store.previous_iteration(session_id)?;
            let snapshots = store.snapshots(session_id)?;
            let handoffs = store.queued_handoffs(session_id)?;
            return report(
                &mut output,
                &scope,
                session_id,
                "status",
                json!({
                    "saved": session.is_some(),
                    "baseline": baseline,
                    "previous_iteration": iteration,
                    "snapshots": snapshots,
                    "handoffs": handoffs,
                    "storage": store.stats()?,
                }),
            );
        }
        StateAction::Status => {
            if let Some(session) = store.session(session_id)? {
                writeln!(
                    output,
                    "Review {:?}, compared with {:?}",
                    session.id, session.baseline.label
                )?;
                for snapshot in store.snapshots(session_id)? {
                    let pinned = if snapshot.pinned { " (kept)" } else { "" };
                    if let Some(metadata) = store.checkpoint_metadata(session_id, snapshot.id)? {
                        writeln!(
                            output,
                            "Checkpoint {}{} · {} · {}, {} left out",
                            snapshot.id,
                            pinned,
                            metadata.label,
                            counted(metadata.coverage.included, "file"),
                            metadata.coverage.excluded
                        )?;
                    } else if snapshot.editor_image {
                        writeln!(
                            output,
                            "Checkpoint {}{} · one file, saved by an editor",
                            snapshot.id, pinned
                        )?;
                    } else {
                        writeln!(output, "Checkpoint {}{}", snapshot.id, pinned)?;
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
                    writeln!(
                        output,
                        "Change on disk {:?}: {:?}",
                        mutation.id, mutation.state
                    )?;
                }
                match store.previous_iteration(session_id)? {
                    Some(id) => writeln!(output, "Last sent review: checkpoint {id}")?,
                    None => writeln!(output, "No review sent yet")?,
                }
            } else {
                writeln!(output, "No saved review {:?}", session_id)?;
            }
            storage_stats(&store, &mut output)?;
        }
        StateAction::Review {
            base,
            checkpoint,
            thread,
        } => {
            if let Some(thread) = thread {
                let conversation = store.conversation(session_id, thread)?;
                if structured {
                    return report(
                        &mut output,
                        &scope,
                        session_id,
                        "review_thread",
                        json!({
                            "thread": conversation.thread,
                            "messages": conversation.lines.iter().map(|line| json!({"message": line.message, "receipt": line.receipt, "unstructured": line.unstructured, "artifacts": line.artifacts})).collect::<Vec<_>>(),
                        }),
                    );
                }
                writeln!(
                    output,
                    "Thread {} ({:?})",
                    conversation.thread.id, conversation.thread.state
                )?;
                for (label, anchor) in [
                    ("First at", conversation.thread.original_anchor.as_ref()),
                    ("Now at", conversation.thread.confirmed_anchor.as_ref()),
                ] {
                    if let Some(anchor) = anchor {
                        write_anchor(&mut output, label, &anchor.location)?;
                    }
                }
                for line in conversation.lines {
                    let author = line
                        .message
                        .agent_binding_id
                        .map_or_else(|| "You".into(), |id| format!("Agent {id}"));
                    writeln!(output, "Message {} · {author}", line.message.id)?;
                    write_body(&mut output, &line.message.body)?;
                    if let Some(receipt) = line.receipt {
                        writeln!(
                            output,
                            "Sent {} · {}",
                            receipt.delivery_id,
                            if receipt.acknowledged {
                                "received"
                            } else {
                                "not received yet"
                            }
                        )?;
                    }
                }
                return Ok(());
            }
            let comparison = if let Some(id) = checkpoint {
                store
                    .compare_checkpoint(
                        session_id,
                        id,
                        &settings.storage.scope,
                        settings.storage.capture,
                        &cancel,
                    )?
                    .comparison
            } else {
                let baseline = if let Some(base) = base {
                    backend.resolve_base(&workspace, &base)?
                } else if let Some(session) = store.session(session_id)? {
                    session.baseline
                } else {
                    backend.resolve_base(&workspace, "HEAD")?
                };
                backend.compare(&workspace, &baseline, &cancel)?
            };
            let review =
                remeow::review_summary::summarize(&store, session_id, &comparison, &cancel)?;
            if structured {
                return report(
                    &mut output,
                    &scope,
                    session_id,
                    "review",
                    json!({"checkpoint": checkpoint, "summary": review}),
                );
            }
            writeln!(output, "Folder {}", display_path(&workspace.root))?;
            writeln!(
                output,
                "Compared with {} · {}",
                remeow::vcs::display_text(&review.baseline.label),
                review
                    .baseline
                    .revision
                    .as_ref()
                    .map_or("empty", |revision| &revision.id)
            )?;
            if let Some(id) = checkpoint {
                writeln!(output, "Checkpoint #{id} → disk")?;
            }
            writeln!(
                output,
                "Files on disk · revision {}",
                review
                    .revision
                    .as_ref()
                    .map_or("unknown", |revision| &revision.id)
            )?;
            writeln!(
                output,
                "Accepted {} of {}, {} of {}; {} cannot be shown",
                review.reviewed_files,
                counted(review.files.len(), "file"),
                review.reviewed_hunks,
                counted(review.hunks, "change"),
                review.unavailable_files
            )?;
            for file in review.files {
                writeln!(
                    output,
                    "{} {} +{} -{}{}{}",
                    file.kind,
                    file.path.display(),
                    file.added,
                    file.removed,
                    if file.reviewed { " [accepted]" } else { "" },
                    if file.incomplete { " [incomplete]" } else { "" }
                )?;
            }
            for comment in review.directives {
                writeln!(
                    output,
                    "Comment {} ({:?}){}",
                    comment.id,
                    comment.status,
                    if comment.attached && !comment.rewritten {
                        ""
                    } else {
                        " [code changed]"
                    }
                )?;
                write_anchor(&mut output, "At", &comment.anchor)?;
                write_body(&mut output, &comment.instruction)?;
            }
            for thread in review.threads {
                writeln!(
                    output,
                    "Thread {} ({:?}) · {} unread · state review --thread {}",
                    thread.thread.id, thread.thread.state, thread.unread, thread.thread.id
                )?;
                if let Some(anchor) = thread.thread.confirmed_anchor {
                    write_anchor(&mut output, "At", &anchor.location)?;
                }
            }
            if let Some((id, outcome)) = review.latest_round {
                writeln!(output, "Last answer #{id} · {}", outcome.verdict.label())?;
                write_body(&mut output, &outcome.summary)?;
            }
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
            if structured {
                return report(&mut output, &scope, session_id, "capture", json!(capture));
            }
            writeln!(output, "Saved checkpoint {}", capture.snapshot.id)?;
            for id in capture.pruned {
                writeln!(output, "Removed checkpoint {id}")?;
            }
        }
        StateAction::Diff { id } => {
            let Some(id) = id.or(store.previous_iteration(session_id)?) else {
                if structured {
                    return report(
                        &mut output,
                        &scope,
                        session_id,
                        "diff",
                        json!({
                            "snapshot_id": null, "changes": [],
                        }),
                    );
                }
                writeln!(
                    output,
                    "No review sent yet. Give the ID of a checkpoint to compare with."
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
            if structured {
                let changes = changes.iter().map(|change| -> Result<_> {
                    let path = RepoPath::from_relative(&change.path)?;
                    let from = change.renamed_from.as_deref().map(RepoPath::from_relative).transpose()?;
                    Ok(json!({"path": path, "renamed_from": from, "kind": change_kind(change.kind)}))
                }).collect::<Result<Vec<_>>>()?;
                return report(
                    &mut output,
                    &scope,
                    session_id,
                    "diff",
                    json!({
                        "snapshot_id": id, "changes": changes, "coverage": comparison.coverage,
                    }),
                );
            }
            if changes.is_empty() {
                writeln!(output, "No changes since checkpoint {id}")?;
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
            let snapshot = store.snapshot_info(session_id, id)?;
            ensure!(
                !snapshot.editor_image,
                "this checkpoint has one file, saved by an editor; see state editor-windows"
            );
            let metadata = store
                .checkpoint_metadata(session_id, id)?
                .context("this checkpoint does not say which files it includes")?;
            if structured {
                return report(
                    &mut output,
                    &scope,
                    session_id,
                    "scope",
                    json!({
                        "snapshot_id": id, "metadata": metadata,
                    }),
                );
            }
            writeln!(
                output,
                "{} · {}, {} left out",
                metadata.label,
                counted(metadata.coverage.included, "file"),
                metadata.coverage.excluded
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
                writeln!(output, "Left out {}", path.display())?;
            }
        }
        StateAction::EditorWindows => {
            let windows = store.editor_windows(session_id)?;
            if structured {
                let windows = windows
                    .iter()
                    .map(|window| -> Result<_> {
                        Ok(json!({"before": window.before, "after": window.after,
                              "path": RepoPath::from_relative(&window.path)?}))
                    })
                    .collect::<Result<Vec<_>>>()?;
                return report(
                    &mut output,
                    &scope,
                    session_id,
                    "editor_windows",
                    json!(windows),
                );
            }
            for window in windows {
                writeln!(
                    output,
                    "{} changed while an editor was open · checkpoint {} → {}",
                    display_path(&window.path),
                    window.before,
                    window.after
                )?;
            }
        }
        action @ (StateAction::Pin { id } | StateAction::Unpin { id }) => {
            let pinned = matches!(action, StateAction::Pin { .. });
            store.set_pinned(session_id, id, pinned)?;
            if structured {
                return report(
                    &mut output,
                    &scope,
                    session_id,
                    "pin",
                    json!({
                        "snapshot_id": id, "pinned": pinned,
                    }),
                );
            }
        }
        StateAction::Prune { .. } => {
            let pruned = store.prune()?;
            if structured {
                return report(
                    &mut output,
                    &scope,
                    session_id,
                    "prune",
                    json!({
                        "pruned": pruned, "storage": store.stats()?,
                    }),
                );
            }
            for id in pruned {
                writeln!(output, "Removed checkpoint {id}")?;
            }
            storage_stats(&store, &mut output)?;
        }
        StateAction::References { action } => {
            match action {
                ReferenceAction::List => {}
                ReferenceAction::Put { file } => {
                    let input: Box<dyn Read> = if file.as_os_str() == "-" {
                        Box::new(io::stdin())
                    } else {
                        Box::new(File::open(&file)?)
                    };
                    const MAX_REFERENCE_BYTES: usize = 32 * 1024;
                    let mut data = Vec::new();
                    input
                        .take(MAX_REFERENCE_BYTES as u64 + 1)
                        .read_to_end(&mut data)?;
                    ensure!(
                        data.len() <= MAX_REFERENCE_BYTES,
                        "the link is larger than 32 KiB"
                    );
                    let reference: Reference =
                        serde_json::from_slice(&data).context("read the link")?;
                    store.put_reference(session_id, reference)?;
                }
                ReferenceAction::Remove { kind, id } => {
                    let kind: ReferenceKind =
                        serde_json::from_value(json!(kind)).context("unknown kind of link")?;
                    store.remove_reference(session_id, kind, &id)?;
                }
            }
            let references = store.references(session_id)?;
            if structured {
                return report(
                    &mut output,
                    &scope,
                    session_id,
                    "references",
                    json!(references),
                );
            }
            for reference in references {
                writeln!(
                    output,
                    "{} {} · {}",
                    reference.kind.label(),
                    reference.id,
                    reference.label
                )?;
            }
        }
    }
    Ok(())
}

fn storage_stats(store: &Store, output: &mut impl Write) -> Result<()> {
    let stats = store.stats()?;
    writeln!(
        output,
        "{} checkpoints, {} file entries, {} file contents ({} bytes)",
        stats.snapshots, stats.manifest_rows, stats.unique_blobs, stats.blob_bytes,
    )?;
    Ok(())
}

fn write_body(output: &mut impl Write, body: &str) -> io::Result<()> {
    for line in body.lines() {
        writeln!(output, "  {}", remeow::vcs::display_text(line))?;
    }
    Ok(())
}

fn write_anchor(
    output: &mut impl Write,
    label: &str,
    location: &remeow::packet::Location,
) -> io::Result<()> {
    writeln!(
        output,
        "{label}: {} {:?} {}",
        location.path.display(),
        location.side,
        location.range.map_or_else(String::new, |range| format!(
            "{}-{}",
            range.start, range.end
        ))
    )?;
    writeln!(
        output,
        "  Version {}",
        remeow::vcs::display_text(&location.source_generation)
    )?;
    if let Some(excerpt) = &location.excerpt {
        write_body(output, excerpt)?;
    }
    Ok(())
}

fn report(
    output: &mut impl Write,
    workspace: &remeow::packet::WorkspaceScope,
    session: &str,
    result: &str,
    data: Value,
) -> Result<()> {
    writeln!(
        output,
        "{}",
        json!({
            "version": 1, "workspace": workspace, "session_id": session, "result": result, "data": data,
        })
    )?;
    Ok(())
}

fn change_kind(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Added => "added",
        ChangeKind::Deleted => "deleted",
        ChangeKind::Modified => "modified",
        ChangeKind::Renamed => "renamed",
        ChangeKind::Copied => "copied",
        ChangeKind::Conflict => "conflict",
        ChangeKind::Unavailable => "unavailable",
        ChangeKind::IndexOnly => "index_only",
    }
}
