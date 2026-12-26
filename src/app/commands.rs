// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use super::{App, HitMap, Modal, Mode, Pane, Prompt, RepositoryRequest, Update};
use crate::{
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    review::{Motion, Side},
};

impl App {
    pub(crate) fn command_available(&self, command: Command) -> bool {
        if let Some(available) = self.hierarchy_available(command) {
            return available;
        }
        if let Some(available) = self.theme_available(command) {
            return available;
        }
        if self.historical()
            && matches!(
                command,
                Command::ReviewAcceptHunk
                    | Command::ReviewAcceptFile
                    | Command::AcceptAll
                    | Command::ReviewReopen
                    | Command::MarkdownAccept
                    | Command::StageAccepted
                    | Command::AskRevert
                    | Command::Reject
                    | Command::ExportReject
                    | Command::UndoReject
                    | Command::Protect
                    | Command::RestoreRegion
                    | Command::Unprotect
                    | Command::CreateCheckpoint
                    | Command::Send
                    | Command::SendAgentTask
            )
        {
            return false;
        }
        if self.historical()
            && matches!(
                command,
                Command::SwitchMode
                    | Command::FindFiles
                    | Command::FindSymbols
                    | Command::SearchTracked
                    | Command::SearchTodos
                    | Command::OpenSource
                    | Command::OpenContext
                    | Command::LanguageStart
                    | Command::LanguageRestart
                    | Command::LanguageReferences
                    | Command::LanguageImplementations
                    | Command::LanguageDeclaration
                    | Command::LanguageTypeDefinition
                    | Command::LanguageHover
                    | Command::DiagnosticNext
                    | Command::DiagnosticPrevious
                    | Command::RiskBlast
                    | Command::Pin
            )
        {
            return false;
        }
        if self.historical()
            && matches!(
                command,
                Command::LanguageDefinition | Command::LanguageContext
            )
        {
            return self.markdown_available(command).unwrap_or(false);
        }
        if let Some(available) = self.menu_available(command) {
            return available;
        }
        if let Some(available) = self.history_available(command) {
            return available;
        }
        // In the file list these keys open and close folders.
        let folders = self.modal.is_none()
            && self.focus == Pane::Sidebar
            && matches!(command, Command::CaretLeft | Command::CaretRight);
        if !folders && super::caret::is_motion(command) {
            return self.caret_context()
                && match command {
                    Command::VisualSwap | Command::VisualYank => self.exact_visual(),
                    Command::CopyLine => !self.exact_visual(),
                    _ => true,
                };
        }

        if command == Command::Help {
            return self.help_can_open();
        }
        if matches!(command, Command::Quit | Command::Cancel) {
            return true;
        }
        if matches!(self.modal, Some(Modal::Help(_))) {
            return matches!(
                command,
                Command::Close
                    | Command::Choose
                    | Command::HelpSelect
                    | Command::ReviewUp
                    | Command::ReviewDown
                    | Command::ReviewHalfUp
                    | Command::ReviewHalfDown
            );
        }
        if matches!(self.modal, Some(Modal::DiscardDraft(_))) {
            return matches!(command, Command::Choose | Command::Close);
        }
        if let Some(available) = self.activity_available(command) {
            return available;
        }
        if command == Command::PreviousWorktree
            && matches!(
                self.modal,
                Some(Modal::Conversation(
                    super::conversations::Dialog::Thread { draft: None, .. }
                        | super::conversations::Dialog::List { .. },
                ))
            )
        {
            return self.previous_worktree().is_some();
        }
        let dialog_motion = matches!(
            command,
            Command::ReviewUp
                | Command::ReviewDown
                | Command::ReviewHalfUp
                | Command::ReviewHalfDown
        );
        match &self.modal {
            Some(Modal::Worktrees(picker)) => {
                let available = picker
                    .number()
                    .is_some_and(|number| self.available_worktree(number));
                return dialog_motion
                    || matches!(
                        command,
                        Command::Close
                            | Command::Help
                            | Command::Worktree
                            | Command::NewWorktree
                            | Command::NewTaskWorktree
                            | Command::NewIssueWorktree
                            | Command::LinkIssue
                            | Command::Checks
                    )
                    || (command == Command::WorktreeIssue
                        && self.tracker_available(command) == Some(true))
                    || (command == Command::SendAgentTask && available)
                    || (command == Command::AgentConnect
                        && self.binding_ticket.is_none()
                        && self.launch_ticket.is_none()
                        && available)
                    || (command == Command::Choose && available);
            }
            Some(Modal::Integrations { .. } | Modal::ReviewInfo { .. })
                if command != Command::Choose =>
            {
                return dialog_motion || matches!(command, Command::Close | Command::Help);
            }
            Some(Modal::ConfigError { .. }) => {
                return matches!(command, Command::Close | Command::Help);
            }
            _ => {}
        }
        if let Some(available) = self.artifacts_available(command) {
            return available;
        }
        if let Some(available) = self.references_available(command) {
            return available;
        }
        if let Some(available) = self.checks_available(command) {
            return available;
        }
        if let Some(available) = self.dashboard_available(command) {
            return available;
        }
        if let Some(available) = self.workspace_session_available(command) {
            return available;
        }
        if let Some(available) = self.worktree_task_available(command) {
            return available;
        }
        if let Some(available) = self.tracker_available(command) {
            return available;
        }
        if let Some(available) = self.launch_available(command) {
            return available;
        }
        if let Some(available) = self.conversation_available(command) {
            return available;
        }
        if let Some(available) = self.directive_available(command) {
            return available;
        }
        if let Some(available) = self.needs_available(command) {
            return available;
        }
        if let Some(available) = self.binding_available(command) {
            return available;
        }
        if let Some(available) = self.handoff_available(command) {
            return available;
        }
        if let Some(available) = self.round_available(command) {
            return available;
        }
        if let Some(available) = self.checkpoint_available(command) {
            return available;
        }
        if let Some(available) = self.protection_available(command) {
            return available;
        }
        if let Some(available) = self.reject_available(command) {
            return available;
        }
        if let Some(available) = self.jump_available(command) {
            return available;
        }
        if let Some(available) = self.search_available(command) {
            return available;
        }
        if let Some(available) = self.markdown_available(command) {
            return available;
        }
        if let Some(available) = self.language_available(command) {
            return available;
        }
        if let Some(available) = self.risk_available(command) {
            return available;
        }
        if let Some(available) = self.auxiliary_available(command) {
            return available;
        }
        if let Some(available) = self.explore_available(command) {
            return available;
        }
        if matches!(
            command,
            Command::ReviewPreviousUnreviewedFile | Command::ReviewNextUnreviewedFile
        ) {
            return self.repository.is_some()
                && self.focus == Pane::Main
                && self.explore.mode == super::explore::MajorMode::Review
                && !self.review.is_empty()
                && self.mode == Mode::Normal;
        }
        if let Some(action) = review_motion(command) {
            let Some(view) = &self.repository else {
                return false;
            };
            return self.focus == Pane::Main
                && !self.review.is_empty()
                && (!matches!(action, Motion::AcceptHunk | Motion::AcceptFile)
                    || self.review.can_accept(&view.review, action));
        }
        match command {
            Command::Undo => self.modal.is_none() && !self.undo.is_empty(),
            Command::InnerWord | Command::OuterWord => {
                self.mode == Mode::Visual && self.source_line_in(self.focus).is_some()
            }
            Command::InnerFunction
            | Command::OuterFunction
            | Command::InnerHunk
            | Command::OuterHunk => {
                let function = matches!(command, Command::InnerFunction | Command::OuterFunction);
                self.mode == Mode::Visual
                    && self.focus == Pane::Main
                    && if self.explore.mode == super::explore::MajorMode::Explore {
                        function && self.explore.document.is_some()
                    } else {
                        self.review.cursor().row.hunk().is_some()
                    }
            }
            Command::FocusMain => true,
            Command::ReviewInfo => self.repository.is_some(),
            Command::ReadingWrap
            | Command::ReadingNumbers
            | Command::ReadingRecenter
            | Command::ReadingScrollUp
            | Command::ReadingScrollDown => self.focus == Pane::Main || self.focus == Pane::Context,
            Command::ReadingScrollLeft | Command::ReadingScrollRight => {
                !self.settings.reading.wrap && self.source_line_in(self.focus).is_some()
            }
            Command::ReviewPeekSource => {
                self.focus == Pane::Main
                    && self.explore.mode == super::explore::MajorMode::Review
                    && self
                        .initial_context()
                        .is_some_and(|(source, _)| source.len() > 0)
            }
            Command::ReviewGapExpand | Command::ReviewGapCollapse | Command::ReviewGapAll => {
                self.explore.mode == super::explore::MajorMode::Review
                    && self.focus == Pane::Main
                    && self.mode == Mode::Normal
                    && self.review.cursor().row.gap().is_some()
            }
            Command::ReviewProjection => {
                self.repository.is_some() && self.explore.mode == super::explore::MajorMode::Review
            }
            Command::ReviewBaseColumn | Command::ReviewCurrentColumn => {
                self.explore.mode == super::explore::MajorMode::Review
                    && self.focus == Pane::Main
                    && self.review.paired()
            }
            Command::FocusSidebar => self.pane_requested(Pane::Sidebar),
            Command::FocusContext => self.pane_requested(Pane::Context),
            Command::FocusDrawer => self.pane_requested(Pane::Drawer),
            Command::ToggleSidebar | Command::ToggleContext | Command::ToggleDrawer => true,
            Command::ResizeSidebar => {
                !self.zoom && !self.layout().compact && self.pane_visible(Pane::Sidebar)
            }
            Command::ResizeContext => {
                !self.zoom && !self.layout().compact && self.pane_visible(Pane::Context)
            }
            Command::ResizeDrawer => {
                !self.zoom && !self.layout().compact && self.pane_visible(Pane::Drawer)
            }
            Command::Choose
            | Command::Compare
            | Command::JumpForward
            | Command::FindFiles
            | Command::SearchText
            | Command::FindSymbols
            | Command::Pin
            | Command::SwitchMode
            | Command::OpenEditor
            | Command::Send => false,
            Command::PreviousWorktree => self.previous_worktree().is_some(),
            Command::Worktree | Command::Worktrees => self
                .repository
                .as_ref()
                .is_some_and(|view| !view.comparison.workspace.is_directory()),
            Command::Base => self
                .repository
                .as_ref()
                .is_none_or(|view| !view.comparison.workspace.is_directory()),
            Command::ReviewRow | Command::ReviewRange | Command::ReviewScroll => {
                self.pane_visible(Pane::Main) && !self.review.is_empty()
            }
            _ => true,
        }
    }

