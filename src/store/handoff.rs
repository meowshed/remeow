// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::Serialize;

use super::{
    AgentBinding, DirectiveStatus, Store, read_session, threads, transaction, validate_id,
};
use crate::{agent::Observation, packet::ReviewPacket};

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct QueueReceipt {
    pub packet_id: String,
    pub binding_id: i64,
    pub snapshot_id: i64,
    pub iteration: i64,
    pub consumer: Option<String>,
    pub acknowledged: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QueueClaim {
    pub receipt: QueueReceipt,
    pub packet: ReviewPacket,
    pub replayed: bool,
}

/// One sent review with everything the reviewer needs to follow it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SentReview {
    pub receipt: QueueReceipt,
    pub recipient: Observation,
    pub packet: ReviewPacket,
    /// The state of the last attempt to tell the agent, and why it failed.
    pub notification: Option<(String, Option<String>)>,
}

/// Older reviews stay in the store.
const SENT: i64 = 50;

const COLUMNS: &str =
    "q.packet_id, b.binding_id, p.snapshot_id, q.iteration, q.consumer, q.acknowledged";
const TABLES: &str = "queued_handoff q JOIN outbox_packet p ON p.id = q.packet_id JOIN outbox_binding b ON b.packet_id = q.packet_id";

impl Store {
    pub fn queued_handoffs(&self, session: &str) -> Result<Vec<QueueReceipt>> {
        let mut query = self.connection.prepare(&format!(
            "SELECT {COLUMNS} FROM {TABLES} WHERE q.session_id = ?1 ORDER BY q.iteration"
        ))?;
        let rows = query.query_map([session], receipt_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The latest reviews, newest first.
    pub(crate) fn sent_reviews(&self, session: &str) -> Result<Vec<SentReview>> {
        let mut query = self.connection.prepare(&format!(
            "SELECT {COLUMNS}, a.target, p.packet, n.state, n.detail FROM {TABLES}
             JOIN agent_binding a ON a.id = b.binding_id
             LEFT JOIN receiver_notification n ON n.packet_id = q.packet_id
             WHERE q.session_id = ?1 ORDER BY q.iteration DESC LIMIT ?2"
        ))?;
        let rows = query.query_map(params![session, SENT], |row| {
            Ok((
                receipt_row(row)?,
                row.get::<_, Vec<u8>>(6)?,
                row.get::<_, Vec<u8>>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, Option<String>>(9)?,
            ))
        })?;
        rows.map(|row| {
            let (receipt, recipient, packet, state, detail) = row?;
            Ok(SentReview {
                receipt,
                recipient: serde_json::from_slice(&recipient)?,
                packet: ReviewPacket::read_json(packet.as_slice())?,
                notification: state.map(|state| (state, detail)),
            })
        })
        .collect()
    }

    pub fn queued_handoff(&self, session: &str, packet: &str) -> Result<Option<QueueReceipt>> {
        read_receipt(&self.connection, session, packet)
    }

    pub fn receiver_queue(
        &self,
        session: &str,
        binding: i64,
        observed: &Observation,
    ) -> Result<Vec<QueueReceipt>> {
        self.verified_agent(session, binding, observed)?;
        let mut query = self.connection.prepare(&format!(
            "SELECT {COLUMNS} FROM {TABLES}
             WHERE q.session_id = ?1 AND b.binding_id = ?2 AND q.acknowledged = 0 ORDER BY q.iteration"
        ))?;
        let rows = query.query_map(params![session, binding], receipt_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn claim_handoff(
        &mut self,
        session: &str,
        binding: i64,
        observed: &Observation,
        packet: &str,
        consumer: &str,
    ) -> Result<QueueClaim> {
        self.verified_agent(session, binding, observed)?;
        validate_id(consumer)?;
        let tx = transaction(&mut self.connection)?;
        let mut receipt = scoped_receipt(&tx, session, packet, binding)?;
        ensure!(
            !receipt.acknowledged,
            "handoff already acknowledged; list pending items"
        );
        let replayed = receipt.consumer.is_some();
        match &receipt.consumer {
            Some(current) => ensure!(
                current == consumer,
                "handoff is already claimed by another consumer"
            ),
            None => {
                tx.execute(
                    "UPDATE queued_handoff SET consumer = ?1 WHERE packet_id = ?2",
                    params![consumer, packet],
                )?;
                receipt.consumer = Some(consumer.into());
            }
        }
        let bytes: Vec<u8> = tx.query_row(
            "SELECT packet FROM outbox_packet WHERE id = ?1",
            [packet],
            |row| row.get(0),
        )?;
        let packet = ReviewPacket::read_json(bytes.as_slice())?;
        tx.commit()?;
        Ok(QueueClaim {
            receipt,
            packet,
            replayed,
        })
    }

    pub fn acknowledge_handoff(
        &mut self,
        session: &str,
        binding: i64,
        observed: &Observation,
        packet: &str,
        consumer: &str,
    ) -> Result<QueueReceipt> {
        self.verified_agent(session, binding, observed)?;
        let tx = transaction(&mut self.connection)?;
        let mut receipt = scoped_receipt(&tx, session, packet, binding)?;
        ensure!(
            receipt.consumer.as_deref() == Some(consumer),
            "claim this handoff with the same consumer before acknowledging it"
        );
        if !receipt.acknowledged {
            tx.execute(
                "UPDATE queued_handoff SET acknowledged = 1 WHERE packet_id = ?1",
                [packet],
            )?;
            receipt.acknowledged = true;
        }
        tx.commit()?;
        Ok(receipt)
    }
}

pub(super) fn record_queue_publication(
    tx: &Transaction<'_>,
    workspace: &crate::vcs::Workspace,
    binding: &AgentBinding,
    packet: &ReviewPacket,
    snapshot: i64,
    confirmed_session_version: i64,
) -> Result<QueueReceipt> {
    let content = packet.content();
    let session_id = &content.session_id;
    let mut session =
        read_session(tx, workspace, session_id)?.context("review session disappeared")?;
    ensure!(
        session.version == confirmed_session_version,
        "review state changed; open a new preview"
    );
    let iteration: i64 = tx.query_row(
        "SELECT coalesce(max(iteration), 0) + 1 FROM queued_handoff WHERE session_id = ?1",
        [session_id],
        |row| row.get(0),
    )?;
    tx.execute(
        "INSERT INTO queued_handoff (packet_id, session_id, iteration) VALUES (?1, ?2, ?3)",
        params![content.packet_id, session_id, iteration],
    )?;
    tx.execute(
        "INSERT INTO delivery_attempt (packet_id, recipient, state, detail)
         VALUES (?1, ?2, 'succeeded', 'published to local pull queue')",
        params![content.packet_id, binding.observation.target.id],
    )?;
    for directive in &content.directives {
        let stored = session
            .state
            .directives
            .iter_mut()
            .find(|saved| saved.directive.id == directive.id)
            .context("previewed directive disappeared")?;
        ensure!(
            stored.status != DirectiveStatus::Resolved
                && (stored.directive.instruction == directive.instruction
                    || directive
                        .instruction
                        .strip_suffix(crate::handoff::REWRITTEN)
                        .is_some_and(|text| stored.directive.instruction == text)),
            "previewed directive changed"
        );
        stored.status = DirectiveStatus::Sent;
        let message = tx.query_row(
            "SELECT m.id FROM review_thread t JOIN thread_message m ON m.thread_id = t.id
             WHERE t.session_id = ?1 AND t.directive_id = ?2 AND m.directive_body = 1
             ORDER BY m.id DESC LIMIT 1",
            params![session_id, directive.id],
            |row| row.get(0),
        )?;
        threads::publish(tx, session_id, binding.id, message)?;
    }
    if !content.directives.is_empty() {
        tx.execute(
            "UPDATE session SET state = ?1, version = version + 1 WHERE id = ?2",
            params![serde_json::to_string(&session.state)?, session_id],
        )?;
    }
    Ok(QueueReceipt {
        packet_id: content.packet_id.clone(),
        binding_id: binding.id,
        snapshot_id: snapshot,
        iteration,
        consumer: None,
        acknowledged: false,
    })
}

fn receipt_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<QueueReceipt> {
    Ok(QueueReceipt {
        packet_id: row.get(0)?,
        binding_id: row.get(1)?,
        snapshot_id: row.get(2)?,
        iteration: row.get(3)?,
        consumer: row.get(4)?,
        acknowledged: row.get(5)?,
    })
}

fn read_receipt(
    connection: &Connection,
    session: &str,
    packet: &str,
) -> Result<Option<QueueReceipt>> {
    Ok(connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM {TABLES} WHERE q.session_id = ?1 AND q.packet_id = ?2"),
            params![session, packet],
            receipt_row,
        )
        .optional()?)
}

fn scoped_receipt(
    connection: &Connection,
    session: &str,
    packet: &str,
    binding: i64,
) -> Result<QueueReceipt> {
    let receipt = read_receipt(connection, session, packet)?
        .context("unknown queued delivery ID in this session")?;
    ensure!(
        receipt.binding_id == binding,
        "queued delivery belongs to another agent binding"
    );
    Ok(receipt)
}
