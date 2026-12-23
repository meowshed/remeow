// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{fmt, path::Path};

use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use super::{
    Message, MessageDraft, Store, ThreadAnchor, ThreadState,
    threads::{
        self, GENERAL_THREAD, MESSAGE_COLUMNS, check_agent_thread, message_row, require_active,
    },
    transaction, validate_id,
};
use crate::{
    agent::Observation,
    packet::{LineRange, Location, RepoPath, Side},
    review::anchor::SourceLines,
    vcs::{Content, Workspace},
};

const MAX_PAGE: u32 = 64;
const CURSOR_VERSION: &str = "v1";

pub struct CommentAccess<'a> {
    pub session: &'a str,
    pub binding: i64,
    pub observed: &'a Observation,
}

pub struct CommentQuery<'a> {
    pub thread: Option<i64>,
    pub after: Option<&'a str>,
    pub consumer: Option<&'a str>,
    pub latest: bool,
    pub limit: u32,
}

#[derive(Debug)]
pub struct CommentCursorError;

impl fmt::Display for CommentCursorError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(
            "cursor requires reset; rerun comments list or show without --after or --consumer",
        )
    }
}

impl std::error::Error for CommentCursorError {}

#[derive(Debug, Serialize)]
pub struct CommentPage {
    pub general_thread: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<CommentThread>,
    pub events: Vec<CommentEvent>,
    pub next_cursor: String,
    pub more: bool,
}

#[derive(Debug, Serialize)]
pub struct CommentThread {
    pub id: i64,
    pub directive_id: Option<String>,
    pub state: ThreadState,
    pub anchor: Option<Location>,
}

