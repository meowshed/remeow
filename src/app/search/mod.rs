// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

mod provider;
pub(super) use provider::fuzzy_score;

use std::{collections::VecDeque, io, sync::Arc};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio_util::sync::CancellationToken;

use super::{
    App, HitMap, Modal, Pane, Update,
    auxiliary::ContextSource,
    explore::{self, Document, Navigation, Request, SourceRequest},
};
use crate::{
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    domain::Ticket,
    review::{Row, Side},
    vcs::{Revision, Workspace},
};

pub(crate) use provider::{Batch, Hit, Identity, Location, Options, Query, Scope, Status, run};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Work {
    Query,
    Preview,
}

#[derive(Default)]
pub(crate) struct State {
    sequence: u64,
    pub picker: Option<Picker>,
    pub quickfix: Option<Vec<Hit>>,
    history: VecDeque<(Scope, String, Options)>,
}

pub(crate) struct Picker {
    pub id: u64,
    pub scope: Scope,
    pub query: String,
    pub editor: super::composer::Composer,
    pub options: Options,
    pub marks: Vec<Identity>,
    pub preview_toggled: bool,
    /// The keys go to the results and not to the text field.
    pub in_results: bool,
    preferred: Option<Identity>,
    history_index: Option<usize>,
    history_query: Option<(String, Options)>,
    pub rows: Vec<Hit>,
    pub selected: usize,
    pub status: Status,
    pub preview: Option<io::Result<Preview>>,
    pub preview_ticket: Option<Ticket>,
    pub notice: Option<&'static str>,
    open_when_ready: Option<bool>,
    /// Go to the only definition at once, in the main view or in Context.
    jump: Option<bool>,
    cancel: CancellationToken,
    catalog: Arc<provider::FileCatalog>,
}

impl Picker {
    pub(crate) fn is_marked(&self, row: &Hit) -> bool {
        self.marks.contains(&row.location.identity())
    }
    fn marked_rows(&self) -> Vec<Hit> {
        if self.marks.is_empty() {
            self.rows.clone()
        } else {
            self.rows
                .iter()
                .filter(|row| self.is_marked(row))
                .cloned()
                .collect()
        }
    }
}

impl Drop for Picker {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.catalog.cancel();
    }
}

pub(crate) struct Preview {
    pub source: ContextSource,
    pub line: usize,
    pin: Option<explore::SourceLocation>,
}

pub(crate) struct PreviewRequest {
    workspace: Workspace,
    revision: Option<Revision>,
    location: Location,
}

impl PreviewRequest {
    pub(crate) fn run(self, cancel: &CancellationToken) -> io::Result<Preview> {
        let Self {
            workspace,
            revision,
            location,
        } = self;
        let make_document = |path, raw: &[u8]| {
            Document::from_bytes(path, raw, revision, cancel).map_err(io::Error::other)
        };
        match location {
            Location::Live {
                path,
                line,
                identity,
                ..
            } => {
                let raw = workspace.source_text(&path)?;
                if identity.is_some_and(|expected| blake3::hash(&raw) != expected) {
                    return Err(io::Error::other(
                        "Search result changed on disk; run the search again",
                    ));
                }
                let document = make_document(path, &raw)?;
                let pin = document.location(&workspace.id, line.map(|line| (line, line)));
                Ok(Preview {
                    source: ContextSource::Explore(document),
                    line: line.unwrap_or(0),
                    pin: Some(pin),
                })
            }
            Location::Diff {
                file, side, line, ..
            } => {
                let pin = if side == Side::Current {
                    let text = file
                        .source_text(side)
                        .ok_or_else(|| io::Error::other("Diff source is unavailable"))?;
                    let document = make_document(file.path.clone(), text.as_bytes())?;
                    Some(document.location(&workspace.id, Some((line, line))))
                } else {
                    None
                };
                file.read_syntax(side, cancel);
                Ok(Preview {
                    source: ContextSource::Review { file, side },
                    line,
                    pin,
                })
            }
            Location::Jump { .. } => Err(io::Error::other(
                "Saved jump source is outside the current comparison or changed; Enter reopens its comparison",
            )),
            Location::Directive { .. } | Location::Thread { .. } => {
                Err(io::Error::other("Enter opens the saved conversation"))
            }
        }
    }
}

