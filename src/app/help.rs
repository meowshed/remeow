// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{App, Modal, Prompt, Update, search::fuzzy_score};
use crate::config::{
    Command,
    invocation::{Argument, ArgumentKind, Invocation},
};

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Entry {
    pub action: Invocation,
    pub label: String,
    pub keys: Vec<String>,
    pub reason: Option<&'static str>,
    pub needs_argument: bool,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Dialog {
    pub(crate) previous: Option<Box<Modal>>,
    pub(crate) query: Prompt,
    pub(crate) editing: bool,
    pub(crate) entries: Vec<Entry>,
    pub(crate) results: Vec<usize>,
    pub(crate) selected: usize,
    pub(crate) error: Option<String>,
}

impl Dialog {
    fn filter(&mut self) {
        let query = self.query.text.trim().to_lowercase();
        let mut results = Vec::new();
        for (index, row) in self.entries.iter().enumerate() {
            let haystack = format!(
                "{} {} {} {} {}",
                row.label,
                row.action.command.name(),
                row.action.command.usage(),
                row.keys.join(" "),
                synonyms(row.action.command)
            )
            .to_lowercase();
            // Every word must match. Exact subsequences and the original
            // contextual order break ties, so a live query stays predictable.
            let mut score = (0, 0, 0);
            let mut matched = true;
            for term in query.split_whitespace() {
                if let Some((fuzzy, gap, start)) = fuzzy_score(&haystack, term) {
                    score.0 += usize::from(fuzzy);
                    score.1 += gap;
                    score.2 += start;
                } else {
                    matched = false;
                    break;
                }
            }
            if matched && (row.reason.is_none() || !query.is_empty()) {
                results.push((score, index));
            }
        }
        results.sort_unstable();
        self.results = results.into_iter().map(|(_, index)| index).collect();
        self.selected = 0;
        self.error = None;
    }
}

/// Words that people use for an action and that its name does not contain.
fn synonyms(command: Command) -> &'static str {
    match command {
        Command::Directive => "comment note question directive",
        Command::Send => "submit review handoff",
        Command::Handoffs => "sent reviews handoff queue",
        Command::AskRevert => "reject revert discard decline undo change",
        Command::Reject => "revert reverse patch export",
        Command::ReviewAcceptHunk | Command::ReviewAcceptFile => "approve reviewed change hunk",
        Command::ReviewNextHunk | Command::ReviewPreviousHunk => "change hunk",
        Command::SwitchMode => "explore whole files browse review",
        Command::Worktrees => "branch checkout switch",
        Command::Basket => "pinned pins context",
        Command::CompareAgainst => "base diff checkpoint commit",
        Command::Themes => "color scheme dark light",
        Command::Activity => "messages notifications log",
        Command::Threads => "comments conversation chat replies",
        Command::MouseToggle => "terminal selection",
        Command::ScreenReader => "accessibility voice blind one column",
        Command::DescribeLine => "accessibility read aloud words",
        Command::UseKeys => "keyboard vim classic keymap",
        _ => "",
    }
}

fn primary(command: Command) -> usize {
    [
        Command::FindFiles,
        Command::SearchText,
        Command::SwitchMode,
        Command::CompareAgainst,
        Command::AgentConnect,
        Command::NewAgent,
        Command::OpenThread,
        Command::SourceThreads,
        Command::Threads,
        Command::Send,
        Command::Activity,
        Command::ReviewInfo,
        Command::Directive,
        Command::OpenEditor,
        Command::ReviewAcceptHunk,
        Command::Prompt,
        Command::ToggleSidebar,
    ]
    .iter()
    .position(|item| *item == command)
    .unwrap_or(100)
}

fn requires_argument(command: Command) -> bool {
    !matches!(
        command.argument(),
        ArgumentKind::None | ArgumentKind::OptionalText
    )
}

fn noteworthy_unavailable(command: Command) -> bool {
    primary(command) < 100
        || matches!(
            command,
            Command::LanguageDefinition
                | Command::LanguageContext
                | Command::LanguageReferences
                | Command::LanguageImplementations
                | Command::LanguageHover
                | Command::ReviewAcceptFile
                | Command::StageAccepted
                | Command::Base
                | Command::Worktrees
                | Command::CreateCheckpoint
                | Command::FindSymbols
                | Command::AskRevert
                | Command::Reject
        )
}

impl App {
    pub(super) fn help_can_open(&self) -> bool {
        matches!(self.modal, Some(Modal::Help(_)))
            || (!matches!(
                self.modal,
                Some(
                    Modal::Picker
                        | Modal::AgentPending
                        | Modal::LanguageLoading
                        | Modal::Handoff(super::handoff::Dialog::Waiting)
                )
            ) && self.binding_ticket.is_none()
                && self.launch_ticket.is_none()
                && self.handoff_ticket.is_none()
                && self.worktree_task_ticket.is_none()
                && self.reject_ticket.is_none()
                && self.checkpoint_ticket.is_none()
                && self.chat.effect.is_none()
                && self.language.ticket.is_none())
    }

