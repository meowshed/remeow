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
    vcs::{Baseline, Workspace, checkpoint},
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

    pub(crate) fn comparison_options(&self) -> Vec<(String, Option<ComparisonAction>)> {
        let Some(view) = &self.repository else {
            return Vec::new();
        };
        let mut options = Vec::new();
        if !view.comparison.workspace.is_directory() {
            let backend = match view.comparison.workspace.id.backend.0.as_str() {
                "git" => "Git",
                "jj" => "Jujutsu",
                id => id,
            };
            options.push((
                if view.comparison.historical() {
                    "Return to live review".into()
                } else {
                    format!("{backend} base {}", view.git_base.label)
                },
                Some(if view.comparison.historical() {
                    ComparisonAction::ReturnLive
                } else {
                    ComparisonAction::Repository(RepositoryRequest::Git)
                }),
            ));
        }
        options.push((
            view.previous_handoff.map_or_else(
                || "Previous handoff · none".into(),
                |id| format!("Previous handoff · #{id}"),
            ),
            view.previous_handoff
                .map(|id| ComparisonAction::Repository(RepositoryRequest::Checkpoint(id))),
        ));
        options.extend(
            view.checkpoints
                .iter()
                .filter(|checkpoint| Some(checkpoint.id) != view.previous_handoff)
                .map(|checkpoint| {
                    (
                        format!("#{} · {}", checkpoint.id, checkpoint.label),
                        Some(ComparisonAction::Repository(RepositoryRequest::Checkpoint(
                            checkpoint.id,
                        ))),
                    )
                }),
        );
        if view.comparison.workspace.is_git() {
            use super::historical::Kind;
            options.extend([
                (
                    "Inspect a commit / parent…".into(),
                    Some(ComparisonAction::Historical(Kind::Commit)),
                ),
                (
                    "Compare two revisions…".into(),
                    Some(ComparisonAction::Historical(Kind::Range)),
                ),
                (
                    "Compare merge-base to target…".into(),
                    Some(ComparisonAction::Historical(Kind::MergeBase)),
                ),
            ]);
        }
        options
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
                    .is_some_and(|(_, action)| action.is_some()),
                _ => false,
            }),
            Some(Modal::CheckpointName(_)) => {
                Some(command == Command::Choose && self.checkpoint_ticket.is_none())
            }
            None | Some(Modal::Prompt(_)) => match command {
                Command::Compare | Command::CompareAgainst | Command::UseCheckpoint => {
                    Some(self.repository.is_some() && self.explore.mode == MajorMode::Review)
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
                    let action = self.comparison_options().get(*selected)?.1.clone()?;
                    self.modal = None;
                    match action {
                        ComparisonAction::Repository(request) => Update::Repository(request),
                        ComparisonAction::Historical(kind) => self.open_history(kind),
                        ComparisonAction::ReturnLive => Update::Repository(self.live_request()),
                    }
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
