// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Shared preview and publication for review handoffs.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use tokio_util::sync::CancellationToken;

use crate::{
    app::directives,
    config::Storage,
    packet::{
        ComparisonScope, Exclusion, Intent, Location, OmissionReason, PacketContent, Pin,
        ReviewPacket, Section, Selection, Side,
    },
    review::protection::{self, Status as ProtectionStatus},
    store::{AgentBinding, CheckpointMetadata, DirectiveStatus, QueueReceipt, Store},
    vcs::{
        Workspace, checkpoint,
        snapshot::{Manifest, SnapshotFile},
    },
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Draft {
    pub intent: Intent,
    pub instruction: String,
    pub pins: bool,
    pub directives: bool,
    pub references: bool,
    pub carried_pins: Vec<Pin>,
    pub source_context: Option<Workspace>,
}

impl Draft {
    pub fn new(intent: Intent) -> Self {
        Self {
            intent,
            instruction: String::new(),
            pins: true,
            directives: true,
            references: true,
            carried_pins: Vec::new(),
            source_context: None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Preview {
    pub binding: AgentBinding,
    pub approval: String,
    pub packet: ReviewPacket,
    /// Identifies the recipient and everything but the message.
    pub(crate) contents: String,
    session_version: i64,
}

/// The excerpt of a comment is the text that the reviewer saw.
pub(crate) const REWRITTEN: &str =
    "\n\n(The code at this place changed after this comment. The excerpt is the earlier text.)";

pub fn preview(
    workspace: &Workspace,
    session_id: &str,
    draft: &Draft,
    storage: Storage,
    cancel: &CancellationToken,
) -> Result<Preview> {
    let plan = contents(workspace, session_id, draft, storage, cancel)?;
    ensure_content(&plan)?;
    Ok(plan)
}

/// A preview that may still be empty, for a form that is being filled in.
pub(crate) fn contents(
    workspace: &Workspace,
    session_id: &str,
    draft: &Draft,
    storage: Storage,
    cancel: &CancellationToken,
) -> Result<Preview> {
    let store = Store::open_with_retention(workspace, storage.retention)?;
    prepare(&store, workspace, session_id, draft, &storage, cancel)
}

fn ensure_content(plan: &Preview) -> Result<()> {
    let content = plan.packet.content();
    ensure!(
        content.instruction.is_some() || !content.directives.is_empty() || !content.pins.is_empty(),
        "Write a message, comment on a line or pin a section first"
    );
    Ok(())
}

fn prepare(
    store: &Store,
    workspace: &Workspace,
    session_id: &str,
    draft: &Draft,
    storage: &Storage,
    cancel: &CancellationToken,
) -> Result<Preview> {
    let binding = store
        .active_agent(session_id)?
        .context("Connect an agent before sending review")?;
    let session = store
        .session(session_id)?
        .context("unknown handoff review session")?;
    let previous = store.previous_iteration(session_id)?;
    let previous_source = previous.map(|id| format!("checkpoint-{id}"));
    let backend = workspace.backend();
    let mut omissions = Vec::new();
    let mut pins = Vec::new();
    let mut sources = BTreeMap::new();
    let mut inherited = Vec::new();
    if draft.pins
        && let Some(source) = &draft.source_context
        && let Some(source_store) = Store::existing(source)?
        && let Some(source_session) = source_store.session(session_id)?
    {
        inherited = source_session.state.pins;
    }
    let mut identities = BTreeSet::new();
    for pin in session
        .state
        .pins
        .iter()
        .chain(&draft.carried_pins)
        .chain(&inherited)
    {
        if !identities.insert(&pin.id) {
            continue;
        }
        ensure!(!cancel.is_cancelled(), "handoff preview cancelled");
        if !draft.pins {
            pins.push(pin.clone());
            continue;
        }
        let path = pin.location.path.to_native()?;
        let digest = sources.entry(path.clone()).or_insert_with(|| {
            workspace
                .source_text(&path)
                .ok()
                .map(|bytes| blake3::hash(&bytes).to_hex().to_string())
        });
        if pin.location.side == Side::Current
            && digest
                .as_deref()
                .is_some_and(|digest| matching_digest(&pin.location, digest))
        {
            pins.push(pin.clone());
        } else {
            omissions.push(Exclusion::Item {
                section: Section::Pins,
                reason: OmissionReason::Stale,
                id: pin.id.clone(),
                path: Some(pin.location.path.clone()),
            });
        }
    }
    let mut session_directives = Vec::new();
    if draft.directives
        && session
            .state
            .directives
            .iter()
            .any(|entry| entry.status != DirectiveStatus::Resolved)
    {
        let comparison = backend.compare(workspace, &session.baseline, cancel)?;
        let state = directives::State::from_session(&comparison, session.clone(), cancel);
        for entry in state.entries {
            if entry.saved.status == DirectiveStatus::Resolved {
                continue;
            }
            let mut directive = entry.saved.directive;
            if let Some(location) = entry.attached {
                directive.location = location;
                let instruction = directive.instruction.len() + REWRITTEN.len();
                if entry.rewritten && instruction <= crate::packet::MAX_INSTRUCTION_BYTES {
                    directive.instruction.push_str(REWRITTEN);
                }
                session_directives.push(directive);
            } else if directive.location.side == Side::PreviousSnapshot
                && directive
                    .location
                    .source_generation
                    .split_once(':')
                    .map(|(id, _)| id)
                    == previous_source.as_deref()
                && previous.is_some()
            {
                session_directives.push(directive);
            } else {
                omissions.push(Exclusion::Item {
                    section: Section::Directives,
                    reason: OmissionReason::Stale,
                    id: directive.id,
                    path: Some(directive.location.path),
                });
            }
        }
    } else if !draft.directives {
        session_directives.extend(
            session
                .state
                .directives
                .iter()
                .filter(|entry| entry.status != DirectiveStatus::Resolved)
                .map(|entry| entry.directive.clone()),
        );
    }
    ensure!(!cancel.is_cancelled(), "handoff preview cancelled");
    let mut protected = Vec::new();
    for mut saved in session.state.protections {
        ensure!(!cancel.is_cancelled(), "handoff preview cancelled");
        let status = protection::observe(workspace, &saved)
            .map_or(ProtectionStatus::Unavailable, |(_, status)| status);
        if let ProtectionStatus::Verified(mut location) = status {
            location.excerpt = None;
            saved.region.location = location;
            protected.push(saved.region);
        } else {
            omissions.push(Exclusion::Item {
                section: Section::Protected,
                reason: if status == ProtectionStatus::Unavailable {
                    OmissionReason::Unavailable
                } else {
                    OmissionReason::Stale
                },
                id: saved.region.id,
                path: Some(saved.region.location.path),
            });
        }
    }
    let instruction = draft.instruction.trim();
    let content = PacketContent {
        packet_id: "preview".into(),
        session_id: session_id.into(),
        intent: draft.intent,
        workspace: store.packet_workspace(),
        comparison: ComparisonScope {
            baseline: session.baseline.revision,
            previous_snapshot_id: previous.map(|id| id.to_string()),
            snapshot_id: None,
        },
        instruction: (!instruction.is_empty()).then(|| instruction.to_owned()),
        pins,
        directives: session_directives,
        accepted: Vec::new(),
        protected,
        references: if draft.references {
            session.state.references
        } else {
            Vec::new()
        },
        exclusions: omissions,
    };
    let selection = Selection {
        pins: draft.pins,
        directives: draft.directives,
        ..Selection::default()
    };
    let packet = ReviewPacket::build(content, selection)?;
    let mut digest = blake3::Hasher::new();
    digest.update(&packet.to_json()?);
    digest.update(&binding.id.to_le_bytes());
    digest.update(&session.version.to_le_bytes());
    digest.update(&serde_json::to_vec(&(&storage.scope, storage.capture))?);
    let approval = digest.finalize().to_hex().to_string();
    let mut content = packet.content().clone();
    let message = content.instruction.take();
    let mut digest = blake3::Hasher::new();
    digest.update(&serde_json::to_vec(&content)?);
    digest.update(&binding.id.to_le_bytes());
    let contents = digest.finalize().to_hex().to_string();
    content.instruction = message;
    content.packet_id = format!("handoff-{approval}");
    let packet = ReviewPacket::build(content, Selection::default())?;
    Ok(Preview {
        binding,
        approval,
        packet,
        contents,
        session_version: session.version,
    })
}

pub fn publish(
    workspace: &Workspace,
    session_id: &str,
    draft: &Draft,
    approval: &str,
    storage: Storage,
    cancel: &CancellationToken,
) -> Result<QueueReceipt> {
    publish_retained(
        workspace, session_id, draft, approval, storage, cancel, None,
    )
}

pub(crate) fn publish_retained(
    workspace: &Workspace,
    session_id: &str,
    draft: &Draft,
    approval: &str,
    storage: Storage,
    cancel: &CancellationToken,
    retained: Option<(&str, &str)>,
) -> Result<QueueReceipt> {
    ensure!(
        approval.len() == 64 && approval.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "provide the approval token from handoff preview"
    );
    let mut store = Store::open_with_retention(workspace, storage.retention)?;
    let packet_id = format!("handoff-{approval}");
    if let Some(receipt) = store.queued_handoff(session_id, &packet_id)? {
        if let Some((key, expected)) = retained {
            store.discard_draft(key, expected)?;
        }
        return Ok(receipt);
    }
    let plan = prepare(&store, workspace, session_id, draft, &storage, cancel)?;
    ensure_content(&plan)?;
    ensure!(
        plan.approval == approval,
        "handoff changed; open a new preview before sending"
    );
    let content = plan.packet.content();
    let observation = checkpoint::capture(workspace, &storage.scope, storage.capture, cancel)?;
    let metadata = CheckpointMetadata::from_observation("Handoff", &observation, storage.capture)?;
    let manifest = &observation.manifest;
    ensure!(
        !cancel.is_cancelled(),
        "handoff cancelled before queue publication"
    );
    let locations = content
        .pins
        .iter()
        .map(|pin| &pin.location)
        .chain(
            content
                .directives
                .iter()
                .map(|directive| &directive.location),
        )
        .chain(content.protected.iter().map(|region| &region.location));
    for location in locations {
        if location.side == Side::Current {
            ensure!(
                in_snapshot(manifest, location)?,
                "previewed source changed or was omitted from capture; refresh the handoff"
            );
        }
    }
    let staged = store.stage_queued_handoff(
        session_id,
        &plan.binding,
        manifest,
        (plan.session_version, &metadata),
        retained,
        |snapshot_id| {
            let mut content = content.clone();
            content.comparison.snapshot_id = Some(snapshot_id.to_string());
            ReviewPacket::build(content, Selection::default())
        },
    );
    match staged {
        Ok(receipt) => Ok(receipt),
        Err(error) => store.queued_handoff(session_id, &packet_id)?.ok_or(error),
    }
}

fn matching_digest(location: &Location, digest: &str) -> bool {
    location
        .source_generation
        .rsplit_once(':')
        .is_some_and(|(_, stored)| stored == digest)
}

fn in_snapshot(manifest: &Manifest, location: &Location) -> Result<bool> {
    let path = location.path.to_native()?;
    Ok(
        matches!(manifest.get(&path), Some(SnapshotFile::Regular { bytes, .. })
        if matching_digest(location, blake3::hash(bytes).to_hex().as_str())),
    )
}