    pub(super) fn action_reason(&self, command: Command) -> Option<&'static str> {
        if matches!(
            command,
            Command::LanguageDefinition
                | Command::LanguageContext
                | Command::LanguageReferences
                | Command::LanguageImplementations
                | Command::LanguageHover
                | Command::FindSymbols
        ) && self.settings.language_servers.is_empty()
        {
            return Some("Configure a language server for semantic navigation");
        }
        if command == Command::OpenEditor && self.settings.editor.is_none() {
            return Some("Configure an external editor");
        }
        if self.command_available(command) {
            return None;
        }
        Some(if self.first_read {
            "The files are still being read"
        } else if self.repository.is_none() {
            "Open a workspace first"
        } else if command == Command::Undo {
            "Nothing to undo"
        } else if matches!(command, Command::ReviewAcceptHunk | Command::AskRevert)
            && self.focus == super::Pane::Main
            && self.explore.mode == super::explore::MajorMode::Review
            && !self.historical()
        {
            "This line has not changed"
        } else {
            self.place_reason(command)
        })
    }

    /// Where a command would work. The names say which ones belong to the review.
    fn place_reason(&self, command: Command) -> &'static str {
        let name = command.name();
        let review = name.starts_with("review_")
            || name.starts_with("accept")
            || matches!(command, Command::AskRevert | Command::ShowAccepted);
        let empty = self
            .repository
            .as_ref()
            .is_some_and(|view| view.review.files.is_empty());
        if self.historical() {
            "Not for a comparison of two commits"
        } else if self
            .repository
            .as_ref()
            .is_some_and(|view| view.comparison.workspace.is_directory())
            && matches!(
                command,
                Command::Base | Command::Worktree | Command::Worktrees
            )
        {
            "This folder is not in Git"
        } else if review && empty {
            "There are no changes"
        } else if review && self.explore.mode == super::explore::MajorMode::Explore {
            "Only in the review"
        } else if review && self.focus != super::Pane::Main {
            "Only in the main pane"
        } else {
            "Not possible here"
        }
    }

    pub(crate) fn key_hint(&self, command: Command) -> String {
        self.settings
            .keymap
            .bindings()
            .filter(|(_, candidate)| *candidate == command)
            .min_by_key(|(key, _)| key.len())
            .map_or_else(
                || match command {
                    // These keys are not in the tables, because they do more.
                    Command::Cancel => "Esc".into(),
                    Command::VisualYank => "Ctrl-c".into(),
                    _ => format!(":{}", command.name()),
                },
                |(key, _)| key,
            )
    }

    fn help_entries(&self) -> Vec<Entry> {
        let mut entries: Vec<Entry> = Vec::new();
        for (key, action) in self.settings.keymap.invocations() {
            if matches!(action.command, Command::Help | Command::HelpSelect) {
                continue;
            }
            let reason = self.action_reason(action.command).or_else(|| {
                (!self.action_available(action)).then_some("Unavailable at the current location")
            });
            if reason.is_some() && !noteworthy_unavailable(action.command) {
                continue;
            }
            if let Some(entry) = entries.iter_mut().find(|entry| entry.action == *action) {
                entry.keys.push(key);
                continue;
            }
            entries.push(Entry {
                action: action.clone(),
                label: if action.argument == Argument::None {
                    action.command.label().into()
                } else {
                    action.to_string()
                },
                keys: vec![key],
                reason,
                needs_argument: action.argument == Argument::None
                    && requires_argument(action.command),
            });
        }
        for command in Command::all() {
            if matches!(
                command,
                Command::Help
                    | Command::HelpSelect
                    | Command::MenuRow
                    | Command::Close
                    | Command::Cancel
                    | Command::Quit
            ) {
                continue;
            }
            if matches!(
                command.argument(),
                ArgumentKind::Number | ArgumentKind::Signed | ArgumentKind::Range
            ) {
                continue;
            }
            let reason = self.action_reason(command);
            if reason.is_some() && !noteworthy_unavailable(command) {
                continue;
            }
            let action = Invocation::plain(command);
            if entries.iter().any(|entry| entry.action == action) {
                continue;
            }
            entries.push(Entry {
                action,
                label: command.label().into(),
                keys: Vec::new(),
                reason,
                needs_argument: requires_argument(command),
            });
        }
        entries.push(Entry {
            action: Invocation {
                command: Command::OpenThread,
                argument: Argument::Text("general".into()),
            },
            label: "Open main thread (General)".into(),
            keys: Vec::new(),
            reason: self.action_reason(Command::OpenThread),
            needs_argument: false,
        });
        entries.sort_by_key(|entry| (entry.reason.is_some(), primary(entry.action.command)));
        entries
    }

    pub(super) fn open_help(&mut self, query: &str) -> Update {
        let entries = if let Some(Modal::Prompt(mut prompt)) = self
            .modal
            .take_if(|modal| matches!(modal, Modal::Prompt(_)))
        {
            self.modal = prompt.return_to.take().map(|previous| *previous);
            let entries = self.help_entries();
            prompt.return_to = self.modal.take().map(Box::new);
            self.modal = Some(Modal::Prompt(prompt));
            entries
        } else {
            self.help_entries()
        };
        let previous = self.modal.take().map(Box::new);
        let mut dialog = Dialog {
            previous,
            query: Prompt::default(),
            editing: false,
            entries,
            results: Vec::new(),
            selected: 0,
            error: None,
        };
        dialog.query.paste(query);
        dialog.filter();
        self.modal = Some(Modal::Help(dialog));
        self.hits = Default::default();
        Update::Redraw
    }

    pub(super) fn help_paste(&mut self, value: &str) -> bool {
        let Some(Modal::Help(dialog)) = &mut self.modal else {
            return false;
        };
        dialog.editing = true;
        dialog.query.paste(value);
        dialog.filter();
        true
    }

    pub(super) fn help_key(&mut self, key: KeyEvent) -> Option<Update> {
        let Some(Modal::Help(dialog)) = &mut self.modal else {
            return None;
        };
        let command = match key.code {
            KeyCode::Esc => Some(Command::Cancel),
            KeyCode::Enter => Some(Command::Choose),
            KeyCode::Up => Some(Command::ReviewUp),
            KeyCode::Down => Some(Command::ReviewDown),
            KeyCode::PageUp => Some(Command::ReviewHalfUp),
            KeyCode::PageDown => Some(Command::ReviewHalfDown),
            KeyCode::Char('n') if key.modifiers == KeyModifiers::CONTROL => {
                Some(Command::ReviewDown)
            }
            KeyCode::Char('p') if key.modifiers == KeyModifiers::CONTROL => Some(Command::ReviewUp),
            KeyCode::Char('j') if !dialog.editing => Some(Command::ReviewDown),
            KeyCode::Char('k') if !dialog.editing => Some(Command::ReviewUp),
            KeyCode::Char('q' | '?') if !dialog.editing => Some(Command::Close),
            KeyCode::Char('/') if !dialog.editing => {
                dialog.editing = true;
                None
            }
            _ => {
                let before = dialog.query.text.clone();
                if dialog.query.edit(key) {
                    dialog.editing = true;
                }
                if dialog.query.text != before {
                    dialog.filter();
                }
                None
            }
        };
        Some(command.map_or(Update::Redraw, |command| {
            self.invoke(Invocation::plain(command))
        }))
    }

    pub(super) fn help_action(&mut self, action: &Invocation) -> Option<Update> {
        let Some(Modal::Help(dialog)) = &mut self.modal else {
            return None;
        };
        match action.command {
            Command::Cancel if dialog.editing => {
                dialog.editing = false;
            }
            Command::Cancel | Command::Close | Command::Help => {
                self.modal = dialog.previous.take().map(|previous| *previous);
                if matches!(self.modal, Some(Modal::Hierarchy)) {
                    return Some(self.hierarchy_update());
                }
            }
            Command::ReviewUp
            | Command::ReviewDown
            | Command::ReviewHalfUp
            | Command::ReviewHalfDown => {
                let delta = match action.command {
                    Command::ReviewUp => -1,
                    Command::ReviewDown => 1,
                    Command::ReviewHalfUp => -5,
                    _ => 5,
                };
                dialog.selected = dialog
                    .selected
                    .saturating_add_signed(delta)
                    .min(dialog.results.len().saturating_sub(1));
                dialog.error = None;
            }
            Command::HelpSelect => {
                if let Argument::Number(row) = action.argument {
                    dialog.selected = row
                        .saturating_sub(1)
                        .min(dialog.results.len().saturating_sub(1));
                    dialog.error = None;
                }
            }
            Command::Choose => {
                let Some(row) = dialog
                    .results
                    .get(dialog.selected)
                    .and_then(|index| dialog.entries.get(*index))
                else {
                    return Some(Update::Unchanged);
                };
                if let Some(reason) = row.reason {
                    dialog.error = Some(reason.into());
                    return Some(Update::Redraw);
                }
                let action = row.action.clone();
                let needs_argument = row.needs_argument;
                let Some(Modal::Help(mut dialog)) = self.modal.take() else {
                    unreachable!()
                };
                self.modal = dialog.previous.take().map(|previous| *previous);
                let mut replaced_prompt = None;
                if let Some(Modal::Prompt(mut prompt)) = self
                    .modal
                    .take_if(|modal| matches!(modal, Modal::Prompt(_)))
                {
                    self.modal = prompt.return_to.take().map(|previous| *previous);
                    replaced_prompt = Some(prompt);
                }
                if needs_argument && self.command_available(action.command) {
                    let mut prompt = Prompt::default();
                    prompt.paste(&format!("{} ", action.command.name()));
                    prompt.return_to = self.modal.take().map(Box::new);
                    self.modal = Some(Modal::Prompt(prompt));
                } else if self.action_available(&action) {
                    return Some(self.invoke(action));
                } else {
                    if let Some(mut prompt) = replaced_prompt {
                        prompt.return_to = self.modal.take().map(Box::new);
                        self.modal = Some(Modal::Prompt(prompt));
                    }
                    dialog.previous = self.modal.take().map(Box::new);
                    dialog.error = Some("Action is no longer available".into());
                    self.modal = Some(Modal::Help(dialog));
                }
            }
            _ => return None,
        }
        Some(Update::Redraw)
    }
}

