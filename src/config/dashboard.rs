// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use super::{
    invocation::Invocation,
    schema::{identifier, validate_module},
};

pub(crate) const BUILT_INS: &[&str] = &["attention", "review", "worktrees", "sessions", "workflow"];

#[derive(Clone, Debug, Serialize)]
pub struct DashboardSettings {
    pub startup: bool,
    pub profile: String,
    pub profiles: BTreeMap<String, Vec<Slot>>,
}

impl Default for DashboardSettings {
    fn default() -> Self {
        Self {
            startup: false,
            profile: "default".into(),
            profiles: BTreeMap::from([(
                "default".into(),
                BUILT_INS
                    .iter()
                    .map(|id| Slot {
                        widget: (*id).into(),
                        hide_empty: *id == "attention",
                        rows: if *id == "workflow" { 16 } else { 8 },
                        ..Slot::default()
                    })
                    .collect(),
            )]),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DashboardPatch {
    startup: Option<bool>,
    profile: Option<String>,
    #[serde(default)]
    profiles: BTreeMap<String, Vec<Slot>>,
}

impl DashboardPatch {
    pub(super) fn validate(&self) -> Result<()> {
        if let Some(profile) = &self.profile {
            identifier(profile)?;
        }
        ensure!(
            self.profiles.len() <= 16,
            "start page supports up to 16 profiles per layer"
        );
        for (profile, slots) in &self.profiles {
            identifier(profile)?;
            ensure!(
                slots.len() <= 16,
                "start page profile {profile} supports up to 16 widgets"
            );
            let mut ids = BTreeSet::new();
            for slot in slots {
                identifier(&slot.widget)?;
                ensure!(
                    ids.insert(&slot.widget),
                    "duplicate start page slot {:?}",
                    slot.widget
                );
                ensure!(
                    (1..=16).contains(&slot.rows),
                    "start page slot rows must be between 1 and 16"
                );
                if let Some(action) = &slot.default_action {
                    Invocation::parse(action)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn apply(self, target: &mut DashboardSettings) {
        if let Some(startup) = self.startup {
            target.startup = startup;
        }
        if let Some(profile) = self.profile {
            target.profile = profile;
        }
        target.profiles.extend(self.profiles);
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Slot {
    pub widget: String,
    pub rows: usize,
    pub visible: bool,
    pub hide_empty: bool,
    pub default_action: Option<String>,
}

impl Default for Slot {
    fn default() -> Self {
        Self {
            widget: String::new(),
            rows: 8,
            visible: true,
            hide_empty: false,
            default_action: None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Widget {
    pub title: String,
    pub module: std::path::PathBuf,
    #[serde(default)]
    pub inputs: BTreeSet<Input>,
}

impl Widget {
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            !self.title.is_empty()
                && self.title.len() <= 96
                && !self.title.chars().any(char::is_control),
            "invalid start page widget title"
        );
        validate_module(&self.module, &[])
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    Worktrees,
    Sessions,
    Review,
    Task,
    Agent,
    Status,
}

impl Input {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Worktrees => "worktrees",
            Self::Sessions => "sessions",
            Self::Review => "review",
            Self::Task => "task",
            Self::Agent => "agent",
            Self::Status => "status",
        }
    }
}
