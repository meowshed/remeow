// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    env,
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use remeow::{
    config::{Options, Sources},
    store::{
        CommentAccess, CommentCursorError, CommentEventKind, CommentPage, CommentPost,
        CommentQuery, CommentReceipt, CommentTarget, ConversationReceipt, DEFAULT_SESSION,
        GENERAL_THREAD, ImportedReply, Message, Store,
    },
    vcs::display_text,
};
use serde::Serialize;
use tokio_util::sync::CancellationToken;

const MAX_INPUT_BYTES: u64 = 128 * 1024;

#[derive(Args)]
pub(crate) struct CommentArgs {
    /// Address a review session in the current Git worktree.
    #[arg(long, global = true, default_value = DEFAULT_SESSION)]
    session: String,
    /// Verify the specific agent binding used by this invocation.
    #[arg(long, global = true)]
    binding: Option<i64>,
    /// Read the provider's explicit target observation from a file.
    #[arg(long, global = true)]
    observed: Option<PathBuf>,
    /// Print the versioned JSON response.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// List visible activity across General and published code threads.
    List(Paging),
    /// Read one visible thread using its own cursor scope.
    Show {
        #[arg(long, value_parser = thread_id)]
        thread: i64,
        #[command(flatten)]
        paging: Paging,
    },
    /// Post a JSON document or a short reply from stdin.
    Post {
        /// Read a JSON request from a file or '-' for stdin.
        #[arg(long, conflicts_with = "stdin", required_unless_present = "stdin")]
        input: Option<PathBuf>,
        /// Read a plain-text message body from stdin.
        #[arg(long, requires_all = ["thread", "id"])]
        stdin: bool,
        #[arg(long, requires = "stdin", value_parser = thread_id)]
        thread: Option<i64>,
        /// A caller-generated ID that remains stable when this request is retried.
        #[arg(long, requires = "stdin")]
        id: Option<String>,
        #[arg(long, requires = "stdin")]
        reply_to: Option<i64>,
        /// Reference a delivered chat message or review packet.
        #[arg(long, requires = "stdin")]
        delivery_id: Option<String>,
        /// Save a small local image or report. Repeat for multiple paths.
        #[arg(long = "attach")]
        attachments: Vec<PathBuf>,
        /// Reference a local output or an HTTPS or loopback HTTP address.
        #[arg(long = "artifact")]
        artifacts: Vec<String>,
        /// Bind attached evidence to a specific retained checkpoint.
        #[arg(long)]
        artifact_checkpoint: Option<i64>,
    },
    /// Read one chat delivery by its exact ID without advancing a cursor.
    Delivery { delivery_id: String },
    /// Acknowledge one queued conversation message.
    Ack { delivery_id: String },
    /// Import a bounded provider completion when a turn has no structured reply.
    ImportReply {
        #[arg(long)]
        delivery_id: String,
        #[arg(long)]
        event_id: String,
        #[arg(long, default_value = "-")]
        input: PathBuf,
    },
    /// Persist a consumed cursor for an independent agent reader.
    Checkpoint {
        #[arg(long)]
        consumer: String,
        #[arg(long)]
        cursor: String,
        #[arg(long, value_parser = thread_id)]
        thread: Option<i64>,
    },
    /// Return the current source version for an inline code comment.
    Source { path: PathBuf },
}

#[derive(Args)]
struct Paging {
    /// Return only events after this cursor.
    #[arg(long, conflicts_with = "latest")]
    after: Option<String>,
    /// Resume this reader's saved checkpoint if no explicit cursor is provided.
    #[arg(long)]
    consumer: Option<String>,
    /// Return the current cursor without replaying the earlier events.
    #[arg(long)]
    latest: bool,
    #[arg(long, default_value_t = 32)]
    limit: u32,
}

impl Paging {
    fn query(&self, thread: Option<i64>) -> CommentQuery<'_> {
        CommentQuery {
            thread,
            after: self.after.as_deref(),
            consumer: self.consumer.as_deref(),
            latest: self.latest,
            limit: self.limit,
        }
    }
}

