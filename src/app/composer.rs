// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{collections::VecDeque, ops::Range};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_segmentation::UnicodeSegmentation;

use crate::packet::MAX_INSTRUCTION_BYTES;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RetainedDraft {
    pub(crate) key: String,
    pub(crate) payload: String,
}

impl RetainedDraft {
    pub(crate) fn remove(&self, workspace: &crate::vcs::Workspace) -> anyhow::Result<()> {
        crate::store::Store::open(workspace)?.discard_draft(&self.key, &self.payload)
    }
}

/// The scopes of comments start with this.
const COMMENT_DRAFTS: &str = "directive:";

/// The text of a kept draft of any kind.
pub(crate) fn saved_text(payload: &str) -> Option<String> {
    serde_json::from_str::<SavedBody>(payload)
        .ok()
        .map(|saved| saved.body)
}

/// New comments that were kept, with their places. Kept edits of a saved
/// comment are found through that comment.
pub(super) fn kept_comments(
    store: &crate::store::Store,
) -> anyhow::Result<Vec<super::directives::Draft>> {
    let mut drafts = Vec::new();
    for (key, payload) in store.retained_drafts(COMMENT_DRAFTS)? {
        // A record from another version is still found when its line is opened.
        let Ok(saved) = serde_json::from_str::<SavedBody>(&payload) else {
            continue;
        };
        if let Some(capture) = saved.capture {
            let mut draft = super::directives::Draft::new(capture);
            draft.instruction = saved.body;
            draft.kind = saved.kind.unwrap_or(draft.kind);
            draft.editor.retained = Some(RetainedDraft { key, payload });
            drafts.push(draft);
        }
    }
    Ok(drafts)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedBody {
    body: String,
    kind: Option<crate::packet::DirectiveKind>,
    options: Option<[bool; 3]>,
    task_fields: Option<[String; 3]>,
    #[serde(default)]
    carried_pins: Vec<crate::packet::Pin>,
    /// Where a new comment belongs, so that its line can be found again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    capture: Option<super::directives::Capture>,
}

/// Editing state for a human-authored body. The caller retains ownership of
/// the body and its publication scope.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Composer {
    cursor: Option<usize>,
    anchor: Option<usize>,
    undo: VecDeque<(String, usize, Option<usize>)>,
    column: Option<usize>,
    pub(crate) retained: Option<RetainedDraft>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Text {
    pub(crate) body: String,
    pub(crate) editor: Composer,
}

impl std::ops::Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        &self.body
    }
}

impl Composer {
    pub(crate) fn cursor(&self, body: &str) -> usize {
        self.cursor.unwrap_or(body.len()).min(body.len())
    }

    pub(crate) fn selection(&self, body: &str) -> Option<Range<usize>> {
        let cursor = self.cursor(body);
        self.anchor
            .filter(|anchor| *anchor != cursor)
            .map(|anchor| {
                let anchor = anchor.min(body.len());
                anchor.min(cursor)..anchor.max(cursor)
            })
    }

    fn remember(&mut self, body: &str) {
        if self.undo.len() == 32 {
            self.undo.pop_front();
        }
        self.undo
            .push_back((body.to_owned(), self.cursor(body), self.anchor));
    }

    pub(crate) fn replace(&mut self, body: &mut String, range: Range<usize>, value: &str) {
        if range.is_empty() && value.is_empty() {
            return;
        }
        self.remember(body);
        body.replace_range(range.clone(), value);
        let end = range.start + value.len();
        // Joining a combining sequence can change the grapheme boundary at
        // the insertion point. Move to the first complete boundary after it.
        self.cursor = Some(
            boundaries(body)
                .find(|index| *index >= end)
                .unwrap_or(body.len()),
        );
        self.anchor = None;
        self.column = None;
    }

    pub(crate) fn paste(&mut self, body: &mut String, value: &str) {
        self.paste_mode(body, value, MAX_INSTRUCTION_BYTES, true);
    }

