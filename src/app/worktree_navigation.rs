// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde::{Deserialize, Serialize};

use super::{
    App, HitMap, Modal, Pane, Prompt, Update, conversations,
    explore::{MajorMode, Navigation, Request, SourceRequest},
    repository::RepositoryView,
};
use crate::{
    config::{Command, invocation::Invocation},
    review::{Cursor, Row, Side},
    store::{Store, decode_path, encode_path},
    vcs::{BackendChoice, Baseline, Workspace, configured_repository, display_text},
};

const HISTORY_LIMIT: usize = 32;

#[derive(Debug, Default, Eq, PartialEq)]
pub struct Picker {
    pub(crate) selected: usize,
    pub(crate) rows: Vec<usize>,
    pub(crate) query: Prompt,
    pub(crate) editing: bool,
}

impl Picker {
    /// The letters that act on the list, with the words on their buttons.
    pub(crate) const ACTIONS: [(char, &'static str); 6] = [
        ('n', "New"),
        ('t', "New with a task"),
        ('i', "New from an issue"),
        ('u', "Connect agent"),
        ('s', "Send a task"),
        ('o', "Show issue"),
    ];

    pub(crate) fn command(key: char) -> Option<Command> {
        Some(match key {
            'n' => Command::NewWorktree,
            't' => Command::NewTaskWorktree,
            'i' => Command::NewIssueWorktree,
            'u' => Command::AgentConnect,
            's' => Command::SendAgentTask,
            'o' => Command::WorktreeIssue,
            _ => return None,
        })
    }

    pub(crate) fn number(&self) -> Option<usize> {
        self.rows.get(self.selected).map(|row| row + 1)
    }

    fn refresh(&mut self, view: &RepositoryView, history: &History, selected: Option<usize>) {
        let terms: Vec<_> = self
            .query
            .text
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        self.rows = view
            .worktrees
            .iter()
            .enumerate()
            .filter_map(|(index, tree)| {
                let path = tree.root.to_string_lossy().to_lowercase();
                let branch = tree.branch.as_deref().unwrap_or_default().to_lowercase();
                terms
                    .iter()
                    .all(|term| {
                        super::search::fuzzy_score(&path, term).is_some()
                            || super::search::fuzzy_score(&branch, term).is_some()
                    })
                    .then_some(index)
            })
            .collect();
        self.rows.sort_by_key(|&index| {
            let tree = &view.worktrees[index];
            (
                tree.root != view.comparison.workspace.root,
                history
                    .entries
                    .iter()
                    .position(|saved| saved.is_path(&tree.root))
                    .unwrap_or(usize::MAX),
                index,
            )
        });
        self.selected = selected
            .and_then(|number| self.rows.iter().position(|&index| index + 1 == number))
            .unwrap_or_default();
    }
}

#[derive(Default, Deserialize, Serialize)]
pub(crate) struct History {
    pub(super) entries: Vec<Bookmark>,
    #[serde(skip)]
    origin: Option<Workspace>,
    #[serde(skip)]
    view: Option<String>,
    #[serde(skip)]
    pub(crate) source: Option<SourceRequest>,
}

pub(super) fn git_backend_name() -> String {
    "git".into()
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Bookmark {
    pub(super) root: Vec<u8>,
    pub(super) identity: Vec<u8>,
    #[serde(default = "git_backend_name")]
    pub(super) backend: String,
    #[serde(default)]
    pub(super) project: Vec<u8>,
    #[serde(default)]
    pub(super) branch: Option<String>,
    pub(super) base: Baseline,
    pub(super) checkpoint: Option<i64>,
    place: Place,
    focus: Pane,
    sidebar: bool,
    #[serde(default)]
    paired: bool,
    #[serde(default)]
    single_file: bool,
    drawer: bool,
    context: bool,
    thread: Option<i64>,
    #[serde(default)]
    pub(super) context_label: String,
    #[serde(default)]
    activity: Vec<super::activity::Notice>,
    #[serde(default)]
    jumps: super::jumps::History,
}

#[derive(Clone, Deserialize, Serialize)]
enum Place {
    Review(Option<ReviewLocation>),
    Source {
        path: Vec<u8>,
        line: usize,
        #[serde(default)]
        byte: usize,
    },
    Explore,
}

#[derive(Clone, Deserialize, Serialize)]
struct ReviewLocation {
    path: Vec<u8>,
    line: Option<usize>,
    #[serde(default)]
    byte: usize,
    base: bool,
}

impl Bookmark {
    pub(super) fn is_path(&self, path: &Path) -> bool {
        self.root == encode_path(path.as_os_str())
    }

    pub(super) fn matches(&self, workspace: &Workspace) -> bool {
        self.backend == workspace.id.backend.0
            && self.identity == encode_path(workspace.id.identity.as_os_str())
    }
}

impl History {
    pub(crate) fn open(
        root: &Path,
        choice: BackendChoice,
        settings: &crate::config::Settings,
        view: Option<String>,
        restore_target: bool,
    ) -> (Self, PathBuf) {
        let Some(origin) = configured_repository(root, choice, settings).ok().flatten() else {
            return (Self::default(), root.to_owned());
        };
        let mut history: Self = Store::existing(&origin)
            .ok()
            .flatten()
            .and_then(|store| store.navigation(view.as_deref()).ok().flatten())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        history.entries.truncate(HISTORY_LIMIT);
        let restored = history
            .entries
            .first()
            .and_then(|saved| decode_path(saved.root.clone()).ok().map(PathBuf::from))
            .filter(|target| {
                restore_target
                    && origin.backend().workspaces(&origin).is_ok_and(|trees| {
                        trees
                            .iter()
                            .any(|tree| tree.available && tree.root == *target)
                    })
                    && origin
                        .backend()
                        .discover(target)
                        .ok()
                        .flatten()
                        .is_some_and(|workspace| {
                            history
                                .entries
                                .first()
                                .is_some_and(|saved| saved.matches(&workspace))
                        })
            })
            .unwrap_or_else(|| origin.root.clone());
        history.origin = Some(origin);
        history.view = view;
        (history, restored)
    }

    pub(super) fn origin(&self) -> Option<&Workspace> {
        self.origin.as_ref()
    }

    pub(super) fn snapshot(&self) -> Self {
        Self {
            entries: self.entries.clone(),
            ..Self::default()
        }
    }

    pub(super) fn apply(&mut self, snapshot: &Self) {
        self.entries.clone_from(&snapshot.entries);
        self.source = None;
    }

    pub(crate) fn save(self) -> anyhow::Result<()> {
        if let Some(origin) = &self.origin
            && !self.entries.is_empty()
        {
            Store::open(origin)?
                .save_navigation(self.view.as_deref(), &serde_json::to_vec(&self)?)?;
        }
        Ok(())
    }

    pub(super) fn retained_views(&self, starting: bool) -> Vec<Bookmark> {
        self.entries
            .iter()
            .filter(|view| {
                !starting
                    || !matches!(view.base.label.as_str(), "HEAD" | "@-")
                    || view.checkpoint.is_some()
            })
            .cloned()
            .collect()
    }

    fn remember(&mut self, view: Bookmark) {
        self.entries.retain(|saved| saved.identity != view.identity);
        self.entries.insert(0, view);
        self.entries.truncate(HISTORY_LIMIT);
    }

    pub(crate) fn cached_context(&self, root: &Path) -> Option<&str> {
        self.entries
            .iter()
            .find(|view| view.is_path(root) && !view.context_label.is_empty())
            .map(|view| view.context_label.as_str())
    }

    fn previous(&self, view: &RepositoryView) -> Option<usize> {
        self.entries
            .iter()
            .filter(|saved| !saved.is_path(&view.comparison.workspace.root))
            .find_map(|saved| {
                view.worktrees
                    .iter()
                    .position(|tree| tree.available && saved.is_path(&tree.root))
            })
            .map(|index| index + 1)
    }
}

impl App {
    pub(super) fn open_worktree_picker(&mut self) {
        let mut picker = Picker::default();
        if let Some(view) = &self.repository {
            picker.refresh(view, &self.navigation, None);
        }
        self.modal = Some(Modal::Worktrees(picker));
    }

    /// Read the branches and worktrees again when they changed. The files did not,
    /// so the review stays as it is.
    pub(super) fn current_lists(&self) -> Update {
        let watch = self
            .repository
            .as_ref()
            .and_then(|view| view.watch.as_ref());
        if watch.is_some_and(|watch| watch.monitor.lists_changed()) {
            Update::Repository(super::RepositoryRequest::Refresh)
        } else {
            Update::Redraw
        }
    }

    pub(super) fn refresh_worktree_picker(&mut self) {
        if let (Some(Modal::Worktrees(picker)), Some(view)) = (&mut self.modal, &self.repository) {
            picker.refresh(view, &self.navigation, picker.number());
        }
    }

    pub(super) fn previous_worktree(&self) -> Option<usize> {
        self.navigation.previous(self.repository.as_ref()?)
    }

    pub(crate) fn selected_worktree_number(&self) -> Option<usize> {
        if let Some(Modal::Worktrees(picker)) = &self.modal {
            picker.number()
        } else {
            None
        }
    }

    pub(super) fn worktree_picker_paste(&mut self, text: &str) -> Option<Update> {
        let (Some(Modal::Worktrees(picker)), Some(view)) = (&mut self.modal, &self.repository)
        else {
            return None;
        };
        if !picker.editing {
            return None;
        }
        picker.query.paste(text);
        picker.refresh(view, &self.navigation, None);
        self.hits = HitMap::default();
        Some(Update::Redraw)
    }

    pub(super) fn worktree_picker_text(&mut self, key: KeyEvent) -> Option<Update> {
        let (Some(Modal::Worktrees(picker)), Some(view)) = (&mut self.modal, &self.repository)
        else {
            return None;
        };
        match key.code {
            KeyCode::Tab | KeyCode::BackTab => picker.editing = !picker.editing,
            KeyCode::Char('/') if !picker.editing && key.modifiers == KeyModifiers::NONE => {
                picker.editing = true;
            }
            _ if picker.editing && picker.query.edit(key) => {
                picker.refresh(view, &self.navigation, None);
            }
            KeyCode::Char(letter) if !picker.editing && key.modifiers == KeyModifiers::NONE => {
                let command = Picker::command(letter)?;
                return self
                    .command_available(command)
                    .then(|| self.invoke(Invocation::plain(command)));
            }
            _ => return None,
        }
        self.hits = HitMap::default();
        Some(Update::Redraw)
    }

    pub(crate) fn worktree_context(&self) -> String {
        let Some(view) = &self.repository else {
            return String::new();
        };
        let mut context = Vec::new();
        if let Some(link) = &view.linked_task {
            context.push(format!("#{}", display_text(&link.task.key.issue)));
        }
        if let Some(agent) = &view.binding {
            context.push(display_text(&agent.observation.label));
        }
        if self.chat.status.unread > 0 {
            context.push(format!("{} unread", self.chat.status.unread));
        }
        context.join(" · ")
    }

    pub(crate) fn remember_worktree(&mut self) {
        if self.historical() {
            if let Some(view) = &self.repository
                && let Some(mut saved) = self
                    .navigation
                    .entries
                    .iter()
                    .find(|saved| saved.matches(&view.comparison.workspace))
                    .cloned()
            {
                saved.jumps.entries = self.jumps.entries.clone();
                saved.jumps.marks = self.jumps.marks.clone();
                saved.jumps = saved.jumps.bounded();
                self.sessions.visit(&saved);
                self.navigation.remember(saved);
            }
            return;
        }
        self.capture_activity();
        if self.sessions.detached
            || self.navigation.source.is_some()
            || self.explore.read.is_some()
                && self.explore.read_navigation == Some(Navigation::Restore)
        {
            return;
        }
        let Some(view) = &self.repository else { return };
        let workspace = &view.comparison.workspace;
        if workspace.is_directory() {
            return;
        }
        let place = if self.explore.mode == MajorMode::Explore {
            match &self.explore.document {
                Some(document) => Place::Source {
                    path: encode_path(document.path.as_os_str()),
                    line: self.explore.line,
                    byte: self.caret_byte(Pane::Main),
                },
                None => Place::Explore,
            }
        } else {
            let cursor = self.review.cursor();
            Place::Review(view.review.files.get(cursor.file).map(|file| {
                let (line, base) = if let Some(row) = file.row_line(cursor.row) {
                    if self.review.line_side(row) == Side::Base {
                        (row.base, true)
                    } else {
                        (row.current, false)
                    }
                } else {
                    (None, false)
                };
                ReviewLocation {
                    path: encode_path(file.path.as_os_str()),
                    line: line.map(|line| line as usize),
                    byte: self.caret_byte(Pane::Main),
                    base,
                }
            }))
        };
        let saved = Bookmark {
            root: encode_path(workspace.root.as_os_str()),
            identity: encode_path(workspace.id.identity.as_os_str()),
            backend: workspace.id.backend.0.clone(),
            project: encode_path(
                view.project
                    .as_deref()
                    .unwrap_or(&workspace.root)
                    .as_os_str(),
            ),
            branch: view
                .worktrees
                .iter()
                .find(|tree| tree.root == workspace.root)
                .and_then(|tree| tree.branch.as_deref())
                .map(|branch| {
                    branch
                        .strip_prefix("refs/heads/")
                        .unwrap_or(branch)
                        .to_owned()
                }),
            base: view.git_base.clone(),
            checkpoint: view.checkpoint.as_ref().map(|checkpoint| checkpoint.id),
            place,
            focus: self.focus,
            sidebar: self.sidebar,
            paired: self.paired_requested,
            single_file: self.review.single_file(),
            drawer: self.drawer,
            context: self.context,
            context_label: self.worktree_context(),
            activity: self.activity.saved(),
            jumps: self.saved_jump_history(),
            thread: match &self.modal {
                Some(Modal::Conversation(conversations::Dialog::Thread { id, .. })) => Some(*id),
                _ => None,
            },
        };
        self.sessions.visit(&saved);
        self.navigation.remember(saved);
    }

    pub(super) fn restore_worktree(&mut self) {
        self.navigation.source = None;
        let Some(view) = &self.repository else { return };
        let Some(saved) = self
            .navigation
            .entries
            .iter()
            .find(|saved| saved.matches(&view.comparison.workspace))
            .cloned()
        else {
            self.focus = Pane::Main;
            return;
        };
        self.navigation.remember(saved.clone());
        self.activity.restore(saved.activity.clone());
        self.jumps = saved.jumps.clone();
        self.sidebar = saved.sidebar;
        self.paired_requested = saved.paired;
        self.drawer = saved.drawer;
        self.context = saved.context;
        self.focus = if self.pane_requested(saved.focus) {
            saved.focus
        } else {
            Pane::Main
        };
        match saved.place {
            Place::Review(Some(saved)) => {
                if let Ok(path) = decode_path(saved.path)
                    && let Some(file) = view
                        .review
                        .files
                        .iter()
                        .position(|file| file.path == Path::new(&path))
                {
                    let side = if saved.base {
                        Side::Base
                    } else {
                        Side::Current
                    };
                    let row = saved
                        .line
                        .and_then(|number| {
                            view.review.files[file]
                                .row_for_source(side, u32::try_from(number).ok()?)
                        })
                        .unwrap_or(Row::File);
                    self.review.reveal(
                        &view.review,
                        Cursor { file, row },
                        side,
                        self.review_height(),
                    );
                    let text = saved
                        .line
                        .and_then(|number| view.review.files[file].source_line(side, number as u32))
                        .unwrap_or_default();
                    self.carets.review.set_byte(text, saved.byte);
                    // The place may have been accepted.
                    let height = self.review_height();
                    self.review.hide_accepted(&view.review, height);
                }
            }
            Place::Review(None) => {}
            Place::Source { path, line, byte } => {
                if let Ok(path) = decode_path(path) {
                    self.navigation.source = Some(SourceRequest {
                        path: path.into(),
                        line,
                        byte,
                        navigation: Navigation::Restore,
                        expected: None,
                        selection_end: None,
                    });
                }
            }
            Place::Explore => {
                self.explore.mode = MajorMode::Explore;
            }
        }
        if saved.single_file && !self.review.single_file() {
            self.review.apply(
                &view.review,
                crate::review::Motion::FileScope,
                self.review_height(),
            );
        }
        if let Some(id) = saved.thread {
            self.modal = Some(Modal::Conversation(conversations::Dialog::Thread {
                id,
                room: None,
                offset_from_bottom: 0,
                draft: None,
            }));
        }
        self.restore_jump_history();
    }

    pub(crate) fn worktree_source(&mut self) -> Option<Request> {
        self.navigation.source.take().map(Request::Open)
    }
}
