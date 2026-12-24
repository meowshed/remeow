// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::agent::Observation;

use super::{Store, location, transaction, validate_id};

const MAX_BINDINGS: i64 = 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AgentBinding {
    pub id: i64,
    pub workspace_id: String,
    pub session: String,
    pub observation: Observation,
}

impl Store {
    pub fn active_agent(&self, session: &str) -> Result<Option<AgentBinding>> {
        active(
            &self.connection,
            session,
            &location::workspace_key(&self.workspace),
        )
    }

    pub fn connect_agent(&mut self, session: &str, target: &Observation) -> Result<AgentBinding> {
        self.connect_agent_for(session, target, None)
    }

    pub(crate) fn confirm_agent(
        &mut self,
        session: &str,
        target: &Observation,
        expected: Option<i64>,
    ) -> Result<AgentBinding> {
        self.connect_agent_for(session, target, Some(expected))
    }

    fn connect_agent_for(
        &mut self,
        session: &str,
        target: &Observation,
        expectation: Option<Option<i64>>,
    ) -> Result<AgentBinding> {
        validate_id(session)?;
        let observation = target.in_workspace(&self.workspace)?;
        let key = location::workspace_key(&self.workspace);
        let tx = transaction(&mut self.connection)?;
        let current = active(&tx, session, &key)?;
        if let Some(expected) = expectation {
            ensure!(
                current.as_ref().map(|binding| binding.id) == expected,
                "active agent changed since the preview; connect again"
            );
        }
        if let Some(binding) = current
            && binding.observation.same_instance(&observation)
        {
            tx.execute("DELETE FROM pending_launch WHERE singleton = 1", [])?;
            tx.commit()?;
            return Ok(binding);
        }
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM session WHERE id = ?1)",
            [session],
            |row| row.get(0),
        )?;
        ensure!(exists, "review session does not exist");
        let count: i64 = tx.query_row(
            "SELECT count(*) FROM agent_binding WHERE session_id = ?1",
            [session],
            |row| row.get(0),
        )?;
        ensure!(
            count < MAX_BINDINGS,
            "review session reached its binding history limit"
        );
        tx.execute(
            "INSERT INTO agent_binding (session_id, target) VALUES (?1, ?2)",
            params![session, serde_json::to_vec(&observation)?],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO active_agent (session_id, binding_id) VALUES (?1, ?2)
             ON CONFLICT(session_id) DO UPDATE SET binding_id = excluded.binding_id",
            params![session, id],
        )?;
        tx.execute("DELETE FROM pending_launch WHERE singleton = 1", [])?;
        tx.commit()?;
        Ok(AgentBinding {
            id,
            workspace_id: key,
            session: session.to_owned(),
            observation,
        })
    }

    pub fn disconnect_agent(&mut self, session: &str, expected: i64) -> Result<()> {
        let updated = self.connection.execute(
            "DELETE FROM active_agent WHERE session_id = ?1 AND binding_id = ?2",
            params![session, expected],
        )?;
        ensure!(
            updated == 1,
            "active agent changed; refresh the binding before disconnecting"
        );
        Ok(())
    }

    /// Validate an inbound claim against the active binding and worktree.
    pub fn verify_active_agent(
        &self,
        session: &str,
        expected: i64,
        observed: &Observation,
    ) -> Result<AgentBinding> {
        let binding = self
            .active_agent(session)?
            .context("session has no bound agent")?;
        ensure!(binding.id == expected, "active agent binding changed");
        self.verify_agent(&binding, observed)?;
        Ok(binding)
    }

    pub(super) fn verify_agent(
        &self,
        binding: &AgentBinding,
        observed: &Observation,
    ) -> Result<()> {
        ensure!(
            binding.workspace_id == location::workspace_key(&self.workspace),
            "agent binding belongs to another worktree"
        );
        let current = observed.in_workspace(&self.workspace)?;
        ensure!(
            binding.observation.same_instance(&current),
            "the observed target does not match the saved agent instance"
        );
        Ok(())
    }

    pub(super) fn verified_agent(
        &self,
        session: &str,
        id: i64,
        observed: &Observation,
    ) -> Result<AgentBinding> {
        let binding = read(
            &self.connection,
            session,
            id,
            &location::workspace_key(&self.workspace),
        )?;
        self.verify_agent(&binding, observed)?;
        Ok(binding)
    }
}

pub(super) fn active(
    connection: &Connection,
    session: &str,
    workspace_id: &str,
) -> Result<Option<AgentBinding>> {
    let id = connection
        .query_row(
            "SELECT binding_id FROM active_agent WHERE session_id = ?1",
            [session],
            |row| row.get(0),
        )
        .optional()?;
    id.map(|id| read(connection, session, id, workspace_id))
        .transpose()
}

pub(super) fn read(
    connection: &Connection,
    session: &str,
    id: i64,
    workspace_id: &str,
) -> Result<AgentBinding> {
    let data: Vec<u8> = connection
        .query_row(
            "SELECT target FROM agent_binding WHERE session_id = ?1 AND id = ?2",
            params![session, id],
            |row| row.get(0),
        )
        .optional()?
        .context("agent binding does not belong to this session")?;
    Ok(AgentBinding {
        id,
        workspace_id: workspace_id.to_owned(),
        session: session.to_owned(),
        observation: Observation::read(data.as_slice())?,
    })
}
