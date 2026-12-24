// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::vcs::{
    Comparison,
    checkpoint::{self, CaptureScope, CheckpointPolicy, Coverage, Observation},
    display_path,
    snapshot::{CaptureLimits, SnapshotFile},
};

use super::{CaptureOutcome, Store, history::insert_snapshot, location, transaction, validate_id};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EditorWindow {
    pub before: i64,
    pub after: i64,
    pub path: std::path::PathBuf,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct CheckpointMetadata {
    pub label: String,
    pub created: u64,
    pub policy: CheckpointPolicy,
    pub coverage: Coverage,
    pub limits: CaptureLimits,
}

pub struct CheckpointComparison {
    pub comparison: Comparison,
    pub metadata: Option<CheckpointMetadata>,
    pub coverage: Coverage,
    pub unavailable: usize,
}

impl CheckpointMetadata {
    pub fn from_observation(
        label: &str,
        observation: &Observation,
        limits: CaptureLimits,
    ) -> Result<Self> {
        validate_id(label)?;
        ensure!(label.len() <= 128, "checkpoint label exceeds 128 bytes");
        if let Some((path, reason)) = observation.unavailable.first() {
            if *reason == crate::vcs::Unavailable::OverBudget {
                anyhow::bail!("{} exceeds capture budget", display_path(path));
            }
            anyhow::bail!(
                "checkpoint source unavailable: {} ({reason:?})",
                display_path(path)
            );
        }
        Ok(Self {
            label: label.to_owned(),
            created: unix_time(),
            policy: observation.policy.clone(),
            coverage: observation.coverage.clone(),
            limits,
        })
    }

    pub fn age_seconds(&self) -> u64 {
        unix_time().saturating_sub(self.created)
    }
}

impl Store {
    pub fn record_editor_window(
        &mut self,
        session: &str,
        path: &Path,
        before: SnapshotFile,
        after: SnapshotFile,
    ) -> Result<Option<EditorWindow>> {
        if before == after {
            return Ok(None);
        }
        crate::packet::RepoPath::from_relative(path)?;
        let tx = transaction(&mut self.connection)?;
        // Keep both images while inserting them so normal pruning can retire
        // a complete observation once it reaches the retention boundary.
        let save = |file| {
            insert_snapshot(
                &tx,
                &self.workspace,
                session,
                &[(path.to_owned(), file)].into(),
                true,
                self.retention,
            )
            .map(|captured| captured.snapshot.id)
        };
        let before = save(before)?;
        let after = save(after)?;
        tx.execute(
            "INSERT INTO editor_window (before_id, after_id, session_id, path) VALUES (?1, ?2, ?3, ?4)",
            params![before, after, session, location::encode(path.as_os_str())],
        )?;
        tx.execute(
            "UPDATE snapshot SET pinned = 0, editor_image = 1 WHERE id IN (?1, ?2)",
            params![before, after],
        )?;
        tx.commit()?;
        Ok(Some(EditorWindow {
            before,
            after,
            path: path.to_owned(),
        }))
    }

    pub fn editor_windows(&self, session: &str) -> Result<Vec<EditorWindow>> {
        let mut query = self.connection.prepare("SELECT before_id, after_id, path FROM editor_window WHERE session_id = ?1 ORDER BY before_id")?;
        let mut rows = query.query([session])?;
        let mut output = Vec::new();
        while let Some(row) = rows.next()? {
            output.push(EditorWindow {
                before: row.get(0)?,
                after: row.get(1)?,
                path: location::decode(row.get(2)?)?.into(),
            });
        }
        Ok(output)
    }

    pub fn compare_checkpoint(
        &self,
        session: &str,
        id: i64,
        fallback_scope: &CaptureScope,
        limits: CaptureLimits,
        cancel: &CancellationToken,
    ) -> Result<CheckpointComparison> {
        let saved = self.snapshot(session, id)?;
        let metadata = self.checkpoint_metadata(session, id)?;
        let observed = match &metadata {
            Some(metadata) => {
                checkpoint::current(&self.workspace, &metadata.policy, metadata.limits, cancel)?
            }
            None if saved.info.editor_image => {
                let mut manifest = crate::vcs::snapshot::Manifest::new();
                for path in saved.manifest.keys() {
                    ensure!(
                        !cancel.is_cancelled(),
                        "checkpoint comparison was cancelled"
                    );
                    manifest.insert(
                        path.clone(),
                        checkpoint::observe_file(&self.workspace, path, limits.file_bytes)?,
                    );
                }
                Observation {
                    coverage: Coverage {
                        included: manifest.len(),
                        ..Coverage::default()
                    },
                    manifest,
                    policy: CheckpointPolicy::default(),
                    unavailable: Vec::new(),
                }
            }
            None => checkpoint::capture(&self.workspace, fallback_scope, limits, cancel)?,
        };
        let label = metadata.as_ref().map_or_else(
            || {
                if saved.info.editor_image {
                    format!("Editor image {id}")
                } else {
                    format!("Snapshot {id}")
                }
            },
            |metadata| metadata.label.clone(),
        );
        let head = self
            .workspace
            .backend()
            .resolve_base(&self.workspace, "HEAD")
            .ok()
            .and_then(|base| base.revision);
        let comparison = checkpoint::compare(
            &self.workspace,
            id,
            &label,
            head,
            &saved.manifest,
            &observed,
        );
        Ok(CheckpointComparison {
            comparison,
            metadata,
            coverage: observed.coverage,
            unavailable: observed.unavailable.len(),
        })
    }

    pub fn save_checkpoint(
        &mut self,
        session: &str,
        observation: &Observation,
        label: &str,
        limits: CaptureLimits,
    ) -> Result<CaptureOutcome> {
        let metadata = CheckpointMetadata::from_observation(label, observation, limits)?;
        let tx = transaction(&mut self.connection)?;
        let captured = insert_snapshot(
            &tx,
            &self.workspace,
            session,
            &observation.manifest,
            false,
            self.retention,
        )?;
        record(&tx, captured.snapshot.id, &metadata)?;
        tx.commit()?;
        Ok(captured)
    }

    pub fn checkpoint_metadata(
        &self,
        session: &str,
        id: i64,
    ) -> Result<Option<CheckpointMetadata>> {
        let bytes: Option<Vec<u8>> = self.connection.query_row(
            "SELECT m.metadata FROM checkpoint_metadata m JOIN snapshot s ON s.id = m.snapshot_id
             WHERE s.session_id = ?1 AND s.id = ?2",
            params![session, id], |row| row.get(0),
        ).optional()?;
        bytes
            .map(|bytes| serde_json::from_slice(&bytes).map_err(Into::into))
            .transpose()
    }
}

pub(super) fn record(tx: &Transaction<'_>, id: i64, metadata: &CheckpointMetadata) -> Result<()> {
    tx.execute(
        "INSERT INTO checkpoint_metadata (snapshot_id, metadata) VALUES (?1, ?2)",
        params![id, serde_json::to_vec(metadata)?],
    )?;
    Ok(())
}

fn unix_time() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
