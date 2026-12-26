// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::BTreeSet,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use tokio_util::sync::CancellationToken;

use super::{Retention, Store, location, read_session, transaction, typed_revision};
use crate::vcs::{
    Revision, VcsBackend,
    snapshot::{CaptureLimits, CaptureRequest, Manifest, OpaqueKind, SnapshotFile},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Snapshot {
    pub info: SnapshotInfo,
    pub manifest: Manifest,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct SnapshotInfo {
    pub id: i64,
    pub session_id: String,
    pub baseline: Option<Revision>,
    pub pinned: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub editor_image: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct CaptureOutcome {
    pub snapshot: SnapshotInfo,
    pub pruned: Vec<i64>,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct StorageStats {
    pub snapshots: u32,
    pub manifest_rows: u32,
    pub unique_blobs: u32,
    pub blob_bytes: u64,
}

impl Store {
    pub fn capture(
        &mut self,
        backend: &impl VcsBackend,
        session_id: &str,
        limits: CaptureLimits,
        cancel: &CancellationToken,
    ) -> Result<CaptureOutcome> {
        let _capture_lock = location::lock_file(&self.worktree_lock)?;
        let session = self.session(session_id)?.context("unknown session")?;
        let (previous, retained) = self.latest_paths(session_id)?;
        let request = CaptureRequest {
            baseline: if previous.is_none() {
                session.baseline.revision.as_ref()
            } else {
                None
            },
            retained_paths: &retained,
            limits,
        };
        let manifest = self.observe(backend, &request, cancel)?;
        ensure!(!cancel.is_cancelled(), "snapshot capture was cancelled");
        self.persist_snapshot(session_id, &manifest, false)
    }

    fn latest_paths(&self, session_id: &str) -> Result<(Option<i64>, BTreeSet<PathBuf>)> {
        let tx = self.connection.unchecked_transaction()?;
        let latest = tx.query_row(
            "SELECT max(id) FROM snapshot WHERE session_id = ?1 AND editor_image = 0",
            [session_id],
            |row| row.get(0),
        )?;
        let mut paths = BTreeSet::new();
        if let Some(id) = latest {
            let mut query = tx.prepare(
                "SELECT path FROM snapshot_file WHERE snapshot_id = ?1 AND kind <> 'absent'",
            )?;
            let mut rows = query.query([id])?;
            while let Some(row) = rows.next()? {
                let path = PathBuf::from(location::decode(row.get(0)?)?);
                validate_path(&path)?;
                paths.insert(path);
            }
        }
        tx.commit()?;
        Ok((latest, paths))
    }

    pub fn observe(
        &self,
        backend: &impl VcsBackend,
        request: &CaptureRequest<'_>,
        cancel: &CancellationToken,
    ) -> Result<Manifest> {
        ensure!(
            backend.id() == self.workspace.id.backend,
            "capture backend differs from workspace backend"
        );
        Ok(backend.capture_snapshot(&self.workspace, request, cancel)?)
    }

    pub fn retain_snapshot(
        &mut self,
        session_id: &str,
        manifest: &Manifest,
        pinned: bool,
    ) -> Result<SnapshotInfo> {
        Ok(self
            .persist_snapshot(session_id, manifest, pinned)?
            .snapshot)
    }

    fn persist_snapshot(
        &mut self,
        session_id: &str,
        manifest: &Manifest,
        pinned: bool,
    ) -> Result<CaptureOutcome> {
        let tx = transaction(&mut self.connection)?;
        let info = insert_snapshot(
            &tx,
            &self.workspace,
            session_id,
            manifest,
            pinned,
            self.retention,
        )?;
        tx.commit()?;
        Ok(info)
    }

    pub fn latest_snapshot(&self, session_id: &str) -> Result<Option<SnapshotInfo>> {
        latest_id(&self.connection, session_id)?
            .map(|id| self.snapshot_info(session_id, id))
            .transpose()
    }

    pub fn snapshot_info(&self, session_id: &str, id: i64) -> Result<SnapshotInfo> {
        snapshot_info(&self.connection, &self.workspace, session_id, id)
    }

    pub fn snapshot(&self, session_id: &str, id: i64) -> Result<Snapshot> {
        let tx = self.connection.unchecked_transaction()?;
        let info = snapshot_info(&tx, &self.workspace, session_id, id)?;
        let manifest = read_manifest(&tx, id)?;
        tx.commit()?;
        Ok(Snapshot { info, manifest })
    }

    pub fn snapshots(&self, session_id: &str) -> Result<Vec<SnapshotInfo>> {
        self.list_snapshots(session_id, true)
    }

    /// Retained workspace comparisons, excluding single-file editor observations.
    pub fn checkpoint_snapshots(&self, session_id: &str) -> Result<Vec<SnapshotInfo>> {
        self.list_snapshots(session_id, false)
    }

    fn list_snapshots(
        &self,
        session_id: &str,
        include_editor_images: bool,
    ) -> Result<Vec<SnapshotInfo>> {
        let mut query = self.connection.prepare(
            "SELECT id, baseline_revision, pinned, editor_image FROM snapshot
             WHERE session_id = ?1 AND (?2 OR editor_image = 0) ORDER BY id",
        )?;
        let rows = query.query_map(params![session_id, include_editor_images], |row| {
            Ok(SnapshotInfo {
                id: row.get(0)?,
                session_id: session_id.into(),
                baseline: typed_revision(&self.workspace, row.get(1)?),
                pinned: row.get(2)?,
                editor_image: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_pinned(&mut self, session_id: &str, id: i64, pinned: bool) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE snapshot SET pinned = ?1 WHERE session_id = ?2 AND id = ?3",
            params![pinned, session_id, id],
        )?;
        ensure!(changed == 1, "snapshot does not belong to this session");
        Ok(())
    }

    pub fn stats(&self) -> Result<StorageStats> {
        stats(&self.connection)
    }

    /// Apply the configured budgets, preserving snapshots used by live records.
    pub fn prune(&mut self) -> Result<Vec<i64>> {
        let tx = transaction(&mut self.connection)?;
        let pruned = prune(&tx, self.retention, None)?;
        tx.commit()?;
        Ok(pruned)
    }
}

fn latest_id(connection: &Connection, session_id: &str) -> Result<Option<i64>> {
    Ok(connection.query_row(
        "SELECT max(id) FROM snapshot WHERE session_id = ?1",
        [session_id],
        |row| row.get(0),
    )?)
}

pub(super) fn insert_snapshot(
    tx: &Transaction<'_>,
    workspace: &crate::vcs::Workspace,
    session_id: &str,
    manifest: &Manifest,
    pinned: bool,
    retention: Retention,
) -> Result<CaptureOutcome> {
    ensure!(
        manifest.len() <= retention.manifest_rows as usize,
        "snapshot alone exceeds the store's manifest budget"
    );
    let session = read_session(tx, workspace, session_id)?.context("unknown session")?;
    let baseline = session.baseline.revision;
    tx.execute(
        "INSERT INTO snapshot (session_id, baseline_revision, pinned) VALUES (?1, ?2, ?3)",
        params![
            session_id,
            baseline.as_ref().map(|revision| &revision.id),
            pinned
        ],
    )?;
    let id = tx.last_insert_rowid();
    write_manifest(tx, id, manifest, retention.blob_bytes)?;
    let pruned = prune(tx, retention, Some(id))?;
    let snapshot = SnapshotInfo {
        id,
        session_id: session_id.into(),
        baseline,
        pinned,
        editor_image: false,
    };
    Ok(CaptureOutcome { snapshot, pruned })
}

pub(super) fn snapshot_info(
    connection: &Connection,
    workspace: &crate::vcs::Workspace,
    session_id: &str,
    id: i64,
) -> Result<SnapshotInfo> {
    connection
        .query_row(
            "SELECT baseline_revision, pinned, editor_image FROM snapshot WHERE session_id = ?1 AND id = ?2",
            params![session_id, id],
            |row| {
                Ok(SnapshotInfo {
                    id,
                    session_id: session_id.into(),
                    baseline: typed_revision(workspace, row.get(0)?),
                    pinned: row.get(1)?,
                    editor_image: row.get(2)?,
                })
            },
        )
        .optional()?
        .context("snapshot does not belong to this session")
}

fn write_manifest(tx: &Transaction<'_>, id: i64, manifest: &Manifest, budget: u64) -> Result<()> {
    let mut store_blob = tx.prepare(
        "INSERT INTO blob (digest, bytes) VALUES (?1, ?2) ON CONFLICT(digest) DO NOTHING",
    )?;
    let mut check_blob = tx.prepare("SELECT bytes = ?2 FROM blob WHERE digest = ?1")?;
    let mut store_file = tx.prepare("INSERT INTO snapshot_file VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
    let mut distinct = BTreeSet::new();
    let mut remaining = budget;
    for (path, file) in manifest {
        validate_path(path)?;
        let (kind, permissions, bytes, opaque) = match file {
            SnapshotFile::Absent => ("absent", None, None, None),
            SnapshotFile::Regular { permissions, bytes } => (
                "regular",
                Some(*permissions),
                Some(std::borrow::Cow::Borrowed(bytes.as_ref())),
                None,
            ),
            SnapshotFile::Symlink { target } => (
                "symlink",
                None,
                Some(std::borrow::Cow::Owned(location::encode(
                    target.as_os_str(),
                ))),
                None,
            ),
            SnapshotFile::Opaque { kind, revision } => {
                if let Some(revision) = revision {
                    super::validate_id(revision)?;
                }
                (
                    match kind {
                        OpaqueKind::Gitlink => "gitlink",
                        OpaqueKind::NestedRepository => "nested_repository",
                    },
                    None,
                    None,
                    revision.as_deref(),
                )
            }
        };
        let digest = if let Some(bytes) = bytes {
            let hash = blake3::hash(&bytes);
            if distinct.insert(*hash.as_bytes()) {
                remaining = remaining
                    .checked_sub(bytes.len() as u64)
                    .context("snapshot alone exceeds the store's unique blob budget")?;
            }
            if store_blob.execute(params![hash.as_bytes(), bytes.as_ref()])? == 0 {
                let matches: bool = check_blob
                    .query_row(params![hash.as_bytes(), bytes.as_ref()], |row| row.get(0))?;
                ensure!(matches, "stored blob does not match retained content");
            }
            Some(hash)
        } else {
            None
        };
        store_file.execute(params![
            id,
            location::encode(path.as_os_str()),
            kind,
            permissions,
            digest.as_ref().map(|hash| hash.as_bytes()),
            opaque,
        ])?;
    }
    Ok(())
}

pub(super) fn read_manifest(connection: &Connection, id: i64) -> Result<Manifest> {
    let mut query = connection.prepare(
        "SELECT f.path, f.kind, f.permissions, b.bytes, f.opaque_revision
         FROM snapshot_file f LEFT JOIN blob b ON b.digest = f.blob_digest
         WHERE f.snapshot_id = ?1",
    )?;
    let mut rows = query.query([id])?;
    let mut manifest = Manifest::new();
    while let Some(row) = rows.next()? {
        let path = PathBuf::from(location::decode(row.get(0)?)?);
        validate_path(&path)?;
        let kind = row.get_ref(1)?.as_str()?;
        let file = match kind {
            "absent" => SnapshotFile::Absent,
            "regular" => SnapshotFile::Regular {
                permissions: row.get(2)?,
                bytes: Arc::from(row.get::<_, Vec<u8>>(3)?),
            },
            "symlink" => SnapshotFile::Symlink {
                target: location::decode(row.get(3)?)?.into(),
            },
            "gitlink" | "nested_repository" => SnapshotFile::Opaque {
                kind: if kind == "gitlink" {
                    OpaqueKind::Gitlink
                } else {
                    OpaqueKind::NestedRepository
                },
                revision: row.get(4)?,
            },
            _ => bail!("unknown snapshot file kind {kind:?}"),
        };
        manifest.insert(path, file);
    }
    Ok(manifest)
}

fn validate_path(path: &Path) -> Result<()> {
    let bytes = location::encode(path.as_os_str());
    ensure!(
        !bytes.is_empty()
            && bytes.len() <= 4096
            && path.components().all(|part| matches!(part, Component::Normal(name) if name != ".git" && !name.as_encoded_bytes().contains(&0)))
            && path.components().collect::<PathBuf>().as_os_str() == path.as_os_str(),
        "snapshot path must be a canonical repository-relative path"
    );
    Ok(())
}

fn stats(connection: &Connection) -> Result<StorageStats> {
    let (snapshots, manifest_rows, unique_blobs, bytes): (u32, u32, u32, i64) = connection
        .query_row(
            "SELECT (SELECT count(*) FROM snapshot), (SELECT count(*) FROM snapshot_file),
                    count(*), coalesce(sum(length(bytes)), 0) FROM blob",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
    Ok(StorageStats {
        snapshots,
        manifest_rows,
        unique_blobs,
        blob_bytes: bytes.try_into()?,
    })
}

/// Forget the oldest sent review that its agent has, or that is older than one the
/// agent has. The last sent review stays for the comparison with it.
fn forget_received(tx: &Transaction<'_>, keep: Option<i64>) -> Result<Option<i64>> {
    let oldest: Option<(String, i64)> = tx
        .query_row(
            "SELECT p.id, p.snapshot_id FROM outbox_packet p
             JOIN queued_handoff q ON q.packet_id = p.id
             JOIN snapshot s ON s.id = p.snapshot_id
             WHERE s.pinned = 0 AND s.id IS NOT ?1
               AND EXISTS (SELECT 1 FROM queued_handoff later WHERE later.session_id = q.session_id
                           AND later.iteration >= q.iteration AND later.acknowledged = 1)
               AND EXISTS (SELECT 1 FROM queued_handoff later WHERE later.session_id = q.session_id
                           AND later.iteration > q.iteration)
               AND NOT EXISTS (SELECT 1 FROM mutation_journal
                               WHERE before_id = s.id OR after_id = s.id)
             ORDER BY p.snapshot_id LIMIT 1",
            [keep],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((packet, snapshot)) = oldest else {
        return Ok(None);
    };
    tx.execute("DELETE FROM outbox_packet WHERE id = ?1", [packet])?;
    Ok(Some(snapshot))
}

fn prune(tx: &Transaction<'_>, budget: Retention, keep: Option<i64>) -> Result<Vec<i64>> {
    let mut pruned = Vec::new();
    loop {
        let stats = stats(tx)?;
        if stats.snapshots <= budget.snapshots
            && stats.manifest_rows <= budget.manifest_rows
            && stats.blob_bytes <= budget.blob_bytes
        {
            return Ok(pruned);
        }
        let oldest: Option<i64> = tx.query_row(
            "SELECT id FROM snapshot
             WHERE pinned = 0 AND id IS NOT ?1
               AND NOT EXISTS (SELECT 1 FROM outbox_packet WHERE snapshot_id = snapshot.id)
               AND NOT EXISTS (SELECT 1 FROM mutation_journal WHERE before_id = snapshot.id OR after_id = snapshot.id)
             ORDER BY id LIMIT 1",
            [keep], |row| row.get(0),
        ).optional()?;
        let oldest = match oldest {
            Some(oldest) => oldest,
            None => forget_received(tx, keep)?
                .context("snapshot retention budget is full of protected history")?,
        };
        tx.execute("DELETE FROM snapshot WHERE id = ?1", [oldest])?;
        tx.execute(
            "DELETE FROM blob WHERE NOT EXISTS (SELECT 1 FROM snapshot_file WHERE blob_digest = blob.digest)",
            [],
        )?;
        pruned.push(oldest);
    }
}
