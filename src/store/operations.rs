// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, params};

use super::{
    AgentBinding, CheckpointMetadata, QueueReceipt, Store, bindings, checkpoints, handoff,
    history::{insert_snapshot, read_manifest, snapshot_info},
    location, transaction, validate_id,
};
use crate::{
    agent::Observation,
    packet::{ReviewPacket, WorkspaceScope},
    vcs::snapshot::{Manifest, SnapshotFile, delta},
};

const MAX_ATTEMPTS: i64 = 64;
const MAX_MUTATIONS: i64 = 128;
const MAX_DETAIL_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MutationState {
    Pending,
    Applied,
    NotApplied,
    NeedsAttention,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Mutation {
    pub id: String,
    pub before_id: i64,
    pub after_id: i64,
    pub state: MutationState,
}

/// Keep this guard alive across the corresponding filesystem writes.
#[must_use = "hold the guard until the filesystem writes have stopped"]
pub struct MutationGuard {
    _lock: location::WorktreeLock,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeliveryState {
    InProgress,
    Succeeded,
    Failed,
    Interrupted,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeliveryOutcome {
    Succeeded {
        detail: String,
    },
    Failed {
        detail: String,
    },
    /// Use only after the running transport is known to have stopped.
    Interrupted {
        detail: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Attempt {
    pub id: i64,
    pub recipient: String,
    pub state: DeliveryState,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingPacket {
    pub snapshot_id: i64,
    pub packet: ReviewPacket,
    pub latest_attempt: Option<Attempt>,
    pub binding: Option<AgentBinding>,
}

impl Store {
    pub fn packet_workspace(&self) -> WorkspaceScope {
        WorkspaceScope {
            backend: self.workspace.id.backend.clone(),
            workspace_id: location::workspace_key(&self.workspace),
        }
    }

    /// Commit the snapshot and immutable pending packet together.
    pub fn stage_handoff(
        &mut self,
        session: &str,
        manifest: &Manifest,
        make_packet: impl FnOnce(i64) -> Result<ReviewPacket>,
    ) -> Result<PendingPacket> {
        Ok(self
            .stage_handoff_for(session, manifest, None, None, None, make_packet)?
            .0)
    }

    pub fn stage_bound_handoff(
        &mut self,
        session: &str,
        binding: &AgentBinding,
        manifest: &Manifest,
        make_packet: impl FnOnce(i64) -> Result<ReviewPacket>,
    ) -> Result<PendingPacket> {
        Ok(self
            .stage_handoff_for(session, manifest, Some(binding), None, None, make_packet)?
            .0)
    }

    pub(crate) fn stage_queued_handoff(
        &mut self,
        session: &str,
        binding: &AgentBinding,
        manifest: &Manifest,
        confirmed: (i64, &CheckpointMetadata),
        retained: Option<(&str, &str)>,
        make_packet: impl FnOnce(i64) -> Result<ReviewPacket>,
    ) -> Result<QueueReceipt> {
        self.stage_handoff_for(
            session,
            manifest,
            Some(binding),
            Some(confirmed),
            retained,
            make_packet,
        )?
        .1
        .context("missing queue publication receipt")
    }

    fn stage_handoff_for(
        &mut self,
        session: &str,
        manifest: &Manifest,
        expected: Option<&AgentBinding>,
        confirmed_checkpoint: Option<(i64, &CheckpointMetadata)>,
        retained: Option<(&str, &str)>,
        make_packet: impl FnOnce(i64) -> Result<ReviewPacket>,
    ) -> Result<(PendingPacket, Option<QueueReceipt>)> {
        let scope = self.packet_workspace();
        let tx = transaction(&mut self.connection)?;
        let binding = bindings::active(&tx, session, &scope.workspace_id)?;
        ensure!(
            binding.as_ref() == expected,
            "active agent changed before staging the packet"
        );
        let info = insert_snapshot(
            &tx,
            &self.workspace,
            session,
            manifest,
            false,
            self.retention,
        )?
        .snapshot;
        let packet = make_packet(info.id)?;
        let content = packet.content();
        let snapshot_id = info.id.to_string();
        let previous = previous_iteration(&tx, session)?.map(|id| id.to_string());
        ensure!(
            content.session_id == session
                && content.workspace == scope
                && content.comparison.baseline == info.baseline
                && content.comparison.previous_snapshot_id == previous
                && content.comparison.snapshot_id.as_deref() == Some(snapshot_id.as_str()),
            "packet does not match the snapshot's workspace, session or comparison"
        );
        tx.execute(
            "INSERT INTO outbox_packet (id, session_id, snapshot_id, packet) VALUES (?1, ?2, ?3, ?4)",
            params![content.packet_id, session, info.id, packet.to_json()?],
        )?;
        if let Some(binding) = &binding {
            tx.execute(
                "INSERT INTO outbox_binding (packet_id, session_id, binding_id) VALUES (?1, ?2, ?3)",
                params![content.packet_id, session, binding.id],
            )?;
        }
        let queued = confirmed_checkpoint
            .map(|(version, metadata)| {
                checkpoints::record(&tx, info.id, metadata)?;
                handoff::record_queue_publication(
                    &tx,
                    &self.workspace,
                    binding
                        .as_ref()
                        .context("queued handoff requires an agent binding")?,
                    &packet,
                    info.id,
                    version,
                )
            })
            .transpose()?;
        if let Some((key, expected)) = retained {
            super::drafts::discard(&tx, key, expected)?;
        }
        tx.commit()?;
        Ok((
            PendingPacket {
                snapshot_id: info.id,
                packet,
                latest_attempt: None,
                binding,
            },
            queued,
        ))
    }

    pub fn pending_packets(&self, session: &str) -> Result<Vec<PendingPacket>> {
        let tx = self.connection.unchecked_transaction()?;
        let mut output = Vec::new();
        {
            let mut query = tx.prepare(
                "SELECT p.id, p.snapshot_id, p.packet, b.binding_id FROM outbox_packet p
                 LEFT JOIN outbox_binding b ON b.packet_id = p.id
                 WHERE p.session_id = ?1 AND NOT EXISTS (
                     SELECT 1 FROM delivery_attempt WHERE packet_id = p.id AND state = 'succeeded'
                 ) ORDER BY snapshot_id",
            )?;
            let mut rows = query.query([session])?;
            while let Some(row) = rows.next()? {
                let id = row.get_ref(0)?.as_str()?;
                let binding = row
                    .get::<_, Option<i64>>(3)?
                    .map(|id| {
                        bindings::read(&tx, session, id, &self.packet_workspace().workspace_id)
                    })
                    .transpose()?;
                output.push(PendingPacket {
                    snapshot_id: row.get(1)?,
                    packet: ReviewPacket::read_json(row.get_ref(2)?.as_blob()?)?,
                    latest_attempt: read_attempt(&tx, id)?,
                    binding,
                });
            }
        }
        tx.commit()?;
        Ok(output)
    }

    pub fn begin_delivery(&mut self, session: &str, packet: &str, recipient: &str) -> Result<i64> {
        self.begin_delivery_for(session, packet, recipient, None)
    }

    pub fn begin_bound_delivery(
        &mut self,
        session: &str,
        packet: &str,
        binding_id: i64,
        observed: &Observation,
    ) -> Result<i64> {
        let binding = self.verified_agent(session, binding_id, observed)?;
        self.begin_delivery_for(
            session,
            packet,
            &binding.observation.target.id,
            Some(binding_id),
        )
    }

    fn begin_delivery_for(
        &mut self,
        session: &str,
        packet: &str,
        recipient: &str,
        binding_id: Option<i64>,
    ) -> Result<i64> {
        validate_id(recipient)?;
        let tx = transaction(&mut self.connection)?;
        let exists: bool = tx.query_row(
            "SELECT EXISTS (
                SELECT 1 FROM outbox_packet p LEFT JOIN outbox_binding b ON b.packet_id = p.id
                WHERE p.session_id = ?1 AND p.id = ?2 AND b.binding_id IS ?3
             )",
            params![session, packet, binding_id],
            |row| row.get(0),
        )?;
        ensure!(
            exists,
            "packet does not belong to this session and agent binding"
        );
        let count: i64 = tx.query_row(
            "SELECT count(*) FROM delivery_attempt WHERE packet_id = ?1",
            [packet],
            |row| row.get(0),
        )?;
        ensure!(
            count < MAX_ATTEMPTS,
            "packet reached its delivery attempt limit"
        );
        if let Some(attempt) = read_attempt(&tx, packet)? {
            ensure!(
                !matches!(
                    attempt.state,
                    DeliveryState::InProgress | DeliveryState::Succeeded
                ),
                "packet already has an active or successful attempt"
            );
        }
        tx.execute(
            "INSERT INTO delivery_attempt (packet_id, recipient, state) VALUES (?1, ?2, 'in_progress')",
            params![packet, recipient],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(id)
    }

    pub fn finish_delivery(
        &mut self,
        session: &str,
        id: i64,
        outcome: DeliveryOutcome,
    ) -> Result<()> {
        self.finish_delivery_for(session, id, None, outcome)
    }

    pub fn finish_bound_delivery(
        &mut self,
        session: &str,
        id: i64,
        binding_id: i64,
        observed: &Observation,
        outcome: DeliveryOutcome,
    ) -> Result<()> {
        self.verified_agent(session, binding_id, observed)?;
        self.finish_delivery_for(session, id, Some(binding_id), outcome)
    }

    fn finish_delivery_for(
        &mut self,
        session: &str,
        id: i64,
        binding_id: Option<i64>,
        outcome: DeliveryOutcome,
    ) -> Result<()> {
        let (state, detail) = match &outcome {
            DeliveryOutcome::Succeeded { detail } => ("succeeded", detail),
            DeliveryOutcome::Failed { detail } => ("failed", detail),
            DeliveryOutcome::Interrupted { detail } => ("interrupted", detail),
        };
        ensure!(
            detail.len() <= MAX_DETAIL_BYTES,
            "delivery outcome exceeds its detail budget"
        );
        let updated = self.connection.execute(
            "UPDATE delivery_attempt SET state = ?1, detail = ?2
             WHERE id = ?3 AND state = 'in_progress' AND packet_id IN (
                 SELECT p.id FROM outbox_packet p LEFT JOIN outbox_binding b ON b.packet_id = p.id
                 WHERE p.session_id = ?4 AND b.binding_id IS ?5
             )",
            params![state, detail, id, session, binding_id],
        )?;
        ensure!(
            updated == 1,
            "attempt is no longer active for this session and agent binding"
        );
        Ok(())
    }

    pub fn previous_iteration(&self, session: &str) -> Result<Option<i64>> {
        previous_iteration(&self.connection, session)
    }

    pub fn discard_pending(&mut self, session: &str, packet: &str) -> Result<()> {
        let deleted = self.connection.execute(
            "DELETE FROM outbox_packet
             WHERE session_id = ?1 AND id = ?2 AND NOT EXISTS (
                 SELECT 1 FROM delivery_attempt WHERE packet_id = ?2 AND state IN ('in_progress', 'succeeded')
             )",
            params![session, packet],
        )?;
        ensure!(
            deleted == 1,
            "packet is unavailable, active or already delivered"
        );
        Ok(())
    }

    /// Record the intended change before making any filesystem writes.
    pub fn plan_mutation(
        &mut self,
        session: &str,
        id: &str,
        before: i64,
        after: i64,
    ) -> Result<MutationGuard> {
        validate_id(id)?;
        let lock = location::lock_file(&self.worktree_lock)?;
        let tx = transaction(&mut self.connection)?;
        snapshot_info(&tx, &self.workspace, session, before)?;
        snapshot_info(&tx, &self.workspace, session, after)?;
        let count: i64 = tx.query_row("SELECT count(*) FROM mutation_journal", [], |row| {
            row.get(0)
        })?;
        ensure!(
            count < MAX_MUTATIONS,
            "mutation journal reached its record limit"
        );
        let unresolved: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM mutation_journal WHERE state IN ('pending', 'needs_attention'))",
            [], |row| row.get(0),
        )?;
        ensure!(
            !unresolved,
            "reconcile the existing worktree mutation first"
        );
        ensure!(
            !delta(&read_manifest(&tx, before)?, &read_manifest(&tx, after)?).is_empty(),
            "mutation must change at least one path"
        );
        tx.execute(
            "INSERT INTO mutation_journal VALUES (?1, ?2, ?3, ?4, 'pending')",
            params![id, session, before, after],
        )?;
        tx.commit()?;
        Ok(MutationGuard { _lock: lock })
    }

    pub fn mutations(&self, session: &str) -> Result<Vec<Mutation>> {
        let mut query = self.connection.prepare(
            "SELECT id, before_id, after_id, state FROM mutation_journal WHERE session_id = ?1 ORDER BY rowid",
        )?;
        let mut rows = query.query([session])?;
        let mut output = Vec::new();
        while let Some(row) = rows.next()? {
            output.push(Mutation {
                id: row.get(0)?,
                before_id: row.get(1)?,
                after_id: row.get(2)?,
                state: mutation_state(row.get_ref(3)?.as_str()?)?,
            });
        }
        Ok(output)
    }

    /// Compare only affected paths against the saved pre- and post-images.
    /// A mixed or externally edited state remains protected for recovery.
    pub fn reconcile_mutation(
        &mut self,
        session: &str,
        id: &str,
        observe: impl FnOnce(&std::collections::BTreeSet<std::path::PathBuf>) -> Result<Manifest>,
    ) -> Result<MutationState> {
        let _recovery_lock = location::lock_file(&self.worktree_lock)?;
        let tx = transaction(&mut self.connection)?;
        let (before, after, state): (i64, i64, String) = tx.query_row(
            "SELECT before_id, after_id, state FROM mutation_journal WHERE id = ?1 AND session_id = ?2",
            params![id, session], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        ).optional()?.context("unknown mutation in this session")?;
        let state = mutation_state(&state)?;
        if matches!(state, MutationState::Applied | MutationState::NotApplied) {
            return Ok(state);
        }
        let before = read_manifest(&tx, before)?;
        let after = read_manifest(&tx, after)?;
        let changed = delta(&before, &after);
        let observed = observe(&changed.keys().map(|path| path.to_path_buf()).collect())?;
        let matches = |expected: &Manifest| {
            changed.keys().all(|path| {
                observed.get(*path).is_some_and(|entry| {
                    entry == expected.get(*path).unwrap_or(&SnapshotFile::Absent)
                })
            })
        };
        let (state, label) = if matches(&after) {
            (MutationState::Applied, "applied")
        } else if matches(&before) {
            (MutationState::NotApplied, "not_applied")
        } else {
            (MutationState::NeedsAttention, "needs_attention")
        };
        tx.execute(
            "UPDATE mutation_journal SET state = ?1 WHERE id = ?2",
            params![label, id],
        )?;
        tx.commit()?;
        Ok(state)
    }

    pub fn release_mutation(&mut self, session: &str, id: &str) -> Result<()> {
        let _recovery_lock = location::lock_file(&self.worktree_lock)?;
        let deleted = self.connection.execute(
            "DELETE FROM mutation_journal WHERE session_id = ?1 AND id = ?2
             AND state IN ('applied', 'not_applied')",
            params![session, id],
        )?;
        ensure!(deleted == 1, "only reconciled mutations can be released");
        Ok(())
    }
}

fn previous_iteration(connection: &Connection, session: &str) -> Result<Option<i64>> {
    Ok(connection.query_row(
        "SELECT max(p.snapshot_id) FROM outbox_packet p
         JOIN delivery_attempt a ON a.packet_id = p.id
         WHERE p.session_id = ?1 AND a.state = 'succeeded'",
        [session],
        |row| row.get(0),
    )?)
}

fn mutation_state(label: &str) -> Result<MutationState> {
    Ok(match label {
        "pending" => MutationState::Pending,
        "applied" => MutationState::Applied,
        "not_applied" => MutationState::NotApplied,
        "needs_attention" => MutationState::NeedsAttention,
        _ => bail!("unknown mutation state {label:?}"),
    })
}

fn read_attempt(connection: &Connection, packet: &str) -> Result<Option<Attempt>> {
    let stored = connection.query_row(
        "SELECT id, recipient, state, detail FROM delivery_attempt WHERE packet_id = ?1 ORDER BY id DESC LIMIT 1",
        [packet], |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, String>(2)?, row.get(3)?)),
    ).optional()?;
    stored
        .map(|(id, recipient, label, detail)| {
            let state = match label.as_str() {
                "in_progress" => DeliveryState::InProgress,
                "succeeded" => DeliveryState::Succeeded,
                "failed" => DeliveryState::Failed,
                "interrupted" => DeliveryState::Interrupted,
                _ => bail!("unknown delivery attempt state {label:?}"),
            };
            Ok(Attempt {
                id,
                recipient,
                state,
                detail,
            })
        })
        .transpose()
}
