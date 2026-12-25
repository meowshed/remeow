// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{
    App, Modal, Mode, Pane, Update,
    directives::{Capture, Request},
    explore::{MajorMode, Navigation},
    reject,
};
use crate::{
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    packet::{LineRange, Side},
    review::{
        Side as ReviewSide,
        protection::{Entry, Status},
    },
};

impl App {
    pub(crate) fn protection_entries(&self) -> &[Entry] {
        self.repository
            .as_ref()
            .map_or(&[], |view| &view.protections)
    }

    pub(super) fn protection_available(&self, command: Command) -> Option<bool> {
        let entries = self.protection_entries();
        if let Some(selected) = self.protection_selection() {
            let present = entries.get(selected).is_some();
            return Some(match command {
                Command::Close
                | Command::Help
                | Command::Prompt
                | Command::ReviewUp
                | Command::ReviewDown
                | Command::Protections => true,
                Command::Choose
                | Command::InspectProtection
                | Command::ProtectionSource
                | Command::Unprotect => present,
                Command::RestoreRegion => present && self.reject_ticket.is_none(),
                _ => false,
            });
        }
        let can_start = matches!(self.modal, None | Some(Modal::Prompt(_)));
        match command {
            Command::Protections => Some(can_start && self.repository.is_some()),
            Command::Protect => {
                Some(can_start && self.repository.is_some() && self.focus == Pane::Main)
            }
            Command::ProtectionSource | Command::InspectProtection | Command::Unprotect => {
                Some(can_start && !entries.is_empty())
            }
            Command::RestoreRegion => {
                Some(can_start && !entries.is_empty() && self.reject_ticket.is_none())
            }
            _ => None,
        }
    }

    fn protection_selection(&self) -> Option<usize> {
        match self.modal {
            Some(Modal::Protections { selected } | Modal::ProtectionEvidence { selected, .. }) => {
                Some(selected)
            }
            _ => None,
        }
    }

    pub(super) fn selected_protection(&self, argument: &Argument) -> Option<&Entry> {
        let entries = self.protection_entries();
        if let Argument::Text(id) = argument {
            entries.iter().find(|entry| &entry.saved.region.id == id)
        } else {
            entries.get(self.protection_selection()?)
        }
    }

    fn capture_protection(&self) -> anyhow::Result<Capture> {
        use anyhow::Context as _;
        if self.explore.mode != MajorMode::Review || self.mode == Mode::Visual {
            return self.directive_capture().and_then(Capture::exact);
        }
        let cursor = self.review.cursor();
        let view = self.repository.as_ref().context("Open a workspace")?;
        let file = view
            .review
            .files
            .get(cursor.file)
            .context("Put the cursor on a changed line first.")?;
        let hunk = file
            .hunks
            .get(
                cursor
                    .row
                    .hunk()
                    .context("Put the cursor on a changed line first.")?,
            )
            .context("Put the cursor on a changed line first.")?;
        let changed = || {
            hunk.lines
                .iter()
                .filter(|line| line.base.is_none())
                .filter_map(|line| line.current)
        };
        let first = changed()
            .next()
            .context("Select current lines in Visual mode to protect this location")?;
        let last = changed().next_back().unwrap_or(first);
        let text = file
            .source_text(ReviewSide::Current)
            .context("Current source is unavailable")?;
        Capture::new(
            &file.path,
            Side::Current,
            "disk",
            text,
            LineRange {
                start: first + 1,
                end: last + 1,
            },
        )
        .and_then(Capture::exact)
    }

    /// Letters on the buttons of the lists.
    pub(super) fn findings_key(&mut self, key: KeyEvent) -> Option<Update> {
        if self.chord.is_some() || key.modifiers != KeyModifiers::NONE {
            return None;
        }
        let command = match (&self.modal, key.code) {
            (Some(Modal::Basket { rows, .. }), KeyCode::Char('p'))
                if rows.is_empty() && self.can_pin() =>
            {
                self.modal = None;
                Command::Pin
            }
            (Some(Modal::Basket { .. }), KeyCode::Char('x')) => Command::Unpin,
            (
                Some(Modal::Protections { .. } | Modal::ProtectionEvidence { .. }),
                KeyCode::Char('o'),
            ) => Command::ProtectionSource,
            (
                Some(Modal::Protections { .. } | Modal::ProtectionEvidence { .. }),
                KeyCode::Char('x'),
            ) => Command::Unprotect,
            (Some(Modal::ProtectionEvidence { .. }), KeyCode::Char('r')) => Command::RestoreRegion,
            (Some(Modal::Activity(_)), KeyCode::Char('x')) => Command::ActivityAcknowledge,
            (Some(Modal::Checks), KeyCode::Char('o')) => Command::LanguageDefinition,
            (Some(Modal::WorkspaceSession(_)), KeyCode::Char('x')) => Command::WorkspaceDetach,
            (Some(Modal::LanguagePreview { .. }), KeyCode::Char('n')) => {
                return Some(self.remember_language(false));
            }
            (Some(Modal::ConfigError { .. }), KeyCode::Char('r')) => {
                self.modal = None;
                Command::ReloadConfig
            }
            (Some(Modal::Directives { .. }), KeyCode::Char('d')) => Command::DirectiveResolve,
            (Some(Modal::Directives { .. }), KeyCode::Char('h')) => Command::DirectiveThread,
            (Some(Modal::Directives { .. }), KeyCode::Char('n')) => {
                return self.new_comment_here();
            }
            (Some(Modal::DirectiveHistory { .. }), KeyCode::Char('m')) => {
                Command::DirectiveReattach
            }
            // A draft is thrown away only with its own key.
            (Some(Modal::DiscardDraft(_)), KeyCode::Char('d')) => Command::Choose,
            (Some(Modal::DiscardDraft(_)), KeyCode::Enter) => Command::Close,
            _ => return None,
        };
        Some(self.invoke(Invocation::plain(command)))
    }

