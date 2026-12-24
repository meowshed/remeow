// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{path::Path, sync::Arc};

use super::{
    App, Mode, Pane, Update,
    directives::Entry,
    explore::{Document, MajorMode, Navigation},
};
use crate::{
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    packet,
    review::{File, Side},
};

#[derive(Default)]
pub(crate) struct Auxiliary {
    pub sidebar: usize,
    pub drawer: usize,
    pub context: Option<ContextSource>,
    pub context_line: usize,
}

#[derive(Clone)]
pub(crate) enum ContextSource {
    Review { file: Arc<File>, side: Side },
    Explore(Document),
}

impl ContextSource {
    pub(crate) fn side(&self) -> Side {
        match self {
            Self::Review { side, .. } => *side,
            Self::Explore(_) => Side::Current,
        }
    }
    pub(crate) fn identity(&self) -> Option<blake3::Hash> {
        match self {
            Self::Review { file, side } => file.source_identity(*side),
            Self::Explore(document) => Some(document.identity()),
        }
    }

    pub fn current_identity(&self) -> Option<blake3::Hash> {
        match self {
            Self::Review {
                file,
                side: Side::Current,
            } => file.source_identity(Side::Current),
            Self::Review { .. } => None,
            Self::Explore(document) => Some(document.identity()),
        }
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::Review {
                file,
                side: Side::Base,
            } => file.renamed_from.as_deref().unwrap_or(&file.path),
            Self::Review { file, .. } => &file.path,
            Self::Explore(document) => &document.path,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Review {
                side: Side::Base, ..
            } => "Historical source",
            _ => "Current source at open",
        }
    }

    pub fn len(&self) -> usize {
        match self {
            Self::Review { file, side } => file.source_line_count(*side),
            Self::Explore(document) => document.len(),
        }
    }

    pub fn line(&self, index: usize) -> Option<&str> {
        match self {
            Self::Review { file, side } => file.source_line(*side, u32::try_from(index).ok()?),
            Self::Explore(document) => (index < document.len()).then(|| document.line(index)),
        }
    }

    pub fn syntax_site(&self, index: usize) -> (Option<&crate::syntax::Syntax>, usize) {
        match self {
            Self::Review { file, side } => {
                let offset = u32::try_from(index)
                    .ok()
                    .and_then(|line| file.source_offsets(*side, &(line..line + 1)))
                    .map_or(0, |range| range.start);
                (file.syntax(*side), offset)
            }
            Self::Explore(document) => (document.syntax.as_deref(), document.line_start(index)),
        }
    }
}

impl App {
    pub(super) fn initial_context(&self) -> Option<(ContextSource, usize)> {
        if self.explore.mode == MajorMode::Explore {
            let document = self.explore.document.as_deref()?.clone();
            return Some((ContextSource::Explore(document), self.explore.line));
        }
        let view = self.repository.as_ref()?;
        let file = view.review.files.get(self.review.cursor().file)?.clone();
        let selection = self.review.source_range(&view.review);
        let side = selection.map_or_else(
            || {
                if file.source_line_count(Side::Current) == 0 {
                    Side::Base
                } else {
                    Side::Current
                }
            },
            |(_, side, _)| side,
        );
        let line = selection.map_or_else(
            || {
                self.review
                    .cursor()
                    .row
                    .gap()
                    .and_then(|index| file.gap(index))
                    .map_or(0, |gap| {
                        if side == Side::Base {
                            gap.base.start as usize
                        } else {
                            gap.current.start as usize
                        }
                    })
            },
            |(_, _, range)| range.start.saturating_sub(1) as usize,
        );
        Some((ContextSource::Review { file, side }, line))
    }

    pub(super) fn open_context_document(&mut self, document: Document, line: usize) {
        self.install_context(ContextSource::Explore(document), line);
    }

    pub(super) fn install_context(&mut self, source: ContextSource, line: usize) {
        self.auxiliary.context_line = line.min(source.len().saturating_sub(1));
        self.carets.context = super::caret::Caret::default();
        self.auxiliary.context = Some(source);
        self.context = true;
        self.zoom = false;
        self.focus = Pane::Context;
        self.fit_review();
        self.invalidate_context();
    }

    pub(crate) fn drawer_entries(&self) -> impl Iterator<Item = &Entry> {
        self.directive_entries(None)
            .filter(|entry| entry.actionable())
    }

    pub(super) fn auxiliary_available(&self, command: Command) -> Option<bool> {
        if self.modal.is_some() && !matches!(self.modal, Some(super::Modal::Prompt(_))) {
            return None;
        }
        let has_files = self
            .repository
            .as_ref()
            .is_some_and(|view| !view.review.files.is_empty());
        match command {
            Command::OpenContext => Some(self.repository.is_some()),
            Command::SidebarFile => Some(has_files && self.pane_visible(Pane::Sidebar)),
            Command::DrawerItem => Some(self.pane_visible(Pane::Drawer) && self.drawer_count() > 0),
            Command::Choose if self.focus == Pane::Sidebar => Some(has_files),
            Command::Choose if self.focus == Pane::Drawer => Some(self.drawer_count() > 0),
            Command::ReviewUp
            | Command::ReviewDown
            | Command::ReviewHalfUp
            | Command::ReviewHalfDown
            | Command::ReviewFirst
            | Command::ReviewLast
                if self.focus != Pane::Main =>
            {
                Some(true)
            }
            _ => None,
        }
    }

