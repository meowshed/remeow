pub(crate) mod repository;
pub mod runtime;
pub mod workers;

use std::{
    io,
    path::{Path, PathBuf},
};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::{
    config::{
        Command, Settings,
        keys::{Match, Stroke},
    },
    domain::WorkspaceVersion,
};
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
    ConfigError { message: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Update {
    Unchanged,
    Redraw,
    Quit,
    Repository(RepositoryRequest),
    ReloadConfig,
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
    pub(crate) prefix: Option<Stroke>,
    pub(crate) settings: Settings,
    pub(crate) truecolor: bool,
    pub(crate) config_notice: Option<String>,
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
            prefix: None,
            settings: Settings::default(),
            truecolor: false,
            config_notice: None,
            sidebar: false,
            context: false,
            drawer: false,
            width,
            height,
        }
    }

    pub fn configure(&mut self, settings: Settings, truecolor: bool) {
        self.settings = settings;
        self.truecolor = truecolor;
        self.prefix = None;
    }

    pub(crate) fn command_available(&self, command: Command) -> bool {
        match command {
            Command::FocusMain => self.pane_visible(Pane::Main),
            Command::FocusSidebar => self.pane_visible(Pane::Sidebar),
            Command::FocusContext => self.pane_visible(Pane::Context),
            Command::FocusDrawer => self.pane_visible(Pane::Drawer),
            Command::ToggleSidebar | Command::ToggleContext => self.width >= MIN_SIDE_WIDTH,
            Command::ToggleDrawer => self.height >= MIN_DRAWER_HEIGHT,
            Command::Compare | Command::JumpForward => false,
            _ => true,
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
        let Some(stroke) = Stroke::new(key) else {
            return Update::Unchanged;
        };
        if stroke.interrupt() {
            return Update::Quit;
        }
        let direct = self.settings.keymap.resolve(None, stroke);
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
                        "reload" => {
                            self.modal = None;
                            Update::ReloadConfig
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
                Modal::Help | Modal::Worktrees { .. } | Modal::ConfigError { .. }
                    if key.code == KeyCode::Esc
                        || matches!(direct, Match::Command(Command::Close | Command::Help)) =>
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
                Modal::Help | Modal::ConfigError { .. } => Update::Unchanged,
            };
        }

        let prefix = self.prefix.take();
        if key.code == KeyCode::Esc {
            return if prefix.is_some() {
                Update::Redraw
            } else {
                self.close(false)
            };
        }
        let command = match self.settings.keymap.resolve(prefix, stroke) {
            Match::Prefix => {
                self.prefix = Some(stroke);
                return Update::Redraw;
            }
            Match::Command(command) if self.command_available(command) => command,
            _ if prefix.is_some() => return Update::Redraw,
            _ => return Update::Unchanged,
        };
        match command {
            Command::Close => return self.close(true),
            Command::Help => self.modal = Some(Modal::Help),
            Command::Prompt => {
                self.modal = Some(Modal::Prompt {
                    text: String::new(),
                    unknown: false,
                });
            }
            Command::Visual => {
                self.mode = match self.mode {
                    Mode::Normal => Mode::Visual,
                    Mode::Visual => Mode::Normal,
                };
            }
            Command::Zoom => self.zoom = !self.zoom,
            Command::ToggleSidebar => self.toggle(Pane::Sidebar),
            Command::ToggleContext => self.toggle(Pane::Context),
            Command::ToggleDrawer => self.toggle(Pane::Drawer),
            Command::FocusMain => self.focus = Pane::Main,
            Command::FocusSidebar => self.focus = Pane::Sidebar,
            Command::FocusContext => self.focus = Pane::Context,
            Command::FocusDrawer => self.focus = Pane::Drawer,
            Command::Refresh => return Update::Repository(RepositoryRequest::Refresh),
            Command::ReloadConfig => return Update::ReloadConfig,
            Command::Compare | Command::JumpForward => return Update::Unchanged,
        }
        Update::Redraw
    }

    fn close(&mut self, quit: bool) -> Update {
        if self.mode == Mode::Visual {
            self.mode = Mode::Normal;
        } else if self.focus != Pane::Main {
            self.toggle(self.focus);
        } else if self.zoom {
            self.zoom = false;
        } else {
            return if quit {
                Update::Quit
            } else {
                Update::Unchanged
            };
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