impl App {
    pub(super) fn search_available(&self, command: Command) -> Option<bool> {
        if matches!(self.modal, Some(Modal::Picker)) {
            let picker = self.search.picker.as_ref()?;
            return Some(match command {
                Command::Help | Command::Choose | Command::PickerPreview => true,
                Command::PickerRefreshFiles => picker.scope == Scope::Files,
                Command::PickerScope | Command::PickerCase | Command::PickerLiteral => {
                    picker.scope.is_text()
                }
                Command::PickerSplit => !matches!(picker.scope, Scope::Directives | Scope::Threads),
                Command::PickerPin => {
                    !self.historical()
                        && !matches!(
                            picker.scope,
                            Scope::Directives | Scope::Threads | Scope::Jumps
                        )
                }
                Command::PickerMove
                | Command::PickerRow
                | Command::PickerMark
                | Command::PickerMarkRow
                | Command::PickerAll
                | Command::PickerQuickfix => !picker.rows.is_empty(),
                Command::PickerOlderQuery => self
                    .search
                    .history
                    .iter()
                    .any(|(scope, _, _)| *scope == picker.scope),
                Command::PickerNewerQuery => picker.history_index.is_some(),
                _ => false,
            });
        }
        if self.modal.is_some() && !matches!(self.modal, Some(Modal::Prompt(_))) {
            return None;
        }
        match command {
            Command::FindFiles
            | Command::SearchText
            | Command::FindSymbols
            | Command::FindDocumentSymbols
            | Command::SearchTracked
            | Command::SearchOpen
            | Command::SearchTodos => Some(self.repository.is_some()),
            Command::QuickfixNext | Command::QuickfixPrevious | Command::QuickfixClear => Some(
                self.search
                    .quickfix
                    .as_ref()
                    .is_some_and(|rows| !rows.is_empty()),
            ),
            _ => None,
        }
    }

    pub(super) fn search_command(&mut self, command: Command) -> Option<Update> {
        let scope = match command {
            Command::FindFiles => Scope::Files,
            Command::JumpHistory => Scope::Jumps,
            Command::SearchText => {
                if self.historical() {
                    Scope::Diff
                } else {
                    Scope::Repo
                }
            }
            Command::FindSymbols => Scope::Symbols,
            Command::FindDocumentSymbols => Scope::DocumentSymbols,
            Command::SearchTracked => {
                if self.historical() {
                    Scope::Diff
                } else {
                    Scope::Tracked
                }
            }
            Command::SearchOpen => Scope::Open,
            Command::SearchTodos => {
                if self.historical() {
                    Scope::Diff
                } else {
                    Scope::Todos
                }
            }
            Command::QuickfixClear => {
                self.search.quickfix = None;
                self.auxiliary.drawer = 0;
                self.hits = HitMap::default();
                return Some(Update::Redraw);
            }
            Command::QuickfixNext | Command::QuickfixPrevious => {
                let step = if command == Command::QuickfixNext {
                    1
                } else {
                    -1
                };
                let n = self.search.quickfix.as_ref()?.len();
                let index = (self.auxiliary.drawer as isize + step).rem_euclid(n as isize) as usize;
                return self.open_quickfix(index);
            }
            _ => return None,
        };
        self.modal = Some(Modal::Picker);
        Some(self.start_picker(scope, String::new()))
    }