#[derive(Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
enum Response {
    Page {
        #[serde(flatten)]
        page: CommentPage,
    },
    Posted {
        #[serde(flatten)]
        receipt: CommentReceipt,
    },
    Checkpoint {
        cursor: String,
    },
    Source {
        source_version: String,
    },
    Delivery {
        message: Message,
        receipt: ConversationReceipt,
    },
    Acknowledged {
        receipt: ConversationReceipt,
    },
    Imported {
        #[serde(flatten)]
        reply: ImportedReply,
    },
}

pub(crate) fn run(args: CommentArgs, options: Options) -> ExitCode {
    let json = args.json;
    match execute(args, options).and_then(|response| output(response, json)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let reset = error.is::<CommentCursorError>();
            let code = if reset {
                "cursor_reset"
            } else {
                "comments_error"
            };
            let message = error.to_string();
            eprintln!("remeow comments: {}", display_text(&message));
            if json {
                let error = serde_json::json!({"version": 1, "result":"error", "code": code, "message": message});
                let _ = writeln!(io::stdout().lock(), "{error}");
            }
            ExitCode::from(if reset { 3 } else { 1 })
        }
    }
}

fn execute(args: CommentArgs, options: Options) -> Result<Response> {
    let binding = args
        .binding
        .context("provide --binding ID from remeow agent status")?;
    let path = args
        .observed
        .as_deref()
        .context("provide --observed with an agent target file")?;
    ensure!(
        path.as_os_str() != "-",
        "pass --observed with a target file; stdin is available for comment input"
    );
    let observed = super::agent_cli::read_target(path)?;
    let (workspace, _) =
        Sources::session_workspace(options, &env::current_dir()?, &CancellationToken::new())?;
    let mut store = Store::open(&workspace)?;
    let access = CommentAccess {
        session: &args.session,
        binding,
        observed: &observed,
    };
    match args.action {
        Action::List(paging) => Ok(Response::Page {
            page: store.comment_page(&access, paging.query(None))?,
        }),
        Action::Show { thread, paging } => Ok(Response::Page {
            page: store.comment_page(&access, paging.query(Some(thread)))?,
        }),
        Action::Post {
            input,
            stdin,
            thread,
            id,
            reply_to,
            delivery_id,
            attachments,
            artifacts,
            artifact_checkpoint,
        } => {
            use remeow::{
                packet::RepoPath,
                store::{ArtifactInput, ArtifactSource},
            };
            let path_input = |path: &Path| -> Result<_> {
                let relative = if path.is_absolute() {
                    path.strip_prefix(&workspace.root)
                        .context("artifact must be in the bound worktree")?
                } else {
                    path
                };
                RepoPath::from_relative(relative)
            };
            let mut post = if stdin {
                CommentPost {
                    id: id.context("provide --id with --stdin")?,
                    target: CommentTarget::Thread {
                        thread: thread.context("provide --thread with --stdin")?,
                    },
                    body: String::from_utf8(read_input(Path::new("-"))?)
                        .context("comment stdin must be UTF-8")?,
                    reply_to,
                    delivery_id,
                    artifacts: Vec::new(),
                }
            } else {
                let input = input.context("use --input - for JSON on stdin")?;
                serde_json::from_slice(&read_input(&input)?)
                    .context("invalid comment JSON; provide id, target and body")?
            };
            for path in attachments {
                post.artifacts.push(ArtifactInput {
                    name: None,
                    media: None,
                    checkpoint: artifact_checkpoint,
                    source: ArtifactSource::Copy {
                        path: path_input(&path)?,
                    },
                });
            }
            for artifact in artifacts {
                let source = if artifact.contains("://") {
                    ArtifactSource::Link { uri: artifact }
                } else {
                    ArtifactSource::Local {
                        path: path_input(Path::new(&artifact))?,
                    }
                };
                post.artifacts.push(ArtifactInput {
                    name: None,
                    media: None,
                    checkpoint: artifact_checkpoint,
                    source,
                });
            }
            if let Some(checkpoint) = artifact_checkpoint {
                ensure!(
                    !post.artifacts.is_empty(),
                    "provide an artifact with --artifact-checkpoint"
                );
                for artifact in &mut post.artifacts {
                    artifact.checkpoint.get_or_insert(checkpoint);
                }
            }
            Ok(Response::Posted {
                receipt: store.post_comment(&access, &post)?,
            })
        }
        Action::Checkpoint {
            consumer,
            cursor,
            thread,
        } => Ok(Response::Checkpoint {
            cursor: store.checkpoint_comments(&access, thread, &consumer, &cursor)?,
        }),
        Action::Source { path } => Ok(Response::Source {
            source_version: store.comment_source_version(&access, &path)?,
        }),
        Action::Delivery { delivery_id } => {
            let (message, receipt) = store.delivered_message(&access, &delivery_id)?;
            Ok(Response::Delivery { message, receipt })
        }
        Action::Ack { delivery_id } => Ok(Response::Acknowledged {
            receipt: store.acknowledge_message(&access, &delivery_id)?,
        }),
        Action::ImportReply {
            delivery_id,
            event_id,
            input,
        } => {
            let body = String::from_utf8(read_input(&input)?)
                .context("provider completion must be UTF-8")?;
            Ok(Response::Imported {
                reply: store.import_unstructured_reply(&access, &delivery_id, &event_id, &body)?,
            })
        }
    }
}