    pub(crate) fn paste_single(&mut self, body: &mut String, value: &str, limit: usize) {
        self.paste_mode(body, value, limit, false);
    }

    fn paste_mode(&mut self, body: &mut String, value: &str, limit: usize, multiline: bool) {
        let cursor = self.cursor(body);
        let range = self.selection(body).unwrap_or(cursor..cursor);
        let remaining = limit.saturating_sub(body.len() - range.len());
        let clean: String = value
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .chars()
            .filter(|ch| !ch.is_control() || (multiline && matches!(ch, '\n' | '\t')))
            .collect();
        let length = boundaries(&clean)
            .take_while(|byte| *byte <= remaining)
            .last()
            .unwrap_or(0);
        if length > 0 {
            self.replace(body, range, &clean[..length]);
        }
    }

    pub(crate) fn edit(&mut self, body: &mut String, key: KeyEvent) -> bool {
        self.edit_mode(body, key, MAX_INSTRUCTION_BYTES, true)
    }

    pub(crate) fn edit_single(&mut self, body: &mut String, key: KeyEvent, limit: usize) -> bool {
        self.edit_mode(body, key, limit, false)
    }

    fn edit_mode(
        &mut self,
        body: &mut String,
        key: KeyEvent,
        limit: usize,
        multiline: bool,
    ) -> bool {
        let cursor = self.cursor(body);
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let newline = (key.code == KeyCode::Enter && (alt || shift))
            || (key.code == KeyCode::Char('j') && control);
        if newline && multiline {
            self.paste_mode(body, "\n", limit, true);
            return true;
        }
        if control && key.code == KeyCode::Char('z') {
            if let Some((previous, cursor, anchor)) = self.undo.pop_back() {
                *body = previous;
                self.cursor = Some(cursor);
                self.anchor = anchor;
                self.column = None;
            }
            return true;
        }
        if control && key.code == KeyCode::Char('a') {
            self.anchor = Some(0);
            self.cursor = Some(body.len());
            return true;
        }
        if control && key.code == KeyCode::Char('u') {
            self.replace(body, 0..body.len(), "");
            return true;
        }
        let previous = boundaries(body)
            .take_while(|byte| *byte < cursor)
            .last()
            .unwrap_or(0);
        let next = boundaries(body)
            .find(|byte| *byte > cursor)
            .unwrap_or(body.len());
        if !control && !alt {
            match key.code {
                KeyCode::Char(ch) if !ch.is_control() => {
                    self.paste_mode(body, ch.encode_utf8(&mut [0; 4]), limit, multiline);
                    return true;
                }
                KeyCode::Backspace | KeyCode::Delete => {
                    let range = self.selection(body).unwrap_or_else(|| {
                        if key.code == KeyCode::Backspace {
                            previous..cursor
                        } else {
                            cursor..next
                        }
                    });
                    self.replace(body, range, "");
                    return true;
                }
                _ => {}
            }
        }
        if alt {
            return false;
        }
        let start = body[..cursor].rfind('\n').map_or(0, |index| index + 1);
        let end = body[cursor..]
            .find('\n')
            .map_or(body.len(), |index| cursor + index);
        let target = match key.code {
            KeyCode::Left if control => body
                .split_word_bound_indices()
                .map(|(index, _)| index)
                .take_while(|index| *index < cursor)
                .last()
                .unwrap_or(0),
            KeyCode::Right if control => body
                .split_word_bound_indices()
                .map(|(index, _)| index)
                .find(|index| *index > cursor)
                .unwrap_or(body.len()),
            KeyCode::Left => self
                .selection(body)
                .filter(|_| !shift)
                .map_or(previous, |range| range.start),
            KeyCode::Right => self
                .selection(body)
                .filter(|_| !shift)
                .map_or(next, |range| range.end),
            KeyCode::Home => {
                if control {
                    0
                } else {
                    start
                }
            }
            KeyCode::End => {
                if control {
                    body.len()
                } else {
                    end
                }
            }
            KeyCode::Up | KeyCode::Down if multiline => {
                let column = *self
                    .column
                    .get_or_insert_with(|| body[start..cursor].graphemes(true).count());
                let range = if key.code == KeyCode::Up && start > 0 {
                    let prior_end = start - 1;
                    let prior_start = body[..prior_end].rfind('\n').map_or(0, |index| index + 1);
                    prior_start..prior_end
                } else if key.code == KeyCode::Down && end < body.len() {
                    let next_start = end + 1;
                    let next_end = body[next_start..]
                        .find('\n')
                        .map_or(body.len(), |index| next_start + index);
                    next_start..next_end
                } else {
                    start..end
                };
                range.start
                    + boundaries(&body[range.clone()])
                        .nth(column)
                        .unwrap_or(range.len())
            }
            _ => return false,
        };
        if shift {
            self.anchor.get_or_insert(cursor);
        } else {
            self.anchor = None;
        }
        if !matches!(key.code, KeyCode::Up | KeyCode::Down) {
            self.column = None;
        }
        let target = if target < cursor {
            boundaries(body)
                .take_while(|byte| *byte <= target)
                .last()
                .unwrap_or(0)
        } else {
            boundaries(body)
                .find(|byte| *byte >= target)
                .unwrap_or(body.len())
        };
        self.cursor = Some(target);
        true
    }
}

