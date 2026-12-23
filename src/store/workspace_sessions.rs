// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension, params};

use super::{MAX_STATE_BYTES, Store, transaction};

const LIMIT: i64 = 64;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkspaceSessionEntry {
    pub id: i64,
    pub name: Option<String>,
}

impl Store {
    pub(crate) fn workspace_sessions(&self) -> Result<Vec<WorkspaceSessionEntry>> {
        let mut query = self
            .connection
            .prepare("SELECT id, name FROM workspace_session ORDER BY recent DESC, id DESC")?;
        let entries = query.query_map([], |row| {
            Ok(WorkspaceSessionEntry {
                id: row.get(0)?,
                name: row.get(1)?,
            })
        })?;
        Ok(entries.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn workspace_session(&self, id: i64) -> Result<(WorkspaceSessionEntry, Vec<u8>)> {
        self.connection
            .query_row(
                "SELECT name, state FROM workspace_session WHERE id = ?1",
                [id],
                |row| {
                    Ok((
                        WorkspaceSessionEntry {
                            id,
                            name: row.get(0)?,
                        },
                        row.get(1)?,
                    ))
                },
            )
            .optional()?
            .context("saved workspace session is unavailable")
    }

    pub(crate) fn touch_workspace_session(&self, id: i64) -> Result<()> {
        self.connection.execute(
            "UPDATE workspace_session SET recent = (SELECT coalesce(max(recent), 0) + 1
             FROM workspace_session) WHERE id = ?1",
            [id],
        )?;
        Ok(())
    }

    pub(crate) fn save_workspace_session(
        &mut self,
        id: Option<i64>,
        name: Option<String>,
        state: &[u8],
    ) -> Result<WorkspaceSessionEntry> {
        ensure!(
            state.len() <= MAX_STATE_BYTES,
            "workspace session exceeds the state size limit"
        );
        if let Some(name) = &name {
            ensure!(
                !name.is_empty()
                    && name.len() <= 96
                    && name.trim() == name
                    && !name.chars().any(char::is_control),
                "workspace session name must use 1–96 bytes of printable text"
            );
        }
        let tx = transaction(&mut self.connection)?;
        let recent: i64 = tx.query_row(
            "SELECT coalesce(max(recent), 0) + 1 FROM workspace_session",
            [],
            |row| row.get(0),
        )?;
        let id = if let Some(id) = id {
            ensure!(
                tx.execute(
                    "UPDATE workspace_session SET state = ?2, recent = ?3 WHERE id = ?1",
                    params![id, state, recent],
                )? == 1,
                "saved workspace session is unavailable"
            );
            id
        } else {
            let count: i64 = tx.query_row("SELECT count(*) FROM workspace_session", [], |row| {
                row.get(0)
            })?;
            ensure!(count < LIMIT, "workspace session registry is full");
            if let Some(name) = &name {
                ensure!(
                    !tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM workspace_session WHERE name = ?1)",
                        [name],
                        |row| row.get::<_, bool>(0)
                    )?,
                    "a workspace session already uses that name"
                );
            }
            tx.execute(
                "INSERT INTO workspace_session (name, state, recent) VALUES (?1, ?2, ?3)",
                params![name, state, recent],
            )?;
            tx.last_insert_rowid()
        };
        tx.commit()?;
        Ok(WorkspaceSessionEntry { id, name })
    }
}
