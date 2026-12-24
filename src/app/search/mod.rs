// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

mod provider;
pub(super) use provider::fuzzy_score;

use std::{io, sync::Arc};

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

pub(crate) use provider::{Batch, Hit, Location, Query, Scope, Status, run};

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
}

pub(crate) struct Picker {
    pub id: u64,
    pub scope: Scope,
    pub query: String,
    pub rows: Vec<Hit>,
    pub selected: usize,
    pub status: Status,
    pub preview: Option<io::Result<Preview>>,
    pub preview_ticket: Option<Ticket>,
    pub notice: Option<&'static str>,
    open_when_ready: Option<bool>,
    cancel: CancellationToken,
}

impl Drop for Picker {
    fn drop(&mut self) {
        self.cancel.cancel();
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
                Ok(Preview {
                    source: ContextSource::Review { file, side },
                    line,
                    pin,
                })
            }
            Location::Directive { .. } => Err(io::Error::other(
                "Enter opens the saved directive and its replies",
            )),
        }
    }
}

impl App {
    pub(super) fn search_available(&self, command: Command) -> Option<bool> {
        if matches!(self.modal, Some(Modal::Picker)) {
            return Some(command == Command::Help);
        }
        if self.modal.is_some() && !matches!(self.modal, Some(Modal::Prompt(_))) {
            return None;
        }
        match command {
            Command::FindFiles | Command::SearchText | Command::FindSymbols => {
                Some(self.repository.is_some())
            }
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
            Command::SearchText => Scope::Repo,
            Command::FindSymbols => Scope::Symbols,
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
        let picker = self.search.picker.as_mut()?;
        if key.modifiers == KeyModifiers::CONTROL {
            return Some(match key.code {
                KeyCode::Char('s') if picker.scope.next() != picker.scope => {
                    let (scope, query) = (picker.scope.next(), picker.query.clone());
                    self.start_picker(scope, query)
                }
                KeyCode::Char('v') => self.pick_location(true),
                KeyCode::Char('p') => self.pick_pin(),
                KeyCode::Char('q') if !picker.rows.is_empty() => {
                    let rows = picker.rows.clone();
                    let selected = picker.selected;
                    self.close_picker();
                    self.install_quickfix(rows, selected)
                }
                _ => Update::Unchanged,
            });
        }
        if !matches!(key.modifiers, KeyModifiers::NONE | KeyModifiers::SHIFT) {
            return Some(Update::Unchanged);
        }
        let update = match key.code {
            KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown => {
                let step = match key.code {
                    KeyCode::Up => -1,
                    KeyCode::Down => 1,
                    KeyCode::PageUp => -10,
                    _ => 10,
                };
                let selected = picker
                    .selected
                    .saturating_add_signed(step)
                    .min(picker.rows.len().saturating_sub(1));
                if selected == picker.selected {
                    Update::Unchanged
                } else {
                    picker.selected = selected;
                    picker.preview = None;
                    picker.preview_ticket = None;
                    picker.notice = None;
                    Update::Search(Work::Preview)
                }
            }
            KeyCode::Enter => self.pick_location(false),
            KeyCode::Backspace => {
                let mut query = picker.query.clone();
                query.pop();
                let scope = picker.scope;
                self.start_picker(scope, query)
            }
            KeyCode::Char(ch) if !ch.is_control() => {
                return self.picker_paste(ch.encode_utf8(&mut [0; 4]));
            }
            _ => Update::Unchanged,
        };
        Some(update)
    }

    pub(super) fn picker_paste(&mut self, value: &str) -> Option<Update> {
        let picker = self.search.picker.as_ref()?;
        let mut query = picker.query.clone();
        for ch in value.chars().filter(|ch| !ch.is_control()) {
            if query.len() + ch.len_utf8() > 256 {
                break;
            }
            query.push(ch);
        }
        let scope = picker.scope;
        Some(self.start_picker(scope, query))
    }

    fn start_picker(&mut self, scope: Scope, query: String) -> Update {
        self.search.sequence += 1;
        self.search.picker = Some(Picker {
            id: self.search.sequence,
            scope,
            query,
            rows: Vec::new(),
            selected: 0,
            status: Status::Working,
            preview: None,
            preview_ticket: None,
            notice: None,
            open_when_ready: None,
            cancel: CancellationToken::new(),
        });
        self.hits = HitMap::default();
        Update::Search(Work::Query)
    }

    pub(super) fn close_picker(&mut self) {
        if matches!(self.modal, Some(Modal::Picker)) {
            self.modal = None;
            self.hits = HitMap::default();
        }
        self.search.picker = None;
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
        } else {
            Vec::new()
        };
        Some((
            Query {
                id: picker.id,
                scope: picker.scope,
                query: picker.query.clone(),
                workspace: view.comparison.workspace.clone(),
                files: Arc::clone(&view.files),
                review: Arc::clone(&view.review),
                file_scope: self
                    .review
                    .single_file()
                    .then_some(self.review.cursor().file),
                notes,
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
                if let Some(context) = picker.open_when_ready.take() {
                    self.pick_location(context)
                } else if first {
                    Update::Search(Work::Preview)
                } else {
                    Update::Redraw
                }
            }
            Batch::Done(id, status) if id == picker.id => {
                picker.status = status;
                picker.open_when_ready = None;
                Update::Redraw
            }
            _ => Update::Unchanged,
        }
    }

    pub(crate) fn picker_preview(&self) -> Option<PreviewRequest> {
        let view = self.repository.as_ref()?;
        let picker = self.search.picker.as_ref()?;
        Some(PreviewRequest {
            workspace: view.comparison.workspace.clone(),
            revision: view.comparison.head.clone(),
            location: picker.rows.get(picker.selected)?.location.clone(),
        })
    }

    pub(crate) fn finish_picker_preview(&mut self, ticket: Ticket, result: io::Result<Preview>) {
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
        if context && picker.scope == Scope::Directives {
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
        if self.pane_visible(Pane::Drawer) {
            self.focus = Pane::Drawer;
        }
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
            } => {
                if context && self.width < super::MIN_SIDE_WIDTH {
                    self.explore.notice =
                        Some("Widen the terminal to open the Context Split".into());
                    return Update::Redraw;
                }
                Update::Explore(Request::Open(SourceRequest {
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
                }))
            }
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
                if context && self.width >= super::MIN_SIDE_WIDTH {
                    self.install_context(ContextSource::Review { file, side }, line);
                    self.set_caret_byte(byte);
                } else if context {
                    self.explore.notice =
                        Some("Widen the terminal to open the Context Split".into());
                } else {
                    self.remember_search_jump(cursor, byte);
                    self.focus = Pane::Main;
                    self.zoom = false;
                    self.mode = super::Mode::Normal;
                    self.explore.mode = explore::MajorMode::Review;
                    self.explore.selection = None;
                    self.review
                        .reveal(&review, cursor, side, self.review_height());
                    self.set_caret_byte(byte);
                    self.fit_review();
                }
                Update::Redraw
            }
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