fn boundaries(text: &str) -> impl Iterator<Item = usize> {
    text.grapheme_indices(true)
        .map(|(index, _)| index)
        .chain(std::iter::once(text.len()))
}

pub(crate) struct ExternalDraft {
    path: tempfile::TempPath,
    scope: String,
    workspace: std::path::PathBuf,
    original: String,
}

impl std::fmt::Debug for ExternalDraft {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ExternalDraft")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl super::App {
    pub(super) fn draft_scope(&self) -> Option<String> {
        use super::{Modal, conversations, handoff, worktree_tasks};
        let _ = self.repository.as_ref()?;
        let local = match &self.modal {
            Some(Modal::DirectiveDraft(draft)) => {
                // The version changes with every decision about the comment.
                if let Some(id) = draft.id() {
                    format!("{COMMENT_DRAFTS}{id}")
                } else {
                    let location = &draft.capture()?.location;
                    let bytes = serde_json::to_vec(location).ok()?;
                    format!("{COMMENT_DRAFTS}{}", blake3::hash(&bytes))
                }
            }
            Some(Modal::Conversation(conversations::Dialog::Thread {
                id, draft: Some(_), ..
            })) if self.chat.effect.is_none() => format!("thread:{id}"),
            Some(Modal::Handoff(handoff::Dialog::Draft(draft))) => {
                format!("handoff:{:?}", draft.intent)
            }
            Some(Modal::Launch(super::launch::Dialog::Start(form))) if form.with_task => {
                "start-agent".into()
            }
            Some(Modal::WorktreeTask(worktree_tasks::Dialog::Draft(form))) => {
                form.issue.as_ref().map_or_else(
                    || {
                        if form.with_task {
                            "worktree-task".to_owned()
                        } else {
                            "worktree".to_owned()
                        }
                    },
                    |issue| {
                        format!(
                            "worktree-task:{}",
                            blake3::hash(&serde_json::to_vec(&issue.task.key).unwrap_or_default())
                        )
                    },
                )
            }
            _ => return None,
        };
        Some(local)
    }

    fn draft_body(&self) -> Option<(&str, &Composer)> {
        use super::{Modal, conversations, handoff, worktree_tasks};
        match &self.modal {
            Some(Modal::DirectiveDraft(draft)) => Some((&draft.instruction, &draft.editor)),
            Some(Modal::Conversation(conversations::Dialog::Thread {
                draft: Some(draft), ..
            })) if self.chat.effect.is_none() => Some((&draft.body, &draft.editor)),
            Some(Modal::Handoff(handoff::Dialog::Draft(draft))) => {
                Some((&draft.instruction, &draft.editor))
            }
            Some(Modal::Launch(super::launch::Dialog::Start(form))) if form.with_task => {
                Some((&form.task, &form.editor))
            }
            Some(Modal::WorktreeTask(worktree_tasks::Dialog::Draft(form))) => {
                Some((&form.fields[3], &form.goal_editor))
            }
            _ => None,
        }
    }

