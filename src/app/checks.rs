// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    io,
    time::{Duration, Instant},
};

use super::{
    App, Modal, Update,
    explore::{Navigation, Request, SourceRequest},
    watch,
};
use crate::{
    checks::{CheckRun, Endpoint, State, valid_link},
    config::{
        Command, Settings,
        invocation::{Argument, Invocation},
    },
    domain::Ticket,
    vcs::{Revision, VcsBackend, Workspace},
};

const REFRESH_INTERVAL: Duration = Duration::from_secs(8);
const CACHE_SIZE: usize = 8;

#[derive(Clone, Debug, Eq, PartialEq)]
struct Key {
    workspace: Workspace,
    provider: String,
    endpoint: Endpoint,
}

struct Cached {
    key: Key,
    runs: Vec<CheckRun>,
    fetched: Instant,
}

#[derive(Default)]
pub(crate) struct Checks {
    pub ticket: Option<Ticket>,
    key: Option<Key>,
    cache: Vec<Cached>,
    pub selected: usize,
    pub notice: Option<String>,
    due: Option<Instant>,
}

pub(crate) struct Job {
    pub workspace: Workspace,
    pub provider: String,
    pub endpoint: Endpoint,
    pub settings: Settings,
}

impl Checks {
    fn cached(&self) -> Option<&Cached> {
        self.cache
            .iter()
            .find(|page| Some(&page.key) == self.key.as_ref())
    }

    pub fn runs(&self) -> &[CheckRun] {
        self.cached().map_or(&[], |page| page.runs.as_slice())
    }

    pub fn workspace_badge(&self, workspace: &Workspace) -> Option<String> {
        let page = self
            .cache
            .iter()
            .find(|page| &page.key.workspace == workspace && !page.runs.is_empty())?;
        let mut counts = std::collections::BTreeMap::new();
        for run in &page.runs {
            *counts.entry(run.state_label()).or_insert(0_u32) += 1;
        }
        let statuses = counts
            .into_iter()
            .map(|(state, count)| format!("{count} {state}"))
            .collect::<Vec<_>>()
            .join(", ");
        let endpoint = if page
            .runs
            .iter()
            .any(|run| run.endpoint == Endpoint::Unknown)
        {
            "coverage mixed or unknown".into()
        } else {
            page.key.endpoint.label()
        };
        Some(format!(
            "Checks {endpoint} · {}",
            crate::vcs::display_text(&statuses)
        ))
    }

    pub fn workspace_evidence(&self, workspace: &Workspace) -> serde_json::Value {
        self.cache
            .iter()
            .find(|page| &page.key.workspace == workspace)
            .map_or(serde_json::Value::Null, |page| {
                serde_json::json!({
                    "provider": page.key.provider,
                    "requested_endpoint": page.key.endpoint,
                    "fetched_seconds_ago": page.fetched.elapsed().as_secs(),
                    "runs": page.runs,
                })
            })
    }

    pub fn fetched(&self) -> Option<Duration> {
        self.cached().map(|page| page.fetched.elapsed())
    }

    pub fn label(&self) -> Option<String> {
        let key = self.key.as_ref()?;
        Some(format!("{} · {}", key.provider, key.endpoint.label()))
    }
}

impl App {
    fn check_endpoints(&self) -> Vec<Endpoint> {
        let Some(view) = &self.repository else {
            return Vec::new();
        };
        let mut endpoints = Vec::new();
        for revision in [
            view.comparison
                .target
                .as_ref()
                .or(view.comparison.head.as_ref()),
            view.comparison.base.revision.as_ref(),
            view.git_base.revision.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            if let Some(endpoint) = git_endpoint(revision)
                && !endpoints.contains(&endpoint)
            {
                endpoints.push(endpoint);
            }
        }
        if let Some(checkpoint) = &view.checkpoint {
            endpoints.push(Endpoint::Snapshot { id: checkpoint.id });
        }
        if endpoints.is_empty() {
            endpoints.push(Endpoint::Unknown);
        }
        endpoints
    }