    fn available_worktree(&self, number: usize) -> bool {
        number
            .checked_sub(1)
            .and_then(|index| self.repository.as_ref()?.worktrees.get(index))
            .is_some_and(|entry| entry.available)
    }

    pub(super) fn worktree_number(&self, value: &str) -> Option<usize> {
        if let Ok(number) = value.parse() {
            return self.available_worktree(number).then_some(number);
        }
        let trees = &self.repository.as_ref()?.worktrees;
        if let Some(index) = trees
            .iter()
            .position(|entry| entry.available && entry.root == Path::new(value))
        {
            return Some(index + 1);
        }
        let mut branches = trees.iter().enumerate().filter(|(_, entry)| {
            entry.available
                && entry.branch.as_deref().is_some_and(|branch| {
                    branch == value || branch.strip_prefix("refs/heads/") == Some(value)
                })
        });
        let (index, _) = branches.next()?;
        branches.next().is_none().then_some(index + 1)
    }

    pub(crate) fn action_available(&self, action: &Invocation) -> bool {
        self.command_available(action.command)
            && match (&action.command, &action.argument) {
                (
                    Command::Directive
                    | Command::DirectiveResolve
                    | Command::DirectiveReattach
                    | Command::DirectiveThread,
                    Argument::Text(id),
                ) => self
                    .directives
                    .entries
                    .iter()
                    .any(|entry| entry.saved.directive.id == *id),
                (
                    Command::RestoreRegion
                    | Command::Unprotect
                    | Command::InspectProtection
                    | Command::ProtectionSource,
                    argument,
                ) => self.selected_protection(argument).is_some(),
                (Command::Worktree | Command::SendAgentTask, Argument::Text(value)) => {
                    self.worktree_number(value).is_some()
                }
                (Command::ReviewRow, Argument::Number(row)) => self.review.contains_row(*row),
                (Command::ReviewRange, Argument::Range(start, end)) => self.review.can_select(
                    *start,
                    *end,
                    &self.repository.as_ref().expect("review exists").review,
                ),
                _ => true,
            }
    }

