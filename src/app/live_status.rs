// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{App, needs, watch};
use crate::{
    config::Command,
    domain::Ticket,
    store::{DEFAULT_SESSION, Store, WorkspaceInbox, encode_path},
    vcs::{Workspace, display_path},
};

const POLL_INTERVAL: Duration = Duration::from_secs(2);
/// The other worktrees are read less often.
const WORKTREES_INTERVAL: Duration = Duration::from_secs(6);

#[derive(Default)]
pub(crate) struct LiveStatus {
    pub ticket: Option<Ticket>,
    next_poll: Option<Instant>,
    entries: Vec<Entry>,
    pub dashboard_dirty: bool,
    /// Every worktree of this repository, attached or not.
    pub worktrees: Vec<needs::Worktree>,
    worktrees_due: Option<Instant>,
}

struct Entry {
    workspace: Workspace,
    monitor: Option<Arc<watch::Monitor>>,
    inbox: Option<WorkspaceInbox>,
    inbox_at: Option<u64>,
    inbox_stale: bool,
    files: Option<watch::Observation>,
}

pub(crate) struct Job {
    targets: Vec<(Workspace, Option<Arc<watch::Monitor>>)>,
    worktrees: Option<(Vec<PathBuf>, Workspace, Vec<needs::Worktree>)>,
}

pub(crate) struct ResultView(Vec<Reading>, Option<Vec<needs::Worktree>>);

struct Reading {
    workspace: Workspace,
    monitor: Option<Arc<watch::Monitor>>,
    inbox: Option<WorkspaceInbox>,
    observed_at: u64,
    files: Option<watch::Observation>,
}

impl Job {
    pub(crate) fn run(self, cancel: &CancellationToken) -> std::io::Result<ResultView> {
        let mut results = Vec::new();
        for (workspace, monitor) in self.targets {
            if cancel.is_cancelled() {
                return Err(std::io::ErrorKind::Interrupted.into());
            }
            if workspace
                .backend()
                .discover(&workspace.root)
                .ok()
                .flatten()
                .as_ref()
                != Some(&workspace)
            {
                results.push(Reading {
                    workspace,
                    monitor: None,
                    inbox: None,
                    observed_at: unix_now(),
                    files: None,
                });
                continue;
            }
            let monitor = monitor
                .filter(|monitor| !monitor.restart_required())
                .unwrap_or_else(|| Arc::new(watch::Monitor::start(&workspace)));
            let inbox = Store::existing(&workspace)
                .and_then(|store| {
                    store.map_or_else(
                        || Ok(WorkspaceInbox::default()),
                        |store| store.workspace_inbox(DEFAULT_SESSION),
                    )
                })
                .ok();
            results.push(Reading {
                workspace,
                files: Some(monitor.observation()),
                monitor: Some(monitor),
                inbox,
                observed_at: unix_now(),
            });
        }
        let worktrees = self
            .worktrees
            .map(|(roots, active, known)| needs::read(roots, &active, &known));
        Ok(ResultView(results, worktrees))
    }
}

impl Entry {
    fn badge(&self) -> Option<String> {
        let mut badges = Vec::new();
        if let Some(inbox) = &self.inbox {
            if inbox.unread > 0 {
                badges.push(format!("{} new", inbox.unread));
            }
            if let Some(binding) = inbox.binding {
                badges.push(
                    match inbox
                        .activity
                        .as_ref()
                        .filter(|_| inbox.binding == Some(binding))
                    {
                        Some(activity) if activity.stale || self.inbox_stale => {
                            format!("stale {}", activity.state.name())
                        }
                        Some(activity) => activity.state.name().into(),
                        None => "unknown".into(),
                    },
                );
            }
            if inbox.failed > 0 {
                badges.push(format!("{} failed", inbox.failed));
            }
            if inbox.pending > 0 {
                badges.push(format!("{} pending", inbox.pending));
            }
        }
        if self.inbox_stale {
            badges.push("inbox stale".into());
        }
        if let Some(files) = &self.files {
            match files.status {
                watch::Status::Changed(count) => {
                    badges.push(format!("+{}", crate::vcs::counted(count, "file")))
                }
                watch::Status::Unknown => badges.push("files changed".into()),
                watch::Status::Manual => badges.push("Files not watched".into()),
                watch::Status::Clean | watch::Status::Records => {}
            }
        }
        (!badges.is_empty()).then(|| badges.join(" · "))
    }

