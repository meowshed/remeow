// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use super::{DirectiveEvidence, DirectiveStatus, Store, StoredDirective, transaction, validate_id};
use crate::{
    agent::Observation,
    packet::{Location, MAX_INSTRUCTION_BYTES},
};

pub const GENERAL_THREAD: i64 = 1;
const MAX_THREADS_PER_SESSION: i64 = 1024;
const MAX_THREADS_PER_PAGE: u32 = 128;
const MAX_MESSAGES_PER_PAGE: u32 = 128;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct ThreadAnchor {
    pub location: Location,
    pub evidence: Option<DirectiveEvidence>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadState {
    Open,
    Resolved,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Thread {
    pub id: i64,
    pub session: Option<String>,
    pub directive_id: Option<String>,
    pub state: ThreadState,
    pub original_anchor: Option<ThreadAnchor>,
    pub confirmed_anchor: Option<ThreadAnchor>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Message {
    pub id: i64,
    pub thread_id: i64,
    pub session: String,
    pub agent_binding_id: Option<i64>,
    pub reply_to: Option<i64>,
    pub delivery_id: Option<String>,
    pub body: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MessageDraft {
    pub body: String,
    pub reply_to: Option<i64>,
    pub delivery_id: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PublishedMessage {
    pub sequence: i64,
    pub message: Message,
}

const THREAD_COLUMNS: &str =
    "id, session_id, directive_id, state, original_anchor, confirmed_anchor";
pub(super) const MESSAGE_COLUMNS: &str =
    "m.id, m.thread_id, m.session_id, m.agent_binding_id, m.reply_to, m.delivery_id, m.body";

impl Store {
    pub fn threads(&self, session: &str, after: i64, limit: u32) -> Result<Vec<Thread>> {
        ensure!(
            after >= 0 && (1..=MAX_THREADS_PER_PAGE).contains(&limit),
            "invalid thread page"
        );
        let mut query = self.connection.prepare(&format!(
            "SELECT {THREAD_COLUMNS} FROM review_thread
             WHERE id > ?1 AND (session_id IS NULL OR session_id = ?2) ORDER BY id LIMIT ?3"
        ))?;
        let mut rows = query.query(params![after, session, limit])?;
        let mut threads = Vec::new();
        while let Some(row) = rows.next()? {
            threads.push(thread_row(row)?);
        }
        Ok(threads)
    }

    pub fn thread(&self, session: &str, id: i64) -> Result<Thread> {
        read_thread(&self.connection, session, id)
    }

    pub fn directive_thread(&self, session: &str, directive_id: &str) -> Result<Thread> {
        let id = self
            .connection
            .query_row(
                "SELECT id FROM review_thread WHERE session_id = ?1 AND directive_id = ?2",
                params![session, directive_id],
                |row| row.get(0),
            )
            .optional()?
            .context("no thread for directive in this session")?;
        self.thread(session, id)
    }

    pub fn thread_messages(
        &self,
        session: &str,
        thread: i64,
        after: i64,
        limit: u32,
    ) -> Result<Vec<Message>> {
        ensure!(
            after >= 0 && (1..=MAX_MESSAGES_PER_PAGE).contains(&limit),
            "invalid message page"
        );
        self.thread(session, thread)?;
        let mut query = self.connection.prepare(&format!(
            "SELECT {MESSAGE_COLUMNS} FROM thread_message m
             WHERE m.thread_id = ?1 AND m.id > ?2 ORDER BY m.id LIMIT ?3"
        ))?;
        let messages = query.query_map(params![thread, after, limit], |row| message_row(row, 0))?;
        Ok(messages.collect::<rusqlite::Result<_>>()?)
    }

    pub fn latest_thread_messages(
        &self,
        session: &str,
        thread: i64,
        limit: u32,
    ) -> Result<Vec<Message>> {
        ensure!(
            (1..=MAX_MESSAGES_PER_PAGE).contains(&limit),
            "invalid message page"
        );
        self.thread(session, thread)?;
        let mut query = self.connection.prepare(&format!(
            "SELECT {MESSAGE_COLUMNS} FROM thread_message m
             WHERE m.thread_id = ?1 ORDER BY m.id DESC LIMIT ?2"
        ))?;
        let messages = query.query_map(params![thread, limit], |row| message_row(row, 0))?;
        let mut messages: Vec<_> = messages.collect::<rusqlite::Result<_>>()?;
        messages.reverse();
        Ok(messages)
    }

    pub fn post_reviewer_message(
        &mut self,
        session: &str,
        thread: i64,
        draft: &MessageDraft,
    ) -> Result<i64> {
        let tx = transaction(&mut self.connection)?;
        read_thread(&tx, session, thread)?;
        let id = insert_message(&tx, session, thread, None, draft, false)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn open_code_thread(
        &mut self,
        session: &str,
        anchor: &ThreadAnchor,
        draft: &MessageDraft,
    ) -> Result<i64> {
        let tx = transaction(&mut self.connection)?;
        let id = insert_thread(&tx, session, None, anchor, anchor)?;
        insert_message(&tx, session, id, None, draft, false)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn set_code_thread_state(
        &mut self,
        session: &str,
        id: i64,
        expected: ThreadState,
        resolve: bool,
    ) -> Result<()> {
        let tx = transaction(&mut self.connection)?;
        let thread = read_thread(&tx, session, id)?;
        ensure!(
            thread.session.as_deref() == Some(session) && thread.directive_id.is_none(),
            "use the directive resolution for linked or general threads"
        );
        ensure!(
            thread.state == expected,
            "thread status changed; reopen the conversation"
        );
        tx.execute(
            "UPDATE review_thread SET state = ?1 WHERE id = ?2",
            params![if resolve { "resolved" } else { "open" }, id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn reattach_code_thread(
        &mut self,
        session: &str,
        id: i64,
        expected: &ThreadAnchor,
        anchor: &ThreadAnchor,
    ) -> Result<()> {
        let tx = transaction(&mut self.connection)?;
        let thread = read_thread(&tx, session, id)?;
        ensure!(
            thread.session.as_deref() == Some(session) && thread.directive_id.is_none(),
            "use directive reattachment for linked or general threads"
        );
        ensure!(
            thread.confirmed_anchor.as_ref() == Some(expected),
            "thread anchor changed; reopen the conversation"
        );
        ensure!(
            anchor.location.range.is_some()
                && anchor.location.excerpt.is_some()
                && anchor.evidence.is_some(),
            "reattachment requires a captured source range"
        );
        tx.execute(
            "UPDATE review_thread SET confirmed_anchor = ?1 WHERE id = ?2",
            params![serde_json::to_vec(anchor)?, id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn post_agent_message(
        &mut self,
        session: &str,
        binding_id: i64,
        observed: &Observation,
        thread: i64,
        draft: &MessageDraft,
    ) -> Result<i64> {
        let binding = self.verify_active_agent(session, binding_id, observed)?;
        let tx = transaction(&mut self.connection)?;
        require_active(&tx, session, binding.id)?;
        let id = post_agent_reply(&tx, session, binding.id, thread, draft)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn publish_messages(&mut self, session: &str, binding: i64, ids: &[i64]) -> Result<()> {
        ensure!(
            ids.len() <= MAX_MESSAGES_PER_PAGE as usize,
            "too many messages to publish at once"
        );
        let tx = transaction(&mut self.connection)?;
        require_active(&tx, session, binding)?;
        for id in ids {
            let reviewer_message: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM thread_message WHERE session_id = ?1 AND id = ?2 AND agent_binding_id IS NULL)",
                params![session, id], |row| row.get(0),
            )?;
            ensure!(
                reviewer_message,
                "message {id} is not a reviewer message in this session"
            );
            publish(&tx, session, binding, *id)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn published_messages(
        &self,
        session: &str,
        binding_id: i64,
        observed: &Observation,
        after: i64,
        limit: u32,
    ) -> Result<Vec<PublishedMessage>> {
        ensure!(
            after >= 0 && (1..=MAX_MESSAGES_PER_PAGE).contains(&limit),
            "invalid publication page"
        );
        let binding = self.verify_active_agent(session, binding_id, observed)?;
        let tx = self.connection.unchecked_transaction()?;
        require_active(&tx, session, binding.id)?;
        let output = {
            let mut query = tx.prepare(&format!(
                "SELECT p.sequence, {MESSAGE_COLUMNS} FROM thread_publication p
                 JOIN thread_message m ON m.id = p.message_id
                 WHERE p.session_id = ?1 AND p.binding_id = ?2 AND p.sequence > ?3
                 ORDER BY p.sequence LIMIT ?4"
            ))?;
            let rows = query.query_map(params![session, binding.id, after, limit], |row| {
                Ok(PublishedMessage {
                    sequence: row.get(0)?,
                    message: message_row(row, 1)?,
                })
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        tx.commit()?;
        Ok(output)
    }

    pub fn reviewer_read_position(&self, session: &str, thread: i64) -> Result<Option<i64>> {
        self.thread(session, thread)?;
        Ok(self
            .connection
            .query_row(
                "SELECT message_id FROM thread_read WHERE thread_id = ?1",
                [thread],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn mark_thread_read(&mut self, session: &str, thread: i64, through: i64) -> Result<()> {
        let tx = transaction(&mut self.connection)?;
        read_thread(&tx, session, thread)?;
        let updated = tx.execute(
            "INSERT INTO thread_read (thread_id, message_id)
             SELECT thread_id, id FROM thread_message WHERE thread_id = ?1 AND id = ?2
             ON CONFLICT(thread_id) DO UPDATE SET message_id = max(thread_read.message_id, excluded.message_id)",
            params![thread, through],
        )?;
        ensure!(updated == 1, "read marker does not belong to this thread");
        tx.commit()?;
        Ok(())
    }
}

pub(super) fn check_agent_thread(
    tx: &Transaction<'_>,
    session: &str,
    binding: i64,
    thread: i64,
    reply: Option<i64>,
) -> Result<()> {
    if thread == GENERAL_THREAD && reply.is_none() {
        return Ok(());
    }
    let visible: bool = tx.query_row(
        "SELECT EXISTS (
            SELECT 1 FROM thread_publication p JOIN thread_message m ON m.id = p.message_id
            WHERE p.session_id = ?1 AND p.binding_id = ?2 AND m.thread_id = ?3
              AND (?4 IS NULL OR p.message_id = ?4)
        )",
        params![session, binding, thread, reply],
        |row| row.get(0),
    )?;
    ensure!(
        visible,
        "thread or reply target is unavailable; run comments list for your binding"
    );
    Ok(())
}

pub(super) fn post_agent_reply(
    tx: &Transaction<'_>,
    session: &str,
    binding: i64,
    thread: i64,
    draft: &MessageDraft,
) -> Result<i64> {
    check_agent_thread(tx, session, binding, thread, draft.reply_to)?;
    let id = insert_message(tx, session, thread, Some(binding), draft, false)?;
    publish(tx, session, binding, id)?;
    Ok(id)
}

fn thread_row(row: &rusqlite::Row<'_>) -> Result<Thread> {
    let decode = |index| -> Result<_> {
        row.get::<_, Option<Vec<u8>>>(index)?
            .map(|blob| serde_json::from_slice(&blob).context("decode thread anchor"))
            .transpose()
    };
    let state = match row.get_ref(3)?.as_str()? {
        "open" => ThreadState::Open,
        "resolved" => ThreadState::Resolved,
        _ => anyhow::bail!("unknown stored thread state"),
    };
    Ok(Thread {
        id: row.get(0)?,
        session: row.get(1)?,
        directive_id: row.get(2)?,
        state,
        original_anchor: decode(4)?,
        confirmed_anchor: decode(5)?,
    })
}

pub(super) fn message_row(row: &rusqlite::Row<'_>, start: usize) -> rusqlite::Result<Message> {
    Ok(Message {
        id: row.get(start)?,
        thread_id: row.get(start + 1)?,
        session: row.get(start + 2)?,
        agent_binding_id: row.get(start + 3)?,
        reply_to: row.get(start + 4)?,
        delivery_id: row.get(start + 5)?,
        body: row.get(start + 6)?,
    })
}

pub(super) fn read_thread(connection: &Connection, session: &str, id: i64) -> Result<Thread> {
    let mut query = connection.prepare(&format!(
        "SELECT {THREAD_COLUMNS} FROM review_thread
         WHERE id = ?1 AND (session_id IS NULL OR session_id = ?2)"
    ))?;
    let mut rows = query.query(params![id, session])?;
    thread_row(
        rows.next()?
            .context("thread does not belong to this session")?,
    )
}

pub(super) fn require_active(tx: &Transaction<'_>, session: &str, binding: i64) -> Result<()> {
    let active: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM active_agent WHERE session_id = ?1 AND binding_id = ?2)",
        params![session, binding],
        |row| row.get(0),
    )?;
    ensure!(active, "agent binding changed; refresh the session");
    Ok(())
}

pub(super) fn insert_thread(
    tx: &Transaction<'_>,
    session: &str,
    directive_id: Option<&str>,
    original: &ThreadAnchor,
    current: &ThreadAnchor,
) -> Result<i64> {
    let count: i64 = tx.query_row(
        "SELECT count(*) FROM review_thread WHERE session_id = ?1",
        [session],
        |row| row.get(0),
    )?;
    ensure!(
        directive_id.is_some() || count < MAX_THREADS_PER_SESSION,
        "session reached its thread limit"
    );
    tx.execute(
        "INSERT INTO review_thread (session_id, directive_id, state, original_anchor, confirmed_anchor)
         VALUES (?1, ?2, 'open', ?3, ?4)",
        params![session, directive_id, serde_json::to_vec(original)?, serde_json::to_vec(current)?],
    )?;
    Ok(tx.last_insert_rowid())
}

pub(super) fn insert_message(
    tx: &Transaction<'_>,
    session: &str,
    thread: i64,
    agent: Option<i64>,
    draft: &MessageDraft,
    directive_body: bool,
) -> Result<i64> {
    ensure!(
        directive_body
            || (!draft.body.trim().is_empty() && draft.body.len() <= MAX_INSTRUCTION_BYTES),
        "message body must be nonblank and within the message limit"
    );
    if let Some(delivery) = &draft.delivery_id {
        validate_id(delivery)?;
    }
    tx.execute(
        "INSERT INTO thread_message (thread_id, session_id, agent_binding_id, reply_to, delivery_id, body, directive_body)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![thread, session, agent, draft.reply_to, draft.delivery_id, draft.body, directive_body],
    )?;
    Ok(tx.last_insert_rowid())
}

pub(super) fn publish(
    tx: &Transaction<'_>,
    session: &str,
    binding: i64,
    message: i64,
) -> Result<()> {
    tx.execute(
        "INSERT INTO thread_publication (message_id, session_id, binding_id) VALUES (?1, ?2, ?3)
         ON CONFLICT(message_id, binding_id) DO NOTHING",
        params![message, session, binding],
    )?;
    Ok(())
}

pub(super) fn sync_directives(
    tx: &Transaction<'_>,
    session: &str,
    directives: &[StoredDirective],
) -> Result<()> {
    for saved in directives {
        let directive = &saved.directive;
        let current = ThreadAnchor {
            location: directive.location.clone(),
            evidence: saved.evidence.clone(),
        };
        let stored: Option<i64> = tx
            .query_row(
                "SELECT id FROM review_thread WHERE session_id = ?1 AND directive_id = ?2",
                params![session, directive.id],
                |row| row.get(0),
            )
            .optional()?;
        let thread = match stored {
            Some(id) => id,
            None => {
                // Legacy directives save the original source location after reattachment.
                let original = saved.original_location.as_ref().map_or_else(
                    || current.clone(),
                    |location| ThreadAnchor {
                        location: location.clone(),
                        evidence: None,
                    },
                );
                insert_thread(tx, session, Some(&directive.id), &original, &current)?
            }
        };
        let state = if saved.status == DirectiveStatus::Resolved {
            "resolved"
        } else {
            "open"
        };
        let anchor = serde_json::to_vec(&current)?;
        tx.execute(
            "UPDATE review_thread SET confirmed_anchor = ?1, state = ?2
             WHERE id = ?3 AND (confirmed_anchor <> ?1 OR state <> ?2)",
            params![anchor, state, thread],
        )?;
        sync_directive_body(tx, session, thread, &directive.instruction)?;
    }
    Ok(())
}

fn sync_directive_body(tx: &Transaction<'_>, session: &str, thread: i64, body: &str) -> Result<()> {
    let latest: Option<(i64, String, bool)> = tx.query_row(
        "SELECT m.id, m.body, EXISTS (SELECT 1 FROM thread_publication WHERE message_id = m.id)
         FROM thread_message m WHERE m.thread_id = ?1 AND m.directive_body = 1 ORDER BY m.id DESC LIMIT 1",
        [thread], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    ).optional()?;
    match latest {
        Some((_, previous, _)) if previous == body => {}
        Some((id, _, false)) => {
            tx.execute(
                "UPDATE thread_message SET body = ?1 WHERE id = ?2",
                params![body, id],
            )?;
        }
        previous => {
            let reply_to = previous.map(|(id, _, _)| id);
            let draft = MessageDraft {
                body: body.into(),
                reply_to,
                delivery_id: None,
            };
            insert_message(tx, session, thread, None, &draft, true)?;
        }
    }
    Ok(())
}