    pub(super) fn invoke(&mut self, action: Invocation) -> Update {
        if self.modal.is_none() && action.command != Command::MessageAction {
            self.clear_results();
        }
        let count = self.carets.count.take();
        if self.action_available(&action)
            && let Some(update) = self.caret_action(action.command, count)
        {
            self.sync_selection();
            if action.command == Command::VisualYank
                && let Some(origin) = self.carets.remote.take()
            {
                self.go_address(&origin);
            }
            self.hits = HitMap::default();
            return update;
        }
        self.capture_activity();
        if !matches!(self.modal, Some(Modal::Round(_))) && action.command != Command::ReviewRound {
            self.round_notice = None;
        }
        let repeatable = self.caret_context()
            && matches!(
                action.command,
                Command::ReviewUp
                    | Command::ReviewDown
                    | Command::ReviewHalfUp
                    | Command::ReviewHalfDown
                    | Command::SearchNext
                    | Command::SearchPrevious
                    | Command::ReviewPreviousUnreviewedFile
                    | Command::ReviewNextUnreviewedFile
            );
        let had_modal = self.modal.is_some();
        let previous_draft = self.draft_scope();
        let mut update = self.invoke_once(action.clone());
        if repeatable {
            for _ in 1..count.unwrap_or(1) {
                update = self.invoke_once(action.clone());
            }
        }
        if self.draft_scope().is_some()
            && self.draft_scope() != previous_draft
            && action.command != Command::Cancel
        {
            self.recover_draft();
        }
        if self.modal.is_none() && matches!(action.command, Command::Cancel | Command::Close) {
            self.send_after_agent = None;
        }
        if had_modal
            && self.modal.is_none()
            && matches!(
                action.command,
                Command::Cancel | Command::Close | Command::Choose
            )
            && let Some(refresh) = self.return_to_threads()
            && update == Update::Redraw
        {
            update = refresh;
        }
        self.sync_selection();
        if self.modal.is_none()
            && (had_modal
                || matches!(
                    action.command,
                    Command::Directive | Command::Pin | Command::Cancel
                ))
            && let Some(origin) = self.carets.remote.take()
        {
            self.clear_exact_selection();
            self.go_address(&origin);
        }
        update
    }