    fn json(&self) -> Value {
        let files = self.files.as_ref().map(|files| {
            let (state, count) = match files.status {
                watch::Status::Clean | watch::Status::Records => ("clean", Some(0)),
                watch::Status::Changed(count) => ("changed", Some(count)),
                watch::Status::Unknown => ("changed", None),
                watch::Status::Manual => ("unknown", None),
            };
            json!({
                "source": "filesystem", "state": state, "count": count,
                "observed_at": files.observed_at,
                "last_path": files.last_path.as_deref().map(display_path),
            })
        });
        json!({
            "path": display_path(&self.workspace.root),
            "id": encode_path(self.workspace.id.identity.as_os_str()),
            "files": files,
            "inbox": self.inbox.as_ref().map(|inbox| json!({
                "source": "local_store",
                "observed_at": self.inbox_at,
                "stale": self.inbox_stale,
                "unread": inbox.unread, "pending": inbox.pending, "failed": inbox.failed,
                "binding": inbox.binding,
                "agent": inbox.activity.as_ref().map(|activity| json!({
                    "source": "agent_hook", "state": activity.state,
                    "observed_at": activity.observed_at, "expires_at": activity.expires_at,
                    "stale": activity.stale || self.inbox_stale, "detail": activity.detail,
                })),
            })),
        })
    }
}

impl App {
    pub(crate) fn live_status_job(&mut self, now: Instant) -> Option<Job> {
        let view = self.repository.as_ref()?;
        if self.live_status.ticket.is_some()
            || self.live_status.next_poll.is_some_and(|next| next > now)
        {
            return None;
        }
        self.live_status.next_poll = Some(now + POLL_INTERVAL);
        let active = &view.comparison.workspace;
        let mut targets = vec![(
            active.clone(),
            view.watch.as_ref().map(|watch| Arc::clone(&watch.monitor)),
        )];
        targets.extend(
            self.sessions
                .attached_workspaces()
                .into_iter()
                .filter(|workspace| workspace != active)
                .map(|workspace| {
                    let monitor = self
                        .live_status
                        .entry(&workspace)
                        .and_then(|entry| entry.monitor.clone());
                    (workspace, monitor)
                }),
        );
        let seen = |root: &PathBuf| {
            self.live_status
                .worktrees
                .iter()
                .any(|entry| &entry.workspace.root == root)
        };
        let due =
            self.live_status.worktrees_due.is_none_or(|due| due <= now) || !seen(&active.root);
        let worktrees = due.then(|| {
            let mut roots: Vec<_> = view
                .worktrees
                .iter()
                .filter(|entry| entry.available)
                .map(|entry| entry.root.clone())
                .collect();
            if !roots.contains(&active.root) {
                roots.insert(0, active.root.clone());
            }
            (roots, active.clone(), self.live_status.worktrees.clone())
        });
        if due {
            self.live_status.worktrees_due = Some(now + WORKTREES_INTERVAL);
        }
        Some(Job { targets, worktrees })
    }

    pub(crate) fn live_status_finished(
        &mut self,
        ticket: Ticket,
        outcome: std::io::Result<ResultView>,
    ) -> bool {
        if self.live_status.ticket != Some(ticket) {
            return false;
        }
        self.live_status.ticket = None;
        let Ok(ResultView(readings, worktrees)) = outcome else {
            return false;
        };
        let attached = self.sessions.attached_workspaces();
        let Some(active) = self
            .repository
            .as_ref()
            .map(|view| &view.comparison.workspace)
        else {
            return false;
        };
        let mut old = std::mem::take(&mut self.live_status.entries)
            .into_iter()
            .map(|entry| (identity(&entry.workspace), entry))
            .collect::<HashMap<_, _>>();
        let before = self.live_status.worktrees.clone();
        if let Some(worktrees) = worktrees {
            self.live_status.worktrees = worktrees;
        }
        // The attached ones were read just now.
        for reading in &readings {
            if let Some(inbox) = &reading.inbox
                && let Some(entry) = self
                    .live_status
                    .worktrees
                    .iter_mut()
                    .find(|entry| entry.workspace == reading.workspace)
            {
                entry.overview.inbox = inbox.clone();
            }
        }
        let mut changed = before != self.live_status.worktrees;
        for reading in readings {
            if &reading.workspace != active && !attached.contains(&reading.workspace) {
                continue;
            }
            let previous = old
                .remove(&identity(&reading.workspace))
                .filter(|entry| entry.workspace == reading.workspace);
            let inbox_stale = reading.inbox.is_none();
            let inbox_changed = previous.as_ref().is_none_or(|entry| {
                entry.inbox_stale != inbox_stale
                    || (reading.inbox.is_some() && entry.inbox != reading.inbox)
            });
            let inbox_at = if inbox_changed && !inbox_stale {
                Some(reading.observed_at)
            } else {
                previous.as_ref().and_then(|entry| entry.inbox_at)
            };
            changed |= inbox_changed
                || previous
                    .as_ref()
                    .is_none_or(|entry| entry.files != reading.files);
            self.live_status.entries.push(Entry {
                workspace: reading.workspace,
                monitor: reading.monitor,
                inbox: reading
                    .inbox
                    .or_else(|| previous.and_then(|entry| entry.inbox)),
                inbox_at,
                inbox_stale,
                files: reading.files,
            });
        }
        changed |= !old.is_empty();
        self.live_status.dashboard_dirty |= changed;
        changed
            || self.live_status.entry(active).is_some_and(|entry| {
                entry
                    .inbox
                    .as_ref()
                    .and_then(|inbox| inbox.activity.as_ref())
                    .is_some_and(|activity| !activity.stale && activity.detail.is_some())
            })
    }
}

