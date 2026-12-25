// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, params};

use super::{Store, transaction};

impl Store {
    pub(crate) fn retained_draft(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT body FROM composer_draft WHERE scope = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Every draft whose scope starts with `prefix`, oldest first.
    pub(crate) fn retained_drafts(&self, prefix: &str) -> Result<Vec<(String, String)>> {
        let mut query = self.connection.prepare(
            "SELECT scope, body FROM composer_draft WHERE substr(scope, 1, length(?1)) = ?1 ORDER BY rowid",
        )?;
        let rows = query.query_map([prefix], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn keep_draft(
        &mut self,
        key: &str,
        expected: Option<&str>,
        body: &str,
    ) -> Result<()> {
        ensure!(
            key.len() <= 512 && body.len() <= 131072,
            "draft exceeds local storage bounds"
        );
        let tx = transaction(&mut self.connection)?;
        let current: Option<String> = tx
            .query_row(
                "SELECT body FROM composer_draft WHERE scope = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()?;
        ensure!(
            current.as_deref() == expected,
            "another reviewer changed the retained draft; reopen or keep editing"
        );
        tx.execute("INSERT INTO composer_draft(scope, body) VALUES (?1, ?2) ON CONFLICT(scope) DO UPDATE SET body=excluded.body", params![key, body])?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn discard_draft(&mut self, key: &str, expected: &str) -> Result<()> {
        // A later retained draft from another process must survive this action.
        discard(&self.connection, key, expected)
    }
}

pub(super) fn discard(connection: &rusqlite::Connection, key: &str, expected: &str) -> Result<()> {
    connection.execute(
        "DELETE FROM composer_draft WHERE scope = ?1 AND body = ?2",
        params![key, expected],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        store::Retention,
        vcs::{BackendId, Workspace, WorkspaceId},
    };

    #[test]
    fn retained_drafts_survive_reopen_and_competing_writers() {
        let area = tempfile::tempdir().unwrap();
        let root = area.path().canonicalize().unwrap().join("worktree");
        std::fs::create_dir(&root).unwrap();
        let workspace = Workspace {
            root: root.clone(),
            id: WorkspaceId {
                backend: BackendId("directory".into()),
                identity: root,
            },
            script: None,
        };
        let state = area.path().canonicalize().unwrap().join("state");
        let mut first = Store::open_in(&state, &workspace, Retention::default()).unwrap();
        first.keep_draft("thread:2", None, "first").unwrap();
        let mut second = Store::open_in(&state, &workspace, Retention::default()).unwrap();
        assert_eq!(
            second.retained_draft("thread:2").unwrap().as_deref(),
            Some("first")
        );
        second
            .keep_draft("thread:2", Some("first"), "second")
            .unwrap();
        assert!(first.keep_draft("thread:2", Some("first"), "lost").is_err());
        assert_eq!(first.retained_drafts("thread:").unwrap().len(), 1);
        assert!(first.retained_drafts("directive:").unwrap().is_empty());
        first.discard_draft("thread:2", "first").unwrap();
        assert_eq!(
            first.retained_draft("thread:2").unwrap().as_deref(),
            Some("second")
        );
        second.discard_draft("thread:2", "second").unwrap();
        assert!(first.retained_draft("thread:2").unwrap().is_none());
    }
}