    pub(super) fn invoke_once(&mut self, action: Invocation) -> Update {
        if !self.action_available(&action) {
            return Update::Unchanged;
        }
        let command = action.command;
        if command == Command::Quit {
            if matches!(self.modal, Some(Modal::Help(_)))
                && let Some(Modal::Help(help)) = self.modal.take()
            {
                self.modal = help.previous.map(|previous| *previous);
            }
            if matches!(self.modal, Some(Modal::DiscardDraft(_)))
                && let Some(Modal::DiscardDraft(previous)) = self.modal.take()
            {
                self.modal = Some(*previous);
            }
            if self.dirty_draft()
                && let Err(error) = self.retain_current_draft()
            {
                self.composer_notice = Some(format!("Cannot keep draft: {error:#}"));
                return Update::Redraw;
            }
            if self.external_draft.is_some() {
                self.composer_notice =
                    Some("Import or discard the external draft before quitting".into());
                return Update::Redraw;
            }
            return Update::Quit;
        }
        if command == Command::Choose && self.external_draft_pending() {
            self.composer_notice =
                Some("Import the external draft before saving or publishing".into());
            return Update::Redraw;
        }
        if command == Command::Choose
            && self.draft_scope().is_some()
            && self.dirty_draft()
            && let Err(error) = self.retain_current_draft()
        {
            self.composer_notice = Some(format!("Cannot keep draft: {error:#}"));
            return Update::Redraw;
        }
        if let Some(update) = self.hierarchy_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.theme_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.menu_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        match command {
            Command::Menu => return self.open_menu(),
            Command::MessageAction => return self.press_message(),
            Command::LineMenu => return self.open_line_menu(),
            Command::Undo => return self.undo(),
            Command::Choose
                if self.modal.is_none() && matches!(self.focus, Pane::Main | Pane::Context) =>
            {
                return self.choose_line();
            }
            Command::FocusNext | Command::FocusPrevious => {
                return self.focus_step(command == Command::FocusNext);
            }
            Command::PaneWider
            | Command::PaneNarrower
            | Command::PaneTaller
            | Command::PaneShorter
            | Command::PanesReset => {
                return self.resize_pane(action.command);
            }
            Command::FocusLeft | Command::FocusDown | Command::FocusUp | Command::FocusRight => {
                return self.focus_side(command);
            }
            _ => {}
        }
        if let Some(update) = self.help_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if command == Command::Help {
            let query = if let Argument::Text(query) = &action.argument {
                query.as_str()
            } else {
                ""
            };
            return self.open_help(query);
        }
        if let Some(update) = self.discard_action(command) {
            self.hits = HitMap::default();
            return update;
        }
        if command == Command::Cancel && self.chord.take().is_some() {
            self.hits = HitMap::default();
            return Update::Redraw;
        }
        if command == Command::Cancel
            && self.modal.is_none()
            && self.reattach_directive.take().is_some()
        {
            self.directives.notice = None;
            return Update::Redraw;
        }
        self.chord = None;
        if let Some(Modal::Prompt(prompt)) = &mut self.modal
            && command == Command::Cancel
            && prompt.completion.take().is_some()
        {
            return Update::Redraw;
        }
        if matches!(command, Command::Cancel | Command::Close)
            && let Some(Modal::Prompt(prompt)) = &mut self.modal
            && let Some(previous) = prompt.return_to.take()
        {
            self.modal = Some(*previous);
            self.hits = HitMap::default();
            return Update::Redraw;
        }
        if command == Command::Cancel && self.cancel_worktree_task() {
            return Update::Redraw;
        }
        if command == Command::Cancel && self.cancel_tracker() {
            return Update::Redraw;
        }
        if command == Command::Cancel && self.cancel_launch() {
            return Update::Redraw;
        }
        if matches!(command, Command::Close | Command::Cancel)
            && matches!(
                self.modal,
                Some(
                    Modal::AgentTarget { .. }
                        | Modal::AgentPreview(_)
                        | Modal::Launch(_)
                        | Modal::Worktrees(_)
                )
            )
            && self.return_to_conversation()
        {
            self.hits = HitMap::default();
            return Update::ConversationRefresh;
        }
        if command == Command::Cancel && self.cancel_conversation_draft() {
            return Update::Redraw;
        }
        if matches!(command, Command::Close | Command::Cancel)
            && self.chat.anchor_details
            && let Some(update) = self.conversation_action(&action)
        {
            self.hits = HitMap::default();
            return update;
        }
        if command == Command::Cancel
            && let Some(Modal::ProtectionEvidence { selected, .. }) = &self.modal
        {
            self.modal = Some(Modal::Protections {
                selected: *selected,
            });
            self.hits = HitMap::default();
            return Update::Redraw;
        }
        if matches!(command, Command::Cancel | Command::Close) && self.close_artifacts() {
            self.hits = HitMap::default();
            return Update::Redraw;
        }
        if matches!(self.modal, Some(Modal::LanguagePreview { .. }))
            && matches!(command, Command::Cancel | Command::Close)
        {
            return self.postpone_language();
        }
        if self.modal.is_some()
            && matches!(command, Command::Cancel | Command::Close | Command::Help)
        {
            self.close_picker();
            self.modal = None;
            self.hits = HitMap::default();
            return Update::Redraw;
        }
        let half =
            isize::try_from((self.layout().body.height.saturating_sub(1) / 2).max(1)).unwrap_or(1);
        let step = match command {
            Command::ReviewUp => Some(-1),
            Command::ReviewDown => Some(1),
            Command::ReviewHalfUp => Some(-half),
            Command::ReviewHalfDown => Some(half),
            _ => None,
        };
        if let Some(step) = step {
            let info_max = matches!(self.modal, Some(Modal::ReviewInfo { .. })).then(|| {
                // The summary and the heading of the section stand above.
                (self.comparison_info_rows().len() + self.comparison_summary().len() + 2)
                    .saturating_sub(usize::from(self.height.min(24).saturating_sub(2)))
            });
            match &mut self.modal {
                Some(Modal::ReviewInfo { offset, .. }) => {
                    *offset = offset
                        .saturating_add_signed(step)
                        .min(info_max.unwrap_or_default());
                    return Update::Redraw;
                }
                Some(Modal::Integrations { offset }) => {
                    let count = self.settings.adapters.len();
                    *offset = offset
                        .saturating_add_signed(step)
                        .min(count.saturating_sub(1));
                    return Update::Redraw;
                }
                Some(Modal::Worktrees(picker)) => {
                    picker.selected = picker
                        .selected
                        .saturating_add_signed(step)
                        .min(picker.rows.len().saturating_sub(1));
                    self.hits = HitMap::default();
                    return Update::Redraw;
                }
                _ => {}
            }
        }
        if let Some(update) = self.activity_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.artifacts_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.references_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.checks_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.dashboard_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.workspace_session_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.worktree_task_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.tracker_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.launch_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.conversation_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.directive_action(&action) {
            return update;
        }
        if let Some(update) = self.needs_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.binding_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.handoff_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.history_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.round_action(&action) {
            return update;
        }
        if let Some(update) = self.checkpoint_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if command == Command::Choose
            && let Argument::Number(row) = action.argument
            && self.select_finding(row.saturating_sub(1))
            && !self.command_available(Command::Choose)
        {
            return Update::Redraw;
        }
        if let Some(update) = self.protection_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.reject_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.picker_action(&action) {
            return update;
        }
        if let Some(update) = self.jump_action(&action) {
            return update;
        }
        if let Some(update) = self.search_command(command) {
            return update;
        }
        if let Some(update) = self.markdown_action(command) {
            return update;
        }
        if let Some(update) = self.language_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.risk_action(command) {
            return update;
        }
        if let Some(update) = self.auxiliary_action(&action) {
            self.hits = HitMap::default();
            return update;
        }
        if let Some(update) = self.explore_command(&action) {
            return update;
        }
        if matches!(
            command,
            Command::ReviewPreviousUnreviewedFile | Command::ReviewNextUnreviewedFile
        ) {
            let backwards = command == Command::ReviewPreviousUnreviewedFile;
            if let Some(index) = self.review.unreviewed_file(backwards) {
                let before = self.current_place();
                let target = self.make_review_place(
                    crate::review::Cursor {
                        file: index,
                        row: crate::review::Row::File,
                    },
                    self.review.column(),
                    0,
                );
                self.record_navigation(super::explore::Navigation::New, before, &target);
                let height = self.review_height();
                if let Some(view) = &self.repository {
                    self.review.select_file(&view.review, index, height);
                }
                self.explore.notice = None;
            } else {
                self.explore.notice = Some(
                    if backwards {
                        "No previous unreviewed file"
                    } else {
                        "No next unreviewed file"
                    }
                    .into(),
                );
            }
            self.hits = HitMap::default();
            return Update::Redraw;
        }
        if let Some(motion) = review_motion(command) {
            let height = self.review_height();
            if let Some(view) = &self.repository {
                if self.mode == Mode::Visual {
                    self.review.apply_visual(&view.review, motion, height);
                } else {
                    self.review.apply(&view.review, motion, height);
                }
            }
            self.hits = HitMap::default();
            return Update::Redraw;
        }
        match (command, action.argument) {
            (Command::Close | Command::Cancel, _) => return self.close(command == Command::Close),
            (Command::ReviewInfo, _) => {
                self.modal = Some(Modal::ReviewInfo {
                    offset: 0,
                    open: false,
                })
            }
            (Command::Integrations, _) => self.modal = Some(Modal::Integrations { offset: 0 }),
            (Command::Prompt, _) => self.modal = Some(Modal::Prompt(Prompt::default())),
            (Command::Worktrees, _) => {
                self.open_worktree_picker();
                return self.current_lists();
            }
            (Command::PreviousWorktree, _) => {
                if let Some(number) = self.previous_worktree() {
                    return Update::Repository(RepositoryRequest::Worktree(number));
                }
            }
            (Command::Choose, _) => {
                if let Some(number) = self.selected_worktree_number() {
                    self.modal = None;
                    return Update::Repository(RepositoryRequest::Worktree(number));
                }
            }
            (Command::OpenFolder, Argument::Text(value)) => {
                self.modal = None;
                return Update::Repository(RepositoryRequest::OpenFolder(value.into()));
            }
            (Command::OpenFolder, _) => {
                let mut prompt = Prompt::default();
                prompt.paste("open_folder ");
                self.modal = Some(Modal::Prompt(prompt));
            }
            (Command::Worktree, Argument::Text(value)) => {
                self.modal = None;
                return Update::Repository(RepositoryRequest::Worktree(
                    self.worktree_number(&value).expect("available worktree"),
                ));
            }
            (Command::Base, Argument::Text(value)) => {
                return Update::Repository(RepositoryRequest::Base(value));
            }
            (Command::Visual, _) => {
                self.carets.selection = None;
                self.mode = match self.mode {
                    Mode::Normal => Mode::Visual,
                    Mode::Visual => Mode::Normal,
                };
                self.review.clear_selection();
            }
            (Command::Zoom, _) => self.zoom = !self.zoom,
            (Command::InnerWord | Command::OuterWord, _) => {
                self.select_word(command == Command::OuterWord);
            }
            (
                Command::InnerFunction
                | Command::OuterFunction
                | Command::InnerHunk
                | Command::OuterHunk,
                _,
            ) => {
                let around = matches!(command, Command::OuterFunction | Command::OuterHunk);
                self.carets.selection = None;
                if self.explore.mode == super::explore::MajorMode::Explore {
                    self.select_explore_object(around);
                } else if let Some(view) = &self.repository {
                    let function =
                        matches!(command, Command::InnerFunction | Command::OuterFunction);
                    self.review.select_object(
                        &view.review,
                        function,
                        around,
                        self.caret_byte(Pane::Main),
                    );
                }
            }
            (Command::ReadingWrap, _) => self.settings.reading.wrap = !self.settings.reading.wrap,
            (Command::ReadingNumbers, _) => {
                self.settings.reading.relative_numbers = !self.settings.reading.relative_numbers
            }
            (Command::ReadingScrollLeft | Command::ReadingScrollRight, _) => {
                self.scroll_source_horizontal(command == Command::ReadingScrollRight);
            }
            (Command::ReadingRecenter, _) => self.recenter_source(),
            (Command::ReadingScrollUp | Command::ReadingScrollDown, _) => self
                .scroll_source_vertical(
                    self.focus,
                    if command == Command::ReadingScrollDown {
                        1
                    } else {
                        -1
                    },
                ),
            (Command::ReviewPeekSource, _) => {
                let byte = self.caret_byte(Pane::Main);
                if let Some((source, line)) = self.initial_context() {
                    self.install_context(source, line);
                    self.set_pane_caret_byte(Pane::Context, byte);
                }
            }
            (Command::ReviewGapExpand | Command::ReviewGapCollapse | Command::ReviewGapAll, _) => {
                if let Some(view) = &self.repository {
                    let action = match command {
                        Command::ReviewGapExpand => crate::review::GapAction::Expand,
                        Command::ReviewGapCollapse => crate::review::GapAction::Collapse,
                        _ => crate::review::GapAction::All,
                    };
                    self.review
                        .change_gap(&view.review, action, self.review_height());
                }
            }
            (Command::ReviewProjection, _) => self.paired_requested = !self.paired_requested,
            (Command::ReviewBaseColumn | Command::ReviewCurrentColumn, _) => {
                let side = if command == Command::ReviewBaseColumn {
                    Side::Base
                } else {
                    Side::Current
                };
                self.review.choose_column(side);
                self.mode = Mode::Normal;
            }
            (Command::ToggleSidebar, _) => self.toggle(Pane::Sidebar),
            (Command::ToggleContext, _) => self.toggle(Pane::Context),
            (Command::ToggleDrawer, _) => self.toggle(Pane::Drawer),
            (
                Command::FocusMain
                | Command::FocusSidebar
                | Command::FocusContext
                | Command::FocusDrawer,
                _,
            ) => {
                let focus = match command {
                    Command::FocusSidebar => Pane::Sidebar,
                    Command::FocusContext => Pane::Context,
                    Command::FocusDrawer => Pane::Drawer,
                    _ => Pane::Main,
                };
                if focus != self.focus {
                    return self.focus_pane(focus);
                }
            }
            (Command::Refresh, _) => return Update::Repository(RepositoryRequest::Refresh),
            (Command::UseKeys, Argument::Text(name)) => {
                let Ok(keys) = name.trim().parse::<crate::config::KeySet>() else {
                    self.key_notice = Some("Use classic or vim.".into());
                    return Update::Redraw;
                };
                return Update::RememberKeys(keys);
            }
            (Command::MouseToggle, _) => {
                self.settings.mouse.capture = !self.settings.mouse.capture;
                self.hits = HitMap::default();
                self.drag = None;
                return Update::MouseCapture(self.settings.mouse.capture);
            }
            (Command::ScreenReader, _) => {
                self.settings.screen_reader = !self.settings.screen_reader;
                self.hits = HitMap::default();
                self.drag = None;
                return Update::ScreenReader(self.settings.screen_reader);
            }
            (Command::DescribeLine, _) => self.key_notice = Some(self.describe_line()),
            (Command::ReloadConfig, _) => return Update::ReloadConfig,
            (Command::ReviewRow, Argument::Number(row)) => {
                self.focus = Pane::Main;
                self.review.select_row(row);
                self.mode = Mode::Normal;
                return Update::Redraw;
            }
            (Command::ReviewRange, Argument::Range(start, end)) => {
                self.focus = Pane::Main;
                if let Some(view) = &self.repository {
                    self.review.select_range(start, end, &view.review);
                }
                self.mode = Mode::Visual;
                return Update::Redraw;
            }
            (Command::ReviewScroll, Argument::Signed(delta)) => {
                self.review.scroll(delta, self.review_height());
                self.hits.clear_review_rows();
                return Update::Redraw;
            }
            (Command::ResizeSidebar, Argument::Number(width)) => {
                self.sidebar_size = Some(cell_size(width))
            }
            (Command::ResizeContext, Argument::Number(width)) => {
                self.context_size = Some(cell_size(width))
            }
            (Command::ResizeDrawer, Argument::Number(height)) => {
                self.drawer_size = Some(cell_size(height))
            }
            _ => return Update::Unchanged,
        }
        self.hits = HitMap::default();
        self.fit_review();
        self.fit_explore();
        Update::Redraw
    }