impl LiveStatus {
    /// Read every worktree at the next chance.
    pub(super) fn look_at_worktrees(&mut self) {
        self.next_poll = None;
        self.worktrees_due = None;
    }

    fn entry(&self, workspace: &Workspace) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|entry| &entry.workspace == workspace)
    }

    pub(crate) fn inbox(
        &self,
        workspace: &Workspace,
    ) -> Option<(&WorkspaceInbox, Option<u64>, bool)> {
        let entry = self.entry(workspace)?;
        Some((entry.inbox.as_ref()?, entry.inbox_at, entry.inbox_stale))
    }

    pub fn badge(&self, workspace: &Workspace) -> Option<String> {
        self.entry(workspace)?.badge()
    }

    pub fn attention(
        &self,
        active: &Workspace,
        attached: &[Workspace],
    ) -> Vec<(Workspace, String, Command)> {
        self.entries
            .iter()
            .filter_map(|entry| {
                if entry.inbox_stale
                    || (&entry.workspace != active && !attached.contains(&entry.workspace))
                {
                    return None;
                }
                let inbox = entry.inbox.as_ref()?;
                let needs_attention = inbox.activity.as_ref().is_some_and(|activity| {
                    !activity.stale && activity.state == crate::store::Activity::NeedsAttention
                });
                let command = if needs_attention {
                    Command::AgentStatus
                } else if inbox.unread > 0 {
                    Command::Threads
                } else {
                    return None;
                };
                let name = entry.workspace.root.file_name().map_or_else(
                    || display_path(&entry.workspace.root),
                    |name| display_path(std::path::Path::new(name)),
                );
                Some((
                    entry.workspace.clone(),
                    format!("{name} · {}", entry.badge()?),
                    command,
                ))
            })
            .collect()
    }

    pub fn totals(&self, workspaces: impl Iterator<Item = Workspace>) -> Option<String> {
        let mut unread = 0;
        let mut attention = 0;
        for workspace in workspaces {
            let Some(entry) = self.entry(&workspace).filter(|entry| !entry.inbox_stale) else {
                continue;
            };
            let Some(inbox) = &entry.inbox else {
                continue;
            };
            unread += inbox.unread;
            if inbox.activity.as_ref().is_some_and(|activity| {
                !activity.stale && activity.state == crate::store::Activity::NeedsAttention
            }) {
                attention += 1;
            }
        }
        let mut badges = Vec::new();
        if unread > 0 {
            badges.push(format!("{unread} new"));
        }
        if attention > 0 {
            badges.push(format!("{attention} need attention"));
        }
        (!badges.is_empty()).then(|| badges.join(" · "))
    }

    /// The seconds change all the time, so a screen reader does without them.
    pub fn active_activity(
        &self,
        workspace: &Workspace,
        binding: i64,
        seconds: bool,
    ) -> Option<String> {
        let entry = self.entry(workspace)?;
        let inbox = entry.inbox.as_ref()?;
        let activity = inbox
            .activity
            .as_ref()
            .filter(|_| inbox.binding == Some(binding))?;
        let label = activity.state.name();
        if activity.stale || entry.inbox_stale {
            return Some(format!("stale {label}"));
        }
        let elapsed =
            unix_now().saturating_sub(activity.observed_at.try_into().unwrap_or_default());
        Some(activity.detail.as_deref().map_or_else(
            || label.into(),
            |detail| {
                let detail = crate::vcs::display_text(detail);
                if seconds {
                    format!("{label} {elapsed}s · {detail}")
                } else {
                    format!("{label} · {detail}")
                }
            },
        ))
    }

    pub fn json(
        &self,
        active: &Workspace,
        attached: &[Workspace],
        checks: &super::checks::Checks,
    ) -> Value {
        Value::Array(
            self.entries
                .iter()
                .filter(|entry| &entry.workspace == active || attached.contains(&entry.workspace))
                .map(|entry| {
                    let mut record = entry.json();
                    record["checks"] = checks.workspace_evidence(&entry.workspace);
                    record
                })
                .collect(),
        )
    }
}

fn identity(workspace: &Workspace) -> (String, PathBuf) {
    (
        workspace.id.backend.0.clone(),
        workspace.id.identity.clone(),
    )
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
