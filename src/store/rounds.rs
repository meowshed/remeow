// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::{Store, read_session, transaction};
use crate::vcs::{Baseline, Revision};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Reviewed,
    RequestChanges,
}

impl Verdict {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Reviewed => "Reviewed",
            Self::RequestChanges => "Request changes",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct RoundOutcome {
    pub baseline: Baseline,
    pub revision: Option<Revision>,
    pub checkpoint: Option<i64>,
    pub comparison_digest: String,
    pub session_version: i64,
    pub iteration: Option<i64>,
    pub verdict: Verdict,
    pub summary: String,
    pub files: usize,
    pub reviewed_files: usize,
    pub hunks: usize,
    pub reviewed_hunks: usize,
    pub unavailable_files: usize,
    pub open_directives: usize,
    pub accepted: Vec<String>,
}

impl Store {
    pub fn record_round(&mut self, session: &str, outcome: &RoundOutcome) -> Result<i64> {
        ensure!(
            outcome.summary.len() <= 16_384,
            "round summary exceeds size limit"
        );
        ensure!(
            blake3::Hash::from_hex(&outcome.comparison_digest).is_ok(),
            "invalid comparison digest"
        );
        ensure!(
            outcome.verdict != Verdict::Reviewed
                || (outcome.files == outcome.reviewed_files
                    && outcome.hunks == outcome.reviewed_hunks
                    && outcome.unavailable_files == 0
                    && outcome.open_directives == 0),
            "review still has pending work"
        );
        let payload = serde_json::to_string(outcome)?;
        let idempotency = blake3::hash(payload.as_bytes()).to_hex().to_string();
        let tx = transaction(&mut self.connection)?;
        let found = tx
            .query_row(
                "SELECT id FROM review_round WHERE session_id = ?1 AND identity = ?2",
                params![session, idempotency],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = found {
            return Ok(id);
        }
        let stored = read_session(&tx, &self.workspace, session)?
            .ok_or_else(|| anyhow::anyhow!("review session unavailable"))?;
        ensure!(
            stored.version == outcome.session_version,
            "Review decisions changed; reopen the round summary"
        );
        let accepted: std::collections::HashSet<_> = stored
            .state
            .marks
            .iter()
            .filter(|mark| mark.state == super::ReviewState::Accepted)
            .map(|mark| mark.hunk_id.as_str())
            .collect();
        ensure!(
            outcome
                .accepted
                .iter()
                .all(|id| accepted.contains(id.as_str())),
            "Review marks changed; reopen the round summary"
        );
        ensure!(
            stored
                .state
                .directives
                .iter()
                .filter(|entry| entry.status != super::DirectiveStatus::Resolved)
                .count()
                == outcome.open_directives,
            "Review directives changed; reopen the round summary"
        );
        let iteration: Option<i64> = tx.query_row(
            "SELECT max(iteration) FROM queued_handoff WHERE session_id = ?1",
            [session],
            |row| row.get(0),
        )?;
        ensure!(
            iteration == outcome.iteration,
            "A new handoff was published; reopen the round summary"
        );
        tx.execute(
            "INSERT INTO review_round (session_id, identity, payload) VALUES (?1, ?2, ?3)",
            params![session, idempotency, payload],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(id)
    }

    pub fn latest_round(&self, session: &str) -> Result<Option<(i64, RoundOutcome)>> {
        let row: Option<(i64, String)> = self.connection.query_row("SELECT id, payload FROM review_round WHERE session_id = ?1 ORDER BY id DESC LIMIT 1", [session], |row| Ok((row.get(0)?, row.get(1)?))).optional()?;
        row.map(|(id, body)| Ok((id, serde_json::from_str(&body)?)))
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{
        DEFAULT_SESSION, ReviewMark, ReviewState,
        tests::{plain, refused},
    };

    fn outcome(baseline: &Baseline, version: i64) -> RoundOutcome {
        RoundOutcome {
            baseline: baseline.clone(),
            revision: None,
            checkpoint: None,
            comparison_digest: blake3::hash(b"files").to_hex().to_string(),
            session_version: version,
            iteration: None,
            verdict: Verdict::Reviewed,
            summary: String::new(),
            files: 1,
            reviewed_files: 1,
            hunks: 1,
            reviewed_hunks: 1,
            unavailable_files: 0,
            open_directives: 0,
            accepted: vec!["one".into()],
        }
    }

    #[test]
    fn a_review_is_approved_only_when_nothing_is_open_and_once() {
        let (_area, _, mut store, base) = plain();
        let (session, ()) = store
            .edit_default(&base, |session| {
                session.state.marks.push(ReviewMark {
                    hunk_id: "one".into(),
                    state: ReviewState::Accepted,
                });
                Ok(())
            })
            .unwrap();
        let good = outcome(&base, session.version);
        type Change = fn(&mut RoundOutcome);
        let changes: [(&str, Change); 9] = [
            ("pending work", |round| round.reviewed_files = 0),
            ("pending work", |round| round.reviewed_hunks = 0),
            ("pending work", |round| round.unavailable_files = 1),
            ("pending work", |round| round.open_directives = 1),
            ("size limit", |round| round.summary = "x".repeat(16_385)),
            ("comparison digest", |round| {
                round.comparison_digest = "none".into();
            }),
            ("decisions changed", |round| round.session_version -= 1),
            ("marks changed", |round| round.accepted.push("two".into())),
            ("new handoff", |round| round.iteration = Some(1)),
        ];
        for (reason, change) in changes {
            let mut round = good.clone();
            change(&mut round);
            refused(store.record_round(DEFAULT_SESSION, &round), reason);
        }
        assert!(store.latest_round(DEFAULT_SESSION).unwrap().is_none());

        // With an open comment only a request for changes can be saved.
        let mut round = good.clone();
        round.verdict = Verdict::RequestChanges;
        round.open_directives = 1;
        refused(
            store.record_round(DEFAULT_SESSION, &round),
            "directives changed",
        );

        let id = store.record_round(DEFAULT_SESSION, &good).unwrap();
        // The same answer again, also after the state went on.
        store.edit_default(&base, |_| Ok(())).unwrap();
        assert_eq!(store.record_round(DEFAULT_SESSION, &good).unwrap(), id);
        assert_eq!(
            store.latest_round(DEFAULT_SESSION).unwrap(),
            Some((id, good))
        );
    }
}