    fn close(&mut self, quit: bool) -> Update {
        if self.mode == Mode::Visual {
            self.clear_exact_selection();
        } else if self.focus != Pane::Main {
            self.toggle(self.focus);
        } else if self.zoom {
            self.zoom = false;
        } else {
            return if quit {
                Update::Quit
            } else {
                Update::Unchanged
            };
        }
        self.hits = HitMap::default();
        self.drag = None;
        self.fit_review();
        self.fit_explore();
        Update::Redraw
    }

    fn toggle(&mut self, pane: Pane) {
        if pane == Pane::Sidebar && self.focus != pane {
            // An open list gets the focus first, so one key always leads there.
            self.sidebar = true;
            self.focus_pane(pane);
            return;
        }
        let open = match pane {
            Pane::Main => return,
            Pane::Sidebar => &mut self.sidebar,
            Pane::Context => &mut self.context,
            Pane::Drawer => &mut self.drawer,
        };
        *open = !*open;
        let opened = *open;
        if opened
            && pane == Pane::Context
            && let Some((source, line)) = self.initial_context()
        {
            self.auxiliary.context = Some(source);
            self.auxiliary.context_line = line;
        }
        if self.focus == pane && !opened {
            self.focus = Pane::Main;
            self.zoom = false;
        } else if opened {
            self.zoom = false;
            self.focus = pane;
        }
    }
}

pub(super) fn review_motion(command: Command) -> Option<Motion> {
    Some(match command {
        Command::ReviewUp => Motion::Up,
        Command::ReviewDown => Motion::Down,
        Command::ReviewHalfUp => Motion::HalfUp,
        Command::ReviewHalfDown => Motion::HalfDown,
        Command::ReviewFirst => Motion::First,
        Command::ReviewLast => Motion::Last,
        Command::ReviewPreviousHunk => Motion::PreviousHunk,
        Command::ReviewNextHunk => Motion::NextHunk,
        Command::ReviewPreviousUnreviewed => Motion::PreviousUnreviewed,
        Command::ReviewNextUnreviewed => Motion::NextUnreviewed,
        Command::ReviewFileScope => Motion::FileScope,
        Command::ReviewToggleFold => Motion::ToggleFold,
        Command::ReviewFoldAll => Motion::FoldAll,
        Command::ReviewUnfoldAll => Motion::UnfoldAll,
        Command::ReviewAcceptHunk => Motion::AcceptHunk,
        Command::ReviewAcceptFile => Motion::AcceptFile,
        _ => return None,
    })
}

fn cell_size(value: usize) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}