    fn draft_body_mut(&mut self) -> Option<(&mut String, &mut Composer)> {
        use super::{Modal, conversations, handoff, worktree_tasks};
        match &mut self.modal {
            Some(Modal::DirectiveDraft(draft)) => Some((&mut draft.instruction, &mut draft.editor)),
            Some(Modal::Conversation(conversations::Dialog::Thread {
                draft: Some(draft), ..
            })) if self.chat.effect.is_none() => Some((&mut draft.body, &mut draft.editor)),
            Some(Modal::Handoff(handoff::Dialog::Draft(draft))) => {
                Some((&mut draft.draft.instruction, &mut draft.editor))
            }
            Some(Modal::Launch(super::launch::Dialog::Start(form))) if form.with_task => {
                Some((&mut form.task, &mut form.editor))
            }
            Some(Modal::WorktreeTask(worktree_tasks::Dialog::Draft(form))) => {
                form.dirty = true;
                Some((&mut form.fields[3], &mut form.goal_editor))
            }
            _ => None,
        }
    }

    pub(super) fn external_draft_pending(&self) -> bool {
        self.external_draft.as_ref().is_some_and(|draft| {
            self.draft_scope().as_ref() == Some(&draft.scope)
                && self
                    .repository
                    .as_ref()
                    .is_some_and(|view| view.comparison.workspace.root == draft.workspace)
        })
    }

    pub(super) fn composer_key(&mut self, key: KeyEvent) -> Option<super::Update> {
        if key.modifiers != KeyModifiers::CONTROL
            || self.draft_body().is_none()
            || matches!(&self.modal, Some(super::Modal::WorktreeTask(super::worktree_tasks::Dialog::Draft(form))) if !form.with_task || form.selected != 3)
        {
            return None;
        }
        match key.code {
            KeyCode::Char('e') => Some(self.open_draft_editor()),
            KeyCode::Char('r') => {
                self.import_external_draft();
                Some(super::Update::Redraw)
            }
            _ => None,
        }
    }

    fn open_draft_editor(&mut self) -> super::Update {
        use std::io::Write;
        let Some(scope) = self.draft_scope() else {
            return super::Update::Unchanged;
        };
        if self.editor_ticket.is_some() {
            self.composer_notice = Some("Editor launch is pending".into());
            return super::Update::Redraw;
        }
        let Some((body, editor)) = self.draft_body() else {
            return super::Update::Unchanged;
        };
        let workspace = self
            .repository
            .as_ref()
            .unwrap()
            .comparison
            .workspace
            .clone();
        let cursor = editor.cursor(body);
        let line = body[..cursor].bytes().filter(|byte| *byte == b'\n').count();
        let byte = body[..cursor].rsplit('\n').next().unwrap_or_default().len();
        let body = body.to_owned();
        let result = (|| -> anyhow::Result<_> {
            if let Some(existing) = &self.external_draft {
                anyhow::ensure!(
                    existing.scope == scope
                        && existing.workspace == workspace.root
                        && existing.original == body,
                    "Import the previous draft before opening another editor"
                );
                return Ok(existing.path.to_path_buf());
            }
            let mut file = tempfile::Builder::new()
                .prefix("remeow-draft-")
                .suffix(".md")
                .tempfile()?;
            file.write_all(body.as_bytes())?;
            file.as_file().sync_all()?;
            let path = file.into_temp_path();
            let absolute = path.to_path_buf();
            self.external_draft = Some(ExternalDraft {
                path,
                scope,
                workspace: workspace.root.clone(),
                original: body,
            });
            Ok(absolute)
        })();
        match result {
            Ok(path) => {
                self.composer_notice = Some("External draft · Ctrl-r import saved text".into());
                super::Update::Editor(super::explore::EditorRequest {
                    workspace,
                    path,
                    line,
                    byte,
                    draft: true,
                })
            }
            Err(error) => {
                self.composer_notice = Some(error.to_string());
                super::Update::Redraw
            }
        }
    }

