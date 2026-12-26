// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio_util::sync::CancellationToken;

use super::{App, Modal, RepositoryRequest, Update, explore::MajorMode};
use crate::{
    config::{
        Command, Storage,
        invocation::{Argument, Invocation},
    },
    store::{DEFAULT_SESSION, Store},
    vcs::{Baseline, Workspace, checkpoint, counted, display_text},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Request {
    workspace: Workspace,
    base: Baseline,
    label: String,
}

impl Request {
    pub(crate) fn run(self, storage: Storage, cancel: &CancellationToken) -> anyhow::Result<i64> {
        let observed =
            checkpoint::capture(&self.workspace, &storage.scope, storage.capture, cancel)?;
        let mut store = Store::open_with_retention(&self.workspace, storage.retention)?;
        if store.session(DEFAULT_SESSION)?.is_none() {
            store.open_session(DEFAULT_SESSION, &self.base)?;
        }
        Ok(store
            .save_checkpoint(DEFAULT_SESSION, &observed, &self.label, storage.capture)?
            .snapshot
            .id)
    }
}

const LAST_REVIEW: &str = "My last review";

fn base_name(label: &str) -> &'static str {
    match label {
        "HEAD" | "@-" => "Last commit",
        _ => "Chosen base",
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ComparisonOption {
    pub(crate) label: String,
    pub(crate) detail: String,
    pub(crate) current: bool,
    pub(crate) action: Option<ComparisonAction>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ComparisonAction {
    Repository(RepositoryRequest),
    Historical(super::historical::Kind),
    ReturnLive,
}

impl App {
    pub(crate) fn finish_checkpoint(
        &mut self,
        ticket: crate::domain::Ticket,
        result: std::io::Result<i64>,
    ) -> bool {
        self.checkpoint_ticket = None;
        if ticket.workspace.session != self.repository_version.session {
            return false;
        }
        let captured = result.is_ok();
        self.checkpoint_notice = Some(match result {
            Ok(id) => format!("Captured checkpoint #{id}"),
            Err(error) => error.to_string(),
        });
        captured
    }

    /// What the current files can be compared with.
    pub(crate) fn comparison_options(&self) -> Vec<ComparisonOption> {
        let Some(view) = &self.repository else {
            return Vec::new();
        };
        let current = view.checkpoint.as_ref().map(|checkpoint| checkpoint.id);
        let historical = view.comparison.historical();
        let option = |label: &str, detail: String, action| ComparisonOption {
            label: label.into(),
            detail,
            current: false,
            action,
        };
        let mut options = Vec::new();
        if historical {
            options.push(option(
                "Back to the current files",
                String::new(),
                Some(ComparisonAction::ReturnLive),
            ));
        } else if !view.comparison.workspace.is_directory() {
            let mut last = option(
                base_name(&view.git_base.label),
                view.git_base.label.clone(),
                Some(ComparisonAction::Repository(RepositoryRequest::Git)),
            );
            last.current = current.is_none();
            options.push(last);
        }
        let checkpoint = |label: &str, detail: String, id: i64| ComparisonOption {
            label: label.into(),
            detail,
            current: current == Some(id) && !historical,
            action: Some(ComparisonAction::Repository(RepositoryRequest::Checkpoint(
                id,
            ))),
        };
        options.push(match view.previous_handoff {
            Some(id) => checkpoint(LAST_REVIEW, format!("checkpoint {id}"), id),
            None => option(LAST_REVIEW, "nothing sent yet".into(), None),
        });
        options.extend(
            view.checkpoints
                .iter()
                .filter(|entry| Some(entry.id) != view.previous_handoff)
                .map(|entry| {
                    checkpoint(
                        match entry.label.as_str() {
                            // The name that a sent review gives to its checkpoint.
                            "Handoff" => "Earlier review",
                            label => label,
                        },
                        format!("checkpoint {}", entry.id),
                        entry.id,
                    )
                }),
        );
        if view.comparison.workspace.is_git() {
            use super::historical::Kind;
            for (label, kind) in [
                ("A commit…", Kind::Commit),
                ("Two revisions…", Kind::Range),
                ("Where a branch began…", Kind::MergeBase),
            ] {
                options.push(option(
                    label,
                    String::new(),
                    Some(ComparisonAction::Historical(kind)),
                ));
            }
        }
        options
    }

    /// The comparison in the words of the interface.
    pub(crate) fn comparison_summary(&self) -> Vec<(&'static str, String)> {
        let Some(view) = &self.repository else {
            return Vec::new();
        };
        let label = display_text(&view.comparison.base.label);
        let from = match &view.checkpoint {
            Some(checkpoint) if Some(checkpoint.id) == view.previous_handoff => LAST_REVIEW.into(),
            Some(checkpoint)
                if checkpoint
                    .metadata
                    .as_ref()
                    .is_some_and(|saved| saved.label == super::rounds::FINISHED_REVIEW) =>
            {
                super::rounds::FINISHED_REVIEW.into()
            }
            Some(_) => format!("Checkpoint {label}"),
            None => match base_name(&view.comparison.base.label) {
                "Last commit" => "Last commit".into(),
                _ => label,
            },
        };
        let to: String = view.comparison.target.as_ref().map_or_else(
            || "files on disk".into(),
            |target| {
                let id = display_text(&target.id);
                id.chars().take(12).collect()
            },
        );
        let progress = self.review.progress();
        let mut rows = vec![("Comparing", format!("{from} → {to}"))];
        if let (_, Some(worktree)) = self.place() {
            rows.push(("Worktree", worktree));
        }
        rows.push((
            "Reviewed",
            format!(
                "{} of {} · {} of {}",
                progress.reviewed_files,
                counted(progress.files, "file"),
                progress.reviewed_hunks,
                counted(progress.hunks, "change")
            ),
        ));
        if progress.unavailable_files > 0 {
            rows.push(("Not read", counted(progress.unavailable_files, "file")));
        }
        rows
    }

    pub(super) fn comparison_key(&mut self, key: KeyEvent) -> Option<Update> {
        if self.chord.is_some() || key.modifiers != KeyModifiers::NONE {
            return None;
        }
        match (&mut self.modal, key.code) {
            (Some(Modal::ReviewInfo { open, offset }), KeyCode::Char('i')) => {
                *open = !*open;
                *offset = 0;
                Some(Update::Redraw)
            }
            (Some(Modal::CompareAgainst { .. }), KeyCode::Char('n')) => self
                .command_available(Command::CreateCheckpoint)
                .then(|| self.invoke(Invocation::plain(Command::CreateCheckpoint))),
            _ => None,
        }
    }

    pub(super) fn checkpoint_available(&self, command: Command) -> Option<bool> {
        if matches!(command, Command::Close | Command::Help) {
            return None;
        }
        match &self.modal {
            Some(Modal::CompareAgainst { selected }) => Some(match command {
                Command::ReviewUp
                | Command::ReviewDown
                | Command::CompareAgainst
                | Command::UseCheckpoint => true,
                Command::CreateCheckpoint => self.checkpoint_ticket.is_none(),
                Command::Choose => self
                    .comparison_options()
                    .get(*selected)
                    .is_some_and(|option| option.action.is_some()),
                _ => false,
            }),
            Some(Modal::ReviewInfo { .. }) if command == Command::Choose => {
                Some(self.explore.mode == MajorMode::Review)
            }
            Some(Modal::CheckpointName(_)) => {
                Some(command == Command::Choose && self.checkpoint_ticket.is_none())
            }
            None | Some(Modal::Prompt(_)) => match command {
                Command::Compare | Command::CompareAgainst | Command::UseCheckpoint => {
                    Some(self.repository.is_some())
                }
                Command::CreateCheckpoint => {
                    Some(self.repository.is_some() && self.checkpoint_ticket.is_none())
                }
                _ => None,
            },
            _ => None,
        }
    }

    pub(super) fn checkpoint_action(&mut self, action: &Invocation) -> Option<Update> {
        let view = self.repository.as_ref()?;
        let whole = self.explore.mode == MajorMode::Explore;
        let update = match action.command {
            Command::Compare => {
                if self.historical() {
                    return Some(Update::Repository(self.live_request()));
                }
                let current = view.checkpoint.as_ref().map(|checkpoint| checkpoint.id);
                let request = if current.is_some() && !view.comparison.workspace.is_directory() {
                    RepositoryRequest::Git
                } else if let Some(id) = view
                    .previous_handoff
                    .filter(|id| Some(*id) != current)
                    .or_else(|| {
                        view.checkpoints
                            .iter()
                            .find(|checkpoint| Some(checkpoint.id) != current)
                            .map(|checkpoint| checkpoint.id)
                    })
                {
                    RepositoryRequest::Checkpoint(id)
                } else {
                    self.modal = Some(Modal::CompareAgainst { selected: 0 });
                    return Some(Update::Redraw);
                };
                Update::Repository(request)
            }
            Command::CompareAgainst => {
                self.modal = Some(Modal::CompareAgainst { selected: 0 });
                Update::Redraw
            }
            Command::UseCheckpoint => {
                let Argument::Text(selection) = &action.argument else {
                    return None;
                };
                let request = if selection == "base"
                    || (selection == "git" && view.comparison.workspace.is_git())
                {
                    (!view.comparison.workspace.is_directory()).then_some(RepositoryRequest::Git)
                } else {
                    selection
                        .parse::<i64>()
                        .ok()
                        .filter(|id| view.checkpoints.iter().any(|entry| entry.id == *id))
                        .map(RepositoryRequest::Checkpoint)
                };
                let Some(request) = request else {
                    self.checkpoint_notice =
                        Some("Choose a retained snapshot from :compare_against".to_owned());
                    return Some(Update::Redraw);
                };
                self.modal = None;
                self.explore.mode = MajorMode::Review;
                Update::Repository(request)
            }
            Command::CreateCheckpoint => {
                if let Argument::Text(label) = &action.argument {
                    self.queue_checkpoint(label.clone())?
                } else {
                    self.modal = Some(Modal::CheckpointName(String::new()));
                    Update::Redraw
                }
            }
            Command::Choose => match &self.modal {
                Some(Modal::CompareAgainst { selected }) => {
                    let index = match action.argument {
                        Argument::Number(row) => row.checked_sub(1)?,
                        _ => *selected,
                    };
                    let action = self.comparison_options().get(index)?.action.clone()?;
                    self.modal = None;
                    match action {
                        ComparisonAction::Repository(request) => Update::Repository(request),
                        ComparisonAction::Historical(kind) => self.open_history(kind),
                        ComparisonAction::ReturnLive => Update::Repository(self.live_request()),
                    }
                }
                Some(Modal::ReviewInfo { .. }) => {
                    self.modal = Some(Modal::CompareAgainst { selected: 0 });
                    Update::Redraw
                }
                Some(Modal::CheckpointName(name)) => self.queue_checkpoint(name.clone())?,
                _ => return None,
            },
            Command::ReviewUp | Command::ReviewDown => {
                let last = self.comparison_options().len().saturating_sub(1);
                let Some(Modal::CompareAgainst { selected }) = &mut self.modal else {
                    return None;
                };
                *selected = if action.command == Command::ReviewUp {
                    selected.saturating_sub(1)
                } else {
                    selected.saturating_add(1).min(last)
                };
                Update::Redraw
            }
            _ => return None,
        };
        // A comparison is shown in the review.
        if whole && matches!(update, Update::Repository(_)) {
            self.explore.mode = MajorMode::Review;
        }
        Some(update)
    }

    fn queue_checkpoint(&mut self, label: String) -> Option<Update> {
        let view = self.repository.as_ref()?;
        let request = Request {
            workspace: view.comparison.workspace.clone(),
            base: view.git_base.clone(),
            label: if label.trim().is_empty() {
                "Manual checkpoint".into()
            } else {
                label.trim().into()
            },
        };
        self.modal = None;
        self.checkpoint_notice = Some("Capturing checkpoint…".into());
        Some(Update::Checkpoint(Box::new(request)))
    }

    pub(super) fn checkpoint_text(&mut self, key: KeyEvent) -> Option<Update> {
        let Some(Modal::CheckpointName(name)) = &mut self.modal else {
            return None;
        };
        match key.code {
            KeyCode::Backspace => {
                name.pop();
            }
            KeyCode::Char(ch)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::ALT | KeyModifiers::CONTROL) =>
            {
                append_name(name, ch.encode_utf8(&mut [0; 4]))
            }
            _ => return None,
        }
        Some(Update::Redraw)
    }
}

pub(super) fn append_name(name: &mut String, paste: &str) {
    for ch in paste.chars().filter(|ch| !ch.is_control()) {
        if name.len() + ch.len_utf8() > 128 {
            break;
        }
        name.push(ch);
    }
}
