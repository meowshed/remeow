// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

mod source;

pub(crate) use source::SourceLocation;

use std::{io, ops::Range, path::PathBuf};

use crossterm::event::KeyEvent;
use tokio_util::sync::CancellationToken;

use super::{App, HitMap, Modal, Mode, Pane, Update};
use crate::{
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    domain::{Ticket, WorkspaceVersion},
    review::{Cursor, File, Motion, Row, Side},
    vcs::ChangeKind,
};

use crate::packet::LineRange;
pub use source::{BasketRow, EditorRequest, FollowRequest, Request, SearchPin, SourceRequest};
pub(crate) use source::{ContextData, Document, Response};

const HISTORY_LIMIT: usize = 128;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum MajorMode {
    #[default]
    Review,
    Explore,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Navigation {
    New,
    Back,
    Forward,
    Refresh,
    Restore,
    Context,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Place {
    Review {
        cursor: Cursor,
        generation: WorkspaceVersion,
        byte: usize,
        side: Side,
        record: Option<Box<super::jumps::Record>>,
    },
    Source {
        path: PathBuf,
        line: usize,
        byte: usize,
        identity: Option<blake3::Hash>,
    },
    Saved(Box<super::jumps::Record>),
    Explore,
}

#[derive(Default)]
pub(crate) struct Explore {
    pub mode: MajorMode,
    pub document: Option<Box<source::Document>>,
    pub line: usize,
    pub top: usize,
    pub notice: Option<String>,
    pub editor_error: Option<String>,
    pub read: Option<Ticket>,
    pub read_navigation: Option<Navigation>,
    pub basket_read: Option<Ticket>,
    pub selection: Option<usize>,
    folds: Vec<Range<usize>>,
    pub(super) query: String,
    pub(super) query_backwards: bool,
    pub(super) query_pattern: Option<regex::Regex>,
    pub(super) preview_pattern: Option<regex::Regex>,
    pub(super) highlight_search: bool,
    back: Vec<Place>,
    forward: Vec<Place>,
}

impl Explore {
    pub(crate) fn selection_range(&self) -> Option<(usize, usize)> {
        self.selection
            .map(|anchor| (anchor.min(self.line), anchor.max(self.line)))
    }

    pub(super) fn set_line(&mut self, line: usize, height: usize) {
        if let Some(doc) = &self.document {
            self.line = line.min(doc.len() - 1);
            self.folds
                .retain(|fold| !(fold.start < self.line && self.line < fold.end));
            let height = height.max(1);
            let backfill = |line| (1..height).fold(line, |line, _| self.previous_visible(line));
            let final_row = self.visible_index(doc.len() - 1);
            self.top = self
                .visible_index(self.top.min(self.line))
                .max(backfill(self.line))
                .min(backfill(final_row));
        }
    }

    pub(crate) fn fit_margin(&mut self, height: usize, margin: usize) {
        let height = height.max(1);
        let margin = margin.min((height - 1) / 2);
        let before = (0..margin).fold(self.line, |line, _| self.previous_visible(line));
        let after = (0..margin).fold(self.line, |line, _| self.next_visible(line));
        let earliest = (1..height).fold(after, |line, _| self.previous_visible(line));
        self.top = self.top.min(before).max(earliest);
        self.set_line(self.line, height);
    }

    pub(crate) fn scroll(&mut self, delta: isize, height: usize) {
        let height = height.max(1);
        let step = |line| {
            if delta < 0 {
                self.previous_visible(line)
            } else {
                self.next_visible(line)
            }
        };
        let top = (0..delta.unsigned_abs()).fold(self.top, |line, _| step(line));
        let end = (1..height).fold(top, |line, _| self.next_visible(line));
        self.top = top;
        self.set_line(self.line.clamp(top, end), height);
    }

    pub(crate) fn recenter(&mut self, height: usize) {
        self.top = (0..height / 2).fold(self.line, |line, _| self.previous_visible(line));
        self.set_line(self.line, height);
    }

    fn move_cursor(&mut self, motion: Motion, height: usize) {
        let half = (height / 2).max(1);
        let line = match motion {
            Motion::Up => self.previous_visible(self.line),
            Motion::Down => self.next_visible(self.line),
            Motion::HalfUp => (0..half).fold(self.line, |line, _| self.previous_visible(line)),
            Motion::HalfDown => (0..half).fold(self.line, |line, _| self.next_visible(line)),
            Motion::First => 0,
            Motion::Last => self
                .document
                .as_ref()
                .map_or(0, |doc| self.visible_index(doc.len() - 1)),
            _ => return,
        };
        self.set_line(line, height);
    }

    fn fold_at(&self, line: usize) -> Option<&Range<usize>> {
        let index = self
            .folds
            .partition_point(|fold| fold.start <= line)
            .checked_sub(1)?;
        self.folds.get(index).filter(|fold| fold.contains(&line))
    }

    pub(crate) fn folded_lines(&self, line: usize) -> Option<usize> {
        self.fold_at(line).map(|range| range.len())
    }

    fn visible_index(&self, line: usize) -> usize {
        self.fold_at(line).map_or(line, |fold| fold.start)
    }

    fn previous_visible(&self, line: usize) -> usize {
        self.visible_index(line.saturating_sub(1))
    }

    fn next_visible(&self, line: usize) -> usize {
        let next = self
            .fold_at(line)
            .map_or(line.saturating_add(1), |fold| fold.end);
        self.document.as_ref().map_or(next, |doc| {
            if next >= doc.len() {
                self.visible_index(doc.len() - 1)
            } else {
                next
            }
        })
    }

    pub(crate) fn visible_lines(&self, count: usize) -> impl Iterator<Item = usize> + '_ {
        self.document.as_ref().into_iter().flat_map(move |doc| {
            std::iter::successors(Some(self.visible_index(self.top)), move |&line| {
                let next = self.next_visible(line);
                (next > line && next < doc.len()).then_some(next)
            })
            .take(count)
        })
    }

    fn fold_source(&mut self, command: Command, byte: usize, height: usize) -> Option<()> {
        let document = self.document.as_ref()?;
        // A visible fold owns its full range. Opening a nested scope never
        // leaves overlapping intervals in the line projection.
        match command {
            Command::ReviewUnfoldAll => self.folds.clear(),
            Command::ReviewFoldAll => {
                let mut ranges: Vec<_> = document
                    .syntax
                    .as_deref()?
                    .scopes()
                    .map(|scope| document.lines_for_bytes(scope.outer.clone()))
                    .filter(|range| range.len() > 1)
                    .collect();
                ranges.sort_by_key(|range| (range.start, std::cmp::Reverse(range.end)));
                self.folds.clear();
                for range in ranges {
                    if self
                        .folds
                        .last()
                        .is_none_or(|outer| outer.end <= range.start)
                    {
                        self.folds.push(range);
                    }
                }
            }
            Command::ReviewToggleFold => {
                if let Some(index) = self.folds.iter().position(|fold| fold.contains(&self.line)) {
                    self.folds.remove(index);
                } else {
                    let scope = document
                        .syntax
                        .as_deref()?
                        .scope(document.line_start(self.line) + byte, false)?;
                    let range = document.lines_for_bytes(scope.outer.clone());
                    if range.len() > 1 {
                        self.folds
                            .retain(|fold| fold.end <= range.start || range.end <= fold.start);
                        let at = self.folds.partition_point(|fold| fold.start < range.start);
                        self.folds.insert(at, range);
                    }
                }
            }
            _ => return None,
        }
        self.selection = None;
        self.set_line(self.visible_index(self.line), height);
        Some(())
    }
}

fn remember(list: &mut Vec<Place>, place: Place) {
    if list.last() != Some(&place) {
        if list.len() == HISTORY_LIMIT {
            list.remove(0);
        }
        list.push(place);
    }
}

impl App {
    pub(super) fn select_explore_object(&mut self, around: bool) -> Option<()> {
        let document = self.explore.document.as_ref()?;
        let line = self.explore.line;
        let range = document
            .syntax
            .as_deref()
            .and_then(|syntax| {
                syntax.scope(
                    document.line_start(line) + self.caret_byte(Pane::Main),
                    true,
                )
            })
            .and_then(|scope| {
                let bytes = if around {
                    scope.outer.clone()
                } else {
                    scope.inner.clone()
                };
                let bytes = crate::syntax::trimmed(document.text(), bytes)?;
                Some(document.lines_for_bytes(bytes))
            })
            .unwrap_or(line..line + 1);
        self.explore
            .folds
            .retain(|fold| fold.end <= range.start || range.end <= fold.start);
        self.explore.selection = Some(range.start);
        self.explore.set_line(range.end - 1, self.explore_height());
        Some(())
    }

    pub(super) fn explore_directive_source(&self) -> Option<(&std::path::Path, &str, LineRange)> {
        let document = self.explore.document.as_ref()?;
        let (first, last) = self
            .explore
            .selection_range()
            .unwrap_or((self.explore.line, self.explore.line));
        Some((
            document.path.as_path(),
            document.text(),
            LineRange {
                start: u32::try_from(first + 1).ok()?,
                end: u32::try_from(last + 1).ok()?,
            },
        ))
    }

    pub(crate) fn explore_context(&self) -> Option<ContextData> {
        let view = self.repository.as_ref()?;
        Some(ContextData {
            workspace: view.comparison.workspace.clone(),
            baseline: view.comparison.base.clone(),
        })
    }

    pub(crate) fn run_explore(
        request: Request,
        context: ContextData,
        cancel: &CancellationToken,
    ) -> io::Result<Response> {
        request.execute(context, cancel)
    }

    pub(crate) fn finish_explore(
        &mut self,
        ticket: Ticket,
        is_effect: bool,
        result: io::Result<Response>,
    ) {
        if ticket.workspace.session != self.repository_version.session
            || (!is_effect && self.explore.read != Some(ticket))
        {
            return;
        }
        let navigation = if is_effect {
            None
        } else {
            self.explore.read = None;
            self.explore.read_navigation.take()
        };
        match result {
            Ok(Response::Opened(request, document))
                if request.navigation == Navigation::Context =>
            {
                self.open_context_document(*document, request.line);
                self.set_pane_caret_byte(Pane::Context, request.byte);
                self.remember_jump(Pane::Context);
                self.explore.notice = request
                    .selection_end
                    .map(|end| format!("Reference lines {}–{}", request.line + 1, end + 1));
            }
            Ok(Response::Opened(request, document)) => {
                let previous = self.current_place();
                let destination = Place::Source {
                    path: document.path.clone(),
                    line: request.line,
                    byte: request.byte,
                    identity: Some(document.identity()),
                };
                self.record_navigation(request.navigation, previous, &destination);
                let refresh = request.navigation == Navigation::Refresh;
                let same = self
                    .explore
                    .document
                    .as_ref()
                    .is_some_and(|doc| doc.path == document.path);
                let preserve_selection = refresh
                    && self
                        .explore
                        .document
                        .as_ref()
                        .is_some_and(|doc| doc.same_contents(&document));
                if self
                    .explore
                    .document
                    .as_ref()
                    .is_none_or(|doc| !doc.same_contents(&document))
                {
                    self.explore.folds.clear();
                }
                if !same {
                    self.explore.top = 0;
                }
                self.explore.document = Some(document);
                self.explore.mode = MajorMode::Explore;
                self.explore.notice = self.explore.editor_error.take();
                if !preserve_selection && self.explore.selection.take().is_some() {
                    self.mode = Mode::Normal;
                }
                if !refresh {
                    self.mode = Mode::Normal;
                    self.review.clear_selection();
                    if request.navigation != Navigation::Restore {
                        self.focus = Pane::Main;
                    }
                    self.zoom = false;
                }
                let height = self.explore_height();
                let line = if refresh && same {
                    self.explore.line
                } else {
                    request.line
                };
                self.explore.set_line(line, height);
                self.set_pane_caret_byte(Pane::Main, request.byte);
                if !matches!(
                    request.navigation,
                    Navigation::Refresh | Navigation::Restore
                ) {
                    self.remember_jump(Pane::Main);
                }
                if let Some(end) = request.selection_end {
                    self.explore.selection = Some(end);
                    self.mode = Mode::Visual;
                }
                self.fit_review();
                self.hits = HitMap::default();
            }
            Ok(Response::Basket(rows)) => {
                if self.explore.basket_read != Some(ticket) {
                    return;
                }
                self.explore.basket_read = None;
                self.modal = Some(Modal::Basket { selected: 0, rows });
                self.hits = HitMap::default();
                self.explore.notice = None;
            }
            Ok(Response::Saved(notice, rows)) => {
                self.undo.saved();
                if let Some(rows) = rows
                    && let Some(Modal::Basket {
                        rows: previous,
                        selected,
                    }) = &mut self.modal
                {
                    *previous = rows;
                    *selected = (*selected).min(previous.len().saturating_sub(1));
                }
                self.explore.notice = Some(notice.into());
            }
            Err(error) => {
                if is_effect {
                    self.undo.failed();
                }
                if self.explore.basket_read == Some(ticket) {
                    self.explore.basket_read = None;
                }
                match navigation {
                    Some(Navigation::Back) => {
                        self.explore.back.pop();
                    }
                    Some(Navigation::Forward) => {
                        self.explore.forward.pop();
                    }
                    _ => {}
                }
                self.explore.notice = Some(error.to_string());
            }
        }
    }

    pub(crate) fn edit_finished(&mut self, result: io::Result<()>) {
        self.explore.editor_error = result.err().map(|error| error.to_string());
        self.explore.notice.clone_from(&self.explore.editor_error);
        if self.external_draft.is_some() && self.explore.editor_error.is_some() {
            self.composer_notice.clone_from(&self.explore.editor_error);
        }
    }

    pub(crate) fn refresh_source(&mut self) -> Option<Request> {
        if self.explore.mode == MajorMode::Explore {
            let path = self.explore.document.as_ref()?.path.clone();
            return Some(Request::Open(SourceRequest {
                path,
                line: self.explore.line,
                byte: self.caret_byte(Pane::Main),
                navigation: Navigation::Refresh,
                expected: None,
                selection_end: None,
            }));
        }
        None
    }

    /// The cursor is in a source that can go with a review.
    pub(crate) fn can_pin(&self) -> bool {
        (self.explore.mode == MajorMode::Explore
            && self.explore.document.is_some()
            && self.focus == Pane::Main)
            || (self.focus == Pane::Context
                && matches!(
                    self.auxiliary.context,
                    Some(super::auxiliary::ContextSource::Explore(_))
                ))
    }

    pub(super) fn explore_available(&self, command: Command) -> Option<bool> {
        if let Some(Modal::Basket { selected, rows }) = &self.modal {
            return Some(match command {
                Command::Choose => rows.get(*selected).is_some_and(|row| row.active),
                Command::Unpin | Command::AskRevert => rows.get(*selected).is_some(),
                Command::Undo => !self.undo.is_empty(),
                Command::ReviewUp | Command::ReviewDown | Command::Close | Command::Help => true,
                _ => false,
            });
        }
        if matches!(self.modal, Some(Modal::SourceSearch(_))) {
            return Some(matches!(
                command,
                Command::Choose | Command::Close | Command::Help
            ));
        }
        let explore = self.explore.mode == MajorMode::Explore;
        let source = explore && self.explore.document.is_some() && self.focus == Pane::Main;
        Some(match command {
            Command::OpenSource | Command::SwitchMode | Command::Basket => {
                self.repository.is_some()
            }
            Command::JumpBack => !self.explore.back.is_empty(),
            Command::JumpForward => !self.explore.forward.is_empty(),
            Command::Pin => self.can_pin(),
            Command::SourceSearch | Command::SourceSearchBackward => {
                source || self.searchable_review_or_context()
            }
            Command::ClearSearchHighlight => self.explore.highlight_search,
            Command::SearchNext | Command::SearchPrevious => {
                (source || self.searchable_review_or_context()) && !self.explore.query.is_empty()
            }
            Command::OpenEditor => self.editor_target().is_some(),
            Command::ReviewToggleFold | Command::ReviewFoldAll | Command::ReviewUnfoldAll
                if explore =>
            {
                source
            }
            Command::ReviewNextHunk | Command::ReviewPreviousHunk if explore => source,
            Command::Unpin => false,
            Command::ReviewUp
            | Command::ReviewDown
            | Command::ReviewHalfUp
            | Command::ReviewHalfDown
            | Command::ReviewFirst
            | Command::ReviewLast
                if explore =>
            {
                source
            }
            Command::ReviewUp
            | Command::ReviewDown
            | Command::ReviewHalfUp
            | Command::ReviewHalfDown
            | Command::ReviewFirst
            | Command::ReviewLast => return None,
            Command::ReviewRow
            | Command::ReviewRange
            | Command::ReviewScroll
            | Command::ReviewNextUnreviewed
            | Command::ReviewPreviousUnreviewed
            | Command::ReviewFileScope
            | Command::ReviewToggleFold
            | Command::ReviewFoldAll
            | Command::ReviewUnfoldAll
                if explore =>
            {
                false
            }
            Command::ReviewAcceptFile | Command::ReviewAcceptHunk if explore => {
                source && self.changes_in_document().is_some()
            }
            _ => return None,
        })
    }

    pub(super) fn explore_command(&mut self, action: &Invocation) -> Option<Update> {
        let height = self.explore_height();
        if let Some(Modal::Basket { rows, selected }) = &mut self.modal {
            if let Some(step) = direction(action.command) {
                *selected = selected
                    .saturating_add_signed(step)
                    .min(rows.len().saturating_sub(1));
                return Some(Update::Redraw);
            }
            if let Some(row) = rows.get(*selected) {
                if matches!(action.command, Command::Unpin | Command::AskRevert) {
                    let pin = row.pin.clone();
                    let id = pin.id.clone();
                    self.undo
                        .push(super::undo::Step::Unpin(Box::new(pin), *selected));
                    return Some(Update::Explore(Request::Unpin(id)));
                }
                if action.command == Command::Choose {
                    let path = row.pin.location.path.to_native().ok()?;
                    let line = row
                        .pin
                        .location
                        .range
                        .map_or(0, |range| range.start.saturating_sub(1) as usize);
                    self.modal = None;
                    return Some(self.open_source(path, line, Navigation::New));
                }
            }
        }
        if action.command == Command::Choose && matches!(self.modal, Some(Modal::SourceSearch(_))) {
            return Some(self.accept_source_search());
        }
        let update = match action.command {
            Command::ReviewToggleFold | Command::ReviewFoldAll | Command::ReviewUnfoldAll
                if self.explore.mode == MajorMode::Explore && self.focus == Pane::Main =>
            {
                if self
                    .explore
                    .fold_source(action.command, self.caret_byte(Pane::Main), height)
                    .is_some()
                {
                    self.mode = Mode::Normal;
                } else {
                    self.explore.notice =
                        Some("Syntax fold unavailable at the current location".into());
                }
                Update::Redraw
            }
            Command::SwitchMode => {
                let target = if self.explore.mode == MajorMode::Explore {
                    self.review_of_document()
                } else if let Some(source) = self.file_in_review() {
                    match source {
                        Ok((path, line, byte)) => {
                            return Some(self.open_source_at(path, line, byte, Navigation::New));
                        }
                        Err(reason) => {
                            self.explore.notice = Some(reason.into());
                            return Some(Update::Redraw);
                        }
                    }
                } else {
                    match self.source_place() {
                        Place::Source {
                            path, line, byte, ..
                        } => Place::Source {
                            path,
                            line,
                            byte,
                            identity: None,
                        },
                        other => other,
                    }
                };
                self.navigate(target, Navigation::New)
            }
            Command::JumpBack | Command::JumpForward => {
                let back = action.command == Command::JumpBack;
                let list = if back {
                    &self.explore.back
                } else {
                    &self.explore.forward
                };
                self.navigate(
                    list.last()?.clone(),
                    if back {
                        Navigation::Back
                    } else {
                        Navigation::Forward
                    },
                )
            }
            Command::OpenSource => {
                let Argument::Text(value) = &action.argument else {
                    return None;
                };
                let Some(path) = self
                    .repository
                    .as_ref()?
                    .files
                    .iter()
                    .find(|path| path.as_path() == std::path::Path::new(value))
                    .cloned()
                else {
                    self.explore.notice =
                        Some("File is outside the tracked or nonignored catalog".into());
                    return Some(Update::Redraw);
                };
                self.open_source(path, 0, Navigation::New)
            }
            Command::Basket => Update::Explore(Request::Basket),
            Command::Pin => {
                let workspace = &self.repository.as_ref()?.comparison.workspace.id;
                let location = if self.focus == Pane::Context {
                    let super::auxiliary::ContextSource::Explore(document) =
                        self.auxiliary.context.as_ref()?
                    else {
                        return None;
                    };
                    document.location(workspace, self.exact_line_selection())
                } else {
                    self.explore
                        .document
                        .as_ref()?
                        .location(workspace, self.explore.selection_range())
                };
                Update::Explore(Request::Toggle(location))
            }
            Command::OpenEditor => {
                let (request, historical) = self.editor_target()?;
                if historical {
                    // An old version is not a file that an editor can open.
                    let update = self.open_source(request.path, request.line, Navigation::New);
                    self.explore.notice = Some(
                        "This is the current file. The line you left is from an older version."
                            .into(),
                    );
                    update
                } else {
                    Update::Editor(request)
                }
            }
            Command::SourceSearch | Command::SourceSearchBackward => {
                self.explore.preview_pattern = None;
                self.modal = Some(Modal::SourceSearch(Box::new(
                    super::source_search::Dialog::new(
                        action.command == Command::SourceSearchBackward,
                    ),
                )));
                Update::Redraw
            }
            Command::ClearSearchHighlight => {
                self.explore.highlight_search = false;
                Update::Redraw
            }
            Command::SearchNext | Command::SearchPrevious => {
                self.explore.highlight_search = true;
                self.search_viewport(
                    self.explore.query_backwards ^ (action.command == Command::SearchPrevious),
                );
                Update::Redraw
            }
            Command::Visual
                if self.explore.mode == MajorMode::Explore && self.focus == Pane::Main =>
            {
                if self.exact_visual() {
                    self.carets.selection = None;
                    self.explore.selection = Some(self.explore.line);
                } else if self.explore.selection.take().is_some() {
                    self.mode = Mode::Normal;
                } else if self.explore.document.is_some() {
                    self.explore.selection = Some(self.explore.line);
                    self.mode = Mode::Visual;
                }
                Update::Redraw
            }
            Command::ReviewNextHunk | Command::ReviewPreviousHunk
                if self.explore.mode == MajorMode::Explore =>
            {
                self.next_change_in_files(action.command == Command::ReviewNextHunk)
            }
            command if self.explore.mode == MajorMode::Explore => {
                self.explore
                    .move_cursor(super::commands::review_motion(command)?, height);
                Update::Redraw
            }
            _ => return None,
        };
        self.hits = HitMap::default();
        Some(update)
    }

    pub(crate) fn explore_height(&self) -> usize {
        self.review_height()
    }

    pub(super) fn fit_explore(&mut self) {
        if self.pane_visible(Pane::Main) {
            self.explore
                .set_line(self.explore.line, self.explore_height());
        }
    }

    pub(super) fn explore_text(&mut self, key: KeyEvent) -> Option<Update> {
        self.source_search_edit(key)
    }

    pub(super) fn remember_search_jump(&mut self, cursor: Cursor, side: Side, byte: usize) {
        let previous = self.current_place();
        let target = self.make_review_place(cursor, side, byte);
        self.record_navigation(Navigation::New, previous, &target);
    }

    fn searchable_review_or_context(&self) -> bool {
        match self.focus {
            Pane::Context => self.auxiliary.context.is_some(),
            Pane::Main => self.explore.mode == MajorMode::Review && !self.review.is_empty(),
            _ => false,
        }
    }

    pub(super) fn search_viewport(&mut self, backwards: bool) {
        let Some(query) = self.explore.query_pattern.clone() else {
            return;
        };
        let previous = (self.focus == Pane::Main).then(|| self.current_place());
        if previous.is_some() {
            self.remember_jump(Pane::Main);
        }
        let byte = self.caret_byte(self.focus);
        let hit = match self.focus {
            Pane::Context => self.auxiliary.context.as_ref().and_then(|context| {
                super::caret::search_lines(
                    context.len(),
                    self.auxiliary.context_line,
                    byte,
                    &query,
                    backwards,
                    |line| context.line(line),
                )
            }),
            Pane::Main if self.explore.mode == MajorMode::Explore => {
                self.explore.document.as_ref().and_then(|doc| {
                    super::caret::search_lines(
                        doc.len(),
                        self.explore.line,
                        byte,
                        &query,
                        backwards,
                        |line| Some(doc.line(line)),
                    )
                })
            }
            Pane::Main => {
                let height = self.review_height();
                let result = self.repository.as_ref().and_then(|view| {
                    self.review
                        .find(&view.review, &query, byte, backwards, height)
                });
                self.explore.notice = result.is_none().then(|| "Text not found".into());
                if let Some(byte) = result {
                    self.set_caret_byte(byte);
                    if let Some(previous) = previous {
                        let target = self.current_place();
                        self.record_navigation(Navigation::New, previous, &target);
                    }
                }
                return;
            }
            _ => None,
        };
        self.explore.notice = hit.is_none().then(|| "Text not found".into());
        if let Some((line, byte)) = hit {
            if self.focus == Pane::Context {
                self.auxiliary.context_line = line;
            } else {
                self.explore.set_line(line, self.explore_height());
            }
            self.set_caret_byte(byte);
            if let Some(previous) = previous {
                let target = self.current_place();
                self.record_navigation(Navigation::New, previous, &target);
            }
        }
    }

    pub(super) fn saved_jump_history(&self) -> super::jumps::History {
        let mut history = self.jumps.clone();
        let record = |place: &Place| match place {
            Place::Review { record, .. } => record.as_deref().cloned(),
            Place::Saved(record) => Some((**record).clone()),
            Place::Source {
                path,
                line,
                byte,
                identity,
            } => history
                .entries
                .iter()
                .chain(history.marks.values())
                .find(|record| history.same_source(path, *line, *byte, *identity, record))
                .cloned(),
            Place::Explore => None,
        };
        let collect = |places: &[Place]| {
            let mut records: Vec<_> = places.iter().rev().filter_map(record).take(16).collect();
            records.reverse();
            records
        };
        let back = collect(&self.explore.back);
        let forward = collect(&self.explore.forward);
        history.back = back;
        history.forward = forward;
        history.bounded()
    }

    pub(super) fn restore_jump_history(&mut self) {
        let restore = |records: &[super::jumps::Record]| {
            records
                .iter()
                .cloned()
                .map(|record| Place::Saved(Box::new(record)))
                .collect()
        };
        self.explore.back = restore(&self.jumps.back);
        self.explore.forward = restore(&self.jumps.forward);
    }

    pub(super) fn make_review_place(&self, cursor: Cursor, side: Side, byte: usize) -> Place {
        Place::Review {
            cursor,
            generation: self.repository_version,
            byte,
            side,
            record: self.review_jump_record(cursor, side, byte).map(Box::new),
        }
    }

    fn review_place(&self) -> Place {
        let cursor = self.review.cursor();
        let side = self
            .repository
            .as_ref()
            .and_then(|view| view.review.files.get(cursor.file))
            .and_then(|file| file.row_line(cursor.row))
            .map_or(Side::Current, |line| self.review.line_side(line));
        self.make_review_place(cursor, side, self.caret_byte(Pane::Main))
    }

    /// The reviewed file that is open, if the review has the same contents.
    pub(crate) fn changes_in_document(&self) -> Option<(usize, &File)> {
        let document = self.explore.document.as_ref()?;
        let files = &self.repository.as_ref()?.review.files;
        let index = files.iter().position(|file| {
            file.path == document.path
                && file.source_identity(Side::Current) == Some(document.identity())
        })?;
        Some((index, &files[index]))
    }

    /// The file under the review cursor with the line and byte to read. `Err`
    /// says why there is nothing to read.
    fn file_in_review(&self) -> Option<Result<(PathBuf, usize, usize), &'static str>> {
        let cursor = self.review.cursor();
        let file = self.repository.as_ref()?.review.files.get(cursor.file)?;
        if file.kind == ChangeKind::Deleted {
            return Some(Err("This file was deleted. Only the review shows it."));
        }
        let line = file.current_line(cursor.row);
        let exact = file.row_line(cursor.row).is_some_and(|row| {
            row.current.is_some() && self.review.line_side(row) == Side::Current
        });
        let byte = if exact {
            self.caret_byte(Pane::Main)
        } else {
            0
        };
        Some(Ok((file.path.clone(), line as usize, byte)))
    }

    /// The place in the review for the line that is read. An unchanged line far
    /// from every change leads to the nearest one.
    fn review_of_document(&self) -> Place {
        let line = self.explore.line as u32;
        let Some((index, file)) = self.changes_in_document() else {
            return self.review_place();
        };
        let cursor = self.review.cursor();
        if cursor.file == index && file.current_line(cursor.row) == line {
            return self.review_place();
        }
        let row = match file.row_for_source(Side::Current, line) {
            Some(row @ Row::Line(..)) => row,
            _ => {
                let distance = |hunk: &crate::review::Hunk| {
                    let range = &hunk.current;
                    range
                        .start
                        .saturating_sub(line)
                        .max(line.saturating_sub(range.end))
                };
                (0..file.hunks.len())
                    .min_by_key(|&hunk| distance(&file.hunks[hunk]))
                    .map_or(Row::File, Row::Hunk)
            }
        };
        let byte = match row {
            Row::Line(..) => self.caret_byte(Pane::Main),
            _ => 0,
        };
        self.make_review_place(Cursor { file: index, row }, Side::Current, byte)
    }

    /// Go to another change of the open file, then to the next changed file.
    fn next_change_in_files(&mut self, forward: bool) -> Update {
        let line = self.explore.line;
        let count = self.explore.document.as_ref().map_or(0, |doc| doc.len());
        let Some((index, file)) = self.changes_in_document() else {
            self.explore.notice = Some("The review has no changes in this file.".into());
            return Update::Redraw;
        };
        let mut lines = file
            .current_changes()
            .into_iter()
            .map(|change| change.anchor(count));
        let target = if forward {
            lines.find(|&start| start > line)
        } else {
            lines.rfind(|&start| start < line)
        };
        if let Some(target) = target {
            let height = self.explore_height();
            self.explore.set_line(target, height);
            return Update::Redraw;
        }
        let files = &self.repository.as_ref().expect("a review").review.files;
        let other = |file: &std::sync::Arc<File>| {
            let changes = file.current_changes();
            let change = if forward {
                changes.first()
            } else {
                changes.last()
            }?;
            let line = change.anchor(file.source_line_count(Side::Current));
            (file.kind != ChangeKind::Deleted).then(|| (file.path.clone(), line))
        };
        let found = if forward {
            files[index + 1..].iter().find_map(other)
        } else {
            files[..index].iter().rev().find_map(other)
        };
        if let Some((path, line)) = found {
            return self.open_source(path, line, Navigation::New);
        }
        self.explore.notice = Some(
            if forward {
                "This is the last change."
            } else {
                "This is the first change."
            }
            .into(),
        );
        Update::Redraw
    }

    fn source_place(&self) -> Place {
        self.explore
            .document
            .as_ref()
            .map_or(Place::Explore, |document| Place::Source {
                path: document.path.clone(),
                line: self.explore.line,
                byte: self.caret_byte(Pane::Main),
                identity: Some(document.identity()),
            })
    }

    pub(super) fn current_place(&self) -> Place {
        match self.explore.mode {
            MajorMode::Explore => self.source_place(),
            MajorMode::Review => self.review_place(),
        }
    }

    pub(super) fn record_navigation(&mut self, motion: Navigation, place: Place, target: &Place) {
        match motion {
            Navigation::New if &place != target => {
                self.remember_jump(Pane::Main);
                if self.focus == Pane::Context {
                    self.remember_jump(Pane::Context);
                }
                remember(&mut self.explore.back, place);
                self.explore.forward.clear();
            }
            Navigation::Back => {
                self.explore.back.pop();
                remember(&mut self.explore.forward, place);
            }
            Navigation::Forward => {
                self.explore.forward.pop();
                remember(&mut self.explore.back, place);
            }
            _ => {}
        }
    }

    pub(super) fn navigate(&mut self, mut target: Place, motion: Navigation) -> Update {
        let stale_record = match &target {
            Place::Saved(record) => Some(Some(record.as_ref())),
            Place::Review {
                generation, record, ..
            } if *generation != self.repository_version => Some(record.as_deref()),
            _ => None,
        };
        if let Some(record) = stale_record {
            target = match record.and_then(|record| record.resolve(self)) {
                Some(super::search::Location::Diff {
                    cursor, side, byte, ..
                }) => self.make_review_place(cursor, side, byte),
                Some(super::search::Location::Live {
                    path,
                    line,
                    byte,
                    identity,
                }) => Place::Source {
                    path,
                    line: line.unwrap_or(0),
                    byte,
                    identity,
                },
                _ => {
                    self.explore.notice = Some("Jump source changed or belongs to another comparison; use :jumps to inspect it".into());
                    return Update::Redraw;
                }
            };
        }
        if let Place::Source {
            path,
            line,
            byte,
            identity,
        } = &target
            && (identity.is_some()
                || self
                    .explore
                    .document
                    .as_ref()
                    .is_none_or(|document| document.path != *path))
        {
            return Update::Explore(Request::Open(SourceRequest {
                path: path.clone(),
                line: *line,
                byte: *byte,
                navigation: motion,
                expected: *identity,
                selection_end: None,
            }));
        }
        let previous = self.current_place();
        self.record_navigation(motion, previous, &target);
        self.explore.read = None;
        self.explore.basket_read = None;
        self.explore.notice = None;
        self.focus = Pane::Main;
        self.zoom = false;
        self.mode = Mode::Normal;
        self.review.clear_selection();
        self.explore.selection = None;
        self.explore.mode = match target {
            Place::Review {
                cursor,
                generation,
                byte,
                side,
                ..
            } => {
                if generation == self.repository_version
                    && let Some(view) = &self.repository
                    && view.review.files.get(cursor.file).is_some()
                {
                    self.review
                        .reveal(&view.review, cursor, side, self.review_height());
                }
                self.explore.mode = MajorMode::Review;
                self.set_pane_caret_byte(Pane::Main, byte);
                MajorMode::Review
            }
            Place::Source { line, byte, .. } => {
                self.explore.set_line(line, self.explore_height());
                let text = self
                    .explore
                    .document
                    .as_ref()
                    .map(|doc| doc.line(self.explore.line))
                    .unwrap_or_default();
                self.carets.explore.set_byte(text, byte);
                MajorMode::Explore
            }
            Place::Saved(_) => unreachable!("saved locations are resolved before navigating"),
            Place::Explore => {
                // A history entry for the empty Explore viewport must not
                // point at whichever document happens to be cached now.
                self.explore.document = None;
                self.explore.line = 0;
                self.explore.top = 0;
                self.explore.folds.clear();
                self.explore.query.clear();
                self.explore.query_pattern = None;
                self.explore.highlight_search = false;
                MajorMode::Explore
            }
        };
        self.fit_review();
        self.remember_jump(Pane::Main);
        Update::Redraw
    }

    pub(super) fn open_source(
        &mut self,
        path: PathBuf,
        line: usize,
        navigation: Navigation,
    ) -> Update {
        self.open_source_at(path, line, 0, navigation)
    }

    pub(super) fn open_source_at(
        &mut self,
        path: PathBuf,
        line: usize,
        byte: usize,
        navigation: Navigation,
    ) -> Update {
        self.explore.notice = Some("Reading source…".into());
        Update::Explore(Request::Open(SourceRequest {
            path,
            line,
            byte,
            navigation,
            expected: None,
            selection_end: None,
        }))
    }

    fn editor_target(&self) -> Option<(EditorRequest, bool)> {
        let view = self.repository.as_ref()?;
        let (path, line, historical) = if self.focus == Pane::Context {
            let source = self.auxiliary.context.as_ref()?;
            (
                source.path(),
                self.auxiliary.context_line,
                source.side() == crate::review::Side::Base,
            )
        } else if self.focus == Pane::Main {
            match self.explore.mode {
                MajorMode::Explore => (
                    self.explore.document.as_ref()?.path.as_path(),
                    self.explore.line,
                    false,
                ),
                MajorMode::Review => {
                    let cursor = self.review.cursor();
                    let file = view.review.files.get(cursor.file)?;
                    let (line, historical) = match cursor.row {
                        Row::Line(_, _) | Row::Context(_, _) => {
                            let entry = file.row_line(cursor.row)?;
                            let historical =
                                self.review.line_side(entry) == crate::review::Side::Base;
                            let line = if historical {
                                entry.base
                            } else {
                                entry.current
                            };
                            (line.unwrap_or_default() as usize, historical)
                        }
                        Row::Hunk(index) => (file.hunks.get(index)?.current.start as usize, false),
                        _ => (0, false),
                    };
                    (file.path.as_path(), line, historical)
                }
            }
        } else {
            return None;
        };
        Some((
            EditorRequest {
                draft: false,
                workspace: view.comparison.workspace.clone(),
                path: path.to_owned(),
                line,
                byte: self.caret_byte(self.focus),
            },
            historical || view.comparison.historical(),
        ))
    }
}

fn direction(command: Command) -> Option<isize> {
    match command {
        Command::ReviewDown => Some(1),
        Command::ReviewUp => Some(-1),
        _ => None,
    }
}