impl App {
    pub(crate) fn starter_actions(&self) -> Vec<(Invocation, String)> {
        if !self.settings.keymap.context_hints {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let accepted = self.review.all_accepted();
        let first = [
            (Command::ReviewRound, "Finish review"),
            (Command::ShowAccepted, "Show accepted changes"),
        ];
        let first = first.into_iter().filter(|_| accepted);
        for (command, label) in first.chain([
            (Command::FindFiles, "Find files"),
            (Command::SearchText, "Search text"),
            (Command::SwitchMode, "Whole files or review"),
            (Command::CompareAgainst, "Compare with…"),
            (Command::AgentConnect, "Use a running agent"),
            (Command::NewAgent, "Start an agent"),
            (Command::CreateCheckpoint, "New checkpoint"),
            (Command::Dashboard, "Start page"),
            (Command::ReviewRound, "Finish review"),
        ]) {
            if accepted && command == Command::ReviewRound && !actions.is_empty() {
                continue;
            }
            let action = Invocation::plain(command);
            if self.action_available(&action) {
                actions.push((action, format!("[{}] {label}", self.key_hint(command))));
            }
        }
        let general = Invocation {
            command: Command::OpenThread,
            argument: Argument::Text("general".into()),
        };
        if self.action_available(&general) {
            actions.push((general, "[:thread general] Main thread".into()));
        }
        actions
    }
}

impl App {
    pub(crate) fn reading_focus_label(&self) -> String {
        use super::{Pane, explore::MajorMode};
        use crate::review::Side;
        let side = match self.focus {
            Pane::Context => self.auxiliary.context.as_ref().map(|source| source.side()),
            Pane::Main
                if self.explore.mode == MajorMode::Review
                    && self.review.cursor().row.is_source() =>
            {
                self.repository.as_ref().and_then(|view| {
                    self.review
                        .source_range(&view.review)
                        .map(|(_, side, _)| side)
                })
            }
            _ => None,
        };
        let mut label = self.focus.label().to_owned();
        if self.width >= 32
            && let Some(side) = side
        {
            label.push_str(if side == Side::Base { ":base" } else { ":disk" });
        }
        if self.width >= 100
            && self.settings.reading.position
            && let Some(position) = self.source_position()
        {
            label.push(' ');
            label.push_str(&position);
        }
        label
    }

    pub(crate) fn interaction_mode_label(&self) -> &'static str {
        let classic = self.settings.keymap.keys == crate::config::KeySet::Classic;
        match &self.modal {
            Some(Modal::Prompt(_)) => "COMMAND",
            Some(Modal::Help(_)) => "ACTIONS",
            Some(Modal::Hierarchy) => "HIERARCHY",
            Some(Modal::DiscardDraft(_)) => "CONFIRM",
            Some(
                Modal::DirectiveDraft(_)
                | Modal::Handoff(super::handoff::Dialog::Draft(_))
                | Modal::WorktreeTask(super::worktree_tasks::Dialog::Draft(_))
                | Modal::Conversation(super::conversations::Dialog::Thread {
                    draft: Some(_), ..
                }),
            ) => {
                if classic {
                    "WRITING"
                } else {
                    "DRAFT"
                }
            }
            // Only Vim has modes. The others select or they do not.
            _ if classic => match self.mode {
                super::Mode::Normal => "",
                super::Mode::Visual => "SELECTING",
            },
            _ => match self.mode {
                super::Mode::Normal => "NORMAL",
                super::Mode::Visual => self.visual_mode_label(),
            },
        }
    }
}
