// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Syntax colors for the files near the screen. All others stay plain text, so
//! that a large change does not keep a tree of every file in memory.

use std::sync::Arc;

use super::{App, auxiliary::ContextSource};
use crate::{domain::WorkspaceVersion, review::File};

/// Source bytes. A tree with its colors takes many times as much.
const KEPT_BYTES: usize = 1024 * 1024;

#[derive(Default)]
pub(crate) struct Colors {
    /// What the running read works on. A new workspace version cancels it.
    asked: Option<(WorkspaceVersion, Vec<Arc<File>>)>,
}

impl App {
    /// Files near the screen that have no colors yet, the most urgent first. The
    /// answer is empty while a read for all of them is running.
    pub(crate) fn uncolored(&mut self) -> Vec<Arc<File>> {
        let Some(view) = &self.repository else {
            return Vec::new();
        };
        let beside = match &self.auxiliary.context {
            Some(ContextSource::Review { file, .. }) => Some(file),
            _ => None,
        };
        let missing: Vec<_> = beside
            .into_iter()
            .chain(
                self.review
                    .near(self.review_height())
                    .into_iter()
                    .filter_map(|index| view.review.files.get(index)),
            )
            .filter(|file| file.lacks_syntax())
            .map(Arc::clone)
            .collect();
        let running = self.colors.asked.as_ref().is_some_and(|(version, asked)| {
            *version == self.repository_version
                && missing
                    .iter()
                    .all(|file| asked.iter().any(|other| Arc::ptr_eq(file, other)))
        });
        if missing.is_empty() || running {
            return Vec::new();
        }
        self.colors.asked = Some((self.repository_version, missing.clone()));
        missing
    }

    /// A read ended. Files far from the screen lose their colors when there are
    /// too many.
    pub(crate) fn colored(&mut self) {
        self.colors.asked = None;
        self.keep_colors(KEPT_BYTES);
    }

    pub(crate) fn keep_colors(&self, limit: usize) {
        let Some(view) = &self.repository else {
            return;
        };
        let near = self.review.near(self.review_height());
        let here = self.review.cursor().file;
        let mut held: Vec<_> = view
            .review
            .files
            .iter()
            .enumerate()
            .map(|(index, file)| (index, file, file.syntax_bytes()))
            .filter(|(.., bytes)| *bytes > 0)
            .collect();
        held.sort_by_key(|(index, ..)| (!near.contains(index), index.abs_diff(here)));
        let mut kept = 0;
        for (index, file, bytes) in held {
            kept += bytes;
            if kept > limit && !near.contains(&index) {
                file.drop_syntax();
            }
        }
    }
}