    pub(super) fn auxiliary_action(&mut self, action: &Invocation) -> Option<Update> {
        if self.modal.is_some() {
            return None;
        }
        match (&action.command, &action.argument) {
            (Command::OpenContext, Argument::Text(path)) => {
                Some(self.open_source(path.into(), 0, Navigation::Context))
            }
            (Command::SidebarFile, Argument::Number(number)) => {
                self.open_review_file(number.checked_sub(1)?)
            }
            (Command::DrawerItem, Argument::Number(number)) => {
                self.open_drawer_item(number.checked_sub(1)?)
            }
            (Command::Choose, _) if self.focus == Pane::Sidebar => {
                self.open_review_file(self.auxiliary.sidebar)
            }
            (Command::Choose, _) if self.focus == Pane::Drawer => {
                self.open_drawer_item(self.auxiliary.drawer)
            }
            (command, _) if self.focus != Pane::Main => self.move_auxiliary(*command),
            _ => None,
        }
    }

    fn open_review_file(&mut self, index: usize) -> Option<Update> {
        let view = self.repository.as_ref()?;
        view.review.files.get(index)?;
        self.auxiliary.sidebar = index;
        self.explore.mode = MajorMode::Review;
        self.mode = Mode::Normal;
        self.focus = Pane::Main;
        self.zoom = false;
        self.review
            .select_file(&view.review, index, self.review_height());
        self.fit_review();
        Some(Update::Redraw)
    }

    fn open_drawer_item(&mut self, index: usize) -> Option<Update> {
        if self.search.quickfix.is_some() {
            return self.open_quickfix(index);
        }
        let anchor = self.drawer_entries().nth(index)?.location().clone();
        if !self.anchor_in_comparison(&anchor) {
            self.explore.notice =
                Some("Open the matching source comparison to inspect this directive".into());
            return Some(Update::Redraw);
        }
        let path = anchor.path.to_native().ok()?;
        let line = anchor
            .range
            .map_or(0, |range| range.start.saturating_sub(1) as usize);
        if anchor.side == packet::Side::Current {
            return Some(self.open_source(path, line, Navigation::New));
        }
        let view = self.repository.as_ref()?;
        let side = if anchor.side == packet::Side::Revision {
            Side::Current
        } else {
            Side::Base
        };
        let file = view.review.files.iter().find(|file| {
            let source_path = if side == Side::Base {
                file.renamed_from.as_ref().unwrap_or(&file.path)
            } else {
                &file.path
            };
            source_path == &path && file.source_line_count(side) > 0
        });
        if let Some(file) = file {
            self.install_context(
                ContextSource::Review {
                    file: Arc::clone(file),
                    side,
                },
                line,
            );
        } else {
            self.explore.notice =
                Some("Open the directive history to inspect this earlier source".into());
        }
        Some(Update::Redraw)
    }

    fn drawer_count(&self) -> usize {
        self.search
            .quickfix
            .as_ref()
            .map_or_else(|| self.drawer_entries().count(), Vec::len)
    }

    fn move_auxiliary(&mut self, command: Command) -> Option<Update> {
        let count = match self.focus {
            Pane::Sidebar => self
                .repository
                .as_ref()
                .map_or(0, |view| view.review.files.len()),
            Pane::Context => self
                .auxiliary
                .context
                .as_ref()
                .map_or(0, ContextSource::len),
            Pane::Drawer => self.drawer_count(),
            Pane::Main => return None,
        };
        let page = if self.focus == Pane::Drawer {
            usize::from(self.layout().drawer.height / 2)
        } else {
            usize::from(self.height / 2)
        }
        .max(1) as isize;
        let selected = match self.focus {
            Pane::Sidebar => &mut self.auxiliary.sidebar,
            Pane::Drawer => &mut self.auxiliary.drawer,
            Pane::Context => &mut self.auxiliary.context_line,
            Pane::Main => unreachable!("auxiliary pane is focused"),
        };
        let next = match command {
            Command::ReviewUp => selected.saturating_sub(1),
            Command::ReviewDown => selected.saturating_add(1),
            Command::ReviewHalfUp => selected.saturating_add_signed(-page),
            Command::ReviewHalfDown => selected.saturating_add_signed(page),
            Command::ReviewFirst => 0,
            Command::ReviewLast => count.saturating_sub(1),
            _ => return None,
        };
        *selected = next.min(count.saturating_sub(1));
        Some(Update::Redraw)
    }
}
