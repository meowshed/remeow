// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Portable review content for local clients and delivery adapters.

mod markdown;
mod path;
mod reference;

use std::{collections::HashSet, io::Read};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

pub use self::path::{PathComponent, RepoPath};
use crate::vcs::{BackendId, Revision};
pub use reference::{CheckOutcome, CheckedInput, MAX_REFERENCES, Reference, ReferenceKind};

pub const SCHEMA_VERSION: u32 = 1;
pub const SCHEMA: &str = include_str!("../../schemas/review-packet-v1.json");
pub const PROTECTION_SCHEMA_VERSION: u32 = 2;
pub const PROTECTION_SCHEMA: &str = include_str!("../../schemas/review-packet-v2.json");
pub const REFERENCE_SCHEMA_VERSION: u32 = 3;
pub const REFERENCE_SCHEMA: &str = include_str!("../../schemas/review-packet-v3.json");
pub const MAX_JSON_BYTES: usize = 512 * 1024;
pub const MAX_EXCERPT_BYTES: usize = 16 * 1024;
pub(crate) const MAX_INSTRUCTION_BYTES: usize = 16 * 1024;
const MAX_ID_BYTES: usize = 256;
const MAX_ITEMS: usize = 256;
const MAX_EXCLUSIONS: usize = 1024;

