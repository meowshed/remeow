// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::BTreeMap,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use super::{App, Modal, Update, watch};
use crate::{
    config::{Command, invocation::Invocation},
    vcs::{counted, display_path},
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Source {
    Repository,
    Handoff,
    Worktree,
    Session,
    Checkpoint,
    Binding,
    Conversation,
    Explore,
    Language,
    Directive,
    Config,
    Launch,
    Checks,
    References,
    Round,
}

impl Source {
    fn label(self) -> &'static str {
        match self {
            Self::Repository => "Files",
            Self::Handoff => "Review",
            Self::Worktree => "Task",
            Self::Session => "Session",
            Self::Checkpoint => "Checkpoint",
            Self::Binding => "Agent",
            Self::Conversation => "Threads",
            Self::Explore => "File",
            Self::Language => "Language server",
            Self::Directive => "Comments",
            Self::Config => "Settings",
            Self::Launch => "Agent start",
            Self::Checks => "Checks",
            Self::References => "Links",
            Self::Round => "Finish review",
        }
    }

    fn inspect(self) -> Option<Command> {
        Some(match self {
            Self::Repository | Self::Explore => Command::ReviewInfo,
            Self::Handoff => Command::Handoffs,
            Self::Worktree | Self::Session => Command::Dashboard,
            Self::Checkpoint => Command::CompareAgainst,
            Self::Binding | Self::Launch => Command::AgentStatus,
            Self::Conversation | Self::Directive => Command::Threads,
            Self::Config => Command::ReloadConfig,
            Self::Checks => Command::Checks,
            Self::References => Command::References,
            Self::Round => Command::ReviewRound,
            Self::Language => return None,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct Notice {
    source: Source,
    text: String,
    observed_at: u64,
}

#[derive(Default)]
pub(crate) struct Log {
    recent: BTreeMap<Source, Notice>,
    seen: BTreeMap<Source, String>,
}

impl Log {
    fn observe(&mut self, current: Vec<(Source, String)>, now: u64) {
        let current: BTreeMap<_, _> = current.into_iter().collect();
        for (source, text) in &current {
            if self.seen.get(source) != Some(text) {
                self.recent.insert(
                    *source,
                    Notice {
                        source: *source,
                        text: truncate_notice(text),
                        observed_at: now,
                    },
                );
            }
        }
        self.seen = current;
    }

    pub(crate) fn saved(&self) -> Vec<Notice> {
        self.recent.values().cloned().collect()
    }

    pub(crate) fn restore(&mut self, notices: Vec<Notice>) {
        self.recent = notices
            .into_iter()
            .map(|notice| (notice.source, notice))
            .collect();
    }

    pub(crate) fn clear_workspace(&mut self) {
        self.recent.clear();
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Dialog {
    pub selected: usize,
    pub detail_offset: usize,
}

/// The rows for the titles. The details of the selected one stand below.
pub(crate) fn list_rows(height: u16, count: usize) -> usize {
    let available = usize::from(height.min(24).saturating_sub(3));
    (available / 2).max(1).min(count)
}

pub(crate) fn detail_capacity(height: u16, count: usize) -> usize {
    let available = usize::from(height.min(24).saturating_sub(3));
    available.saturating_sub(list_rows(height, count)).max(1)
}

pub(crate) struct Item {
    pub title: String,
    pub detail: String,
    pub command: Option<Command>,
    pub(crate) notice: Option<Source>,
}

impl Item {
    /// The details, broken between words.
    pub(crate) fn rows(&self, width: u16) -> Vec<ratatui::text::Line<'static>> {
        self.detail
            .lines()
            .flat_map(|line| crate::ui::popup::prose(&crate::vcs::display_text(line), width))
            .collect()
    }

    fn new(title: impl Into<String>, detail: impl Into<String>, command: Option<Command>) -> Self {
        Self {
            title: title.into(),
            detail: detail.into(),
            command,
            notice: None,
        }
    }
}

fn truncate_notice(text: &str) -> String {
    const MAX_BYTES: usize = 256;
    if text.len() <= MAX_BYTES {
        return text.to_owned();
    }
    let mut end = MAX_BYTES - "…".len();
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn age(observed: Option<u64>) -> String {
    observed.map_or_else(
        || "Time not known".into(),
        |observed| {
            let seconds = i64::try_from(now().saturating_sub(observed)).unwrap_or(i64::MAX);
            format!("Seen {}", crate::ui::window::seconds_ago(seconds))
        },
    )
}

impl App {
    pub(crate) fn notice_sources(&self) -> impl Iterator<Item = (Source, &str)> + '_ {
        [
            (Source::Repository, self.repository_notice.as_deref()),
            (Source::Handoff, self.handoff_notice.as_deref()),
            (Source::Worktree, self.worktree_task_notice.as_deref()),
            (Source::Session, self.sessions.notice.as_deref()),
            (Source::Round, self.round_notice.as_deref()),
            (Source::Checkpoint, self.checkpoint_notice.as_deref()),
            (Source::Binding, self.binding_notice.as_deref()),
            (Source::Conversation, self.chat.notice.as_deref()),
            (Source::Explore, self.explore.notice.as_deref()),
            (Source::Language, self.language.notice.as_deref()),
            (
                Source::Directive,
                self.directives.notice.as_deref().or(self.review.fallback),
            ),
            (Source::Config, self.config_notice.as_deref()),
            (Source::Launch, self.launch_notice.as_deref()),
            (Source::Checks, self.checks.notice.as_deref()),
            (Source::References, self.references.notice.as_deref()),
        ]
        .into_iter()
        .filter_map(|(source, text)| text.map(|text| (source, text)))
    }

    pub(crate) fn capture_activity(&mut self) {
        let current = self
            .notice_sources()
            .map(|(source, text)| (source, text.to_owned()))
            .collect();
        self.activity.observe(current, now());
    }

    pub(crate) fn review_progress_label(&self) -> String {
        let progress = self.review.progress();
        format!(
            "{} of {} · {} of {}",
            progress.reviewed_files,
            counted(progress.files, "file"),
            progress.reviewed_hunks,
            counted(progress.hunks, "change")
        )
    }

    pub(crate) fn unread_count(&self) -> usize {
        self.chat.status.unread
    }

    pub(crate) fn delivery_counts(&self) -> Option<(usize, usize, bool)> {
        let workspace = &self.repository.as_ref()?.comparison.workspace;
        let (inbox, _, stale) = self.live_status.inbox(workspace)?;
        let binding = self.current_agent().map(|binding| binding.id);
        (inbox.binding == binding).then_some((inbox.pending, inbox.failed, stale))
    }

    pub(crate) fn activity_items(&self) -> Vec<Item> {
        let mut items = Vec::new();
        if let Some(view) = &self.repository {
            let progress = self.review.progress();
            let open = self
                .directive_entries(None)
                .filter(|entry| entry.actionable())
                .count();
            let stale = self
                .directive_entries(None)
                .filter(|entry| entry.actionable() && (entry.rewritten || entry.attached.is_none()))
                .count();
            items.push(Item::new(
                "Comparison",
                self.comparison_details(false),
                Some(Command::ReviewInfo),
            ));
            items.push(Item::new(
                format!("Review {}", self.review_progress_label()),
                {
                    let left = progress
                        .files
                        .saturating_sub(progress.reviewed_files + progress.unavailable_files);
                    let changes = progress.hunks.saturating_sub(progress.reviewed_hunks);
                    let mut text = format!(
                        "Left: {}, {}.",
                        counted(left, "file"),
                        counted(changes, "change")
                    );
                    for (count, word, what) in [
                        (progress.unavailable_files, "file", "cannot be read"),
                        (progress.hidden_files, "file", "not shown by the filter"),
                        (open, "open comment", ""),
                        (stale, "comment", "on code that changed"),
                    ] {
                        if count > 0 {
                            text.push(' ');
                            text.push_str(counted(count, word).as_str());
                            if !what.is_empty() {
                                text.push(' ');
                                text.push_str(what);
                            }
                            text.push('.');
                        }
                    }
                    text
                },
                Some(Command::Directives),
            ));
            let observation = view.watch.as_ref().map(|watch| watch.monitor.observation());
            let label = match observation.as_ref().map(|value| value.status) {
                Some(watch::Status::Clean) => "Files are up to date".to_owned(),
                Some(watch::Status::Changed(count)) => match count {
                    1 => "1 file changed on disk".into(),
                    _ => format!("{count} files changed on disk"),
                },
                Some(watch::Status::Records) => {
                    "Git has another commit or other staged changes".into()
                }
                Some(watch::Status::Unknown) => "Files changed on disk".into(),
                _ => "Files are not watched. r reads them again.".into(),
            };
            let details = observation
                .as_ref()
                .and_then(|value| value.last_path.as_ref())
                .map_or_else(
                    || label.clone(),
                    |path| format!("{label}\nLast one {}", display_path(path)),
                );
            items.push(Item::new(
                label,
                format!(
                    "{details}\n{}\nRefresh reads the files again. What you accepted stays when it did not change.",
                    age(observation.and_then(|value| value.observed_at))
                ),
                Some(Command::Refresh),
            ));
            let workspace = &view.comparison.workspace;
            if let Some(binding) = self.current_agent() {
                let state = self
                    .live_status
                    .active_activity(workspace, binding.id, !self.settings.screen_reader)
                    .unwrap_or_else(|| "unknown".into());
                let activity_time = self
                    .live_status
                    .inbox(workspace)
                    .and_then(|(inbox, _, _)| inbox.activity.as_ref())
                    .and_then(|activity| u64::try_from(activity.observed_at).ok());
                items.push(Item::new(
                    format!("Agent · {state}"),
                    format!(
                        "{} · connection {}\nSession {}\n{}",
                        binding.observation.label,
                        binding.id,
                        binding.observation.instance,
                        age(activity_time)
                    ),
                    Some(Command::AgentStatus),
                ));
            } else {
                items.push(Item::new(
                    "Agent · not connected",
                    "Start an agent or use a running one.",
                    Some(Command::AgentConnect),
                ));
            }
            let (summary, mut detail) = self.delivery_counts().map_or_else(|| ("Sent reviews · not known".into(), "The state was not read yet.".into()), |(pending, failed, stale)| {
                let status = if stale { "maybe old · " } else { "" };
                (format!("Sent reviews · {status}{pending} waiting · {failed} failed"), format!("{}\nAn agent can still read a review when telling it about the review failed.", age(self.live_status.inbox(workspace).and_then(|(_, observed, _)| observed))))
            });
            if let Some((inbox, _, _)) = self.live_status.inbox(workspace) {
                use std::fmt::Write as _;
                if inbox.binding == self.current_agent().map(|binding| binding.id) {
                    for evidence in &inbox.notifications {
                        writeln!(
                            detail,
                            "\n{} · {} · {}\n{}",
                            evidence.delivery,
                            if evidence.state == "sending" {
                                "not known if the agent was told"
                            } else {
                                "the agent was not told"
                            },
                            age(u64::try_from(evidence.observed_at).ok()),
                            evidence.detail.as_deref().unwrap_or("There is no result.")
                        )
                        .unwrap();
                    }
                }
            }
            items.push(Item::new(summary, detail, Some(Command::Handoffs)));
            items.push(Item::new(
                format!("Threads · {} new", self.unread_count()),
                "Comments, replies and messages that wait.",
                Some(Command::Threads),
            ));
            items.push(Item::new(
                "Services",
                format!(
                    "Files: {}\nLanguage servers: {}",
                    view.watch
                        .as_ref()
                        .map_or("manual refresh", |watch| watch.monitor.service_label()),
                    self.language_service_label()
                ),
                None,
            ));
        }
        for notice in self.activity.recent.values() {
            items.push(Item {
                title: format!(
                    "{} · {}",
                    notice.source.label(),
                    notice.text.lines().next().unwrap_or_default()
                ),
                detail: format!("{}\n{}", notice.text, age(Some(notice.observed_at))),
                command: notice.source.inspect(),
                notice: Some(notice.source),
            });
        }
        items
    }

    pub(super) fn activity_available(&self, command: Command) -> Option<bool> {
        if matches!(self.modal, Some(Modal::Activity(_))) {
            return Some(matches!(
                command,
                Command::Close
                    | Command::Help
                    | Command::Choose
                    | Command::ActivityAcknowledge
                    | Command::ActivitySelect
                    | Command::ReviewUp
                    | Command::ReviewDown
                    | Command::ReviewHalfUp
                    | Command::ReviewHalfDown
            ));
        }
        (command == Command::Activity)
            .then_some(self.modal.is_none() || matches!(self.modal, Some(Modal::Prompt(_))))
    }

    pub(super) fn activity_action(&mut self, action: &Invocation) -> Option<Update> {
        if action.command == Command::Activity {
            self.capture_activity();
            self.modal = Some(Modal::Activity(Dialog::default()));
            return Some(Update::Redraw);
        }
        let Some(Modal::Activity(dialog)) = &self.modal else {
            return None;
        };
        let items = self.activity_items();
        let selected = dialog.selected.min(items.len().saturating_sub(1));
        let item = items.get(selected);
        match action.command {
            Command::Choose => {
                if let Some(command) = item.and_then(|item| item.command) {
                    let previous = self.modal.take();
                    if self.command_available(command) {
                        return Some(self.invoke(Invocation::plain(command)));
                    }
                    self.modal = previous;
                }
            }
            Command::ActivitySelect => {
                let crate::config::invocation::Argument::Number(row) = action.argument else {
                    return None;
                };
                let Some(Modal::Activity(dialog)) = &mut self.modal else {
                    return None;
                };
                dialog.selected = row.saturating_sub(1).min(items.len().saturating_sub(1));
                dialog.detail_offset = 0;
            }
            Command::ActivityAcknowledge => {
                if let Some(source) = item.and_then(|item| item.notice) {
                    self.activity.recent.remove(&source);
                }
            }
            Command::ReviewUp | Command::ReviewDown => {
                let Some(Modal::Activity(dialog)) = &mut self.modal else {
                    return None;
                };
                dialog.selected = if action.command == Command::ReviewDown {
                    selected
                        .saturating_add(1)
                        .min(items.len().saturating_sub(1))
                } else {
                    selected.saturating_sub(1)
                };
                dialog.detail_offset = 0;
            }
            Command::ReviewHalfUp | Command::ReviewHalfDown => {
                let Some(Modal::Activity(dialog)) = &mut self.modal else {
                    return None;
                };
                let max = item.map_or(0, |item| {
                    item.rows(crate::ui::popup::content_width(
                        self.width,
                        crate::ui::popup::MEDIUM,
                    ))
                    .len()
                    .saturating_sub(detail_capacity(self.height, items.len()))
                });
                dialog.detail_offset = if action.command == Command::ReviewHalfDown {
                    dialog.detail_offset.saturating_add(3).min(max)
                } else {
                    dialog.detail_offset.saturating_sub(3)
                };
            }
            _ => return None,
        }
        Some(Update::Redraw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_survive_unrelated_actions_and_acknowledgement_is_stable() {
        let mut log = Log::default();
        log.observe(
            vec![
                (Source::Language, "The language server failed".into()),
                (Source::Config, "Config rejected".into()),
            ],
            1,
        );
        log.observe(vec![(Source::Handoff, "Queued".into())], 2);
        assert_eq!(log.recent.len(), 3);
        log.recent.remove(&Source::Handoff);
        log.observe(vec![(Source::Handoff, "Queued".into())], 3);
        assert!(!log.recent.contains_key(&Source::Handoff));
        let saved = serde_json::to_string(&log.saved()).unwrap();
        let mut restored = Log::default();
        restored.restore(serde_json::from_str(&saved).unwrap());
        assert_eq!(restored.saved(), log.saved());
    }
}
