// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use crate::packet::RepoPath;

pub(crate) const MAX_RUNS: usize = 30;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Endpoint {
    Commit { sha: String },
    Snapshot { id: i64 },
    Unknown,
}

impl Endpoint {
    pub fn label(&self) -> String {
        match self {
            Self::Commit { sha } => format!("commit {}", sha.chars().take(12).collect::<String>()),
            Self::Snapshot { id } => format!("checkpoint #{id}"),
            Self::Unknown => "unknown input".into(),
        }
    }

    pub fn check(&self) -> Result<()> {
        match self {
            Self::Commit { sha } => ensure!(
                matches!(sha.len(), 40 | 64) && sha.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "invalid checked commit SHA"
            ),
            Self::Snapshot { id } => ensure!(*id > 0, "invalid checkpoint ID"),
            Self::Unknown => {}
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct Query {
    pub provider: String,
    pub project: String,
    pub endpoint: Endpoint,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    Queued,
    Running,
    Completed,
    Unavailable,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Location {
    pub path: RepoPath,
    pub line: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CheckRun {
    pub id: String,
    pub provider: String,
    pub project: String,
    pub name: String,
    pub endpoint: Endpoint,
    pub state: State,
    pub conclusion: Option<String>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    pub url: Option<String>,
    pub summary: Option<String>,
    pub location: Option<Location>,
}

impl CheckRun {
    pub fn state_label(&self) -> &str {
        match self.state {
            State::Queued => "queued",
            State::Running => "running",
            State::Completed => self.conclusion.as_deref().unwrap_or("completed"),
            State::Unavailable => "unavailable",
        }
    }
}

pub(crate) fn checked(query: &Query, runs: Vec<CheckRun>) -> Result<Vec<CheckRun>> {
    ensure!(
        runs.len() <= MAX_RUNS,
        "check provider returned too many runs"
    );
    let mut ids = BTreeSet::new();
    for run in &runs {
        ensure!(
            run.provider == query.provider && run.project == query.project,
            "check belongs to another provider or project"
        );
        run.endpoint.check()?;
        ensure!(
            run.endpoint == query.endpoint || run.endpoint == Endpoint::Unknown,
            "check belongs to another revision or checkpoint"
        );
        ensure!(
            display_field(&run.id, 128) && ids.insert(&run.id),
            "invalid or duplicate check run ID"
        );
        ensure!(display_field(&run.name, 250), "invalid check name");
        ensure!(
            run.conclusion
                .as_deref()
                .is_none_or(|value| display_field(value, 40)),
            "invalid check conclusion"
        );
        for stamp in [&run.started_at, &run.completed_at].into_iter().flatten() {
            ensure!(display_field(stamp, 64), "invalid check timestamp");
        }
        ensure!(
            run.url.as_deref().is_none_or(valid_link),
            "invalid check URL"
        );
        ensure!(
            run.summary.as_ref().is_none_or(|text| text.len() <= 4096),
            "check summary is too large"
        );
        if let Some(location) = &run.location {
            location.path.to_native()?;
            ensure!(
                location.line > 0,
                "a check location must be on a positive line"
            );
        }
    }
    Ok(runs)
}

fn display_field(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && !value.chars().any(char::is_control)
}

pub(crate) fn valid_link(value: &str) -> bool {
    value.len() <= 2048
        && !value
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
        && value.strip_prefix("https://").is_some_and(|rest| {
            let authority = rest.split('/').next().unwrap_or_default();
            !authority.is_empty()
                && authority
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b':'))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_known_evidence_for_another_endpoint_and_keeps_unknown_coverage() {
        let endpoint = Endpoint::Commit {
            sha: "a".repeat(40),
        };
        let query = Query {
            provider: "fixture".into(),
            project: "owner/repo".into(),
            endpoint: endpoint.clone(),
        };
        let mut run = CheckRun {
            id: "run-1".into(),
            provider: query.provider.clone(),
            project: query.project.clone(),
            name: "Integration".into(),
            endpoint,
            state: State::Completed,
            conclusion: Some("success".into()),
            started_at: None,
            completed_at: None,
            url: Some("https://example.com/runs/1".into()),
            summary: None,
            location: None,
        };
        assert!(checked(&query, vec![run.clone()]).is_ok());
        run.endpoint = Endpoint::Commit {
            sha: "b".repeat(40),
        };
        assert!(checked(&query, vec![run.clone()]).is_err());
        run.endpoint = Endpoint::Unknown;
        assert_eq!(
            checked(&query, vec![run.clone()]).unwrap(),
            vec![run.clone()]
        );
        run.url = Some("file:///tmp/source".into());
        assert!(checked(&query, vec![run]).is_err());
    }
}