    pub(crate) fn import_external_draft(&mut self) {
        if self.editor_ticket.is_some() {
            self.composer_notice = Some("Wait for the editor launch before importing".into());
            return;
        }
        let result = (|| -> anyhow::Result<Option<String>> {
            let Some(draft) = &self.external_draft else {
                return Ok(None);
            };
            anyhow::ensure!(
                self.draft_scope().as_ref() == Some(&draft.scope)
                    && self
                        .repository
                        .as_ref()
                        .is_some_and(|view| view.comparison.workspace.root == draft.workspace),
                "Return to the original composer before importing"
            );
            let (body, _) = self.draft_body().unwrap();
            anyhow::ensure!(
                body == draft.original,
                "Local draft changed; undo those edits before importing the saved file"
            );
            let metadata = std::fs::symlink_metadata(&draft.path)?;
            anyhow::ensure!(
                metadata.is_file() && metadata.len() <= MAX_INSTRUCTION_BYTES as u64,
                "Edited draft must be a regular UTF-8 file of at most 16 KiB"
            );
            let body = std::fs::read_to_string(&draft.path)?;
            anyhow::ensure!(
                !body
                    .chars()
                    .any(|ch| ch.is_control() && !matches!(ch, '\r' | '\n' | '\t')),
                "Edited draft contains unsupported control characters"
            );
            Ok(Some(body.replace("\r\n", "\n").replace('\r', "\n")))
        })();
        match result {
            Ok(Some(value)) => {
                let (body, editor) = self.draft_body_mut().unwrap();
                if *body == value {
                    self.composer_notice = Some("External draft unchanged".into());
                } else {
                    editor.replace(body, 0..body.len(), &value);
                    self.composer_notice = Some("Imported saved draft".into());
                }
                self.external_draft = None;
            }
            Ok(None) => self.composer_notice = Some("No external draft to import".into()),
            Err(error) => self.composer_notice = Some(error.to_string()),
        }
    }
}

impl super::App {
    pub(super) fn retain_current_draft(&mut self) -> anyhow::Result<()> {
        use super::{Modal, handoff, worktree_tasks};
        let Some(key) = self.draft_scope() else {
            return Ok(());
        };
        anyhow::ensure!(
            self.external_draft.is_none(),
            "Import or discard the external draft before keeping this body"
        );
        let workspace = self
            .repository
            .as_ref()
            .unwrap()
            .comparison
            .workspace
            .clone();
        let (body, editor) = self.draft_body().unwrap();
        let mut saved = SavedBody {
            body: body.to_owned(),
            kind: None,
            options: None,
            task_fields: None,
            carried_pins: Vec::new(),
            capture: None,
        };
        match &self.modal {
            Some(Modal::DirectiveDraft(draft)) => {
                saved.kind = Some(draft.kind);
                saved.capture = draft.capture().cloned();
            }
            Some(Modal::Handoff(handoff::Dialog::Draft(draft))) => {
                saved.options = Some([draft.pins, draft.directives, draft.references]);
                saved.carried_pins = draft.carried_pins.clone();
                if let Some(source) = &draft.source_context
                    && let Some(store) = crate::store::Store::existing(source)?
                    && let Some(session) = store.session(crate::store::DEFAULT_SESSION)?
                {
                    saved.carried_pins.extend(session.state.pins);
                }
            }
            Some(Modal::WorktreeTask(worktree_tasks::Dialog::Draft(form))) => {
                saved.task_fields = Some([
                    form.fields[0].clone(),
                    form.fields[1].clone(),
                    form.fields[2].clone(),
                ])
            }
            _ => {}
        }
        let payload = serde_json::to_string(&saved)?;
        let expected = editor
            .retained
            .as_ref()
            .map(|retained| retained.payload.as_str());
        crate::store::Store::open(&workspace)?.keep_draft(&key, expected, &payload)?;
        self.draft_body_mut().unwrap().1.retained = Some(RetainedDraft { key, payload });
        if let Some(Modal::DirectiveDraft(draft)) = &self.modal {
            let kept = super::directives::Kept::of(draft);
            self.keep_comment(kept);
        }
        Ok(())
    }

