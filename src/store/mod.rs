// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Durable per-worktree review state and iteration history.

pub(crate) mod artifacts;
mod bindings;
mod checkpoints;
mod comments;
mod conversations;
mod drafts;
mod handoff;
mod history;
mod launches;
mod listing;
pub(crate) use listing::{last_listing, save_listing};
mod location;
pub(crate) use launches::PendingLaunch;
pub(crate) use location::{backend_approval_path, choice_path, workspace_trust_path};
pub(crate) mod notifications;
mod operations;
mod references;
mod rounds;
pub use rounds::{RoundOutcome, Verdict};
mod threads;
mod tracker;
mod workspace_sessions;
pub use artifacts::{Artifact, ArtifactInput, ArtifactMedia, ArtifactSource};
#[cfg(test)]
pub(crate) use conversations::ObservedActivity;
pub(crate) use conversations::{WorkspaceInbox, WorktreeOverview};
pub(crate) use workspace_sessions::WorkspaceSessionEntry;

use std::{
    fs, io,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{
    Connection, ErrorCode, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
};
use serde::{Deserialize, Serialize};

pub use self::{
    bindings::AgentBinding,
    checkpoints::{CheckpointComparison, CheckpointMetadata, EditorWindow},
    comments::{
        CommentAccess, CommentCursorError, CommentEvent, CommentEventKind, CommentPage,
        CommentPost, CommentQuery, CommentReceipt, CommentTarget, CommentThread,
    },
    conversations::{
        Activity, ActivityReport, Conversation, ConversationLine, ConversationPreview,
        ConversationReceipt, ImportedReply,
    },
    handoff::{QueueClaim, QueueReceipt, SentReview},
    history::{CaptureOutcome, Snapshot, SnapshotInfo, StorageStats},
    operations::{
        Attempt, DeliveryOutcome, DeliveryState, Mutation, MutationGuard, MutationState,
        PendingPacket,
    },
    threads::{
        GENERAL_THREAD, Message, MessageDraft, PublishedMessage, Thread, ThreadAnchor, ThreadState,
    },
};
use crate::{
    packet::{Directive, Location, Pin},
    vcs::{Baseline, Revision, Workspace},
};

pub(crate) use location::{
    daemon_directory, decode as decode_path, encode as encode_path, verify_private_file,
};

const SCHEMA_VERSION: i64 = 19;
const APPLICATION_ID: i64 = 0x524D454F;
const MAX_STATE_BYTES: usize = 512 * 1024;
const MAX_SESSIONS: i64 = 64;
const DATABASE_BUSY_TIMEOUT: Duration = Duration::from_secs(3);
pub const DEFAULT_SESSION: &str = "default";

#[derive(Clone, Copy, Debug)]
pub struct Retention {
    pub snapshots: u32,
    pub manifest_rows: u32,
    pub blob_bytes: u64,
}

impl Default for Retention {
    fn default() -> Self {
        Self {
            snapshots: 64,
            manifest_rows: 400_000,
            blob_bytes: 512 * 1024 * 1024,
        }
    }
}

pub struct Store {
    connection: Connection,
    worktree_lock: std::path::PathBuf,
    workspace: Workspace,
    retention: Retention,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Session {
    workspace: crate::vcs::WorkspaceId,
    pub id: String,
    pub baseline: Baseline,
    pub version: i64,
    pub state: SessionState,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionState {
    pub review_order: Vec<String>,
    pub marks: Vec<ReviewMark>,
    pub directives: Vec<StoredDirective>,
    pub pins: Vec<Pin>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protections: Vec<StoredProtection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<crate::packet::Reference>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct StoredProtection {
    pub region: crate::packet::ProtectedRegion,
    pub evidence: DirectiveEvidence,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReviewMark {
    pub hunk_id: String,
    pub state: ReviewState,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewState {
    Accepted,
    NeedsFix,
    Rejected,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct StoredDirective {
    pub directive: Directive,
    pub status: DirectiveStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<DirectiveEvidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_location: Option<Location>,
    #[serde(default)]
    pub delivery_version: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DirectiveEvidence {
    pub document: String,
    pub before: String,
    pub after: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub syntax_key: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectiveStatus {
    Open,
    Sent,
    Resolved,
    Stale,
}

impl Store {
    pub(crate) fn language_choice(
        &self,
        root: &Path,
        profile: &str,
        digest: &str,
    ) -> Result<Option<bool>> {
        Ok(self.connection.query_row(
            "SELECT allowed FROM language_choice WHERE root = ?1 AND profile = ?2 AND digest = ?3",
            params![location::encode(root.as_os_str()), profile, digest],
            |row| row.get(0),
        ).optional()?)
    }

    /// The approved servers that ran when the last run ended, with their approval.
    pub(crate) fn running_languages(&self) -> Result<Vec<(std::path::PathBuf, String, String)>> {
        let mut query = self.connection.prepare(
            "SELECT root, profile, digest FROM language_choice
             WHERE allowed = 1 AND running = 1 ORDER BY root, profile LIMIT 64",
        )?;
        let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        rows.map(|row| {
            let (root, profile, digest) = row?;
            Ok((location::decode(root)?.into(), profile, digest))
        })
        .collect()
    }

    /// Whether an approved server was on, or the reviewer had stopped it.
    pub(crate) fn language_running(&self, root: &Path, profile: &str) -> Result<bool> {
        let running = self.connection.query_row(
            "SELECT running FROM language_choice WHERE root = ?1 AND profile = ?2",
            params![location::encode(root.as_os_str()), profile],
            |row| row.get(0),
        );
        Ok(running.optional()?.unwrap_or(true))
    }

    /// The reviewer stopped the servers. Their approval stays.
    pub(crate) fn stop_languages(&self) -> Result<()> {
        self.connection
            .execute("UPDATE language_choice SET running = 0", [])?;
        Ok(())
    }

    pub(crate) fn remember_language_choice(
        &self,
        root: &Path,
        profile: &str,
        digest: &str,
        allowed: bool,
    ) -> Result<()> {
        self.connection.execute(
            "INSERT INTO language_choice(root, profile, digest, allowed) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(root, profile) DO UPDATE SET digest = excluded.digest, allowed = excluded.allowed, running = 1",
            params![location::encode(root.as_os_str()), profile, digest, allowed],
        )?;
        Ok(())
    }

    pub fn open(workspace: &Workspace) -> Result<Self> {
        Self::open_with_retention(workspace, Retention::default())
    }

    pub fn open_with_retention(workspace: &Workspace, retention: Retention) -> Result<Self> {
        Self::open_in(&location::default_home()?, workspace, retention)
    }

    pub(crate) fn existing(workspace: &Workspace) -> Result<Option<Self>> {
        let data = location::default_home()?;
        let path = data
            .join(location::workspace_key(workspace))
            .join("state.sqlite3");
        match fs::symlink_metadata(path) {
            Ok(_) => Self::open_in(&data, workspace, Retention::default()).map(Some),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub(crate) fn edit_default<T>(
        &mut self,
        baseline: &Baseline,
        change: impl Fn(&mut Session) -> Result<T>,
    ) -> Result<(Session, T)> {
        self.edit_default_retained(baseline, None, change)
    }

    pub(crate) fn edit_default_retained<T>(
        &mut self,
        baseline: &Baseline,
        retained: Option<(&str, &str)>,
        change: impl Fn(&mut Session) -> Result<T>,
    ) -> Result<(Session, T)> {
        for _ in 0..3 {
            let mut session = if let Some(session) = self.session(DEFAULT_SESSION)? {
                session
            } else {
                match self.open_session(DEFAULT_SESSION, baseline) {
                    Ok(session) => session,
                    Err(error) => self.session(DEFAULT_SESSION)?.ok_or(error)?,
                }
            };
            let result = change(&mut session)?;
            match self.save_state_retained(&session, retained) {
                Ok(version) => {
                    session.version = version;
                    return Ok((session, result));
                }
                Err(error) => {
                    let current = self
                        .session(DEFAULT_SESSION)?
                        .context("saved session disappeared")?;
                    if current.version == session.version {
                        return Err(error);
                    }
                }
            }
        }
        bail!("session is changing in another instance; retry the edit")
    }

    /// The caller can supply a private application-data directory.
    pub fn open_in(data: &Path, workspace: &Workspace, retention: Retention) -> Result<Self> {
        validate_id(&workspace.id.backend.0)?;
        ensure!(
            workspace.id.identity.is_absolute(),
            "workspace identity must be absolute"
        );
        let file = location::database(data, workspace).context("locate the worktree database")?;
        let deadline = Instant::now() + DATABASE_BUSY_TIMEOUT;
        let connection = loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match open_connection(&file, workspace, remaining) {
                Ok(connection) => break connection,
                Err(error)
                    if error
                        .downcast_ref::<rusqlite::Error>()
                        .and_then(rusqlite::Error::sqlite_error_code)
                        == Some(ErrorCode::DatabaseBusy)
                        && Instant::now() < deadline =>
                {
                    // A connection can encounter SQLITE_BUSY before the busy
                    // handler runs, including during WAL setup or cleanup.
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(error),
            }
        };
        connection.busy_timeout(DATABASE_BUSY_TIMEOUT)?;
        Ok(Self {
            connection,
            worktree_lock: location::worktree_lock(&file, workspace)?,
            workspace: workspace.clone(),
            retention,
        })
    }

    pub(crate) fn navigation(&self, view: Option<&str>) -> Result<Option<Vec<u8>>> {
        if let Some(view) = view {
            return self
                .connection
                .query_row(
                    "SELECT state FROM tui_named_navigation WHERE name = ?1",
                    [view],
                    |row| row.get(0),
                )
                .optional()
                .map_err(Into::into);
        }
        self.connection
            .query_row(
                "SELECT state FROM tui_navigation WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    pub(crate) fn save_navigation(&self, view: Option<&str>, bytes: &[u8]) -> Result<()> {
        ensure!(
            bytes.len() <= MAX_STATE_BYTES,
            "worktree navigation exceeds the state size limit"
        );
        if let Some(view) = view {
            self.connection.execute(
                "INSERT INTO tui_named_navigation VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET state = excluded.state",
                params![view, bytes],
            )?;
        } else {
            self.connection.execute(
                "INSERT INTO tui_navigation VALUES (1, ?1) ON CONFLICT(singleton) DO UPDATE SET state = excluded.state",
                [bytes],
            )?;
        }
        Ok(())
    }

    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    pub fn open_session(&mut self, id: &str, baseline: &Baseline) -> Result<Session> {
        validate_id(id)?;
        validate_id(&baseline.label)?;
        if let Some(revision) = &baseline.revision {
            validate_id(&revision.id)?;
            ensure!(
                revision.backend == self.workspace.id.backend,
                "session baseline belongs to another backend"
            );
        }
        let transaction = transaction(&mut self.connection)?;
        let session = match read_session(&transaction, &self.workspace, id)? {
            Some(session) => {
                ensure!(
                    session.baseline.revision == baseline.revision,
                    "session already uses a different baseline revision"
                );
                session
            }
            None => {
                let count: i64 =
                    transaction.query_row("SELECT count(*) FROM session", [], |row| row.get(0))?;
                ensure!(count < MAX_SESSIONS, "worktree reached its session limit");
                let state = SessionState::default();
                transaction.execute(
                    "INSERT INTO session (id, baseline_label, baseline_revision, state) VALUES (?1, ?2, ?3, ?4)",
                    params![id, baseline.label, revision_id(baseline), serde_json::to_string(&state)?],
                )?;
                Session {
                    workspace: self.workspace.id.clone(),
                    id: id.into(),
                    baseline: baseline.clone(),
                    version: 0,
                    state,
                }
            }
        };
        transaction.commit()?;
        Ok(session)
    }

    pub fn session(&self, id: &str) -> Result<Option<Session>> {
        read_session(&self.connection, &self.workspace, id)
    }

    /// Optimistic write protects edits made by a second running instance.
    pub fn save_state(&mut self, session: &Session) -> Result<i64> {
        self.save_state_retained(session, None)
    }

    fn save_state_retained(
        &mut self,
        session: &Session,
        retained: Option<(&str, &str)>,
    ) -> Result<i64> {
        ensure!(
            session.workspace == self.workspace.id,
            "session belongs to another workspace"
        );
        let json = serde_json::to_string(&session.state)?;
        ensure!(
            json.len() <= MAX_STATE_BYTES,
            "session state exceeds {MAX_STATE_BYTES} bytes"
        );
        let version = session
            .version
            .checked_add(1)
            .context("session version exhausted")?;
        let backend_matches = session
            .baseline
            .revision
            .as_ref()
            .is_none_or(|revision| revision.backend == self.workspace.id.backend);
        ensure!(
            backend_matches,
            "session baseline belongs to another backend"
        );
        let transaction = transaction(&mut self.connection)?;
        let updated = transaction.execute(
            "UPDATE session SET state = ?1, version = ?2 WHERE id = ?3 AND version = ?4 AND baseline_revision IS ?5",
            params![json, version, session.id, session.version, revision_id(&session.baseline)],
        )?;
        ensure!(
            updated == 1,
            "session is unavailable or changed in another process; reopen before writing"
        );
        threads::sync_directives(&transaction, &session.id, &session.state.directives)?;
        if let Some((key, expected)) = retained {
            drafts::discard(&transaction, key, expected)?;
        }
        transaction.commit()?;
        Ok(version)
    }
}

fn open_connection(file: &Path, workspace: &Workspace, timeout: Duration) -> Result<Connection> {
    let mut connection = Connection::open_with_flags(
        file,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .context("open the worktree database")?;
    connection.busy_timeout(timeout)?;
    connection.pragma_update(None, "foreign_keys", true)?;
    connection.pragma_update(None, "trusted_schema", false)?;
    connection
        .pragma_update(None, "synchronous", "FULL")
        .context("configure worktree database synchronization")?;

    open_schema(&mut connection, workspace).context("open the worktree database schema")?;
    let journal: String = connection
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .context("read the worktree database journal mode")?;
    if journal != "wal" {
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .context("enable write-ahead logging for the worktree database")?;
    }
    Ok(connection)
}

fn schema(connection: &Connection) -> Result<(i64, i64)> {
    let application = connection.pragma_query_value(None, "application_id", |row| row.get(0))?;
    let version = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    Ok((application, version))
}

fn open_schema(connection: &mut Connection, workspace: &Workspace) -> Result<()> {
    let verify = |connection: &Connection| -> Result<()> {
        let stored: (String, Vec<u8>, Vec<u8>) = connection.query_row(
            "SELECT backend, identity, root FROM workspace WHERE singleton = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let identity = location::encode(workspace.id.identity.as_os_str());
        let root = location::encode(workspace.root.as_os_str());
        ensure!(
            stored == (workspace.id.backend.0.clone(), identity, root),
            "state database workspace identity changed"
        );
        Ok(())
    };
    if schema(connection)? == (APPLICATION_ID, SCHEMA_VERSION) {
        return verify(connection);
    }

    let tx = transaction(connection)?;
    let (application, version) = schema(&tx)?;
    match (application, version) {
        (0, 0) => {
            let objects: i64 =
                tx.query_row("SELECT count(*) FROM sqlite_schema", [], |row| row.get(0))?;
            ensure!(objects == 0, "unidentified database is not empty");
            tx.execute_batch(include_str!("schema.sql"))?;
            tx.execute(
                "INSERT INTO workspace VALUES (1, ?1, ?2, ?3)",
                params![
                    workspace.id.backend.0,
                    location::encode(workspace.id.identity.as_os_str()),
                    location::encode(workspace.root.as_os_str())
                ],
            )?;
            tx.pragma_update(None, "application_id", APPLICATION_ID)?;
        }
        (APPLICATION_ID, 1..=SCHEMA_VERSION) => verify(&tx)?,
        _ => bail!(
            "unsupported state database application or schema version ({application}, {version})"
        ),
    }
    if version < 2 {
        tx.execute_batch(include_str!("bindings.sql"))?;
    }
    if version < 3 {
        tx.execute_batch(include_str!("threads.sql"))?;
        let mut query = tx.prepare("SELECT id, state FROM session ORDER BY id")?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let session = row.get_ref(0)?.as_str()?;
            let state: SessionState = serde_json::from_str(row.get_ref(1)?.as_str()?)
                .context("decode review state for thread migration")?;
            threads::sync_directives(&tx, session, &state.directives)?;
        }
    }
    if version < 4 {
        tx.execute_batch(include_str!("comments.sql"))?;
    }
    if version < 5 {
        tx.execute_batch(include_str!("handoff.sql"))?;
    }
    if version < 6 {
        tx.execute_batch(include_str!("checkpoints.sql"))?;
    }
    if version < 7 {
        tx.execute_batch(include_str!("conversations.sql"))?;
    }
    if version < 8 {
        tx.execute_batch(include_str!("tracker.sql"))?;
    }
    if version < 9 {
        tx.execute_batch(
            "CREATE TABLE tui_navigation (
                singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                state BLOB NOT NULL CHECK (length(state) <= 524288)
            ) STRICT",
        )?;
    }
    if version < 10 {
        tx.execute_batch(
            "CREATE TABLE workspace_session (
                id INTEGER PRIMARY KEY,
                name TEXT UNIQUE,
                state BLOB NOT NULL CHECK (length(state) <= 524288),
                recent INTEGER NOT NULL
            ) STRICT",
        )?;
    }
    if version < 11 {
        tx.execute_batch("ALTER TABLE provider_activity ADD COLUMN detail TEXT")?;
    }
    if version < 12 {
        tx.execute_batch(include_str!("artifacts.sql"))?;
    }
    if version < 13 {
        tx.execute_batch(
            "ALTER TABLE snapshot ADD COLUMN editor_image INTEGER NOT NULL DEFAULT 0
                CHECK (editor_image IN (0, 1));
             UPDATE snapshot SET editor_image = 1 WHERE id IN
                (SELECT before_id FROM editor_window UNION SELECT after_id FROM editor_window);",
        )?;
    }
    if version < 14 {
        tx.execute_batch("CREATE TABLE tui_named_navigation (name TEXT PRIMARY KEY, state BLOB NOT NULL CHECK (length(state) <= 524288)) STRICT")?;
    }
    if version < 15 {
        tx.execute_batch(include_str!("notifications.sql"))?;
    }
    if version < 16 {
        tx.execute_batch("CREATE TABLE IF NOT EXISTS composer_draft (scope TEXT PRIMARY KEY, body TEXT NOT NULL CHECK (length(body) <= 131072)) STRICT")?;
    }
    if version < 17 {
        tx.execute_batch(
            "CREATE TABLE review_round (
            id INTEGER PRIMARY KEY,
            session_id TEXT NOT NULL REFERENCES session(id) ON DELETE CASCADE,
            identity TEXT NOT NULL,
            payload TEXT NOT NULL CHECK (length(payload) <= 524288),
            UNIQUE(session_id, identity)
        ) STRICT;
        CREATE TABLE pending_launch (
            singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
            token TEXT NOT NULL,
            previous_binding INTEGER,
            target BLOB
        ) STRICT",
        )?;
    }
    if version < 18 {
        tx.execute_batch(
            "CREATE TABLE language_choice (
            root BLOB NOT NULL,
            profile TEXT NOT NULL,
            digest TEXT NOT NULL,
            allowed INTEGER NOT NULL CHECK (allowed IN (0, 1)),
            PRIMARY KEY (root, profile)
        ) STRICT",
        )?;
    }
    if version < 19 {
        tx.execute_batch(
            "ALTER TABLE language_choice ADD COLUMN running INTEGER NOT NULL DEFAULT 1
                CHECK (running IN (0, 1))",
        )?;
    }
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    tx.commit()?;
    Ok(())
}

fn read_session(
    connection: &Connection,
    workspace: &Workspace,
    id: &str,
) -> Result<Option<Session>> {
    let stored = connection
        .query_row(
            "SELECT baseline_label, baseline_revision, version, state FROM session WHERE id = ?1",
            [id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;
    stored
        .map(|(label, revision, version, state)| {
            Ok(Session {
                workspace: workspace.id.clone(),
                id: id.to_owned(),
                baseline: Baseline {
                    label,
                    revision: typed_revision(workspace, revision),
                },
                version,
                state: serde_json::from_str(&state).context("decode saved review state")?,
            })
        })
        .transpose()
}

fn typed_revision(workspace: &Workspace, revision: Option<String>) -> Option<Revision> {
    revision.map(|id| Revision {
        backend: workspace.id.backend.clone(),
        id,
    })
}

fn revision_id(baseline: &Baseline) -> Option<&str> {
    baseline
        .revision
        .as_ref()
        .map(|revision| revision.id.as_str())
}

fn validate_id(value: &str) -> Result<()> {
    ensure!(
        !value.trim().is_empty() && value.len() <= 256 && !value.chars().any(char::is_control),
        "ID or label must be nonblank, at most 256 bytes, and free of control characters"
    );
    Ok(())
}

fn transaction(connection: &mut Connection) -> Result<Transaction<'_>> {
    Ok(connection.transaction_with_behavior(TransactionBehavior::Immediate)?)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A plain folder with a store and an open session.
    pub(crate) fn plain() -> (tempfile::TempDir, Workspace, Store, Baseline) {
        let area = tempfile::tempdir().unwrap();
        let root = area.path().canonicalize().unwrap();
        let workspace = crate::vcs::discover_workspace(&root, Some(&root)).unwrap();
        let base = Baseline {
            label: "folder".into(),
            revision: None,
        };
        let mut store = Store::open(&workspace).unwrap();
        store.open_session(DEFAULT_SESSION, &base).unwrap();
        (area, workspace, store, base)
    }

    pub(crate) fn refused(result: Result<impl std::fmt::Debug>, reason: &str) {
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains(reason), "{error}");
    }

    fn accept(session: &mut Session, id: &str) {
        session.state.marks.push(ReviewMark {
            hunk_id: id.into(),
            state: ReviewState::Accepted,
        });
    }

    #[test]
    fn a_database_of_a_newer_version_is_refused_and_not_changed() {
        let (_area, workspace, store, _) = plain();
        let newer = SCHEMA_VERSION + 1;
        store
            .connection
            .pragma_update(None, "user_version", newer)
            .unwrap();
        drop(store);
        assert!(Store::open(&workspace).is_err());
        assert!(Store::existing(&workspace).is_err());
        let file = location::database(&location::default_home().unwrap(), &workspace).unwrap();
        let (_, version) = schema(&Connection::open(file).unwrap()).unwrap();
        assert_eq!(version, newer);
    }

    #[test]
    fn an_edit_is_repeated_on_the_state_that_another_instance_saved() {
        let (_area, workspace, mut store, base) = plain();
        let other = std::cell::RefCell::new(Store::open(&workspace).unwrap());
        let rounds = std::cell::Cell::new(0);
        let (session, ()) = store
            .edit_default(&base, |session| {
                if rounds.replace(rounds.get() + 1) == 0 {
                    let mut other = other.borrow_mut();
                    let mut newer = other.session(DEFAULT_SESSION)?.unwrap();
                    accept(&mut newer, "theirs");
                    other.save_state(&newer)?;
                }
                accept(session, "ours");
                Ok(())
            })
            .unwrap();
        assert_eq!(rounds.get(), 2);
        let marks: Vec<_> = session
            .state
            .marks
            .iter()
            .map(|mark| &mark.hunk_id)
            .collect();
        assert_eq!(marks, ["theirs", "ours"]);

        // It does not go on for ever, and the state of the other one stays.
        let result = store.edit_default(&base, |session| {
            let mut other = other.borrow_mut();
            let mut newer = other.session(DEFAULT_SESSION)?.unwrap();
            accept(&mut newer, "more");
            other.save_state(&newer)?;
            accept(session, "lost");
            Ok(())
        });
        refused(result.map(|_| ()), "changing in another instance");
        let saved = store.session(DEFAULT_SESSION).unwrap().unwrap();
        assert!(!saved.state.marks.iter().any(|mark| mark.hunk_id == "lost"));
        assert_eq!(saved.state.marks.len(), 5);
    }

    #[test]
    fn a_state_that_is_too_large_leaves_the_saved_one() {
        let (_area, _, mut store, base) = plain();
        let result = store.edit_default(&base, |session| {
            accept(session, &"x".repeat(MAX_STATE_BYTES));
            Ok(())
        });
        refused(result.map(|_| ()), "session state exceeds");
        let saved = store.session(DEFAULT_SESSION).unwrap().unwrap();
        assert!(saved.state.marks.is_empty());
    }

    #[test]
    fn a_stopped_language_server_keeps_its_approval() {
        let (_area, workspace, store, _) = plain();
        let root = &workspace.root;
        store
            .remember_language_choice(root, "rust", "digest", true)
            .unwrap();
        store
            .remember_language_choice(root, "c", "digest", false)
            .unwrap();
        let running = |store: &Store| {
            let rows = store.running_languages().unwrap();
            rows.into_iter().map(|(_, id, _)| id).collect::<Vec<_>>()
        };
        assert_eq!(running(&store), ["rust"]);
        store.stop_languages().unwrap();
        assert!(running(&store).is_empty());
        assert!(!store.language_running(root, "rust").unwrap());
        let choice = |digest| store.language_choice(root, "rust", digest).unwrap();
        assert_eq!(choice("digest"), Some(true));
        assert_eq!(choice("other"), None);
        store
            .remember_language_choice(root, "rust", "digest", true)
            .unwrap();
        assert_eq!(running(&store), ["rust"]);
    }
}
