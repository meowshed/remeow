// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use super::RepoPath;

pub const MAX_REFERENCES: usize = 48;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceKind {
    Requirement,
    Specification,
    Task,
    Check,
    Artifact,
}

impl ReferenceKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Requirement => "Requirement",
            Self::Specification => "Specification",
            Self::Task => "Task",
            Self::Check => "Check",
            Self::Artifact => "Artifact",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CheckedInput {
    Commit { sha: String },
    Checkpoint { id: i64 },
    Unknown,
}

impl CheckedInput {
    pub fn label(&self) -> String {
        match self {
            Self::Commit { sha } => format!("commit {sha}"),
            Self::Checkpoint { id } => format!("checkpoint #{id}"),
            Self::Unknown => "unknown input".into(),
        }
    }

    fn validate(&self) -> Result<()> {
        match self {
            Self::Commit { sha } => ensure!(
                matches!(sha.len(), 40 | 64) && sha.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "reference requires a full commit SHA"
            ),
            Self::Checkpoint { id } => {
                ensure!(*id > 0, "reference requires a positive checkpoint ID")
            }
            Self::Unknown => {}
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckOutcome {
    Passed,
    Failed,
    Pending,
    Unknown,
}

impl CheckOutcome {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Pending => "pending",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub kind: ReferenceKind,
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<RepoPath>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_input: Option<CheckedInput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<CheckOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Reference {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            field(&self.id, 192) && !self.id.chars().any(char::is_whitespace),
            "reference ID must be a nonempty token of at most 192 bytes"
        );
        ensure!(
            field(&self.label, 320),
            "reference label must use 1–320 bytes"
        );
        ensure!(
            self.version
                .as_deref()
                .is_none_or(|value| field(value, 160)),
            "invalid reference version"
        );
        ensure!(
            self.url.as_deref().is_none_or(crate::checks::valid_link),
            "reference URL must use HTTPS"
        );
        ensure!(
            self.path.is_some() || self.url.is_some(),
            "reference needs a local path or source URL"
        );
        ensure!(
            self.note.as_ref().is_none_or(|text| text.len() <= 4096),
            "reference note exceeds 4096 bytes"
        );
        if let Some(path) = &self.path {
            path.validate()?;
        }
        if let Some(input) = &self.checked_input {
            input.validate()?;
        }
        ensure!(
            self.kind != ReferenceKind::Check || self.checked_input.is_some(),
            "a check reference must identify its input or mark it unknown"
        );
        ensure!(
            self.kind == ReferenceKind::Check || self.outcome.is_none(),
            "only check references can report an outcome"
        );
        Ok(())
    }
}

pub(super) fn validate_references(references: &[Reference]) -> Result<()> {
    ensure!(references.len() <= MAX_REFERENCES, "too many references");
    let mut keys = BTreeSet::new();
    for reference in references {
        reference.validate()?;
        ensure!(
            keys.insert((reference.kind, &reference.id)),
            "duplicate reference ID within its kind"
        );
    }
    Ok(())
}

fn field(text: &str, limit: usize) -> bool {
    !text.trim().is_empty() && text.len() <= limit && !text.chars().any(char::is_control)
}
