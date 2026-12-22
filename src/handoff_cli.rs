use std::{
    env,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

use anyhow::Result;
use clap::{Args, Subcommand};
use remeow::{
    config::{Options, Sources},
    handoff::{self, Draft},
    packet::Intent,
    store::{DEFAULT_SESSION, Store},
    vcs::{discover_workspace_with, display_text},
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

#[derive(Args)]
pub(crate) struct HandoffArgs {
    #[arg(long, global = true, default_value = DEFAULT_SESSION)]
    session: String,
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Preview context and the exact recipient before publication.
    Preview(DraftArgs),
    /// Capture the working tree and publish an approved handoff.
    Send {
        #[command(flatten)]
        draft: DraftArgs,
        /// Use the token printed by handoff preview.
        #[arg(long)]
        approve: String,
    },
    /// Inspect local queue publication and receiver acknowledgement.
    Status,
    /// List this agent binding's queued work.
    List(Receiver),
    /// Claim one delivery and read its immutable packet.
    Claim {
        #[command(flatten)]
        receiver: Receiver,
        delivery_id: String,
        /// Stable reader identity for restarting this claim.
        #[arg(long)]
        consumer: String,
    },
    /// Acknowledge one previously claimed delivery.
    Ack {
        #[command(flatten)]
        receiver: Receiver,
        delivery_id: String,
        #[arg(long)]
        consumer: String,
    },
}

#[derive(Args)]
struct Receiver {
    #[arg(long)]
    binding: i64,
    #[arg(long)]
    observed: PathBuf,
}

#[derive(Args)]
struct DraftArgs {
    #[arg(long)]
    goal: Option<String>,
    #[arg(long)]
    task: bool,
    #[arg(long)]
    no_pins: bool,
    #[arg(long)]
    no_directives: bool,
    #[arg(long)]
    no_references: bool,
}

impl From<DraftArgs> for Draft {
    fn from(args: DraftArgs) -> Self {
        Self {
            intent: if args.task {
                Intent::Task
            } else {
                Intent::Revision
            },
            instruction: args.goal.unwrap_or_default(),
            pins: !args.no_pins,
            directives: !args.no_directives,
            references: !args.no_references,
            carried_pins: Vec::new(),
            source_context: None,
        }
    }
}

pub(crate) fn run(args: HandoffArgs, options: Options) -> ExitCode {
    let structured = args.json;
    let result = execute(args, options).and_then(|(value, text)| {
        let mut output = io::stdout().lock();
        if structured {
            writeln!(output, "{value}")?;
        } else {
            output.write_all(text.as_bytes())?;
        }
        Ok(())
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let message = error.to_string();
            eprintln!("remeow handoff: {}", display_text(&message));
            if structured {
                let error = json!({"version":1,"result":"error","message":message});
                let _ = writeln!(io::stdout().lock(), "{error}");
            }
            ExitCode::FAILURE
        }
    }
}

fn execute(args: HandoffArgs, options: Options) -> Result<(Value, String)> {
    let workspace = discover_workspace_with(
        &env::current_dir()?,
        options.directory.as_deref(),
        options.backend,
    )?;
    let session = args.session.as_str();
    let cancel = CancellationToken::new();
    let storage = || -> Result<_> {
        Ok(Sources::new(options.clone(), &workspace.root)?
            .load(&workspace.root, &cancel)?
            .storage)
    };
    match args.action {
        Action::Preview(draft) => {
            let preview =
                handoff::preview(&workspace, session, &draft.into(), storage()?, &cancel)?;
            let packet: Value = serde_json::from_slice(&preview.packet.to_json()?)?;
            let text = format!(
                "Queue for {} (binding {})\nApproval: {}\n\n{}",
                preview.binding.observation.label,
                preview.binding.id,
                preview.approval,
                preview.packet.to_markdown()
            );
            Ok((
                json!({"version":1,"result":"preview","binding":preview.binding,"approval":preview.approval,"packet":packet}),
                text,
            ))
        }
        Action::Send { draft, approve } => {
            let receipt = handoff::publish(
                &workspace,
                session,
                &draft.into(),
                &approve,
                storage()?,
                &cancel,
            )?;
            let text = format!(
                "Queued {} · iteration {} · awaiting receiver acknowledgement\n",
                receipt.packet_id, receipt.iteration
            );
            Ok((
                json!({"version":1,"result":"queued","receipt":receipt}),
                text,
            ))
        }
        Action::Status => {
            let store = Store::open(&workspace)?;
            let queue = store.queued_handoffs(session)?;
            let text = queue
                .iter()
                .map(|item| {
                    format!(
                        "{} · iteration {} · {}\n",
                        item.packet_id,
                        item.iteration,
                        if item.acknowledged {
                            "acknowledged"
                        } else {
                            "queued"
                        }
                    )
                })
                .collect();
            Ok((json!({"version":1,"result":"status","queue":queue}), text))
        }
        Action::List(receiver) => {
            let observed = crate::agent_cli::read_target(&receiver.observed)?;
            let queue =
                Store::open(&workspace)?.receiver_queue(session, receiver.binding, &observed)?;
            let text = queue
                .iter()
                .map(|item| format!("{}\n", item.packet_id))
                .collect();
            Ok((json!({"version":1,"result":"queue","queue":queue}), text))
        }
        Action::Claim {
            receiver,
            delivery_id,
            consumer,
        } => {
            let observed = crate::agent_cli::read_target(&receiver.observed)?;
            let claim = Store::open(&workspace)?.claim_handoff(
                session,
                receiver.binding,
                &observed,
                &delivery_id,
                &consumer,
            )?;
            let packet: Value = serde_json::from_slice(&claim.packet.to_json()?)?;
            Ok((
                json!({"version":1,"result":"claimed","receipt":claim.receipt,"packet":packet,"replayed":claim.replayed}),
                claim.packet.to_markdown(),
            ))
        }
        Action::Ack {
            receiver,
            delivery_id,
            consumer,
        } => {
            let observed = crate::agent_cli::read_target(&receiver.observed)?;
            let receipt = Store::open(&workspace)?.acknowledge_handoff(
                session,
                receiver.binding,
                &observed,
                &delivery_id,
                &consumer,
            )?;
            let text = format!("Acknowledged {}\n", receipt.packet_id);
            Ok((
                json!({"version":1,"result":"acknowledged","receipt":receipt}),
                text,
            ))
        }
    }
}
