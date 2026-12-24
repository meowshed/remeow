// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use super::Store;
use crate::agent::Observation;
use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, params};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PendingLaunch {
    pub token: String,
    pub previous: Option<i64>,
    pub target: Option<Observation>,
}

impl Store {
    pub(crate) fn pending_launch(&self) -> Result<Option<PendingLaunch>> {
        let row: Option<(String, Option<i64>, Option<Vec<u8>>)> = self
            .connection
            .query_row(
                "SELECT token, previous_binding, target FROM pending_launch WHERE singleton = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        row.map(|(token, previous, target)| {
            Ok(PendingLaunch {
                token,
                previous,
                target: target
                    .map(|bytes| serde_json::from_slice(&bytes))
                    .transpose()?,
            })
        })
        .transpose()
    }

    pub(crate) fn begin_launch(&self, token: &str, previous: Option<i64>) -> Result<()> {
        let updated = self.connection.execute("INSERT OR IGNORE INTO pending_launch (singleton, token, previous_binding) SELECT 1, ?1, ?2 WHERE (SELECT binding_id FROM active_agent WHERE session_id = 'default') IS ?2", params![token, previous])?;
        ensure!(
            updated == 1,
            "A launch is already pending; resume the existing agent binding"
        );
        Ok(())
    }

    pub(crate) fn observe_launch(&self, token: &str, observation: &Observation) -> Result<()> {
        let observation = observation.in_workspace(&self.workspace)?;
        let updated = self.connection.execute(
            "UPDATE pending_launch SET target = ?1 WHERE singleton = 1 AND token = ?2",
            params![serde_json::to_vec(&observation)?, token],
        )?;
        ensure!(
            updated == 1,
            "Launch recovery changed; inspect the existing agent"
        );
        Ok(())
    }

    pub(crate) fn forget_launch(&self, token: &str) -> Result<()> {
        let updated = self.connection.execute(
            "DELETE FROM pending_launch WHERE singleton = 1 AND token = ?1",
            [token],
        )?;
        ensure!(
            updated == 1,
            "Launch recovery changed; refresh and inspect it again"
        );
        Ok(())
    }
}