#[derive(Debug, Serialize)]
pub struct CommentEvent {
    pub id: i64,
    pub thread_id: i64,
    pub state: String,
    pub anchor: Option<Location>,
    #[serde(flatten)]
    pub kind: CommentEventKind,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CommentEventKind {
    Message {
        author: &'static str,
        message: Message,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        artifacts: Vec<super::Artifact>,
    },
    Thread,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CommentPost {
    pub id: String,
    pub target: CommentTarget,
    pub body: String,
    pub reply_to: Option<i64>,
    pub delivery_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<super::ArtifactInput>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CommentTarget {
    General,
    Thread {
        thread: i64,
    },
    Directive {
        directive: String,
    },
    Code {
        path: String,
        start: u32,
        end: Option<u32>,
        source_version: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CommentReceipt {
    pub thread_id: i64,
    pub message_id: i64,
    pub replayed: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<super::Artifact>,
}

impl Store {
    pub fn comment_source_version(
        &self,
        access: &CommentAccess<'_>,
        path: &Path,
    ) -> Result<String> {
        self.verify_active_agent(access.session, access.binding, access.observed)?;
        let native = RepoPath::from_relative(path)?.to_native()?;
        let bytes = self.workspace.source_text(&native)?;
        Ok(format!("blake3:{}", blake3::hash(&bytes).to_hex()))
    }

    pub fn comment_page(
        &self,
        access: &CommentAccess<'_>,
        query: CommentQuery<'_>,
    ) -> Result<CommentPage> {
        ensure!(
            (1..=MAX_PAGE).contains(&query.limit),
            "page limit must be between 1 and {MAX_PAGE}"
        );
        ensure!(
            !query.latest || query.after.is_none(),
            "use either --after or --latest"
        );
        if let Some(consumer) = query.consumer {
            validate_id(consumer)?;
        }
        let session = access.session;
        let binding = self.verify_active_agent(session, access.binding, access.observed)?;
        let tx = self.connection.unchecked_transaction()?;
        let scope = query.thread.unwrap_or(0);
        let head = feed_head(&tx, access, query.thread)?;
        let prefix = format!(
            "{CURSOR_VERSION}.{}.{binding_id}.{scope}.",
            binding.workspace_id,
            binding_id = binding.id
        );
        let position = if query.latest {
            Some(head)
        } else if let Some(after) = query.after {
            Some(parse_cursor(after, &prefix, head)?)
        } else if let Some(consumer) = query.consumer {
            tx.query_row(
                "SELECT sequence FROM comment_consumer WHERE session_id = ?1 AND binding_id = ?2 AND scope = ?3 AND consumer = ?4",
                params![session, binding.id, scope, consumer], |row| row.get(0),
            ).optional()?
        } else {
            None
        };
        let start = position.unwrap_or(0);
        let thread = if position.is_none() || query.latest {
            query
                .thread
                .map(|thread| {
                    let thread = threads::read_thread(&tx, session, thread)?;
                    Ok::<_, anyhow::Error>(CommentThread {
                        id: thread.id,
                        directive_id: thread.directive_id,
                        state: thread.state,
                        anchor: thread.confirmed_anchor.map(|anchor| Location {
                            excerpt: None,
                            ..anchor.location
                        }),
                    })
                })
                .transpose()?
        } else {
            None
        };
        let mut events = if query.latest {
            Vec::new()
        } else {
            read_events(&tx, access, query.thread, start, query.limit)?
        };
        let more = events.len() > query.limit as usize;
        if more {
            events.pop();
        }
        let next = if more {
            events.last().context("missing page end")?.id
        } else {
            head
        };
        tx.commit()?;
        Ok(CommentPage {
            general_thread: GENERAL_THREAD,
            thread,
            events,
            next_cursor: format!("{prefix}{next}"),
            more,
        })
    }

    pub fn checkpoint_comments(
        &mut self,
        access: &CommentAccess<'_>,
        thread: Option<i64>,
        consumer: &str,
        cursor: &str,
    ) -> Result<String> {
        validate_id(consumer)?;
        let binding = self.verify_active_agent(access.session, access.binding, access.observed)?;
        let tx = transaction(&mut self.connection)?;
        let head = feed_head(&tx, access, thread)?;
        let scope = thread.unwrap_or(0);
        let prefix = format!(
            "{CURSOR_VERSION}.{}.{binding_id}.{scope}.",
            binding.workspace_id,
            binding_id = binding.id
        );
        let position = parse_cursor(cursor, &prefix, head)?;
        let stored: i64 = tx.query_row(
            "INSERT INTO comment_consumer (session_id, binding_id, scope, consumer, sequence)
             VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(session_id, binding_id, scope, consumer)
             DO UPDATE SET sequence = max(comment_consumer.sequence, excluded.sequence) RETURNING sequence",
            params![access.session, binding.id, scope, consumer, position], |row| row.get(0),
        )?;
        tx.commit()?;
        Ok(format!("{prefix}{stored}"))
    }

    pub fn post_comment(
        &mut self,
        access: &CommentAccess<'_>,
        post: &CommentPost,
    ) -> Result<CommentReceipt> {
        validate_id(&post.id)?;
        ensure!(
            post.body.len() <= crate::packet::MAX_INSTRUCTION_BYTES && !post.body.trim().is_empty(),
            "comment body must be nonblank and at most 16 KiB"
        );
        let session = access.session;
        let binding = self.verify_active_agent(session, access.binding, access.observed)?;
        let encoded = serde_json::to_vec(post)?;
        let tx = transaction(&mut self.connection)?;
        require_active(&tx, session, binding.id)?;
        let previous: Option<(Vec<u8>, i64, i64)> = tx.query_row(
            "SELECT request, thread_id, message_id FROM comment_request WHERE session_id = ?1 AND binding_id = ?2 AND client_id = ?3",
            params![session, binding.id, post.id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        ).optional()?;
        if let Some((request, thread_id, message_id)) = previous {
            ensure!(
                request == encoded,
                "comment ID already belongs to a different message; retry with the original input or use a new ID"
            );
            return Ok(CommentReceipt {
                thread_id,
                message_id,
                replayed: true,
                artifacts: super::artifacts::for_message(&tx, message_id)?,
            });
        }
        let draft = MessageDraft {
            body: post.body.clone(),
            reply_to: post.reply_to,
            delivery_id: post.delivery_id.clone(),
        };
        if let Some(packet) = &draft.delivery_id {
            ensure!(
                super::conversations::owns_delivery(&tx, session, binding.id, packet)?,
                "delivery_id is unavailable for this agent binding"
            );
        }
        let (thread_id, message_id) = match &post.target {
            CommentTarget::Code {
                path,
                start,
                end,
                source_version,
            } => {
                ensure!(
                    draft.reply_to.is_none(),
                    "new code threads cannot reply to another message"
                );
                let lines = LineRange {
                    start: *start,
                    end: end.unwrap_or(*start),
                };
                let anchor =
                    source_anchor(&self.workspace, Path::new(path), lines, source_version)?;
                let thread = threads::insert_thread(&tx, session, None, &anchor, &anchor)?;
                let id =
                    threads::insert_message(&tx, session, thread, Some(binding.id), &draft, false)?;
                threads::publish(&tx, session, binding.id, id)?;
                (thread, id)
            }
            target => {
                let thread = match target {
                    CommentTarget::General => GENERAL_THREAD,
                    CommentTarget::Thread { thread } => *thread,
                    CommentTarget::Directive { directive } => tx.query_row(
                        "SELECT id FROM review_thread WHERE session_id = ?1 AND directive_id = ?2",
                        params![session, directive], |row| row.get(0),
                    ).optional()?.context("directive unavailable; run comments list for visible thread IDs")?,
                    CommentTarget::Code { .. } => unreachable!("handled new code threads"),
                };
                (
                    thread,
                    threads::post_agent_reply(&tx, session, binding.id, thread, &draft)?,
                )
            }
        };
        super::artifacts::record(
            &tx,
            &self.workspace,
            session,
            message_id,
            post.delivery_id.as_deref(),
            &post.artifacts,
        )?;
        let artifacts = super::artifacts::for_message(&tx, message_id)?;
        tx.execute(
            "INSERT INTO comment_request (session_id, binding_id, client_id, request, thread_id, message_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![session, binding.id, post.id, encoded, thread_id, message_id],
        )?;
        tx.commit()?;
        Ok(CommentReceipt {
            thread_id,
            message_id,
            replayed: false,
            artifacts,
        })
    }
}

fn feed_head(tx: &Transaction<'_>, access: &CommentAccess<'_>, thread: Option<i64>) -> Result<i64> {
    require_active(tx, access.session, access.binding)?;
    if let Some(thread) = thread {
        check_agent_thread(tx, access.session, access.binding, thread, None)?;
    }
    let (sql, third) = match thread {
        Some(thread) => (
            "SELECT coalesce(max(sequence), 0) FROM comment_event WHERE session_id = ?1 AND binding_id = ?2 AND thread_id = ?3",
            thread,
        ),
        None => (
            "SELECT coalesce(max(sequence), 0) FROM comment_event WHERE session_id = ?1 AND binding_id = ?2 AND ?3 = 0",
            0,
        ),
    };
    Ok(
        tx.query_row(sql, params![access.session, access.binding, third], |row| {
            row.get(0)
        })?,
    )
}

fn read_events(
    tx: &Transaction<'_>,
    access: &CommentAccess<'_>,
    thread: Option<i64>,
    after: i64,
    limit: u32,
) -> Result<Vec<CommentEvent>> {
    let mut query = tx.prepare(&format!(
        "SELECT e.sequence, e.thread_id, e.state, e.anchor, t.directive_id, {MESSAGE_COLUMNS} FROM comment_event e
         JOIN review_thread t ON t.id = e.thread_id
         LEFT JOIN thread_message m ON m.id = e.message_id
         WHERE e.session_id = ?1 AND e.binding_id = ?2 AND e.sequence > ?3 AND (?4 IS NULL OR e.thread_id = ?4)
         ORDER BY e.sequence LIMIT ?5"
    ))?;
    let mut rows = query.query(params![
        access.session,
        access.binding,
        after,
        thread,
        limit + 1
    ])?;
    let mut events = Vec::new();
    while let Some(row) = rows.next()? {
        let raw: Option<Vec<u8>> = row.get(3)?;
        let mut anchor = raw
            .map(|raw| serde_json::from_slice::<ThreadAnchor>(&raw).map(|anchor| anchor.location))
            .transpose()?;
        let kind = if matches!(row.get_ref(5)?, rusqlite::types::ValueRef::Null) {
            if let Some(anchor) = &mut anchor {
                anchor.excerpt = None;
            }
            CommentEventKind::Thread
        } else {
            let message = message_row(row, 5)?;
            if message.agent_binding_id.is_some()
                && row.get::<_, Option<String>>(4)?.is_some()
                && let Some(anchor) = &mut anchor
            {
                anchor.excerpt = None;
            }
            CommentEventKind::Message {
                author: if message.agent_binding_id.is_some() {
                    "agent"
                } else {
                    "reviewer"
                },
                artifacts: super::artifacts::for_message(tx, message.id)?,
                message,
            }
        };
        events.push(CommentEvent {
            id: row.get(0)?,
            thread_id: row.get(1)?,
            state: row.get(2)?,
            anchor,
            kind,
        });
    }
    Ok(events)
}

fn parse_cursor(cursor: &str, prefix: &str, head: i64) -> Result<i64> {
    cursor
        .strip_prefix(prefix)
        .and_then(|sequence| sequence.parse::<i64>().ok())
        .filter(|sequence| (0..=head).contains(sequence))
        .ok_or_else(|| CommentCursorError.into())
}

fn source_anchor(
    workspace: &Workspace,
    path: &Path,
    range: LineRange,
    version: &str,
) -> Result<ThreadAnchor> {
    let path = RepoPath::from_relative(path)?;
    let native = path.to_native()?;
    let bytes = if let Some(revision) = version.strip_prefix("git:") {
        let base = workspace.backend().resolve_base(workspace, revision)?;
        let resolved = base
            .revision
            .as_ref()
            .filter(|resolved| resolved.id == revision)
            .context("use a full Git commit ID as the source version")?;
        let file = workspace
            .backend()
            .read_revision_file(workspace, resolved, &native)?
            .context("file is missing from this Git version")?;
        match file.content {
            Content::Text(bytes) => bytes,
            _ => anyhow::bail!("comment source must be readable text"),
        }
    } else {
        let digest = version
            .strip_prefix("blake3:")
            .context("source_version must be git:<commit> or blake3:<document digest>")?;
        let bytes = workspace.source_text(&native)?;
        ensure!(
            blake3::hash(&bytes).to_hex().as_str() == digest,
            "source changed; refresh the captured source version"
        );
        bytes
    };
    let lines =
        SourceLines::new(std::str::from_utf8(&bytes).context("comment source must be UTF-8")?);
    let excerpt = lines
        .excerpt(range)
        .context("comment range is outside the source or exceeds the excerpt limit")?;
    let evidence = lines.capture(range).context("capture comment source")?;
    Ok(ThreadAnchor {
        location: Location {
            path,
            side: Side::Current,
            range: Some(range),
            symbol: None,
            source_generation: format!("{version}:{}", evidence.document),
            excerpt: Some(excerpt.into()),
            provenance: None,
        },
        evidence: Some(evidence),
    })
}