    pub(crate) fn check_coverage(&self, endpoint: &Endpoint) -> &'static str {
        let Some(view) = &self.repository else {
            return "Checkout unavailable";
        };
        match endpoint {
            Endpoint::Commit { sha } => {
                if let Some(target) = &view.comparison.target {
                    return if target.id == *sha {
                        "Checked historical target"
                    } else {
                        "Earlier or different commit"
                    };
                }
                if view
                    .comparison
                    .head
                    .as_ref()
                    .is_none_or(|head| head.id != *sha)
                {
                    "Earlier or different commit"
                } else if view.comparison.changes.iter().any(|change| {
                    let source = &change.provenance;
                    source.staged || source.unstaged || source.untracked || source.incomplete
                }) {
                    "Checked HEAD · working tree or index has edits"
                } else if self.watch_status() != Some(watch::Status::Clean) {
                    "Checked HEAD · working tree coverage unconfirmed"
                } else {
                    "Checked HEAD · no additional edits at last scan"
                }
            }
            Endpoint::Snapshot { .. } => "Checked saved files · current files may differ",
            Endpoint::Unknown => "Checked input unknown",
        }
    }

    pub(crate) fn checks_coverage_label(&self) -> &'static str {
        self.checks
            .key
            .as_ref()
            .map_or("No checked endpoint", |key| {
                self.check_coverage(&key.endpoint)
            })
    }

    pub(super) fn checks_available(&self, command: Command) -> Option<bool> {
        if matches!(self.modal, Some(Modal::Checks)) {
            return Some(match command {
                Command::Checks
                | Command::Close
                | Command::Prompt
                | Command::Help
                | Command::Refresh
                | Command::Compare
                | Command::ReviewUp
                | Command::ReviewDown
                | Command::ReviewHalfUp
                | Command::ReviewHalfDown
                | Command::CheckRow => true,
                Command::Choose => self
                    .checks
                    .runs()
                    .get(self.checks.selected)
                    .is_some_and(|run| run.url.is_some()),
                Command::LanguageDefinition => self
                    .checks
                    .runs()
                    .get(self.checks.selected)
                    .is_some_and(|run| {
                        run.location.is_some() && matches!(run.endpoint, Endpoint::Commit { .. })
                    }),
                _ => false,
            });
        }
        (command == Command::Checks).then_some(
            self.repository.is_some()
                && matches!(
                    self.modal,
                    None | Some(Modal::Prompt(_) | Modal::Worktrees(_))
                ),
        )
    }

    pub(super) fn checks_action(&mut self, action: &Invocation) -> Option<Update> {
        if action.command == Command::Checks {
            let Argument::Text(provider) = &action.argument else {
                if matches!(self.modal, Some(Modal::Checks)) {
                    self.modal = None;
                    return Some(Update::Redraw);
                }
                return self.open_checks("github");
            };
            return self.open_checks(provider);
        }
        if !matches!(self.modal, Some(Modal::Checks)) {
            return None;
        }
        match action.command {
            Command::Refresh => {
                self.checks.due = Some(Instant::now());
                Some(Update::Checks)
            }
            Command::Compare => {
                let endpoints = self.check_endpoints();
                let key = self.checks.key.as_mut()?;
                let index = endpoints
                    .iter()
                    .position(|endpoint| endpoint == &key.endpoint)
                    .unwrap_or_default();
                if endpoints.len() < 2 {
                    return Some(Update::Redraw);
                }
                key.endpoint = endpoints[(index + 1) % endpoints.len()].clone();
                self.checks.selected = 0;
                self.checks.due = Some(Instant::now());
                Some(Update::Checks)
            }
            Command::CheckRow => {
                let Argument::Number(row) = action.argument else {
                    return Some(Update::Unchanged);
                };
                if row > 0 && row <= self.checks.runs().len() {
                    self.checks.selected = row - 1;
                }
                Some(Update::Redraw)
            }
            Command::ReviewUp
            | Command::ReviewDown
            | Command::ReviewHalfUp
            | Command::ReviewHalfDown => {
                let amount = match action.command {
                    Command::ReviewUp => -1,
                    Command::ReviewDown => 1,
                    Command::ReviewHalfUp => -5,
                    Command::ReviewHalfDown => 5,
                    _ => unreachable!(),
                };
                self.checks.selected = self
                    .checks
                    .selected
                    .saturating_add_signed(amount)
                    .min(self.checks.runs().len().saturating_sub(1));
                Some(Update::Redraw)
            }
            Command::Choose => {
                let url = self.checks.runs().get(self.checks.selected)?.url.as_ref()?;
                valid_link(url).then(|| Update::OpenLink(url.clone()))
            }
            Command::LanguageDefinition => {
                let run = self.checks.runs().get(self.checks.selected)?;
                let Endpoint::Commit { sha } = &run.endpoint else {
                    return Some(Update::Redraw);
                };
                let location = run.location.as_ref()?;
                let path = location.path.to_native().ok()?;
                let revision = Revision {
                    backend: crate::vcs::git::GitBackend.id(),
                    id: sha.clone(),
                };
                let source = SourceRequest {
                    path,
                    line: location.line.saturating_sub(1) as usize,
                    byte: 0,
                    navigation: Navigation::New,
                    expected: None,
                    selection_end: None,
                };
                self.modal = None;
                Some(Update::Explore(Request::OpenChecked(source, revision)))
            }
            _ => None,
        }
    }

    fn open_checks(&mut self, provider: &str) -> Option<Update> {
        let workspace = self.repository.as_ref()?.comparison.workspace.clone();
        let endpoints = self.check_endpoints();
        let endpoint = if provider == "github" {
            endpoints
                .iter()
                .find(|endpoint| matches!(endpoint, Endpoint::Commit { .. }))
        } else {
            endpoints
                .iter()
                .find(|endpoint| matches!(endpoint, Endpoint::Snapshot { .. }))
                .or_else(|| endpoints.first())
        }
        .cloned()
        .unwrap_or(Endpoint::Unknown);
        self.checks.key = Some(Key {
            workspace,
            provider: provider.into(),
            endpoint,
        });
        self.checks.selected = 0;
        self.checks.due = Some(Instant::now());
        self.modal = Some(Modal::Checks);
        Some(Update::Checks)
    }

    pub(crate) fn checks_job(&mut self, force: bool) -> Option<Job> {
        if !matches!(self.modal, Some(Modal::Checks)) || (!force && self.checks.ticket.is_some()) {
            return None;
        }
        let key = self.checks.key.as_ref()?;
        if self.checks.due.is_none_or(|due| due > Instant::now()) {
            return None;
        }
        self.checks.due = None;
        self.checks.notice = Some("Reading checks…".into());
        Some(Job {
            workspace: key.workspace.clone(),
            endpoint: key.endpoint.clone(),
            provider: key.provider.clone(),
            settings: self.settings.clone(),
        })
    }

    pub(crate) fn checks_finished(&mut self, ticket: Ticket, outcome: io::Result<Vec<CheckRun>>) {
        if self.checks.ticket != Some(ticket) {
            return;
        }
        self.checks.ticket = None;
        let Some(key) = self.checks.key.as_ref() else {
            return;
        };
        match outcome {
            Ok(runs) => {
                self.checks.notice = None;
                let selected = self
                    .checks
                    .runs()
                    .get(self.checks.selected)
                    .map(|run| run.id.clone());
                self.checks.selected = selected
                    .and_then(|id| runs.iter().position(|run| run.id == id))
                    .unwrap_or_else(|| self.checks.selected.min(runs.len().saturating_sub(1)));
                self.checks.due = runs
                    .iter()
                    .any(|run| matches!(run.state, State::Queued | State::Running))
                    .then(|| Instant::now() + REFRESH_INTERVAL);
                self.checks.cache.retain(|page| &page.key != key);
                self.checks.cache.insert(
                    0,
                    Cached {
                        key: key.clone(),
                        runs,
                        fetched: Instant::now(),
                    },
                );
                self.checks.cache.truncate(CACHE_SIZE);
                self.live_status.dashboard_dirty = true;
            }
            Err(error) => {
                let cached = if self.checks.cached().is_some() {
                    " · showing cached results"
                } else {
                    ""
                };
                self.checks.notice = Some(format!("Checks unavailable{cached} · {error}"));
            }
        }
    }
}

fn git_endpoint(revision: &Revision) -> Option<Endpoint> {
    (revision.backend.0 == "git").then(|| Endpoint::Commit {
        sha: revision.id.clone(),
    })
}