/// A validated, immutable packet. Use its content or render both formats from it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ReviewPacket {
    schema_version: u32,
    content: PacketContent,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PacketContent {
    pub packet_id: String,
    pub session_id: String,
    pub intent: Intent,
    pub workspace: WorkspaceScope,
    pub comparison: ComparisonScope,
    pub instruction: Option<String>,
    pub pins: Vec<Pin>,
    pub directives: Vec<Directive>,
    pub accepted: Vec<AcceptedRegion>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protected: Vec<ProtectedRegion>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<Reference>,
    pub exclusions: Vec<Exclusion>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Intent {
    Task,
    Revision,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceScope {
    pub backend: BackendId,
    /// Opaque identity issued by the producer within this backend.
    pub workspace_id: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComparisonScope {
    /// None denotes an empty baseline.
    pub baseline: Option<Revision>,
    pub previous_snapshot_id: Option<String>,
    pub snapshot_id: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub id: String,
    pub location: Location,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Directive {
    pub id: String,
    pub kind: DirectiveKind,
    pub location: Location,
    pub instruction: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectiveKind {
    Fix,
    Design,
    Question,
    Constraint,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptedRegion {
    pub id: String,
    pub location: Location,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtectedRegion {
    pub id: String,
    pub location: Location,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Location {
    pub path: RepoPath,
    pub side: Side,
    pub range: Option<LineRange>,
    pub symbol: Option<String>,
    pub source_generation: String,
    pub excerpt: Option<String>,
    pub provenance: Option<Provenance>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Baseline,
    PreviousSnapshot,
    Current,
    /// Immutable historical target commit, identified by source generation.
    Revision,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineRange {
    pub start: u32,
    pub end: u32,
}

/// Supply observations that the producing backend can make.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    pub index: Option<IndexProvenance>,
    pub untracked: Option<bool>,
    pub incomplete: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexProvenance {
    pub staged: bool,
    pub unstaged: bool,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    Instruction,
    Pins,
    Directives,
    Accepted,
    Protected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OmissionReason {
    Ignored,
    Oversize,
    ExcerptTooLarge,
    Stale,
    Unavailable,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "scope", rename_all = "snake_case", deny_unknown_fields)]
pub enum Exclusion {
    SectionDisabled {
        section: Section,
        omitted: u32,
    },
    Item {
        section: Section,
        reason: OmissionReason,
        id: String,
        path: Option<RepoPath>,
    },
}

/// Sections selected for inclusion. Defaults to including every section.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Selection {
    pub instruction: bool,
    pub pins: bool,
    pub directives: bool,
    pub accepted: bool,
}

impl Default for Selection {
    fn default() -> Self {
        Self {
            instruction: true,
            pins: true,
            directives: true,
            accepted: true,
        }
    }
}

impl ReviewPacket {
    pub fn build(mut content: PacketContent, selection: Selection) -> Result<Self> {
        let version = if !content.references.is_empty() {
            REFERENCE_SCHEMA_VERSION
        } else if !content.protected.is_empty()
            || content
                .exclusions
                .iter()
                .any(|entry| entry.section() == Section::Protected)
        {
            PROTECTION_SCHEMA_VERSION
        } else {
            SCHEMA_VERSION
        };
        if !selection.instruction {
            let omitted = usize::from(content.instruction.take().is_some());
            content.disable(Section::Instruction, omitted)?;
        }
        if !selection.pins {
            let omitted = std::mem::take(&mut content.pins).len();
            content.disable(Section::Pins, omitted)?;
        }
        if !selection.directives {
            let omitted = std::mem::take(&mut content.directives).len();
            content.disable(Section::Directives, omitted)?;
        }
        if !selection.accepted {
            let omitted = std::mem::take(&mut content.accepted).len();
            if version == SCHEMA_VERSION {
                content.disable(Section::Accepted, omitted)?;
            }
        }

        content.validate_counts()?;
        let entries = content
            .pins
            .iter_mut()
            .map(|pin| (Section::Pins, &pin.id, &mut pin.location))
            .chain(
                content
                    .directives
                    .iter_mut()
                    .map(|directive| (Section::Directives, &directive.id, &mut directive.location)),
            )
            .chain(
                content
                    .accepted
                    .iter_mut()
                    .map(|region| (Section::Accepted, &region.id, &mut region.location)),
            )
            .chain(
                content
                    .protected
                    .iter_mut()
                    .map(|region| (Section::Protected, &region.id, &mut region.location)),
            );
        for (section, id, location) in entries {
            if location
                .excerpt
                .as_ref()
                .is_some_and(|text| text.len() > MAX_EXCERPT_BYTES)
            {
                location.excerpt = None;
                content.exclusions.push(Exclusion::Item {
                    section,
                    reason: OmissionReason::ExcerptTooLarge,
                    id: id.clone(),
                    path: Some(location.path.clone()),
                });
            }
        }
        Self::validated(content, version)
    }

    pub fn read_json(input: impl Read) -> Result<Self> {
        let mut bytes = Vec::new();
        input
            .take(MAX_JSON_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .context("read review packet")?;
        ensure!(
            bytes.len() <= MAX_JSON_BYTES,
            "packet input exceeds {MAX_JSON_BYTES} JSON bytes"
        );

        #[derive(Deserialize)]
        struct Header {
            schema_version: u32,
        }

        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct WirePacket {
            schema_version: u32,
            content: PacketContent,
        }

        let Header { schema_version } =
            serde_json::from_slice(&bytes).context("read packet schema version")?;
        ensure!(
            matches!(
                schema_version,
                SCHEMA_VERSION | PROTECTION_SCHEMA_VERSION | REFERENCE_SCHEMA_VERSION
            ),
            "unsupported packet schema version {schema_version}"
        );
        let wire: WirePacket = serde_json::from_slice(&bytes).context("decode review packet")?;
        Self::validated(wire.content, wire.schema_version)
    }

    pub fn content(&self) -> &PacketContent {
        &self.content
    }

    pub fn to_json(&self) -> Result<Vec<u8>> {
        serde_json::to_vec(self).context("encode review packet")
    }

    pub fn to_markdown(&self) -> String {
        markdown::render(&self.content)
    }

    fn validated(content: PacketContent, schema_version: u32) -> Result<Self> {
        ensure!(
            schema_version == REFERENCE_SCHEMA_VERSION || content.references.is_empty(),
            "references require packet schema version 3"
        );
        reference::validate_references(&content.references)?;
        let legacy = schema_version == SCHEMA_VERSION;
        if legacy {
            ensure!(
                content.protected.is_empty()
                    && content
                        .exclusions
                        .iter()
                        .all(|entry| entry.section() != Section::Protected),
                "protected regions require packet schema version 2"
            );
        } else {
            ensure!(
                content.accepted.is_empty()
                    && content
                        .exclusions
                        .iter()
                        .all(|entry| entry.section() != Section::Accepted),
                "legacy accepted instructions require packet schema version 1"
            );
        }
        content.validate()?;
        let packet = Self {
            schema_version,
            content,
        };
        ensure!(
            packet.to_json()?.len() <= MAX_JSON_BYTES,
            "packet exceeds {MAX_JSON_BYTES} encoded JSON bytes; deselect context and retry"
        );
        Ok(packet)
    }
}

impl PacketContent {
    fn disable(&mut self, section: Section, omitted: usize) -> Result<()> {
        self.exclusions.retain(|entry| entry.section() != section);
        self.exclusions.push(Exclusion::SectionDisabled {
            section,
            omitted: omitted
                .try_into()
                .context("omitted item count exceeds u32")?,
        });
        Ok(())
    }

    fn validate_counts(&self) -> Result<()> {
        for (section, len) in [
            ("pins", self.pins.len()),
            ("directives", self.directives.len()),
            ("accepted", self.accepted.len()),
            ("protected", self.protected.len()),
            ("exclusions", self.exclusions.len()),
        ] {
            let max = if section == "exclusions" {
                MAX_EXCLUSIONS
            } else {
                MAX_ITEMS
            };
            ensure!(
                len <= max,
                "{section} exceeds {max} entries; deselect context and retry"
            );
        }
        Ok(())
    }

    fn validate(&self) -> Result<()> {
        self.validate_counts()?;
        identifier("packet_id", &self.packet_id)?;
        identifier("session_id", &self.session_id)?;
        identifier("workspace.backend", &self.workspace.backend.0)?;
        identifier("workspace_id", &self.workspace.workspace_id)?;
        if let Some(baseline) = &self.comparison.baseline {
            ensure!(
                baseline.backend == self.workspace.backend,
                "baseline backend differs from workspace backend"
            );
            identifier("baseline.id", &baseline.id)?;
        }
        for snapshot in [
            &self.comparison.previous_snapshot_id,
            &self.comparison.snapshot_id,
        ]
        .into_iter()
        .flatten()
        {
            identifier("snapshot ID", snapshot)?;
        }
        if let Some(instruction) = &self.instruction {
            validate_instruction(instruction)?;
        }

        let pins = self.pins.iter().map(|pin| (&pin.id, &pin.location));
        let directives = self
            .directives
            .iter()
            .map(|directive| (&directive.id, &directive.location));
        let accepted = self
            .accepted
            .iter()
            .map(|region| (&region.id, &region.location));
        self.validate_locations(pins, Section::Pins)?;
        self.validate_locations(directives, Section::Directives)?;
        self.validate_locations(accepted, Section::Accepted)?;
        self.validate_locations(
            self.protected
                .iter()
                .map(|region| (&region.id, &region.location)),
            Section::Protected,
        )?;
        for region in &self.protected {
            ensure!(
                region.location.side == Side::Current && region.location.range.is_some(),
                "protected regions require a current line range"
            );
        }
        for directive in &self.directives {
            validate_instruction(&directive.instruction)
                .with_context(|| format!("directive {:?}", directive.id))?;
        }

        let mut disabled = HashSet::new();
        for exclusion in &self.exclusions {
            match exclusion {
                Exclusion::SectionDisabled { section, .. } => {
                    ensure!(
                        disabled.insert(*section),
                        "duplicate disabled section {section:?}"
                    );
                    let contains_entries = match section {
                        Section::Instruction => self.instruction.is_some(),
                        Section::Pins => !self.pins.is_empty(),
                        Section::Directives => !self.directives.is_empty(),
                        Section::Accepted => !self.accepted.is_empty(),
                        Section::Protected => !self.protected.is_empty(),
                    };
                    ensure!(
                        !contains_entries,
                        "disabled section {section:?} contains data"
                    );
                }
                Exclusion::Item {
                    section, id, path, ..
                } => {
                    ensure!(
                        *section != Section::Instruction,
                        "instruction does not support item exclusions"
                    );
                    identifier("excluded item ID", id)?;
                    if let Some(path) = path {
                        path.validate()?;
                    }
                }
            }
        }
        for exclusion in &self.exclusions {
            if let Exclusion::Item { section, .. } = exclusion {
                ensure!(
                    !disabled.contains(section),
                    "disabled section {section:?} contains an item exclusion"
                );
            }
        }
        Ok(())
    }

    fn validate_locations<'a>(
        &self,
        entries: impl Iterator<Item = (&'a String, &'a Location)>,
        section: Section,
    ) -> Result<()> {
        let mut ids = HashSet::new();
        for (id, location) in entries {
            identifier("item ID", id)?;
            ensure!(ids.insert(id), "duplicate item ID {id:?} in {section:?}");
            location
                .validate(&self.comparison)
                .with_context(|| format!("{section:?} item {id:?}"))?;
        }
        Ok(())
    }
}

impl DirectiveKind {
    pub(crate) const ALL: [Self; 4] = [Self::Fix, Self::Question, Self::Design, Self::Constraint];

    /// The name that people see.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Fix => "Fix",
            Self::Question => "Question",
            Self::Design => "Design",
            Self::Constraint => "Rule",
        }
    }
}

impl Location {
    /// The path with its lines, as people read it.
    pub(crate) fn place(&self) -> String {
        let path = self.path.display();
        match self.range {
            Some(range) if range.start == range.end => format!("{path}:{}", range.start),
            Some(range) => format!("{path}:{}–{}", range.start, range.end),
            None => format!("{path}, whole file"),
        }
    }

    fn validate(&self, comparison: &ComparisonScope) -> Result<()> {
        self.path.validate()?;
        identifier("source generation", &self.source_generation)?;
        if let Some(symbol) = &self.symbol {
            identifier("symbol", symbol)?;
        }
        if let Some(range) = &self.range {
            ensure!(
                range.start > 0 && range.end >= range.start,
                "invalid inclusive one-based line range"
            );
        }
        match self.side {
            Side::Baseline => ensure!(
                comparison.baseline.is_some(),
                "baseline location needs a revision"
            ),
            Side::PreviousSnapshot => ensure!(
                comparison.previous_snapshot_id.is_some(),
                "previous snapshot location needs a snapshot ID"
            ),
            Side::Revision => ensure!(
                self.source_generation
                    .split_once(':')
                    .is_some_and(|(revision, digest)| !revision.is_empty()
                        && blake3::Hash::from_hex(digest).is_ok()),
                "historical location needs an exact revision and document digest"
            ),
            Side::Current => {}
        }
        if let Some(excerpt) = &self.excerpt {
            ensure!(
                excerpt.len() <= MAX_EXCERPT_BYTES,
                "excerpt exceeds {MAX_EXCERPT_BYTES} UTF-8 bytes"
            );
        }
        Ok(())
    }
}

impl Exclusion {
    fn section(&self) -> Section {
        match self {
            Self::SectionDisabled { section, .. } | Self::Item { section, .. } => *section,
        }
    }
}

fn identifier(name: &str, value: &str) -> Result<()> {
    ensure!(
        !value.trim().is_empty()
            && value.len() <= MAX_ID_BYTES
            && !value.chars().any(char::is_control),
        "{name} must be nonblank, at most {MAX_ID_BYTES} UTF-8 bytes and free of control characters"
    );
    Ok(())
}

fn validate_instruction(value: &str) -> Result<()> {
    ensure!(
        !value.trim().is_empty() && value.len() <= MAX_INSTRUCTION_BYTES,
        "instruction must be nonblank and at most {MAX_INSTRUCTION_BYTES} UTF-8 bytes"
    );
    Ok(())
}