    pub(super) fn recover_draft(&mut self) {
        use super::{Modal, handoff, worktree_tasks};
        let Some(key) = self.draft_scope() else {
            return;
        };
        let workspace = self
            .repository
            .as_ref()
            .unwrap()
            .comparison
            .workspace
            .clone();
        let (_, editor) = self.draft_body().unwrap();
        if editor.retained.is_some() {
            return;
        }
        let result = (|| -> anyhow::Result<_> {
            let Some(store) = crate::store::Store::existing(&workspace)? else {
                return Ok(None);
            };
            let Some(payload) = store.retained_draft(&key)? else {
                return Ok(None);
            };
            let saved = serde_json::from_str::<SavedBody>(&payload)?;
            Ok(Some((saved, payload)))
        })();
        match result {
            Ok(Some((saved, payload))) => {
                let (body, editor) = self.draft_body_mut().unwrap();
                *body = saved.body;
                *editor = Composer {
                    retained: Some(RetainedDraft { key, payload }),
                    ..Composer::default()
                };
                match &mut self.modal {
                    Some(Modal::DirectiveDraft(draft)) => {
                        if let Some(kind) = saved.kind {
                            draft.kind = kind;
                        }
                    }
                    Some(Modal::Handoff(handoff::Dialog::Draft(draft))) => {
                        if let Some([pins, directives, references]) = saved.options {
                            draft.pins = pins;
                            draft.directives = directives;
                            draft.references = references;
                        }
                        draft.carried_pins = saved.carried_pins;
                        draft.source_context = None;
                    }
                    Some(Modal::WorktreeTask(worktree_tasks::Dialog::Draft(form))) => {
                        if let Some([branch, path, base]) = saved.task_fields {
                            form.fields[0] = branch;
                            form.fields[1] = path;
                            form.fields[2] = base;
                        }
                    }
                    _ => {}
                }
                self.composer_notice = Some("Your draft is back.".into());
            }
            Ok(None) => self.composer_notice = None,
            Err(error) => self.composer_notice = Some(format!("Draft recovery: {error:#}")),
        }
    }

    pub(super) fn draft_kept_before(&self) -> bool {
        self.draft_body()
            .is_some_and(|(_, editor)| editor.retained.is_some())
    }

    pub(super) fn discard_retained_draft(&mut self) -> anyhow::Result<()> {
        let Some((_, editor)) = self.draft_body() else {
            return Ok(());
        };
        if let Some(retained) = &editor.retained {
            retained.remove(&self.repository.as_ref().unwrap().comparison.workspace)?;
            let key = retained.key.clone();
            self.drafts.retain(|kept| kept.retained.key != key);
        }
        if let Some((_, editor)) = self.draft_body_mut() {
            editor.retained = None;
        }
        if self
            .external_draft
            .as_ref()
            .is_some_and(|draft| self.draft_scope().as_ref() == Some(&draft.scope))
        {
            self.external_draft = None;
        }
        Ok(())
    }
}

