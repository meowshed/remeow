// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{path::Path, sync::Arc};

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use super::Store;
use crate::{
    packet::RepoPath,
    vcs::{Workspace, display_path, snapshot::SnapshotFile},
};

const MAX_ARTIFACTS_PER_MESSAGE: usize = 6;
const MAX_ARTIFACT_BYTES: u64 = 4 * 1024 * 1024;
const MAX_WORKSPACE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_OPEN_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactInput {
    pub name: Option<String>,
    pub media: Option<ArtifactMedia>,
    pub checkpoint: Option<i64>,
    pub source: ArtifactSource,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ArtifactSource {
    Copy { path: RepoPath },
    Local { path: RepoPath },
    Link { uri: String },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactMedia {
    Png,
    Jpeg,
    Report,
    Text,
    Recording,
    Other,
}

impl ArtifactMedia {
    pub(crate) const fn suffix(self) -> &'static str {
        match self {
            Self::Png => ".png",
            Self::Jpeg => ".jpg",
            Self::Report => ".html",
            Self::Text => ".txt",
            Self::Recording => ".mp4",
            Self::Other => ".data",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Report => "HTML report",
            Self::Text => "text",
            Self::Recording => "recording",
            Self::Other => "artifact",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct Artifact {
    pub id: i64,
    pub message_id: i64,
    #[serde(flatten)]
    pub(crate) metadata: Metadata,
}

impl Artifact {
    pub fn name(&self) -> &str {
        &self.metadata.name
    }

    pub const fn media(&self) -> ArtifactMedia {
        self.metadata.media
    }

    pub const fn checkpoint(&self) -> Option<i64> {
        self.metadata.checkpoint
    }

    pub const fn iteration(&self) -> Option<i64> {
        self.metadata.iteration
    }

    pub fn location(&self) -> String {
        match &self.metadata.source {
            ArtifactSource::Copy { path } => format!("Saved from {}", path.display()),
            ArtifactSource::Local { path } => path.display(),
            ArtifactSource::Link { uri } => uri.clone(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub(crate) struct Metadata {
    name: String,
    media: ArtifactMedia,
    managed_bytes: Option<usize>,
    workspace: crate::packet::WorkspaceScope,
    checkpoint: Option<i64>,
    iteration: Option<i64>,
    source: ArtifactSource,
}

pub(crate) enum Payload {
    Link(String),
    File(Arc<[u8]>),
}

impl Store {
    pub(crate) fn artifact(&self, id: i64) -> Result<Artifact> {
        let (message_id, metadata) = self
            .connection
            .query_row(
                "SELECT message_id, metadata FROM thread_artifact WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get::<_, Vec<u8>>(1)?)),
            )
            .optional()?
            .context("artifact is unavailable in this worktree")?;
        Ok(Artifact {
            id,
            message_id,
            metadata: serde_json::from_slice(&metadata)?,
        })
    }

    pub(crate) fn artifact_payload(&self, artifact: &Artifact) -> Result<Payload> {
        match &artifact.metadata.source {
            ArtifactSource::Link { uri } => {
                ensure!(valid_uri(uri), "artifact URI is unavailable");
                Ok(Payload::Link(uri.clone()))
            }
            ArtifactSource::Copy { .. } => {
                let bytes: Vec<u8> = self.connection.query_row(
                    "SELECT data FROM thread_artifact WHERE id = ?1",
                    [artifact.id],
                    |row| row.get(0),
                )?;
                Ok(Payload::File(bytes.into()))
            }
            ArtifactSource::Local { path } => {
                let path = path.to_native()?;
                Ok(Payload::File(read_file(
                    &self.workspace,
                    &path,
                    MAX_OPEN_BYTES,
                )?))
            }
        }
    }
}

pub(super) fn for_message(connection: &Connection, message: i64) -> Result<Vec<Artifact>> {
    let mut query = connection.prepare_cached(
        "SELECT id, metadata FROM thread_artifact WHERE message_id = ?1 ORDER BY id",
    )?;
    let rows = query.query_map([message], |row| {
        Ok((row.get(0)?, row.get::<_, Vec<u8>>(1)?))
    })?;
    rows.map(|row| {
        let (id, metadata) = row?;
        Ok(Artifact {
            id,
            message_id: message,
            metadata: serde_json::from_slice(&metadata)?,
        })
    })
    .collect()
}

pub(super) fn record(
    tx: &Transaction<'_>,
    workspace: &Workspace,
    session: &str,
    message: i64,
    delivery: Option<&str>,
    inputs: &[ArtifactInput],
) -> Result<()> {
    ensure!(
        inputs.len() <= MAX_ARTIFACTS_PER_MESSAGE,
        "a message can carry up to six artifacts"
    );
    if inputs.is_empty() {
        return Ok(());
    }
    let delivered: Option<(i64, i64)> = if let Some(delivery) = delivery {
        tx.query_row(
            "SELECT p.snapshot_id, q.iteration FROM queued_handoff q
             JOIN outbox_packet p ON p.id = q.packet_id WHERE q.session_id = ?1 AND q.packet_id = ?2",
            params![session, delivery], |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional()?
    } else {
        None
    };
    let retained = tx.query_row(
        "SELECT coalesce(sum(length(data)), 0) FROM thread_artifact",
        [],
        |row| row.get::<_, i64>(0),
    )?;
    let mut retained = u64::try_from(retained)?;
    for input in inputs {
        let checkpoint = input.checkpoint.or_else(|| delivered.map(|(id, _)| id));
        if let Some(id) = input.checkpoint {
            super::history::snapshot_info(tx, workspace, session, id)?;
        }
        let iteration = delivered
            .filter(|(id, _)| Some(*id) == checkpoint)
            .map(|(_, iteration)| iteration);
        let (name, media, data) = match &input.source {
            ArtifactSource::Copy { path } => {
                let path = path.to_native()?;
                let data = read_file(workspace, &path, MAX_ARTIFACT_BYTES)?;
                ensure!(!data.is_empty(), "artifact file is empty");
                let media = detect_media(&path, &data);
                ensure!(
                    matches!(
                        media,
                        ArtifactMedia::Png
                            | ArtifactMedia::Jpeg
                            | ArtifactMedia::Report
                            | ArtifactMedia::Text
                    ),
                    "use a named reference for this file format"
                );
                ensure!(
                    input.media.is_none_or(|declared| declared == media),
                    "declared media does not match the file"
                );
                retained += data.len() as u64;
                ensure!(
                    retained <= MAX_WORKSPACE_BYTES,
                    "worktree reached its managed artifact storage limit"
                );
                (name_for_path(&path), media, Some(data))
            }
            ArtifactSource::Local { path } => {
                let path = path.to_native()?;
                ensure_path(&path)?;
                (
                    name_for_path(&path),
                    input.media.unwrap_or_else(|| extension_media(&path)),
                    None,
                )
            }
            ArtifactSource::Link { uri } => {
                ensure!(
                    valid_uri(uri),
                    "artifact URI must use HTTPS or a loopback HTTP address"
                );
                (
                    uri.chars().take(100).collect(),
                    input.media.unwrap_or(ArtifactMedia::Other),
                    None,
                )
            }
        };
        let name = input.name.as_deref().unwrap_or(&name);
        ensure!(
            !name.trim().is_empty() && name.len() <= 400 && !name.chars().any(char::is_control),
            "artifact display name must use 1–400 bytes"
        );
        let metadata = Metadata {
            name: name.into(),
            media,
            managed_bytes: data.as_ref().map(|bytes| bytes.len()),
            workspace: crate::packet::WorkspaceScope {
                backend: workspace.id.backend.clone(),
                workspace_id: super::location::workspace_key(workspace),
            },
            checkpoint,
            iteration,
            source: input.source.clone(),
        };
        tx.execute(
            "INSERT INTO thread_artifact(message_id, metadata, data) VALUES (?1, ?2, ?3)",
            params![message, serde_json::to_vec(&metadata)?, data.as_deref()],
        )?;
    }
    Ok(())
}

pub(crate) fn valid_uri(uri: &str) -> bool {
    if crate::checks::valid_link(uri) {
        return true;
    }
    uri.len() <= 2048
        && !uri.chars().any(|ch| ch.is_control() || ch.is_whitespace())
        && uri.strip_prefix("http://").is_some_and(|rest| {
            let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
            ["localhost", "127.0.0.1", "[::1]"].iter().any(|host| {
                authority == *host
                    || authority
                        .strip_prefix(host)
                        .and_then(|suffix| suffix.strip_prefix(':'))
                        .is_some_and(|port| port.parse::<u16>().is_ok_and(|port| port > 0))
            })
        })
}

fn read_file(workspace: &Workspace, path: &Path, limit: u64) -> Result<Arc<[u8]>> {
    ensure_path(path)?;
    ensure!(
        workspace.backend().discover(&workspace.root)?.as_ref() == Some(workspace),
        "artifact workspace changed"
    );
    match crate::vcs::git::read_snapshot_entry(workspace, path, limit)? {
        SnapshotFile::Regular { bytes, .. } => Ok(bytes),
        _ => anyhow::bail!("artifact path is missing or is not a regular file"),
    }
}

fn ensure_path(path: &Path) -> Result<()> {
    ensure!(
        !path
            .components()
            .any(|component| component.as_os_str() == ".git"),
        "artifact path refers to Git metadata"
    );
    Ok(())
}

fn name_for_path(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| display_path(path), |name| display_path(Path::new(name)))
}

fn detect_media(path: &Path, bytes: &[u8]) -> ArtifactMedia {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return ArtifactMedia::Png;
    }
    if bytes.starts_with(b"\xff\xd8\xff") {
        return ArtifactMedia::Jpeg;
    }
    if std::str::from_utf8(bytes).is_ok() && !bytes.contains(&0) {
        return if extension_media(path) == ArtifactMedia::Report {
            ArtifactMedia::Report
        } else {
            ArtifactMedia::Text
        };
    }
    ArtifactMedia::Other
}

fn extension_media(path: &Path) -> ArtifactMedia {
    match path
        .extension()
        .and_then(|suffix| suffix.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => ArtifactMedia::Png,
        Some("jpeg" | "jpg") => ArtifactMedia::Jpeg,
        Some("html" | "htm") => ArtifactMedia::Report,
        Some("txt" | "log" | "md" | "json" | "xml") => ArtifactMedia::Text,
        Some("mp4" | "mov") => ArtifactMedia::Recording,
        _ => ArtifactMedia::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::stage::tests::Fixture;

    #[test]
    fn a_link_is_https_or_leads_to_this_computer() {
        for good in [
            "https://example.com/report",
            "http://localhost/report",
            "http://127.0.0.1:8080/?a=1",
            "http://[::1]:3000",
        ] {
            assert!(valid_uri(good), "{good}");
        }
        let long = format!("http://localhost/{}", "a".repeat(2048));
        for bad in [
            "http://example.com",
            "http://localhost.example.com",
            "http://localhost@example.com",
            "http://localhost:0",
            "http://localhost:port",
            "http://localhost/a b",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "",
            &long,
        ] {
            assert!(!valid_uri(bad), "{bad}");
        }
    }

    #[test]
    fn the_kind_of_a_file_comes_from_its_bytes() {
        for (name, bytes, media) in [
            ("a.txt", &b"\x89PNG\r\n\x1a\n"[..], ArtifactMedia::Png),
            ("a.png", b"\xff\xd8\xff\xe0", ArtifactMedia::Jpeg),
            ("a.HTML", b"<p>", ArtifactMedia::Report),
            ("a.png", b"text", ArtifactMedia::Text),
            ("a.txt", b"a\0b", ArtifactMedia::Other),
        ] {
            assert_eq!(detect_media(Path::new(name), bytes), media, "{name}");
        }
        for (name, media) in [
            ("a.jpeg", ArtifactMedia::Jpeg),
            ("a.MOV", ArtifactMedia::Recording),
            ("a.log", ArtifactMedia::Text),
            ("a", ArtifactMedia::Other),
        ] {
            assert_eq!(extension_media(Path::new(name)), media, "{name}");
        }
    }

    #[test]
    fn a_file_is_read_from_the_worktree_only() {
        let fixture = Fixture::new();
        let read = |path: &str, limit| read_file(&fixture.workspace, Path::new(path), limit);
        assert!(read("a.txt", 1024).unwrap().starts_with(b"ONE"));
        for path in [".git/config", "../a.txt", "missing", "."] {
            assert!(read(path, 1024).is_err(), "{path}");
        }
        assert!(read("a.txt", 4).is_err());
        #[cfg(unix)]
        {
            let link = fixture.workspace.root.join("link");
            std::os::unix::fs::symlink("a.txt", link).unwrap();
            assert!(read("link", 1024).is_err());
        }
    }
}
