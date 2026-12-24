// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::ops::Range;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{App, Modal, Update};
use crate::config::{
    Command,
    invocation::{Invocation, quote, words},
};

const LIMIT: usize = 4096;
const MAX_SUGGESTIONS: usize = 64;

#[derive(Debug, Default, Eq, PartialEq)]
pub struct Prompt {
    pub(crate) text: String,
    pub(crate) cursor: usize,
    pub(crate) error: Option<String>,
    pub(crate) completion: Option<Completion>,
    pub(crate) return_to: Option<Box<Modal>>,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Completion {
    pub(crate) items: Vec<Suggestion>,
    pub(crate) selected: usize,
    span: Range<usize>,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Suggestion {
    pub(crate) value: String,
    pub(crate) detail: String,
}

impl Prompt {
    pub(crate) fn paste(&mut self, text: &str) {
        let mut inserted = String::new();
        for ch in text.chars().filter(|ch| !ch.is_control()) {
            if self.text.len() + inserted.len() + ch.len_utf8() > LIMIT {
                break;
            }
            inserted.push(ch);
        }
        self.text.insert_str(self.cursor, &inserted);
        self.cursor += inserted.len();
        self.clear();
    }

    fn clear(&mut self) {
        self.completion = None;
        self.error = None;
    }

    pub(super) fn edit(&mut self, key: KeyEvent) -> bool {
        let previous = || {
            self.text[..self.cursor]
                .char_indices()
                .next_back()
                .map(|(index, _)| index)
        };
        let next = || {
            self.text[self.cursor..]
                .chars()
                .next()
                .map(|ch| self.cursor + ch.len_utf8())
        };
        match key.code {
            KeyCode::Left => self.cursor = previous().unwrap_or(0),
            KeyCode::Right => self.cursor = next().unwrap_or(self.text.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            KeyCode::Backspace => {
                if let Some(start) = previous() {
                    self.text.drain(start..self.cursor);
                    self.cursor = start;
                }
            }
            KeyCode::Delete => {
                if let Some(end) = next() {
                    self.text.drain(self.cursor..end);
                }
            }
            KeyCode::Char(ch)
                if matches!(key.modifiers, KeyModifiers::NONE | KeyModifiers::SHIFT)
                    && !ch.is_control() =>
            {
                let mut bytes = [0; 4];
                self.paste(ch.encode_utf8(&mut bytes));
                return true;
            }
            _ => return false,
        }
        self.clear();
        true
    }

    fn apply_completion(&mut self) {
        let Some(menu) = &mut self.completion else {
            return;
        };
        let value = quote(&menu.items[menu.selected].value);
        if self.text.len() - menu.span.len() + value.len() > LIMIT {
            self.completion = None;
            return;
        }
        self.text.replace_range(menu.span.clone(), &value);
        self.cursor = menu.span.start + value.len();
        menu.span.end = self.cursor;
        self.error = None;
    }
}

impl App {
    pub(super) fn prompt_input(&mut self, key: KeyEvent) -> Update {
        let Some(Modal::Prompt(prompt)) = &self.modal else {
            return Update::Unchanged;
        };
        match key.code {
            KeyCode::Esc => return self.invoke(Invocation::plain(Command::Cancel)),
            KeyCode::Enter => {
                let parsed = Invocation::parse(&prompt.text);
                if let Ok(ref action) = parsed {
                    if prompt.return_to.is_some() {
                        let Some(Modal::Prompt(mut prompt)) = self.modal.take() else {
                            unreachable!()
                        };
                        self.modal = prompt.return_to.take().map(|previous| *previous);
                        if self.action_available(action) {
                            return self.invoke(parsed.expect("parsed command"));
                        }
                        prompt.return_to = self.modal.take().map(Box::new);
                        self.modal = Some(Modal::Prompt(prompt));
                    } else if self.action_available(action) {
                        self.modal = None;
                        return self.invoke(parsed.expect("parsed command"));
                    }
                }
                if let Some(Modal::Prompt(prompt)) = &mut self.modal {
                    prompt.error = Some(match parsed {
                        Ok(_) => "Command unavailable here".into(),
                        Err(error) => error.to_string(),
                    });
                    prompt.completion = None;
                }
                return Update::Redraw;
            }
            KeyCode::Tab | KeyCode::BackTab => {
                let new = prompt
                    .completion
                    .is_none()
                    .then(|| self.complete(prompt))
                    .flatten();
                let Some(Modal::Prompt(prompt)) = &mut self.modal else {
                    unreachable!()
                };
                if let Some(menu) = &mut prompt.completion {
                    let len = menu.items.len();
                    menu.selected = if key.code == KeyCode::BackTab {
                        (menu.selected + len - 1) % len
                    } else {
                        (menu.selected + 1) % len
                    };
                } else {
                    prompt.completion = new;
                    if key.code == KeyCode::BackTab
                        && let Some(menu) = &mut prompt.completion
                    {
                        menu.selected = menu.items.len() - 1;
                    }
                }
                prompt.apply_completion();
                return Update::Redraw;
            }
            _ => {}
        }
        if let Some(Modal::Prompt(prompt)) = &mut self.modal
            && prompt.edit(key)
        {
            return Update::Redraw;
        }
        Update::Unchanged
    }

    fn complete(&self, prompt: &Prompt) -> Option<Completion> {
        let tokens = words(&prompt.text, true).ok()?;
        let cursor = prompt.cursor;
        let active = tokens
            .iter()
            .position(|word| word.span.start <= cursor && cursor <= word.span.end);
        let index = active.unwrap_or_else(|| tokens.partition_point(|word| word.span.end < cursor));
        let span = active.map_or(cursor..cursor, |index| tokens[index].span.clone());
        let prefix = words(&prompt.text[span.start..cursor], true)
            .ok()?
            .pop()
            .map_or_else(String::new, |word| word.value);
        let mut items = if index == 0 {
            Command::all()
                .filter(|command| self.command_available(*command))
                .map(|command| Suggestion {
                    value: command.name().into(),
                    detail: command.label().into(),
                })
                .collect()
        } else if index == 1 {
            match Command::parse(&tokens.first()?.value).ok()? {
                Command::Directive
                | Command::DirectiveResolve
                | Command::DirectiveReattach
                | Command::DirectiveThread => self
                    .directives
                    .entries
                    .iter()
                    .map(|entry| &entry.saved.directive.id)
                    .filter(|id| id.starts_with(&prefix))
                    .take(MAX_SUGGESTIONS)
                    .map(|id| Suggestion {
                        value: id.clone(),
                        detail: "Directive ID".into(),
                    })
                    .collect(),
                Command::Unprotect
                | Command::RestoreRegion
                | Command::ProtectionSource
                | Command::InspectProtection => self
                    .protection_entries()
                    .iter()
                    .filter(|entry| entry.saved.region.id.starts_with(&prefix))
                    .take(MAX_SUGGESTIONS)
                    .map(|entry| Suggestion {
                        value: entry.saved.region.id.clone(),
                        detail: entry.saved.region.location.path.display(),
                    })
                    .collect(),
                Command::OpenSource | Command::OpenContext => self
                    .repository
                    .as_ref()?
                    .files
                    .iter()
                    .filter_map(|path| path.to_str())
                    .filter(|value| value.starts_with(&prefix))
                    .take(MAX_SUGGESTIONS)
                    .map(|value| Suggestion {
                        value: value.into(),
                        detail: "Repository source".into(),
                    })
                    .collect(),
                Command::Base => {
                    let mut refs = vec!["HEAD".to_owned()];
                    if let Some(view) = &self.repository
                        && view.review.generation.session == self.repository_version.session
                    {
                        refs.extend(view.refs.iter().cloned());
                    }
                    refs.into_iter()
                        .map(|value| Suggestion {
                            value,
                            detail: "Git revision".into(),
                        })
                        .collect()
                }
                Command::UseCheckpoint => self
                    .comparison_options()
                    .into_iter()
                    .filter_map(|(detail, request)| {
                        let value = match request? {
                            crate::app::RepositoryRequest::Git => "git".to_owned(),
                            crate::app::RepositoryRequest::Checkpoint(id) => id.to_string(),
                            _ => return None,
                        };
                        Some(Suggestion { value, detail })
                    })
                    .collect(),
                Command::Worktree => self
                    .repository
                    .as_ref()
                    .filter(|view| view.review.generation == self.repository_version)?
                    .worktrees
                    .iter()
                    .enumerate()
                    .filter(|(_, entry)| entry.available)
                    .flat_map(|(index, entry)| {
                        let display = crate::vcs::display_path(&entry.root);
                        let mut items = vec![Suggestion {
                            value: (index + 1).to_string(),
                            detail: display,
                        }];
                        if let Some(branch) = entry
                            .branch
                            .as_deref()
                            .and_then(|branch| branch.strip_prefix("refs/heads/"))
                            && self.worktree_number(branch) == Some(index + 1)
                        {
                            items.push(Suggestion {
                                value: branch.to_owned(),
                                detail: crate::vcs::display_path(&entry.root),
                            });
                        }
                        if let Some(path) = entry.root.to_str() {
                            items.push(Suggestion {
                                value: path.into(),
                                detail: "Worktree path".into(),
                            });
                        }
                        items
                    })
                    .collect(),
                _ => Vec::new(),
            }
        } else {
            Vec::new()
        };
        items.retain(|candidate| candidate.value.starts_with(&prefix));
        items.sort_by(|left, right| left.value.cmp(&right.value));
        items.dedup_by(|left, right| left.value == right.value);
        items.truncate(MAX_SUGGESTIONS);
        (!items.is_empty()).then_some(Completion {
            items,
            span,
            selected: 0,
        })
    }
}