pub(super) fn retain_created_task(
    workspace: &crate::vcs::Workspace,
    draft: &crate::handoff::Draft,
) -> anyhow::Result<()> {
    let saved = SavedBody {
        body: draft.instruction.clone(),
        kind: None,
        options: Some([draft.pins, draft.directives, draft.references]),
        task_fields: None,
        carried_pins: draft.carried_pins.clone(),
        capture: None,
    };
    crate::store::Store::open(workspace)?.keep_draft(
        "handoff:Task",
        None,
        &serde_json::to_string(&saved)?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_line_motion_limits_and_undo_preserve_grapheme_boundaries() {
        let key = |code, modifiers| KeyEvent::new(code, modifiers);
        let mut editor = Composer::default();
        let mut body = String::from("one two\n三四\nlast");
        editor.edit(&mut body, key(KeyCode::Home, KeyModifiers::CONTROL));
        editor.edit(&mut body, key(KeyCode::Right, KeyModifiers::CONTROL));
        assert_eq!(editor.cursor(&body), 3);
        editor.edit(&mut body, key(KeyCode::Right, KeyModifiers::SHIFT));
        assert_eq!(editor.selection(&body), Some(3..4));
        editor.edit(&mut body, key(KeyCode::Delete, KeyModifiers::NONE));
        assert_eq!(body, "onetwo\n三四\nlast");
        editor.edit(&mut body, key(KeyCode::Char('z'), KeyModifiers::CONTROL));
        editor.edit(&mut body, key(KeyCode::End, KeyModifiers::CONTROL));
        editor.edit(&mut body, key(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(editor.cursor(&body), "one two\n三四".len());
        editor.edit(&mut body, key(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(editor.cursor(&body), body.len());
        editor.edit(&mut body, key(KeyCode::Backspace, KeyModifiers::NONE));
        assert!(body.ends_with("las"));
        editor.edit(&mut body, key(KeyCode::Char('a'), KeyModifiers::CONTROL));
        editor.paste(&mut body, "A\r\nB\0C");
        assert_eq!(body, "A\nBC");
        editor.edit(&mut body, key(KeyCode::Char('u'), KeyModifiers::CONTROL));
        assert!(body.is_empty());
        editor.paste(&mut body, &"🙂".repeat(MAX_INSTRUCTION_BYTES));
        assert_eq!(body.len(), MAX_INSTRUCTION_BYTES);
        editor.paste(&mut body, "extra");
        assert_eq!(body.len(), MAX_INSTRUCTION_BYTES);
        assert!(!editor.edit(&mut body, key(KeyCode::F(1), KeyModifiers::NONE)));
    }

    #[test]
    fn single_line_picker_edits_clusters_and_rejects_line_breaks() {
        let mut editor = Composer::default();
        let mut body = String::new();
        editor.paste_single(&mut body, "e\u{301}🙂\nfile", 256);
        assert_eq!(body, "e\u{301}🙂file");
        editor.edit_single(
            &mut body,
            KeyEvent::new(KeyCode::Home, KeyModifiers::NONE),
            256,
        );
        editor.edit_single(
            &mut body,
            KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT),
            256,
        );
        editor.paste_single(&mut body, "x", 256);
        assert_eq!(body, "x🙂file");
        editor.edit_single(
            &mut body,
            KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL),
            256,
        );
        assert_eq!(body, "e\u{301}🙂file");
        assert!(!editor.edit_single(
            &mut body,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT),
            256
        ));
    }

    #[test]
    fn edits_graphemes_and_multiline_selection_without_losing_suffix() {
        let mut state = Composer::default();
        let mut body = "first\né\u{301}🙂last".to_owned();
        let key = |code, modifiers| KeyEvent::new(code, modifiers);
        state.edit(&mut body, key(KeyCode::Home, KeyModifiers::NONE));
        state.edit(&mut body, key(KeyCode::Right, KeyModifiers::SHIFT));
        state.paste(&mut body, "replacement");
        assert_eq!(body, "first\nreplacement🙂last");
        state.edit(&mut body, key(KeyCode::Char('z'), KeyModifiers::CONTROL));
        assert_eq!(body, "first\né\u{301}🙂last");
        state.edit(&mut body, key(KeyCode::Right, KeyModifiers::NONE));
        state.edit(&mut body, key(KeyCode::Enter, KeyModifiers::ALT));
        assert_eq!(body, "first\né\u{301}\n🙂last");
        state.edit(&mut body, key(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(state.cursor(&body), "first\n".len());
    }
}
