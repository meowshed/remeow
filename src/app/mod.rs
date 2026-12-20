mod input;
pub(crate) mod repository;
pub mod runtime;
pub mod workers;

use std::{
    io,
    path::{Path, PathBuf},
};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::domain::WorkspaceVersion;
use input::{Command, command};
pub use repository::RepositoryRequest;
use repository::{RepositoryScan, RepositoryView};

const PROMPT_LIMIT: usize = 120;
pub(crate) const MIN_SIDE_WIDTH: u16 = 80;
pub(crate) const MIN_DRAWER_HEIGHT: u16 = 14;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Pane {
    #[default]
    Main,
    Sidebar,
    Context,
    Drawer,
}

impl Pane {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Main => "Main",
            Self::Sidebar => "Sidebar",
            Self::Context => "Context",
            Self::Drawer => "Drawer",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Normal,
    Visual,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Modal {
    Help,
    Prompt { text: String, unknown: bool },
    Worktrees { selected: usize },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Update {
    Unchanged,
    Redraw,
    Quit,
    Repository(RepositoryRequest),
}

pub struct App {
    pub(crate) workspace: PathBuf,
    pub(crate) repository: Option<RepositoryView>,
    pub(crate) repository_notice: Option<String>,
    repository_version: WorkspaceVersion,
    pub(crate) focus: Pane,
    pub(crate) mode: Mode,
    pub(crate) modal: Option<Modal>,
    pub(crate) zoom: bool,
    pub(crate) window_prefix: bool,
    sidebar: bool,
    context: bool,
    drawer: bool,
    width: u16,
    height: u16,
}

impl App {
    pub fn new(workspace: impl AsRef<Path>, width: u16, height: u16) -> Self {
        Self {
            workspace: workspace.as_ref().to_owned(),
            repository: None,
            repository_notice: None,
            repository_version: WorkspaceVersion::default(),
            focus: Pane::Main,
            mode: Mode::Normal,
            modal: None,
            zoom: false,
            window_prefix: false,
            sidebar: false,
            context: false,
            drawer: false,
            width,
            height,
        }
    }

    pub(crate) fn scan(
        &mut self,
        request: RepositoryRequest,
    ) -> io::Result<(RepositoryScan, WorkspaceVersion)> {
        let scan = RepositoryScan::new(&self.workspace, self.repository.as_ref(), request)?;
        if scan.directory() != self.workspace {
            self.repository_version.session += 1;
        }
        self.repository_version.generation += 1;
        self.repository_notice = Some("Reading workspace…".into());
        Ok((scan, self.repository_version))
    }

    pub(crate) fn scanned(&mut self, result: io::Result<Option<RepositoryView>>) {
        match result {
            Ok(Some(view)) => {
                self.workspace.clone_from(&view.comparison.workspace.root);
                self.repository = Some(view);
                self.repository_notice = None;
            }
            Ok(None) => {
                self.repository = None;
                self.repository_notice = Some("No Git worktree found".into());
            }
            Err(error) => {
                self.repository_notice = Some(
                    error
                        .to_string()
                        .lines()
                        .map(str::trim)
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            }
        }
    }

    pub(crate) fn pane_visible(&self, pane: Pane) -> bool {
        if self.zoom {
            return self.focus == pane;
        }
        match pane {
            Pane::Main => true,
            Pane::Sidebar => self.sidebar && self.width >= MIN_SIDE_WIDTH,
            Pane::Context => self.context && self.width >= MIN_SIDE_WIDTH,
            Pane::Drawer => self.drawer && self.height >= MIN_DRAWER_HEIGHT,
        }
    }

    pub fn handle(&mut self, event: Event) -> Update {
        match event {
            Event::Resize(width, height) => {
                self.width = width;
                self.height = height;
                if self.zoom {
                    let narrow_side = matches!(self.focus, Pane::Sidebar | Pane::Context)
                        && width < MIN_SIDE_WIDTH;
                    let short_drawer = self.focus == Pane::Drawer && height < MIN_DRAWER_HEIGHT;
                    if narrow_side || short_drawer {
                        self.zoom = false;
                    }
                }
                if !self.pane_visible(self.focus) {
                    self.focus = Pane::Main;
                }
                Update::Redraw
            }
            Event::Key(key) if key.kind != KeyEventKind::Release => self.key(key),
            Event::Paste(value) => {
                if let Some(Modal::Prompt { text, unknown }) = &mut self.modal {
                    append_prompt(text, &value);
                    *unknown = false;
                    return Update::Redraw;
                }
                Update::Unchanged
            }
            _ => Update::Unchanged,
        }
    }

    fn key(&mut self, key: KeyEvent) -> Update {
        if command(key, false) == Some(Command::Interrupt) {
            return Update::Quit;
        }
        if let Some(modal) = &mut self.modal {
            return match modal {
                Modal::Prompt { text, unknown } => match key.code {
                    KeyCode::Esc => {
                        self.modal = None;
                        Update::Redraw
                    }
                    KeyCode::Enter => match text.trim() {
                        "q" | "quit" => Update::Quit,
                        "help" => {
                            self.modal = Some(Modal::Help);
                            Update::Redraw
                        }
                        "worktrees" => {
                            let selected = self
                                .repository
                                .as_ref()
                                .and_then(|view| {
                                    view.worktrees.iter().position(|tree| {
                                        tree.root == view.comparison.workspace.root
                                    })
                                })
                                .unwrap_or(0);
                            self.modal = Some(Modal::Worktrees { selected });
                            Update::Redraw
                        }
                        value => match repository_request(value) {
                            Some(request) => {
                                self.modal = None;
                                Update::Repository(request)
                            }
                            None => {
                                *unknown = true;
                                Update::Redraw
                            }
                        },
                    },
                    KeyCode::Backspace => {
                        text.pop();
                        *unknown = false;
                        Update::Redraw
                    }
                    KeyCode::Char(ch)
                        if matches!(key.modifiers, KeyModifiers::NONE | KeyModifiers::SHIFT)
                            && !ch.is_control()
                            && text.len() + ch.len_utf8() <= PROMPT_LIMIT =>
                    {
                        text.push(ch);
                        *unknown = false;
                        Update::Redraw
                    }
                    _ => Update::Unchanged,
                },
                Modal::Help | Modal::Worktrees { .. }
                    if matches!(key.code, KeyCode::Esc | KeyCode::Char('q' | '?')) =>
                {
                    self.modal = None;
                    Update::Redraw
                }
                Modal::Worktrees { selected } => {
                    let Some(view) = &self.repository else {
                        return Update::Unchanged;
                    };
                    match key.code {
                        KeyCode::Char('j') | KeyCode::Down => {
                            *selected = (*selected + 1).min(view.worktrees.len().saturating_sub(1));
                        }
                        KeyCode::Char('k') | KeyCode::Up => *selected = selected.saturating_sub(1),
                        KeyCode::Enter
                            if view
                                .worktrees
                                .get(*selected)
                                .is_some_and(|tree| tree.available) =>
                        {
                            let request = RepositoryRequest::Worktree(*selected + 1);
                            self.modal = None;
                            return Update::Repository(request);
                        }
                        _ => return Update::Unchanged,
                    }
                    Update::Redraw
                }
                Modal::Help => Update::Unchanged,
            };
        }

        let prefix = std::mem::take(&mut self.window_prefix);
        match command(key, prefix) {
            Some(Command::Close) if self.mode == Mode::Visual => self.mode = Mode::Normal,
            Some(Command::Close) if self.focus != Pane::Main => self.toggle(self.focus),
            Some(Command::Close) if self.zoom => self.zoom = false,
            Some(Command::Close) if key.code == KeyCode::Char('q') => return Update::Quit,
            Some(Command::Help) => self.modal = Some(Modal::Help),
            Some(Command::Prompt) => {
                self.modal = Some(Modal::Prompt {
                    text: String::new(),
                    unknown: false,
                });
            }
            Some(Command::Visual) => {
                self.mode = match self.mode {
                    Mode::Normal => Mode::Visual,
                    Mode::Visual => Mode::Normal,
                };
            }
            Some(Command::WindowPrefix) => self.window_prefix = true,
            Some(Command::Zoom) => self.zoom = !self.zoom,
            Some(Command::Toggle(pane)) => self.toggle(pane),
            Some(Command::Focus(pane)) if self.pane_visible(pane) => self.focus = pane,
            Some(Command::Refresh) => return Update::Repository(RepositoryRequest::Refresh),
            // Comparison and source history resolve only when a feature owns
            // those capabilities. The shell still distinguishes their keys.
            _ if !prefix => return Update::Unchanged,
            _ => {}
        }
        Update::Redraw
    }

    fn toggle(&mut self, pane: Pane) {
        let open = match pane {
            Pane::Main => return,
            Pane::Sidebar => &mut self.sidebar,
            Pane::Context => &mut self.context,
            Pane::Drawer => &mut self.drawer,
        };
        *open = !*open;
        if self.focus == pane && !*open {
            self.focus = Pane::Main;
            self.zoom = false;
        } else if *open && self.pane_visible(pane) {
            self.focus = pane;
        }
    }
}

fn repository_request(value: &str) -> Option<RepositoryRequest> {
    if value == "refresh" {
        return Some(RepositoryRequest::Refresh);
    }
    let (command, argument) = value.split_once(char::is_whitespace)?;
    let argument = argument.trim();
    match command {
        "base" if !argument.is_empty() => Some(RepositoryRequest::Base(argument.into())),
        "worktree" => argument.parse().ok().map(RepositoryRequest::Worktree),
        _ => None,
    }
}

fn append_prompt(text: &mut String, paste: &str) {
    for ch in paste.chars().filter(|ch| !ch.is_control()) {
        if text.len() + ch.len_utf8() > PROMPT_LIMIT {
            break;
        }
        text.push(ch);
    }
}
