// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! The top line, and the message line and action bar below the panes.

use super::{App, Mode, Pane, Update, activity::Source, explore::MajorMode, watch};
use crate::{
    config::{
        self, Command,
        invocation::{Argument, Invocation},
    },
    store::DirectiveStatus,
    vcs::{display_path, display_text},
};

/// One message with at most one button, which `!` presses.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Message {
    pub text: String,
    pub button: Option<(&'static str, Invocation)>,
}

impl Message {
    fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            button: None,
        }
    }

    fn button(mut self, label: &'static str, command: Command) -> Self {
        self.button = Some((label, Invocation::plain(command)));
        self
    }
}

/// An event that stays until it is dealt with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Attention {
    Delivery(usize),
    Config,
    Workspace,
    Messages(usize),
    Files,
}

/// An action button. An unavailable one stays visible so that it can be learned.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Button {
    pub text: String,
    pub action: Invocation,
    pub available: bool,
}

pub(super) fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

impl App {
    /// What the message line shows now. The result of the last action
    /// leaves with the next action. An event that needs attention stays until
    /// it is dealt with, and comes first when it is newer than the result.
    pub(crate) fn message(&self) -> Option<Message> {
        if let Some(prefix) = self.chord_label() {
            return Some(Message::new(format!("{prefix} … · Esc cancel")));
        }
        if let Some(text) = self
            .caret_hint()
            .or_else(|| self.key_notice.clone())
            .or_else(|| self.selection_label())
        {
            return Some(Message::new(text));
        }
        // Until the workspace is read again, commands still act on the old one.
        if let Some(text) = self
            .repository_notice
            .as_ref()
            .filter(|text| text.ends_with('…'))
        {
            return Some(Message::new(display_text(text)));
        }
        // News that arrived after the last action is shown before its result.
        let attention = self.attention();
        let files = matches!(attention, Some((Attention::Files, _)));
        let known = files || attention.as_ref().map(|(kind, _)| *kind) == self.attention_seen;
        if !known && let Some((_, message)) = attention {
            return Some(message);
        }
        let lasting = |source: &Source| match source {
            Source::Repository => true,
            Source::Config => self.config_waits(),
            _ => false,
        };
        let result = self
            .notice_sources()
            .find(|(source, _)| !lasting(source))
            .map(|(source, text)| {
                let message = Message::new(display_text(text));
                if source == Source::Handoff && self.current_agent().is_none() {
                    message.button("Connect", Command::AgentConnect)
                } else if source == Source::Handoff
                    && text.starts_with(super::handoff::NOT_DELIVERED)
                {
                    message.button("Check", Command::Handoffs)
                } else if source == Source::Directive
                    && text == super::directives::BLOCKED
                    && let Some(id) = &self.directives.blocking
                {
                    let action = Invocation {
                        command: Command::DirectiveThread,
                        argument: Argument::Text(id.clone()),
                    };
                    Message {
                        button: Some(("Open", action)),
                        ..message
                    }
                } else if source == Source::Directive
                    && let Some(action) = &self.continue_draft
                {
                    Message {
                        button: Some(("Continue", action.clone())),
                        ..message
                    }
                } else if self.undo.offered() {
                    message.button("Undo", Command::Undo)
                } else {
                    message
                }
            });
        if let Some(mut message) = result {
            // An agent at work changes files all the time, so this joins the
            // result instead of replacing it.
            if let Some((Attention::Files, files)) = self.attention() {
                message.text = format!("{} · {}", message.text, files.text);
                message.button = message.button.or(files.button);
            }
            return Some(message);
        }
        if let Some((_, message)) = self.attention() {
            return Some(message);
        }
        if let Some(text) = &self.repository_notice {
            return Some(Message::new(display_text(text)));
        }
        self.focused_diagnostic()
            .and_then(|item| item.text.lines().next())
            .map(|text| Message::new(display_text(text)))
            .or_else(|| self.protection_summary().map(Message::new))
    }

    /// The configuration needs a decision or a correction.
    fn config_waits(&self) -> bool {
        self.config_notice
            .as_deref()
            .is_some_and(|text| [config::UNTRUSTED_NOTICE, config::KEPT_NOTICE].contains(&text))
    }

    /// The most important event that waits for the user.
    /// Whether a review is among the failed deliveries, not only messages.
    fn review_failed(&self) -> bool {
        let Some(view) = &self.repository else {
            return false;
        };
        self.live_status
            .inbox(&view.comparison.workspace)
            .is_some_and(|(inbox, _, _)| {
                inbox
                    .notifications
                    .iter()
                    .any(|entry| entry.state == "failed" && !entry.delivery.starts_with("chat-"))
            })
    }

