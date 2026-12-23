// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::ops::Range;

use anyhow::{Context, Result, bail, ensure};
use tokio_util::sync::CancellationToken;

use super::{
    anchor::{Attachment, SourceLines},
    reject::{self, Plan},
};
use crate::{
    packet::{Location, ProtectedRegion, Side},
    store::{DEFAULT_SESSION, DirectiveEvidence, Store, StoredProtection},
    vcs::{Baseline, Workspace, checkpoint, snapshot::SnapshotFile},
};

const MAX_PROTECTIONS: usize = 64;
const SOURCE_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Entry {
    pub saved: StoredProtection,
    pub status: Status,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Status {
    Verified(Location),
    Changed(Option<Span>),
    Removed,
    Ambiguous,
    Unavailable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Span {
    pub bytes: Range<usize>,
    pub line: u32,
    pub observed: String,
}

impl Status {
    pub fn changed(&self) -> bool {
        matches!(self, Self::Changed(_) | Self::Removed)
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Verified(_) => "Protected",
            Self::Changed(_) => "Protection changed",
            Self::Removed => "Protected path removed",
            Self::Ambiguous => "Protection location unclear",
            Self::Unavailable => "Protection source unavailable",
        }
    }
}

pub(crate) fn load(workspace: &Workspace, cancel: &CancellationToken) -> Result<Vec<Entry>> {
    let Some(store) = Store::existing(workspace)? else {
        return Ok(Vec::new());
    };
    let Some(session) = store.session(DEFAULT_SESSION)? else {
        return Ok(Vec::new());
    };
    let mut entries = Vec::new();
    for saved in session.state.protections {
        ensure!(!cancel.is_cancelled(), "protection read cancelled");
        let status = observe(workspace, &saved).map_or(Status::Unavailable, |(_, status)| status);
        entries.push(Entry { saved, status });
    }
    entries.sort_by_key(|entry| !entry.status.changed());
    Ok(entries)
}

pub(crate) fn save(
    workspace: &Workspace,
    baseline: &Baseline,
    location: &Location,
    evidence: &DirectiveEvidence,
) -> Result<()> {
    ensure!(
        location.side == Side::Current,
        "Select a current source range to protect"
    );
    let path = location.path.to_native()?;
    let source = checkpoint::observe_file(workspace, &path, SOURCE_BYTES)?;
    let text = source_text(&source).context("The protected source is unavailable")?;
    let range = location.range.context("Select a line range to protect")?;
    let digest = blake3::hash(text.as_bytes());
    ensure!(
        digest.to_hex().as_str() == evidence.document
            && SourceLines::new(text).excerpt(range) == location.excerpt.as_deref(),
        "Source changed; refresh and select the region again"
    );
    let mut store = Store::open(workspace)?;
    store.edit_default(baseline, |session| {
        let protections = &mut session.state.protections;
        ensure!(
            protections.len() < MAX_PROTECTIONS,
            "The session reached its protection limit"
        );
        ensure!(
            !protections.iter().any(|entry| {
                entry.region.location.path == location.path
                    && entry.region.location.range == location.range
            }),
            "The original range already has a protection; remove it from :protections first"
        );
        let serial = session
            .version
            .checked_add(1)
            .context("session version exhausted")?;
        protections.push(StoredProtection {
            region: ProtectedRegion {
                id: format!("p-{serial}"),
                location: location.clone(),
            },
            evidence: evidence.clone(),
        });
        Ok(())
    })?;
    Ok(())
}

pub(crate) fn remove(workspace: &Workspace, baseline: &Baseline, id: &str) -> Result<()> {
    let mut store = Store::open(workspace)?;
    store.edit_default(baseline, |session| {
        let protections = &mut session.state.protections;
        let index = protections
            .iter()
            .position(|entry| entry.region.id == id)
            .context("Protection no longer exists")?;
        protections.remove(index);
        Ok(())
    })?;
    Ok(())
}

pub(crate) fn observe(
    workspace: &Workspace,
    saved: &StoredProtection,
) -> Result<(SnapshotFile, Status)> {
    let path = saved.region.location.path.to_native()?;
    let snapshot = checkpoint::observe_file(workspace, &path, SOURCE_BYTES)?;
    let status = match (&snapshot, source_text(&snapshot)) {
        (SnapshotFile::Absent, _) => Status::Removed,
        (_, Some(text)) => classify(saved, text),
        _ => Status::Unavailable,
    };
    Ok((snapshot, status))
}

fn source_text(snapshot: &SnapshotFile) -> Option<&str> {
    let SnapshotFile::Regular { bytes, .. } = snapshot else {
        return None;
    };
    (!bytes.contains(&0))
        .then(|| std::str::from_utf8(bytes).ok())
        .flatten()
}

fn classify(saved: &StoredProtection, text: &str) -> Status {
    let location = &saved.region.location;
    let (Some(original), Some(excerpt)) = (location.range, location.excerpt.as_deref()) else {
        return Status::Unavailable;
    };
    let source = SourceLines::new(text);
    let digest = blake3::hash(text.as_bytes()).to_hex();
    let verified = |range| {
        let mut current = location.clone();
        current.range = Some(range);
        current.source_generation = format!("disk:{digest}");
        Status::Verified(current)
    };
    if digest.as_str() == saved.evidence.document {
        return if source.excerpt(original) == Some(excerpt) {
            verified(original)
        } else {
            Status::Unavailable
        };
    }
    if let Attachment::Exact(range) = source.locate(original, excerpt, Some(&saved.evidence)) {
        return if source.shares_context(range, &saved.evidence) {
            verified(range)
        } else {
            Status::Ambiguous
        };
    }
    if source.candidates(excerpt).next().is_some() {
        return Status::Ambiguous;
    }
    let span = source.bracket(&saved.evidence).and_then(|(line, bytes)| {
        let observed = text.get(bytes.clone())?;
        (observed.len() <= crate::packet::MAX_EXCERPT_BYTES).then(|| Span {
            bytes,
            line,
            observed: observed.to_owned(),
        })
    });
    Status::Changed(span)
}

pub(crate) fn restore(workspace: &Workspace, saved: &StoredProtection) -> Result<Plan> {
    let active = Store::existing(workspace)?
        .and_then(|store| store.session(DEFAULT_SESSION).transpose())
        .transpose()?;
    ensure!(
        active.is_some_and(|session| session.state.protections.contains(saved)),
        "Protection no longer exists; refresh and select it again"
    );
    let (snapshot, status) = observe(workspace, saved)?;
    let Status::Changed(Some(span)) = status else {
        bail!("The protected range has no unique replacement location; inspect the saved text");
    };
    let location = &saved.region.location;
    let original = location
        .excerpt
        .as_deref()
        .context("Missing protected text")?;
    reject::restore_region(
        workspace,
        location.path.to_native()?,
        &saved.region.id,
        snapshot,
        span.bytes,
        original,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet::{LineRange, RepoPath};
    use std::path::Path;

    fn saved(text: &str) -> StoredProtection {
        let range = LineRange { start: 3, end: 3 };
        let source = SourceLines::new(text);
        StoredProtection {
            region: ProtectedRegion {
                id: "p-1".into(),
                location: Location {
                    path: RepoPath::from_relative(Path::new("source.md")).unwrap(),
                    side: Side::Current,
                    range: Some(range),
                    symbol: None,
                    source_generation: "disk".into(),
                    excerpt: Some(source.excerpt(range).unwrap().to_owned()),
                    provenance: None,
                },
            },
            evidence: source.capture(range).unwrap(),
        }
    }

    #[test]
    fn protection_follows_unique_text_and_refuses_duplicated_boundaries() {
        let original = "before one\nbefore two\nprotected\nafter one\nafter two\n";
        let record = saved(original);
        let shifted = format!("intro\n{original}different unrelated note\n");
        assert!(matches!(
            classify(&record, &shifted),
            Status::Verified(Location {
                range: Some(LineRange { start: 4, end: 4 }),
                ..
            })
        ));
        assert_eq!(
            classify(&record, &format!("{original}{original}")),
            Status::Ambiguous
        );
        let replaced = original.replace("protected\n", "replacement one\nreplacement two\n");
        assert!(
            matches!(classify(&record, &replaced), Status::Changed(Some(span))
            if span.line == 3 && span.observed == "replacement one\nreplacement two\n")
        );
        assert_eq!(
            classify(&record, &format!("{replaced}{replaced}")),
            Status::Changed(None)
        );
        let deleted = original.replace("protected\n", "");
        assert!(
            matches!(classify(&record, &deleted), Status::Changed(Some(span))
            if span.line == 3 && span.bytes.is_empty())
        );
    }
}