    /// A click on a row of these lists selects it first.
    pub(super) fn select_finding(&mut self, row: usize) -> bool {
        let (selected, count) = match &mut self.modal {
            Some(Modal::Basket { selected, rows }) => (selected, rows.len()),
            Some(Modal::Risk(panel)) => (&mut panel.selected, panel.rows.len()),
            Some(Modal::Markdown(picker)) => (&mut picker.selected, picker.rows.len()),
            Some(Modal::Protections { selected }) => (
                selected,
                self.repository
                    .as_ref()
                    .map_or(0, |view| view.protections.len()),
            ),
            _ => return false,
        };
        if row >= count {
            return false;
        }
        *selected = row;
        true
    }

    pub(super) fn protection_action(&mut self, action: &Invocation) -> Option<Update> {
        match action.command {
            Command::Protect => match self.capture_protection() {
                Ok(capture) => Some(Update::Directive(Request::Protect(Box::new(capture)))),
                Err(error) => {
                    self.directives.notice = Some(error.to_string());
                    Some(Update::Redraw)
                }
            },
            Command::Protections => {
                self.modal = Some(Modal::Protections { selected: 0 });
                Some(Update::Redraw)
            }
            Command::InspectProtection => {
                let entry = self.selected_protection(&action.argument)?;
                let selected = self
                    .protection_entries()
                    .iter()
                    .position(|candidate| candidate.saved.region.id == entry.saved.region.id)?;
                self.modal = Some(Modal::ProtectionEvidence {
                    selected,
                    offset: 0,
                });
                Some(Update::Redraw)
            }
            Command::Choose if matches!(self.modal, Some(Modal::Protections { .. })) => {
                let selected = self.protection_selection()?;
                self.modal = Some(Modal::ProtectionEvidence {
                    selected,
                    offset: 0,
                });
                Some(Update::Redraw)
            }
            Command::ReviewUp | Command::ReviewDown if self.protection_selection().is_some() => {
                let delta = if action.command == Command::ReviewUp {
                    -1
                } else {
                    1
                };
                let limit = self.protection_entries().len().saturating_sub(1);
                let evidence_limit = self
                    .selected_protection(&Argument::None)
                    .map_or(0, |entry| {
                        let before = entry
                            .saved
                            .region
                            .location
                            .excerpt
                            .as_deref()
                            .map_or(0, |text| text.lines().count());
                        let after = match &entry.status {
                            Status::Changed(Some(span)) => span.observed.lines().count(),
                            _ => 1,
                        };
                        // The headings and the lines above them.
                        before + after + 7
                    });
                match &mut self.modal {
                    Some(Modal::Protections { selected }) => {
                        *selected = selected.saturating_add_signed(delta).min(limit);
                    }
                    Some(Modal::ProtectionEvidence { offset, .. }) => {
                        *offset = offset.saturating_add_signed(delta).min(evidence_limit);
                    }
                    _ => return None,
                }
                Some(Update::Redraw)
            }
            Command::Unprotect => {
                let id = self
                    .selected_protection(&action.argument)?
                    .saved
                    .region
                    .id
                    .clone();
                self.modal = None;
                Some(Update::Directive(Request::Unprotect(id)))
            }
            Command::ProtectionSource | Command::Choose
                if self.selected_protection(&action.argument).is_some() =>
            {
                let entry = self.selected_protection(&action.argument)?;
                let original = &entry.saved.region.location;
                let path = original.path.to_native().ok()?;
                let line = match &entry.status {
                    Status::Verified(location) => location.range.map(|range| range.start),
                    Status::Changed(Some(span)) => Some(span.line),
                    _ => original.range.map(|range| range.start),
                };
                self.modal = None;
                Some(self.open_source(
                    path,
                    line.unwrap_or(1).saturating_sub(1) as usize,
                    Navigation::New,
                ))
            }
            Command::RestoreRegion => {
                let saved = self.selected_protection(&action.argument)?.saved.clone();
                let workspace = self.repository.as_ref()?.comparison.workspace.clone();
                self.reject_preview = None;
                self.modal = Some(Modal::Reject(reject::Dialog::Loading));
                Some(Update::Reject(Box::new(reject::Request::restore(
                    workspace, saved,
                ))))
            }
            _ => None,
        }
    }
}

impl App {
    pub(crate) fn protection_summary(&self) -> Option<String> {
        let entries = self.protection_entries();
        if entries.is_empty() {
            return None;
        }
        let changed = entries
            .iter()
            .filter(|entry| entry.status.changed())
            .count();
        let pending = self
            .repository
            .as_ref()
            .and_then(|view| view.watch.as_ref())
            .is_some_and(|watch| {
                entries.iter().any(|entry| {
                    entry
                        .saved
                        .region
                        .location
                        .path
                        .to_native()
                        .is_ok_and(|path| watch.monitor.might_affect(&path))
                })
            });
        let text = if changed != 0 {
            format!("Protected code changed ({changed})")
        } else if pending {
            "Checking the protected code…".into()
        } else {
            format!("Protected code ({})", entries.len())
        };
        Some(text)
    }
}
