// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    cell::Cell,
    io::{self, IsTerminal, stdout},
    marker::PhantomData,
    panic,
    rc::Rc,
    sync::{
        Once,
        atomic::{AtomicBool, Ordering},
    },
};

#[cfg(unix)]
use crossterm::event::{
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::{
    cursor::{Hide, Show},
    event::{DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture},
    execute,
    terminal::{
        Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode,
        enable_raw_mode,
    },
};
use ratatui::{DefaultTerminal, Frame, Terminal, backend::CrosstermBackend, layout::Size};

static SESSION: AtomicBool = AtomicBool::new(false);
static MODES: AtomicBool = AtomicBool::new(false);
static MOUSE: AtomicBool = AtomicBool::new(false);
static PANIC_HOOK: Once = Once::new();
thread_local! {
    static OWNS_TERMINAL: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn input_disconnected() -> bool {
    let input = io::stdin();
    if !input.is_terminal() {
        return true;
    }
    #[cfg(unix)]
    {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};

        // A macOS PTY slave can still report terminal attributes after hangup.
        let mut descriptors = [PollFd::new(&input, PollFlags::IN)];
        let immediate = Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        poll(&mut descriptors, Some(&immediate)).is_ok()
            && descriptors[0].revents().contains(PollFlags::HUP)
    }
    #[cfg(not(unix))]
    false
}

/// Exclusive owner of the application's terminal modes.
pub struct TerminalSession {
    terminal: DefaultTerminal,
    // Drop and panic restoration belong to the thread that entered raw mode.
    owner: PhantomData<Rc<()>>,
}

impl TerminalSession {
    pub fn enter() -> io::Result<Self> {
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return Err(io::Error::other("Remeow requires an interactive terminal"));
        }
        if SESSION.swap(true, Ordering::AcqRel) {
            return Err(io::Error::other("a terminal session is already active"));
        }
        OWNS_TERMINAL.set(true);
        PANIC_HOOK.call_once(|| {
            let previous = panic::take_hook();
            panic::set_hook(Box::new(move |info| {
                if OWNS_TERMINAL.try_with(Cell::get).unwrap_or(false) {
                    let _ = leave_modes();
                }
                previous(info);
            }));
        });
        let terminal = enter_modes().and_then(|()| Terminal::new(CrosstermBackend::new(stdout())));
        match terminal {
            Ok(terminal) => Ok(Self {
                terminal,
                owner: PhantomData,
            }),
            Err(error) => {
                let _ = leave_modes();
                OWNS_TERMINAL.set(false);
                SESSION.store(false, Ordering::Release);
                Err(error)
            }
        }
    }

    pub fn size(&self) -> io::Result<Size> {
        self.terminal.size()
    }

    pub fn draw(&mut self, render: impl FnOnce(&mut Frame<'_>)) -> io::Result<()> {
        self.terminal.draw(render).map(|_| ())
    }

    pub fn mouse_capture(&mut self, enabled: bool) -> io::Result<()> {
        let current = MOUSE.load(Ordering::Acquire);
        if enabled && !current {
            MOUSE.store(true, Ordering::Release);
            execute!(stdout(), EnableMouseCapture)?;
        } else if !enabled && current {
            execute!(stdout(), DisableMouseCapture)?;
            MOUSE.store(false, Ordering::Release);
        }
        Ok(())
    }

    /// Run a foreground operation in cooked mode. The caller must stop its
    /// Crossterm event stream before handing input to an editor or child.
    pub fn suspend<T>(&mut self, run: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        let mouse_capture = MOUSE.load(Ordering::Acquire);
        leave_modes()?;
        let result = run();
        enter_modes()?;
        self.mouse_capture(mouse_capture)?;
        // A fresh fullscreen buffer redraws the surface without asking the
        // terminal to report a cursor position during input handoff.
        execute!(stdout(), Clear(ClearType::All))?;
        self.terminal = Terminal::new(CrosstermBackend::new(stdout()))?;
        result
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        let _ = leave_modes();
        OWNS_TERMINAL.set(false);
        SESSION.store(false, Ordering::Release);
    }
}

fn enter_modes() -> io::Result<()> {
    enable_raw_mode()?;
    MODES.store(true, Ordering::Release);
    execute!(stdout(), EnterAlternateScreen, EnableBracketedPaste, Hide)?;
    #[cfg(unix)]
    execute!(
        stdout(),
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    )?;
    Ok(())
}

fn leave_modes() -> io::Result<()> {
    if !MODES.swap(false, Ordering::AcqRel) {
        return Ok(());
    }
    #[cfg(unix)]
    let keyboard = execute!(stdout(), PopKeyboardEnhancementFlags);
    #[cfg(not(unix))]
    let keyboard = Ok(());
    let mouse = if MOUSE.swap(false, Ordering::AcqRel) {
        execute!(stdout(), DisableMouseCapture)
    } else {
        Ok(())
    };
    let screen = execute!(stdout(), DisableBracketedPaste, Show, LeaveAlternateScreen);
    let raw = disable_raw_mode();
    keyboard.and(mouse).and(screen).and(raw)
}