fn read_input(input: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if input.as_os_str() == "-" {
        io::stdin()
            .lock()
            .take(MAX_INPUT_BYTES + 1)
            .read_to_end(&mut bytes)?;
    } else {
        ensure!(
            input.metadata()?.is_file(),
            "comment input must be a regular file"
        );
        File::open(input)?
            .take(MAX_INPUT_BYTES + 1)
            .read_to_end(&mut bytes)?;
    }
    ensure!(
        bytes.len() as u64 <= MAX_INPUT_BYTES,
        "comment input exceeds 128 KiB"
    );
    Ok(bytes)
}

fn thread_id(value: &str) -> Result<i64, String> {
    if value == "general" {
        return Ok(GENERAL_THREAD);
    }
    value
        .parse()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(|| "use a positive thread ID or general".into())
}

fn output(response: Response, json: bool) -> Result<()> {
    let mut stdout = io::stdout().lock();
    if json {
        #[derive(Serialize)]
        struct Envelope {
            version: u8,
            #[serde(flatten)]
            response: Response,
        }
        serde_json::to_writer(
            &mut stdout,
            &Envelope {
                version: 1,
                response,
            },
        )?;
        writeln!(stdout)?;
        return Ok(());
    }
    match response {
        Response::Page { page } => {
            for event in page.events {
                match event.kind {
                    CommentEventKind::Message {
                        author,
                        message,
                        artifacts,
                    } => {
                        let first_line = display_text(
                            &message
                                .body
                                .lines()
                                .next()
                                .unwrap_or_default()
                                .chars()
                                .take(180)
                                .collect::<String>(),
                        );
                        writeln!(
                            stdout,
                            "{} thread {} {author} {} {first_line}",
                            event.id, event.thread_id, message.id
                        )?;
                        for artifact in artifacts {
                            writeln!(
                                stdout,
                                "  artifact #{} · {} · {}",
                                artifact.id,
                                artifact.media().label(),
                                display_text(artifact.name())
                            )?;
                        }
                    }
                    CommentEventKind::Thread => writeln!(
                        stdout,
                        "{} thread {} {}",
                        event.id, event.thread_id, event.state
                    )?,
                }
            }
            writeln!(
                stdout,
                "cursor {}{}",
                page.next_cursor,
                if page.more { " more" } else { "" }
            )?;
        }
        Response::Posted { receipt } => writeln!(
            stdout,
            "thread {} message {}",
            receipt.thread_id, receipt.message_id
        )?,
        Response::Checkpoint { cursor } => writeln!(stdout, "cursor {cursor}")?,
        Response::Source { source_version } => writeln!(stdout, "{source_version}")?,
        Response::Delivery { message, receipt } => {
            let state = if receipt.acknowledged {
                "Acknowledged"
            } else {
                "Pending"
            };
            writeln!(
                stdout,
                "{} thread {} · {state}",
                receipt.delivery_id, message.thread_id
            )?;
            writeln!(stdout, "{}", display_text(&message.body))?;
        }
        Response::Acknowledged { receipt } => {
            writeln!(stdout, "Acknowledged {}", receipt.delivery_id)?
        }
        Response::Imported { reply } => {
            if let Some(message) = reply.message_id {
                writeln!(stdout, "Unstructured reply {message}")?;
            } else {
                writeln!(stdout, "Structured reply already recorded")?;
            }
        }
    }
    Ok(())
}
