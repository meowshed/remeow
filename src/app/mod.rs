mod input;
pub mod runtime;
pub mod workers;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use input::{Command, command};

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
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Update {
    Unchanged,
    Redraw,
    Quit,
}

pub struct App {
    pub(crate) workspace: String,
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
    pub fn new(workspace: &str, width: u16, height: u16) -> Self {
        Self {
            workspace: workspace
                .chars()
                .map(|ch| if ch.is_control() { '�' } else { ch })
                .collect(),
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
                        _ => {
                            *unknown = true;
                            Update::Redraw
                        }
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
                Modal::Help if matches!(key.code, KeyCode::Esc | KeyCode::Char('q' | '?')) => {
                    self.modal = None;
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

fn append_prompt(text: &mut String, paste: &str) {
    for ch in paste.chars().filter(|ch| !ch.is_control()) {
        if text.len() + ch.len_utf8() > PROMPT_LIMIT {
            break;
        }
        text.push(ch);
    }
}