    pub(super) fn picker_key(&mut self, key: KeyEvent) -> Option<Update> {
        if !matches!(self.modal, Some(Modal::Picker)) {
            return None;
        }
        let plain = |command| Invocation::plain(command);
        let move_by = |step| Invocation {
            command: Command::PickerMove,
            argument: Argument::Signed(step),
        };
        let vim = self.settings.keymap.keys == crate::config::KeySet::Vim;
        let picker = self.search.picker.as_mut()?;
        if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            picker.in_results = !picker.in_results;
            return Some(Update::Redraw);
        }
        if picker.in_results && matches!(key.modifiers, KeyModifiers::NONE | KeyModifiers::SHIFT) {
            let last = isize::try_from(picker.rows.len()).unwrap_or(isize::MAX);
            let command = match key.code {
                KeyCode::Char('/') => {
                    picker.in_results = false;
                    return Some(Update::Redraw);
                }
                KeyCode::Char('j') if vim => move_by(1),
                KeyCode::Char('k') if vim => move_by(-1),
                KeyCode::Char('g') if vim => move_by(-last),
                KeyCode::Char('G') if vim => move_by(last),
                KeyCode::Home => move_by(-last),
                KeyCode::End => move_by(last),
                KeyCode::Char(' ') => plain(Command::PickerMark),
                KeyCode::Char('a') => plain(Command::PickerAll),
                KeyCode::Char('p') => plain(Command::PickerPin),
                KeyCode::Char('v') => plain(Command::PickerSplit),
                KeyCode::Char('l') => plain(Command::PickerQuickfix),
                KeyCode::Char('o') => plain(Command::PickerPreview),
                KeyCode::Char('r') => plain(Command::PickerRefreshFiles),
                KeyCode::Char(_) => return Some(Update::Unchanged),
                _ => move_by(0),
            };
            if command != move_by(0) {
                return Some(self.invoke(command));
            }
        }
        let action = match (key.code, key.modifiers) {
            (KeyCode::Up, _) | (KeyCode::Char('k'), KeyModifiers::CONTROL) => Some(move_by(-1)),
            (KeyCode::Down, _) | (KeyCode::Char('j'), KeyModifiers::CONTROL) => Some(move_by(1)),
            (KeyCode::PageUp, _) => Some(move_by(-10)),
            (KeyCode::PageDown, _) => Some(move_by(10)),
            (KeyCode::Enter, KeyModifiers::NONE) => Some(plain(Command::Choose)),
            (KeyCode::Char('r'), KeyModifiers::CONTROL) => Some(plain(Command::PickerRefreshFiles)),
            (KeyCode::Char('s'), KeyModifiers::CONTROL) => Some(plain(Command::PickerScope)),
            (KeyCode::Char('v'), KeyModifiers::CONTROL) => Some(plain(Command::PickerSplit)),
            (KeyCode::Char('p'), KeyModifiers::CONTROL) if vim => Some(move_by(-1)),
            (KeyCode::Char('n'), KeyModifiers::CONTROL) if vim => Some(move_by(1)),
            (KeyCode::Char('q'), KeyModifiers::CONTROL) => Some(plain(Command::PickerQuickfix)),
            (KeyCode::Char('x'), KeyModifiers::CONTROL) => Some(plain(Command::PickerMark)),
            (KeyCode::Char('a'), KeyModifiers::ALT) => Some(plain(Command::PickerAll)),
            (KeyCode::Char('c'), KeyModifiers::ALT) => Some(plain(Command::PickerCase)),
            (KeyCode::Char('r'), KeyModifiers::ALT) => Some(plain(Command::PickerLiteral)),
            _ => None,
        };
        // Alt-up/down recall recent queries instead of moving the result caret.
        let action = if key.modifiers == KeyModifiers::ALT && key.code == KeyCode::Up {
            Some(plain(Command::PickerOlderQuery))
        } else if key.modifiers == KeyModifiers::ALT && key.code == KeyCode::Down {
            Some(plain(Command::PickerNewerQuery))
        } else {
            action
        };
        if let Some(action) = action {
            return Some(self.invoke(action));
        }
        let picker = self.search.picker.as_mut()?;
        if picker.in_results {
            return Some(Update::Unchanged);
        }
        let old = picker.query.clone();
        if picker.editor.edit_single(&mut picker.query, key, 256) {
            if old != picker.query {
                picker.history_index = None;
                picker.history_query = None;
                return Some(self.restart_picker());
            }
            return Some(Update::Redraw);
        }
        Some(Update::Unchanged)
    }

    pub(super) fn picker_paste(&mut self, value: &str) -> Option<Update> {
        let picker = self.search.picker.as_mut()?;
        picker.in_results = false;
        let old = picker.query.clone();
        picker.editor.paste_single(&mut picker.query, value, 256);
        if old == picker.query {
            return Some(Update::Redraw);
        }
        picker.history_index = None;
        picker.history_query = None;
        Some(self.restart_picker())
    }

    pub(super) fn picker_action(&mut self, action: &Invocation) -> Option<Update> {
        if !matches!(self.modal, Some(Modal::Picker)) {
            return None;
        }
        let picker = self.search.picker.as_mut()?;
        let update = match action.command {
            Command::Choose => self.pick_location(false),
            Command::PickerSplit => self.pick_location(true),
            Command::PickerPin => self.pick_pin(),
            Command::PickerQuickfix => {
                let selected = picker
                    .rows
                    .get(picker.selected)
                    .map(|row| row.location.identity());
                let rows = picker.marked_rows();
                let index = selected
                    .and_then(|selected| {
                        rows.iter()
                            .position(|row| row.location.identity() == selected)
                    })
                    .unwrap_or(0);
                if rows.is_empty() {
                    return Some(Update::Unchanged);
                }
                self.close_picker();
                self.install_quickfix(rows, index)
            }
            Command::PickerMove | Command::PickerRow => {
                let selected = match action.argument {
                    Argument::Signed(step) => picker.selected.saturating_add_signed(step),
                    Argument::Number(index) => index.saturating_sub(1),
                    _ => return Some(Update::Unchanged),
                }
                .min(picker.rows.len().saturating_sub(1));
                if picker.selected == selected {
                    Update::Unchanged
                } else {
                    picker.selected = selected;
                    picker.preferred = None;
                    picker.preview = None;
                    picker.preview_ticket = None;
                    picker.notice = None;
                    Update::Search(Work::Preview)
                }
            }
            Command::PickerMark | Command::PickerMarkRow => {
                let index = if let Argument::Number(index) = action.argument {
                    index.saturating_sub(1)
                } else {
                    picker.selected
                };
                if let Some(row) = picker.rows.get(index) {
                    let key = row.location.identity();
                    if let Some(index) = picker.marks.iter().position(|marked| *marked == key) {
                        picker.marks.remove(index);
                    } else {
                        picker.marks.push(key);
                    }
                }
                Update::Redraw
            }
            Command::PickerAll => {
                if !picker.rows.is_empty() && picker.rows.iter().all(|row| picker.is_marked(row)) {
                    picker.marks.clear();
                } else {
                    picker.marks = picker
                        .rows
                        .iter()
                        .map(|row| row.location.identity())
                        .collect();
                }
                Update::Redraw
            }
            Command::PickerPreview => {
                picker.preview_toggled = !picker.preview_toggled;
                Update::Redraw
            }
            Command::PickerRefreshFiles if picker.scope == Scope::Files => {
                picker.catalog.cancel();
                picker.catalog = Arc::new(provider::FileCatalog::default());
                self.restart_picker()
            }
            Command::PickerScope if picker.scope.next() != picker.scope => {
                picker.scope = picker.scope.next();
                if self
                    .repository
                    .as_ref()
                    .is_some_and(|view| view.comparison.historical())
                    && matches!(
                        picker.scope,
                        Scope::Repo | Scope::Tracked | Scope::Open | Scope::Todos | Scope::Changed
                    )
                {
                    picker.scope = Scope::Diff;
                }
                picker.marks.clear();
                picker.history_index = None;
                self.restart_picker()
            }
            Command::PickerCase | Command::PickerLiteral if picker.scope.is_text() => {
                if action.command == Command::PickerCase {
                    picker.options.case_sensitive = !picker.options.case_sensitive;
                } else {
                    picker.options.literal = !picker.options.literal;
                }
                self.restart_picker()
            }
            Command::PickerOlderQuery | Command::PickerNewerQuery => {
                self.recall_picker_query(action.command == Command::PickerOlderQuery)
            }
            _ => return None,
        };
        Some(update)
    }

    fn recall_picker_query(&mut self, older: bool) -> Update {
        let Some(picker) = &mut self.search.picker else {
            return Update::Unchanged;
        };
        let recent: Vec<_> = self
            .search
            .history
            .iter()
            .filter(|(scope, _, _)| *scope == picker.scope)
            .collect();
        if recent.is_empty() {
            return Update::Unchanged;
        }
        if older {
            if picker.history_index.is_none() {
                picker.history_query = Some((picker.query.clone(), picker.options));
            }
            let index = picker
                .history_index
                .map_or(0, |index| (index + 1).min(recent.len() - 1));
            picker.history_index = Some(index);
            picker.query.clone_from(&recent[index].1);
            picker.options = recent[index].2;
        } else if let Some(index) = picker.history_index {
            if let Some(index) = index.checked_sub(1) {
                picker.history_index = Some(index);
                picker.query.clone_from(&recent[index].1);
                picker.options = recent[index].2;
            } else {
                picker.history_index = None;
                if let Some((query, options)) = picker.history_query.take() {
                    picker.query = query;
                    picker.options = options;
                }
            }
        } else {
            return Update::Unchanged;
        }
        picker.editor = Default::default();
        self.restart_picker()
    }

    fn restart_picker(&mut self) -> Update {
        let Some(picker) = &mut self.search.picker else {
            return Update::Unchanged;
        };
        self.search.sequence += 1;
        picker.preferred = picker
            .rows
            .get(picker.selected)
            .map(|row| row.location.identity())
            .or(picker.preferred.take());
        picker.cancel.cancel();
        picker.cancel = CancellationToken::new();
        picker.id = self.search.sequence;
        picker.rows.clear();
        picker.selected = 0;
        picker.status = Status::Working;
        picker.preview = None;
        picker.preview_ticket = None;
        picker.notice = None;
        picker.open_when_ready = None;
        picker.jump = None;
        self.hits = HitMap::default();
        Update::Search(Work::Query)
    }

    fn start_picker(&mut self, scope: Scope, query: String) -> Update {
        self.search.sequence += 1;
        self.search.picker = Some(Picker {
            id: self.search.sequence,
            scope,
            query,
            editor: Default::default(),
            options: Options::default(),
            marks: Vec::new(),
            preview_toggled: false,
            in_results: false,
            preferred: None,
            history_index: None,
            history_query: None,
            rows: Vec::new(),
            selected: 0,
            status: Status::Working,
            preview: None,
            preview_ticket: None,
            notice: None,
            open_when_ready: None,
            jump: None,
            cancel: CancellationToken::new(),
            catalog: Arc::new(provider::FileCatalog::default()),
        });
        self.hits = HitMap::default();
        Update::Search(Work::Query)
    }

    pub(super) fn close_picker(&mut self) {
        if matches!(self.modal, Some(Modal::Picker)) {
            self.modal = None;
            self.hits = HitMap::default();
        }
        if let Some(picker) = self.search.picker.take()
            && !picker.query.trim().is_empty()
        {
            let entry = (picker.scope, picker.query.clone(), picker.options);
            self.search.history.retain(|saved| *saved != entry);
            self.search.history.push_front(entry);
            self.search.history.truncate(32);
        }
    }

    pub(super) fn fallback_symbols(&mut self, id: u64) -> Update {
        let Some(picker) = self.search.picker.as_mut().filter(|picker| picker.id == id) else {
            return Update::Unchanged;
        };
        picker.scope = if picker.scope == Scope::DocumentSymbols {
            Scope::SyntaxSymbols
        } else {
            Scope::Definitions
        };
        picker.options.literal = true;
        picker.options.part_of_name = true;
        let update = self.restart_picker();
        if let Some(picker) = self.search.picker.as_mut() {
            picker.notice = Some("No language server. The names are found in the code itself");
        }
        update
    }

    /// Look for a name in the text of the project. `context` opens the result
    /// beside the main view.
    pub(super) fn find_by_name(&mut self, name: String, definition: bool, context: bool) -> Update {
        self.modal = Some(Modal::Picker);
        let scope = if definition {
            Scope::Definitions
        } else {
            Scope::Uses
        };
        let update = self.start_picker(scope, name);
        if let Some(picker) = self.search.picker.as_mut() {
            picker.jump = definition.then_some(context);
        }
        update
    }

    pub(crate) fn picker_query(&self) -> Option<(Query, CancellationToken)> {
        let view = self.repository.as_ref()?;
        let picker = self.search.picker.as_ref()?;
        let notes = if picker.scope == Scope::Directives {
            self.directives
                .entries
                .iter()
                .filter_map(|entry| {
                    let location = entry.location();
                    let path = location.path.to_native().ok()?;
                    let line = location
                        .range
                        .map(|range| range.start.saturating_sub(1) as usize);
                    let directive = &entry.saved.directive;
                    Some((
                        Location::Directive {
                            id: directive.id.clone(),
                            path,
                            line,
                        },
                        directive.instruction.clone(),
                    ))
                })
                .collect()
        } else if picker.scope == Scope::Jumps {
            self.jumps
                .marks
                .iter()
                .map(|(name, record)| {
                    (
                        Location::Jump {
                            record: record.clone(),
                            mark: Some(name.clone()),
                        },
                        record.snippet.clone(),
                    )
                })
                .chain(self.jumps.entries.iter().rev().map(|record| {
                    (
                        Location::Jump {
                            record: record.clone(),
                            mark: None,
                        },
                        record.snippet.clone(),
                    )
                }))
                .collect()
        } else {
            Vec::new()
        };
        let sources = match picker.scope {
            Scope::Open => {
                let mut sources = Vec::new();
                if let Some((main, _)) = self.initial_context() {
                    sources.push(main);
                }
                if let Some(context) = self.auxiliary.context.as_ref().filter(|_| self.context)
                    && !sources.iter().any(|source| {
                        source.path() == context.path() && source.identity() == context.identity()
                    })
                {
                    sources.push(context.clone());
                }
                sources
            }
            Scope::SyntaxSymbols | Scope::Definitions => {
                if self.focus == Pane::Context {
                    self.auxiliary.context.clone().into_iter().collect()
                } else {
                    self.initial_context()
                        .map(|(source, _)| source)
                        .into_iter()
                        .collect()
                }
            }
            _ => Vec::new(),
        };
        let todo_markers = self.settings.todo_markers.clone().unwrap_or_else(|| {
            ["TODO", "FIXME", "HACK", "BUG", "NOTE"]
                .into_iter()
                .map(str::to_owned)
                .collect()
        });
        Some((
            Query {
                id: picker.id,
                scope: picker.scope,
                query: picker.query.clone(),
                options: picker.options,
                workspace: view.comparison.workspace.clone(),
                catalog: Arc::clone(&picker.catalog),
                review: Arc::clone(&view.review),
                file_scope: self
                    .review
                    .single_file()
                    .then_some(self.review.cursor().file),
                notes,
                sources,
                todo_markers,
            },
            picker.cancel.clone(),
        ))
    }

    pub(crate) fn picker_batch(&mut self, batch: Batch) -> Update {
        let Some(picker) = &mut self.search.picker else {
            return Update::Unchanged;
        };
        match batch {
            Batch::Hits(id, rows) if id == picker.id => {
                let first = picker.rows.is_empty();
                picker.rows.extend(rows);
                let mut changed = first;
                if let Some(preferred) = &picker.preferred
                    && let Some(index) = picker
                        .rows
                        .iter()
                        .position(|row| &row.location.identity() == preferred)
                {
                    picker.selected = index;
                    picker.preferred = None;
                    picker.preview = None;
                    picker.preview_ticket = None;
                    changed = true;
                }
                if let Some(context) = picker.open_when_ready.take() {
                    self.pick_location(context)
                } else if changed {
                    Update::Search(Work::Preview)
                } else {
                    Update::Redraw
                }
            }
            Batch::Done(id, status) if id == picker.id => {
                picker.status = status;
                picker.preferred = None;
                picker.marks.retain(|marked| {
                    picker
                        .rows
                        .iter()
                        .any(|row| row.location.identity() == *marked)
                });
                picker.open_when_ready = None;
                let jump = picker.jump.take();
                let done = matches!(
                    picker.status,
                    Status::Ready {
                        scan_limit: false,
                        ..
                    }
                );
                match jump {
                    Some(context) if done && picker.rows.len() == 1 => self.pick_location(context),
                    Some(_) if picker.rows.is_empty() => {
                        picker.scope = Scope::Uses;
                        let update = self.restart_picker();
                        if let Some(picker) = self.search.picker.as_mut() {
                            picker.notice = Some("No definition found · these are the uses");
                        }
                        update
                    }
                    _ => Update::Redraw,
                }
            }
            _ => Update::Unchanged,
        }
    }

    pub(crate) fn picker_preview(&self) -> Option<PreviewRequest> {
        let view = self.repository.as_ref()?;
        if matches!(self.modal, Some(Modal::Hierarchy)) {
            let site = self.hierarchy.session.as_ref()?.tree.site()?;
            return Some(PreviewRequest {
                workspace: view.comparison.workspace.clone(),
                revision: view.comparison.head.clone(),
                location: Location::Live {
                    path: site.native_path()?,
                    line: Some(site.line),
                    byte: site.byte,
                    identity: Some(blake3::Hash::from_bytes(site.identity)),
                },
            });
        }
        let picker = self.search.picker.as_ref()?;
        Some(PreviewRequest {
            workspace: view.comparison.workspace.clone(),
            revision: view.comparison.head.clone(),
            location: match &picker.rows.get(picker.selected)?.location {
                Location::Jump { record, .. } => record
                    .resolve(self)
                    .unwrap_or_else(|| picker.rows[picker.selected].location.clone()),
                other => other.clone(),
            },
        })
    }

    pub(crate) fn set_picker_preview_ticket(&mut self, ticket: Ticket) {
        if matches!(self.modal, Some(Modal::Hierarchy)) {
            self.hierarchy.preview_ticket = Some(ticket);
        } else if let Some(picker) = &mut self.search.picker {
            picker.preview_ticket = Some(ticket);
        }
    }

    pub(crate) fn finish_picker_preview(&mut self, ticket: Ticket, result: io::Result<Preview>) {
        if self.hierarchy.preview_ticket == Some(ticket) {
            self.hierarchy.preview = Some(result);
            self.hierarchy.preview_ticket = None;
            return;
        }

        if let Some(picker) = &mut self.search.picker
            && picker.preview_ticket == Some(ticket)
        {
            picker.preview = Some(result);
            picker.preview_ticket = None;
            picker.notice = None;
        }
    }

    fn pick_location(&mut self, context: bool) -> Update {
        let Some(picker) = &mut self.search.picker else {
            return Update::Unchanged;
        };
        if context && matches!(picker.scope, Scope::Directives | Scope::Threads) {
            return Update::Unchanged;
        }
        let Some(row) = picker.rows.get(picker.selected).cloned() else {
            if matches!(picker.status, Status::Working) {
                picker.open_when_ready = Some(context);
            }
            return Update::Unchanged;
        };
        self.close_picker();
        self.open_search_hit(row, context)
    }

    fn pick_pin(&mut self) -> Update {
        let Some(picker) = &mut self.search.picker else {
            return Update::Unchanged;
        };
        if !picker.marks.is_empty() {
            let generation = self.repository.as_ref().map(|view| view.review.generation);
            let selected: Option<Vec<_>> = picker
                .marked_rows()
                .into_iter()
                .map(|row| match row.location {
                    Location::Live {
                        path,
                        line,
                        identity,
                        ..
                    } => Some(explore::SearchPin {
                        path,
                        line,
                        identity,
                    }),
                    Location::Diff {
                        file,
                        side: Side::Current,
                        line,
                        version,
                        ..
                    } if Some(version) == generation => Some(explore::SearchPin {
                        path: file.path.clone(),
                        line: Some(line),
                        identity: file.source_identity(Side::Current),
                    }),
                    _ => None,
                })
                .collect();
            if let Some(selected) = selected
                && !selected.is_empty()
            {
                self.close_picker();
                return Update::Explore(Request::AddSearchPins(selected));
            }
            picker.notice = Some("Mark only current source results to pin them together");
            return Update::Redraw;
        }
        if let Some(Ok(preview)) = &picker.preview
            && let Some(location) = &preview.pin
        {
            let update = Update::Explore(Request::AddPin(location.clone()));
            self.close_picker();
            return update;
        }
        picker.notice = Some(if picker.preview_ticket.is_some() {
            "Wait for the current source preview to pin this result"
        } else {
            "Pin a current file or line from the results"
        });
        Update::Redraw
    }

    pub(super) fn open_quickfix(&mut self, index: usize) -> Option<Update> {
        let row = self.search.quickfix.as_ref()?.get(index)?.clone();
        self.auxiliary.drawer = index;
        Some(self.open_search_hit(row, false))
    }

    pub(super) fn install_quickfix(&mut self, rows: Vec<Hit>, selected: usize) -> Update {
        self.search.quickfix = Some(rows);
        self.auxiliary.drawer = selected;
        self.drawer = true;
        self.zoom = false;
        self.focus = Pane::Drawer;
        self.fit_review();
        self.fit_explore();
        Update::Redraw
    }

    pub(super) fn open_search_hit(&mut self, hit: Hit, context: bool) -> Update {
        self.explore.notice = None;
        match hit.location {
            Location::Live {
                path,
                line,
                byte,
                identity,
            } => Update::Explore(Request::Open(SourceRequest {
                path,
                line: line.unwrap_or(0),
                byte,
                expected: identity,
                selection_end: None,
                navigation: if context {
                    Navigation::Context
                } else {
                    Navigation::New
                },
            })),
            Location::Diff {
                file,
                side,
                line,
                byte,
                cursor,
                version,
            } => {
                let Some(review) = self
                    .repository
                    .as_ref()
                    .filter(|view| view.review.generation == version)
                    .map(|view| Arc::clone(&view.review))
                else {
                    self.explore.notice = Some("Diff changed; run the search again".into());
                    return Update::Redraw;
                };
                if context {
                    self.install_context(ContextSource::Review { file, side }, line);
                    self.set_caret_byte(byte);
                    self.remember_jump(Pane::Context);
                } else {
                    self.remember_search_jump(cursor, side, byte);
                    self.focus = Pane::Main;
                    self.zoom = false;
                    self.mode = super::Mode::Normal;
                    self.explore.mode = explore::MajorMode::Review;
                    self.explore.selection = None;
                    self.review
                        .reveal(&review, cursor, side, self.review_height());
                    self.set_caret_byte(byte);
                    self.remember_jump(Pane::Main);
                    self.fit_review();
                }
                Update::Redraw
            }
            Location::Jump { record, .. } => self.open_jump(record, context),
            Location::Thread { id, .. } => self.open_conversation(id),
            Location::Directive { id, .. } => self.invoke(Invocation {
                command: Command::DirectiveThread,
                argument: Argument::Text(id),
            }),
        }
    }

    pub(crate) fn picker_file_mark(&self, hit: &Hit) -> char {
        let Location::Live {
            path, line: None, ..
        } = &hit.location
        else {
            return ' ';
        };
        let Some(view) = &self.repository else {
            return ' ';
        };
        if let Some(index) = view.review.files.iter().position(|file| &file.path == path) {
            let cursor = crate::review::Cursor {
                file: index,
                row: Row::File,
            };
            if self.needs_fix(cursor) {
                '!'
            } else if self.review.accepted(cursor) {
                '✓'
            } else {
                'M'
            }
        } else {
            ' '
        }
    }
}
