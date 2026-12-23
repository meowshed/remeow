// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, params};

use super::{Store, transaction};
use crate::tracker::{Key, LinkedTask, Page, Query};

impl Store {
    pub(crate) fn linked_task(&self) -> Result<Option<LinkedTask>> {
        let data: Option<String> = self
            .connection
            .query_row(
                "SELECT data FROM linked_task WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        data.map(|data| Ok(serde_json::from_str(&data)?))
            .transpose()
    }

    pub(crate) fn link_task(&mut self, task: &LinkedTask, expected: Option<&Key>) -> Result<()> {
        self.write_task(task, expected, false)
    }

    pub(crate) fn refresh_task(&mut self, task: &LinkedTask) -> Result<()> {
        self.write_task(task, Some(&task.task.key), true)
    }

    fn write_task(
        &mut self,
        task: &LinkedTask,
        expected: Option<&Key>,
        refresh: bool,
    ) -> Result<()> {
        let tx = transaction(&mut self.connection)?;
        let current: Option<String> = tx
            .query_row(
                "SELECT data FROM linked_task WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        let current: Option<LinkedTask> =
            current.as_deref().map(serde_json::from_str).transpose()?;
        ensure!(
            current.as_ref().map(|previous| &previous.task.key) == expected
                || (!refresh
                    && current
                        .as_ref()
                        .is_some_and(|previous| previous.task.key == task.task.key)),
            "linked issue changed; reopen the worktree task",
        );
        if current.as_ref().is_none_or(|previous| {
            previous.task.key != task.task.key || previous.fetched_at <= task.fetched_at
        }) {
            tx.execute(
                "INSERT INTO linked_task VALUES (1, ?1) ON CONFLICT(singleton) DO UPDATE SET data = excluded.data",
                [serde_json::to_string(task)?],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn track_cache(&self, query: &Query) -> Result<Option<Page>> {
        let data: Option<String> = self
            .connection
            .query_row(
                "SELECT data FROM tracker_cache WHERE query = ?1",
                [serde_json::to_string(query)?],
                |row| row.get(0),
            )
            .optional()?;
        data.map(|data| Ok(serde_json::from_str(&data)?))
            .transpose()
    }

    pub(crate) fn cache_tasks(&mut self, query: &Query, page: &Page) -> Result<()> {
        let tx = transaction(&mut self.connection)?;
        tx.execute(
            "INSERT INTO tracker_cache VALUES (?1, ?2, ?3)
             ON CONFLICT(query) DO UPDATE SET data = excluded.data, fetched_at = excluded.fetched_at
             WHERE tracker_cache.fetched_at <= excluded.fetched_at",
            params![
                serde_json::to_string(query)?,
                serde_json::to_string(page)?,
                page.fetched_at
            ],
        )?;
        tx.execute("DELETE FROM tracker_cache WHERE query IN
            (SELECT query FROM tracker_cache ORDER BY fetched_at DESC, query DESC LIMIT -1 OFFSET 16)", [])?;
        tx.commit()?;
        Ok(())
    }
}