    fn attention(&self) -> Option<(Attention, Message)> {
        if let Some((_, failed, stale)) = self.delivery_counts().filter(|counts| counts.1 > 0) {
            let what = plural(failed, "delivery", "deliveries");
            let text = if stale {
                format!("Unknown: {what} had failed at the last check.")
            } else if failed == 1 && self.review_failed() {
                "Review not delivered.".into()
            } else {
                format!("Failed: {what} to the agent.")
            };
            return Some((
                Attention::Delivery(failed),
                Message::new(text).button(
                    "Check",
                    if self.review_failed() {
                        Command::Handoffs
                    } else {
                        Command::Threads
                    },
                ),
            ));
        }
        if let Some(text) = self.config_notice.as_ref().filter(|_| self.config_waits()) {
            return Some((
                Attention::Config,
                Message::new(display_text(text)).button("Reload", Command::ReloadConfig),
            ));
        }
        if self.repository_failed
            && let Some(text) = &self.repository_notice
        {
            return Some((
                Attention::Workspace,
                Message::new(display_text(text)).button("Retry", Command::Refresh),
            ));
        }
        let unread = self.chat.status.unread;
        if unread > 0 {
            let text = plural(unread, "new message", "new messages");
            return Some((
                Attention::Messages(unread),
                Message::new(format!("{text}.")).button("Open", Command::Threads),
            ));
        }
        let text = match self.watch_status()? {
            watch::Status::Changed(count) => {
                format!("{} changed on disk.", plural(count, "file", "files"))
            }
            watch::Status::Records => "Git has another commit or other staged changes.".into(),
            watch::Status::Unknown => "Files changed on disk.".into(),
            watch::Status::Manual => "Changes on disk are not watched.".into(),
            watch::Status::Clean => return None,
        };
        Some((
            Attention::Files,
            Message::new(text).button("Refresh", Command::Refresh),
        ))
    }

    /// Drop the result of the previous action. Earlier results stay in the
    /// activity list. Work in progress keeps its message.
    pub(super) fn clear_results(&mut self) {
        self.capture_activity();
        self.see_attention();
        self.undo.withdraw();
        self.continue_draft = None;
        for notice in [
            &mut self.handoff_notice,
            &mut self.worktree_task_notice,
            &mut self.sessions.notice,
            &mut self.checkpoint_notice,
            &mut self.binding_notice,
            &mut self.chat.notice,
            &mut self.explore.notice,
            &mut self.language.notice,
            &mut self.directives.notice,
            &mut self.launch_notice,
            &mut self.checks.notice,
            &mut self.references.notice,
        ] {
            if notice.as_ref().is_some_and(|text| !text.ends_with('…')) {
                *notice = None;
            }
        }
        if !self.config_waits()
            && self
                .config_notice
                .as_ref()
                .is_some_and(|text| !text.ends_with('…'))
        {
            self.config_notice = None;
        }
        self.review.fallback = None;
    }

    /// An answer to input is newer than every event that was already there.
    pub(super) fn see_attention(&mut self) {
        self.attention_seen = self.attention().map(|(kind, _)| kind);
    }

    /// Compare the result with the previous frame. A new one, also from
    /// background work, is newer than every event that was already there.
    pub(crate) fn note_result(&mut self) {
        let result = self
            .notice_sources()
            .find(|(source, _)| *source != Source::Repository)
            .map(|(_, text)| text.to_owned());
        if result != self.result_seen {
            if result.is_some() {
                self.see_attention();
            }
            self.result_seen = result;
        }
    }

    pub(super) fn press_message(&mut self) -> Update {
        if let Some((_, action)) = self.message().and_then(|message| message.button) {
            return self.invoke(action);
        }
        self.key_notice = Some("This message has no button.".into());
        Update::Redraw
    }

    /// The project and, when it says more, the branch or folder of this worktree.
    pub(crate) fn place(&self) -> (String, Option<String>) {
        let name = |path: &std::path::Path| {
            path.file_name().map_or_else(
                || display_path(path),
                |name| display_path(std::path::Path::new(name)),
            )
        };
        let Some(view) = &self.repository else {
            return (name(&self.workspace), None);
        };
        // The main worktree is listed first and names the project.
        let project = view
            .worktrees
            .first()
            .map_or_else(|| name(&self.workspace), |entry| name(&entry.root));
        let current = view
            .worktrees
            .iter()
            .find(|entry| entry.root == view.comparison.workspace.root);
        let worktree = current
            .and_then(|entry| entry.branch.as_deref())
            .map(|branch| display_text(branch.strip_prefix("refs/heads/").unwrap_or(branch)))
            .or_else(|| Some(name(&view.comparison.workspace.root)))
            .filter(|worktree| *worktree != project);
        (project, worktree)
    }

