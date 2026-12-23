// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Explicit target observations shared by the shell, CLI and delivery store.

use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::{
    adapter::{Target, valid_name, validate_targets},
    vcs::Workspace,
};

pub const TARGET_VERSION: u32 = 1;
const MAX_TARGET_DOCUMENT: u64 = 72 * 1024;
const MAX_INSTANCE_BYTES: usize = 512;
const MAX_LABEL_BYTES: usize = 128;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub version: u32,
    pub adapter: String,
    pub provider: String,
    pub instance: String,
    pub label: String,
    pub workspace: PathBuf,
    pub target: Target,
}

impl Observation {
    pub fn from_file(path: &Path) -> Result<Self> {
        ensure!(
            path.metadata()?.is_file(),
            "agent target must be a regular file"
        );
        Self::read(File::open(path)?).with_context(|| format!("read target {}", path.display()))
    }

    pub fn read(input: impl Read) -> Result<Self> {
        let mut bytes = Vec::new();
        input
            .take(MAX_TARGET_DOCUMENT + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= MAX_TARGET_DOCUMENT,
            "agent target exceeds its document limit"
        );
        let observation: Self = serde_json::from_slice(&bytes).context("decode agent target")?;
        observation.validate()?;
        Ok(observation)
    }

    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            self.version == TARGET_VERSION,
            "unsupported agent target version"
        );
        ensure!(
            valid_name(&self.adapter) && valid_name(&self.provider),
            "invalid adapter or provider name"
        );
        ensure!(
            valid_text(&self.instance, MAX_INSTANCE_BYTES),
            "invalid provider instance identity"
        );
        ensure!(
            valid_text(&self.label, MAX_LABEL_BYTES),
            "invalid agent label"
        );
        ensure!(
            self.workspace.is_absolute(),
            "agent target workspace must be an absolute path"
        );
        validate_targets(std::slice::from_ref(&self.target))
    }

    pub(crate) fn in_workspace(&self, workspace: &Workspace) -> Result<Self> {
        self.validate()?;
        let root = self
            .workspace
            .canonicalize()
            .context("resolve the agent target's worktree")?;
        ensure!(
            root == workspace.root,
            "agent target belongs to another worktree"
        );
        let actual = workspace
            .backend()
            .discover(&root)?
            .context("agent target workspace is unavailable")?;
        ensure!(
            &actual == workspace,
            "agent target worktree identity changed"
        );
        let mut observation = self.clone();
        observation.workspace = root;
        Ok(observation)
    }

    pub(crate) fn same_instance(&self, other: &Self) -> bool {
        self.adapter == other.adapter
            && self.provider == other.provider
            && self.instance == other.instance
            && self.workspace == other.workspace
            && self.target == other.target
    }
}

fn valid_text(value: &str, max_bytes: usize) -> bool {
    !value.trim().is_empty() && value.len() <= max_bytes && !value.chars().any(char::is_control)
}
