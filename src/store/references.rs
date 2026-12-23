// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result, ensure};

use super::Store;
use crate::packet::{CheckedInput, MAX_REFERENCES, Reference, ReferenceKind};

impl Store {
    pub fn references(&self, session: &str) -> Result<Vec<Reference>> {
        Ok(self
            .session(session)?
            .map_or_else(Vec::new, |value| value.state.references))
    }

    pub fn put_reference(&mut self, session: &str, reference: Reference) -> Result<()> {
        reference.validate()?;
        match &reference.checked_input {
            Some(CheckedInput::Commit { sha }) => {
                let observed = self
                    .workspace
                    .backend()
                    .resolve_base(&self.workspace, sha)?;
                ensure!(
                    observed
                        .revision
                        .is_some_and(|revision| revision.id.eq_ignore_ascii_case(sha)),
                    "check input is unavailable in this workspace"
                );
            }
            Some(CheckedInput::Checkpoint { id }) => {
                self.snapshot_info(session, *id)?;
            }
            Some(CheckedInput::Unknown) | None => {}
        }
        self.update_references(session, |saved| {
            if let Some(existing) = saved
                .iter_mut()
                .find(|saved| saved.id == reference.id && saved.kind == reference.kind)
            {
                existing.clone_from(&reference);
            } else {
                ensure!(
                    saved.len() < MAX_REFERENCES,
                    "session reached its reference limit"
                );
                saved.push(reference.clone());
            }
            Ok(())
        })
    }

    pub fn remove_reference(&mut self, session: &str, kind: ReferenceKind, id: &str) -> Result<()> {
        self.update_references(session, |saved| {
            saved.retain(|reference| reference.kind != kind || reference.id != id);
            Ok(())
        })
    }

    fn update_references(
        &mut self,
        session: &str,
        change: impl Fn(&mut Vec<Reference>) -> Result<()>,
    ) -> Result<()> {
        for _ in 0..3 {
            let mut value = self
                .session(session)?
                .context("Open the review session before editing references")?;
            let previous = value.state.references.clone();
            change(&mut value.state.references)?;
            if value.state.references == previous {
                return Ok(());
            }
            let Err(error) = self.save_state(&value) else {
                return Ok(());
            };
            let current = self
                .session(session)?
                .context("review session disappeared")?;
            if current.version == value.version {
                return Err(error);
            }
        }
        anyhow::bail!("review session changed in another process; retry the reference update")
    }
}