    pub(crate) fn view_name(&self) -> String {
        if self.explore.mode == MajorMode::Explore {
            return "Whole files".into();
        }
        let mut name = String::from("Review");
        if self.review.paired() {
            name.push_str(", side by side");
        } else if self.paired_requested {
            name.push_str(", one column");
        }
        if self.review.single_file() {
            name.push_str(", one file");
        }
        name
    }

    pub(crate) fn file_progress(&self) -> Option<String> {
        self.repository.as_ref()?;
        let progress = self.review.progress();
        (progress.files > 0).then(|| {
            format!(
                "{} of {}",
                progress.reviewed_files,
                crate::vcs::counted(progress.files, "file")
            )
        })
    }

    /// Comments that the next review would send.
    pub(crate) fn unsent_comments(&self) -> usize {
        self.directive_entries(None)
            .filter(|entry| entry.saved.status == DirectiveStatus::Open)
            .count()
    }

    fn bar_button(&self, command: Command, label: &str) -> Button {
        let key = if command == Command::Menu {
            self.settings.keymap.leader.clone()
        } else {
            self.key_hint(command)
        };
        let action = Invocation::plain(command);
        Button {
            text: format!("[{key} {label}]"),
            available: self.action_available(&action),
            action,
        }
    }

    /// Actions for the focused pane, most useful first.
    pub(crate) fn focus_buttons(&self) -> Vec<Button> {
        let mut buttons = Vec::new();
        if self.layout().compact {
            buttons.push((Command::Cancel, "Back"));
        }
        if self.settings.keymap.context_hints {
            let source = self.explore.mode == MajorMode::Explore;
            buttons.extend_from_slice(match self.focus {
                Pane::Main | Pane::Context if self.mode == Mode::Visual => &[
                    (Command::Directive, "Comment"),
                    (Command::VisualYank, "Copy"),
                    (Command::Cancel, "Clear"),
                ],
                Pane::Main if source && self.changes_in_document().is_some() => &[
                    (Command::Directive, "Comment"),
                    (Command::ReviewAcceptHunk, "Accept"),
                    (Command::SwitchMode, "Back to review"),
                    (Command::FindFiles, "Files"),
                ],
                Pane::Main if source && self.explore.document.is_some() => &[
                    (Command::Directive, "Comment"),
                    (Command::SwitchMode, "Back to review"),
                    (Command::FindFiles, "Files"),
                ],
                Pane::Main if !source && !self.review.is_empty() => &[
                    (Command::Directive, "Comment"),
                    (Command::ReviewAcceptHunk, "Accept"),
                    (Command::AskRevert, "Ask to revert"),
                    (Command::FindFiles, "Files"),
                ],
                Pane::Main if !source && self.review.all_accepted() => &[
                    (Command::ReviewRound, "Finish review"),
                    (Command::ShowAccepted, "Show accepted"),
                    (Command::FindFiles, "Files"),
                ],
                Pane::Main => &[(Command::FindFiles, "Files")],
                Pane::Context => &[
                    (Command::Directive, "Comment"),
                    (Command::LanguageDefinition, "Definition"),
                ],
                Pane::Sidebar | Pane::Drawer => &[(Command::Choose, "Open")],
            });
            if self.focus == Pane::Main && self.mode != Mode::Visual && self.language_ready() {
                let last = buttons.len().saturating_sub(1);
                buttons.insert(last, (Command::LanguageDefinition, "Definition"));
            }
            if self.focus == Pane::Sidebar {
                let list = &self.auxiliary.files;
                let files = if list.all {
                    "Changed files"
                } else {
                    "All files"
                };
                let shape = if list.flat { "Tree" } else { "List" };
                let worktrees = if list.worktrees {
                    "This worktree"
                } else {
                    "All worktrees"
                };
                buttons.extend([
                    (Command::AllFiles, files),
                    (Command::FileTree, shape),
                    (Command::AllWorktrees, worktrees),
                ]);
            }
        }
        buttons
            .into_iter()
            .map(|(command, label)| self.bar_button(command, label))
            .collect()
    }

    /// Send, Menu and Help, which every pane has.
    pub(crate) fn global_buttons(&self) -> [Button; 3] {
        let send = match self.unsent_comments() {
            0 => "Send".into(),
            count => format!("Send {count}"),
        };
        [
            self.bar_button(Command::Send, &send),
            self.bar_button(Command::Menu, "Menu"),
            self.bar_button(Command::Help, "Help"),
        ]
    }
}
