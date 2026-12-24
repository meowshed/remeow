// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::ops::Range;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use regex::{Regex, RegexBuilder};

use super::{App, Modal, Pane, Update, composer::Composer, explore::MajorMode};

pub(crate) const MAX_MATCHES: usize = 10_000;

#[derive(Debug, Eq, PartialEq)]
pub struct Dialog {
    pub(crate) query: String,
    pub(crate) editor: Composer,
    pub(crate) backwards: bool,
    pub(crate) literal: bool,
    pub(crate) case_sensitive: bool,
    pub(crate) count: usize,
    pub(crate) error: Option<String>,
}

impl Dialog {
    pub(super) fn new(backwards: bool) -> Self {
        Self {
            query: String::new(),
            editor: Composer::default(),
            backwards,
            literal: true,
            case_sensitive: true,
            count: 0,
            error: None,
        }
    }

    fn pattern(&self) -> Result<Option<Regex>, regex::Error> {
        compile(&self.query, self.literal, self.case_sensitive, false)
    }
}

pub(super) fn compile(
    query: &str,
    literal: bool,
    case_sensitive: bool,
    whole_word: bool,
) -> Result<Option<Regex>, regex::Error> {
    if query.is_empty() {
        return Ok(None);
    }
    let mut pattern = if literal {
        regex::escape(query)
    } else {
        query.to_owned()
    };
    if whole_word {
        if query
            .chars()
            .next()
            .is_some_and(|ch| ch.is_alphanumeric() || ch == '_')
        {
            pattern.insert_str(0, r"\b");
        }
        if query
            .chars()
            .next_back()
            .is_some_and(|ch| ch.is_alphanumeric() || ch == '_')
        {
            pattern.push_str(r"\b");
        }
    }
    RegexBuilder::new(&pattern)
        .case_insensitive(!case_sensitive)
        .size_limit(1024 * 1024)
        .dfa_size_limit(1024 * 1024)
        .build()
        .map(Some)
}

fn count_lines<'a>(
    pattern: &Regex,
    lines: usize,
    source: impl Fn(usize) -> Option<&'a str>,
) -> usize {
    (0..lines)
        .filter_map(source)
        .flat_map(|text| pattern.find_iter(text))
        .take(MAX_MATCHES)
        .count()
}

impl App {
    pub(super) fn source_search_edit(&mut self, key: KeyEvent) -> Option<Update> {
        let Some(Modal::SourceSearch(dialog)) = &mut self.modal else {
            return None;
        };
        let old = dialog.query.clone();
        let changed = match (key.code, key.modifiers) {
            (KeyCode::Char('r'), KeyModifiers::ALT) => {
                dialog.literal = !dialog.literal;
                true
            }
            (KeyCode::Char('c'), KeyModifiers::ALT) => {
                dialog.case_sensitive = !dialog.case_sensitive;
                true
            }
            _ => {
                if !dialog.editor.edit_single(&mut dialog.query, key, 256) {
                    return None;
                }
                old != dialog.query
            }
        };
        if changed {
            self.refresh_source_search();
        }
        Some(Update::Redraw)
    }

    pub(super) fn source_search_paste(&mut self, value: &str) -> Option<Update> {
        let Some(Modal::SourceSearch(dialog)) = &mut self.modal else {
            return None;
        };
        dialog.editor.paste_single(&mut dialog.query, value, 256);
        self.refresh_source_search();
        Some(Update::Redraw)
    }

    fn refresh_source_search(&mut self) {
        let Some(Modal::SourceSearch(mut dialog)) = self.modal.take() else {
            return;
        };
        let pattern = dialog.pattern();
        dialog.error = pattern.as_ref().err().map(ToString::to_string);
        self.explore.preview_pattern = pattern.ok().flatten();
        dialog.count = self
            .explore
            .preview_pattern
            .as_ref()
            .map_or(0, |pattern| self.source_match_count(pattern));
        self.modal = Some(Modal::SourceSearch(dialog));
    }

    fn source_match_count(&self, pattern: &Regex) -> usize {
        match self.focus {
            Pane::Context => self.auxiliary.context.as_ref().map_or(0, |context| {
                count_lines(pattern, context.len(), |line| context.line(line))
            }),
            Pane::Main if self.explore.mode == MajorMode::Explore => {
                self.explore.document.as_ref().map_or(0, |doc| {
                    count_lines(pattern, doc.len(), |line| Some(doc.line(line)))
                })
            }
            Pane::Main => self.repository.as_ref().map_or(0, |view| {
                self.review.search_count(&view.review, pattern, MAX_MATCHES)
            }),
            _ => 0,
        }
    }

    pub(super) fn accept_source_search(&mut self) -> Update {
        let Some(Modal::SourceSearch(dialog)) = &self.modal else {
            return Update::Unchanged;
        };
        if dialog.error.is_some() {
            return Update::Redraw;
        }
        if !dialog.query.is_empty() {
            self.explore.query.clone_from(&dialog.query);
            self.explore.query_pattern = self.explore.preview_pattern.take();
        }
        self.explore.query_backwards = dialog.backwards;
        self.explore.highlight_search = true;
        self.modal = None;
        self.search_viewport(self.explore.query_backwards);
        Update::Redraw
    }

    pub(crate) fn source_search_matches(&self, pane: Pane, text: &str) -> Vec<Range<usize>> {
        if pane != self.focus {
            return Vec::new();
        }
        let pattern = if matches!(self.modal, Some(Modal::SourceSearch(_))) {
            self.explore.preview_pattern.as_ref()
        } else if self.explore.highlight_search {
            self.explore.query_pattern.as_ref()
        } else {
            None
        };
        pattern.map_or_else(Vec::new, |pattern| {
            pattern
                .find_iter(text)
                .take(MAX_MATCHES)
                .map(|found| found.range())
                .collect()
        })
    }
}
