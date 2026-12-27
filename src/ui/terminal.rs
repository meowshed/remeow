// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    cell::{Cell, RefCell},
    io::{self, IsTerminal, Write, stdout},
    marker::PhantomData,
    panic,
    rc::Rc,
    sync::{
        Once,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::config::Background;
#[cfg(unix)]
use crossterm::event::{
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::{
    cursor::{Hide, Show},
    event::{DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture},
    execute, queue,
    terminal::{
        BeginSynchronizedUpdate, Clear, ClearType, EndSynchronizedUpdate, EnterAlternateScreen,
        LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
    },
};
use ratatui::{Frame, Terminal, backend::CrosstermBackend, layout::Size};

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

/// Collects the output of one frame. Ratatui flushes in the middle of a frame,
/// so a flush sends nothing; `send` does.
#[derive(Clone, Default)]
struct FrameOutput(Rc<RefCell<Vec<u8>>>);

impl Write for FrameOutput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl FrameOutput {
    /// Start a frame. The terminal shows it only when it is complete, and the
    /// hidden cursor does not follow the changed cells in a terminal without
    /// synchronized updates.
    fn begin(&mut self) -> io::Result<()> {
        self.0.borrow_mut().clear();
        queue!(self, BeginSynchronizedUpdate, Hide)
    }

    fn send(&mut self, target: &mut impl Write) -> io::Result<()> {
        queue!(self, EndSynchronizedUpdate)?;
        target.write_all(&self.0.borrow())?;
        target.flush()
    }
}

/// Exclusive owner of the application's terminal modes.
pub struct TerminalSession {
    terminal: Terminal<CrosstermBackend<FrameOutput>>,
    output: FrameOutput,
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
        let output = FrameOutput::default();
        let terminal =
            enter_modes().and_then(|()| Terminal::new(CrosstermBackend::new(output.clone())));
        match terminal {
            Ok(terminal) => Ok(Self {
                terminal,
                output,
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
        self.output.begin()?;
        self.terminal.draw(render)?;
        self.output.send(&mut stdout().lock())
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

    /// Ask the terminal for its background color. The caller must stop its
    /// Crossterm event stream before, because the answer comes as input.
    pub fn background(&mut self) -> Background {
        #[cfg(unix)]
        return background::ask().unwrap_or(Background::Unknown);
        #[cfg(not(unix))]
        Background::Unknown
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
        self.terminal = Terminal::new(CrosstermBackend::new(self.output.clone()))?;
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

/// OSC 11 asks for the background. Every terminal answers the device question
/// after it, so one that does not know OSC 11 costs no waiting.
#[cfg(unix)]
mod background {
    use std::{
        io::{self, Write as _, stdin, stdout},
        time::{Duration, Instant},
    };

    use rustix::event::{PollFd, PollFlags, Timespec, poll};

    use crate::config::Background;

    const LIMIT: Duration = Duration::from_millis(200);

    pub(super) fn ask() -> io::Result<Background> {
        let mut output = stdout();
        output.write_all(b"\x1b]11;?\x1b\\\x1b[c")?;
        output.flush()?;
        let deadline = Instant::now() + LIMIT;
        let mut answer = Vec::new();
        let input = stdin();
        while !finished(&answer) && answer.len() < 1024 {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let wait = Timespec {
                tv_sec: 0,
                tv_nsec: left.subsec_nanos().into(),
            };
            if poll(&mut [PollFd::new(&input, PollFlags::IN)], Some(&wait))? == 0 {
                break;
            }
            let mut chunk = [0; 256];
            let count = rustix::io::read(&input, &mut chunk)?;
            if count == 0 {
                break;
            }
            answer.extend_from_slice(&chunk[..count]);
        }
        Ok(parse(&answer).unwrap_or(Background::Unknown))
    }

    /// The device answer is `ESC [ ? … c`.
    fn finished(answer: &[u8]) -> bool {
        answer
            .windows(3)
            .position(|bytes| bytes == b"\x1b[?")
            .is_some_and(|start| answer[start..].contains(&b'c'))
    }

    fn parse(answer: &[u8]) -> Option<Background> {
        let answer = String::from_utf8_lossy(answer);
        let color = answer.split_once("\x1b]11;rgb")?.1;
        let color = color.strip_prefix('a').unwrap_or(color).strip_prefix(':')?;
        let end = color.find(['\x07', '\x1b'])?;
        let mut channels = color[..end].split('/').map(|digits| {
            let value = u32::from_str_radix(digits, 16).ok()?;
            let most = 16_u32.checked_pow(digits.len().try_into().ok()?)? - 1;
            (digits.len() <= 4).then(|| (value * 255 / most) as u8)
        });
        let rgb = [channels.next()??, channels.next()??, channels.next()??];
        // Black and white text have the same contrast at this luminance.
        Some(if crate::config::relative_luminance(rgb) > 0.179 {
            Background::Light
        } else {
            Background::Dark
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn background_answers_are_read_in_every_common_form() {
            for (answer, expected) in [
                (
                    "\x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\\x1b[?62;c",
                    Some(Background::Dark),
                ),
                (
                    "\x1b]11;rgb:ef/f1/f5\x07\x1b[?1;2c",
                    Some(Background::Light),
                ),
                (
                    "\x1b]11;rgba:ffff/ffff/ffff/ffff\x07",
                    Some(Background::Light),
                ),
                ("\x1b[?62;c", None),
                ("\x1b]11;rgb:zz/00/00\x07", None),
                ("\x1b]11;rgb:ffff/ffff", None),
                ("\x1b]11;rgb://\x07", None),
            ] {
                assert_eq!(parse(answer.as_bytes()), expected, "{answer:?}");
            }
            assert!(finished(b"\x1b]11;rgb:0/0/0\x07\x1b[?62;c"));
            assert!(!finished(b"\x1b]11;rgb:cc/cc/cc\x07"));
        }
    }
}

/// Drops an answer that comes after the time limit, so that it is not read as
/// keys.
#[derive(Debug, Default)]
pub(crate) struct LateAnswer {
    left: usize,
    inside: bool,
}

impl LateAnswer {
    /// Expect one answer that did not come in time.
    pub(crate) fn expect(&mut self) {
        self.left = 64;
    }

    /// Whether this input belongs to the answer.
    pub(crate) fn takes(&mut self, event: &crossterm::event::Event) -> bool {
        use crossterm::event::{Event, KeyCode, KeyModifiers};
        let Event::Key(key) = event else {
            return false;
        };
        if self.left == 0 {
            return false;
        }
        if !self.inside {
            self.inside =
                key.code == KeyCode::Char(']') && key.modifiers.contains(KeyModifiers::ALT);
            return self.inside;
        }
        self.left -= 1;
        let end = (key.code == KeyCode::Char('\\') && key.modifiers.contains(KeyModifiers::ALT))
            || (key.code == KeyCode::Char('g') && key.modifiers.contains(KeyModifiers::CONTROL));
        if end {
            self.left = 0;
        }
        self.inside = self.left > 0;
        true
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

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Viewport, layout::Rect, widgets::Paragraph};

    #[derive(Default)]
    struct Writes(Vec<Vec<u8>>);

    impl Write for Writes {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.push(bytes.to_vec());
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_frame_is_one_write_with_the_cursor_hidden_until_its_end() {
        let mut output = FrameOutput::default();
        let mut terminal = Terminal::with_options(
            CrosstermBackend::new(output.clone()),
            ratatui::TerminalOptions {
                viewport: Viewport::Fixed(Rect::new(0, 0, 200, 50)),
            },
        )
        .unwrap();
        let mut writes = Writes::default();
        for text in ["a", "b"] {
            output.begin().unwrap();
            terminal
                .draw(|frame| {
                    let page = vec![text.repeat(200); 50].join("\n");
                    frame.render_widget(Paragraph::new(page), frame.area());
                    frame.set_cursor_position((3, 4));
                })
                .unwrap();
            output.send(&mut writes).unwrap();
        }
        assert_eq!(writes.0.len(), 2);
        for (frame, text) in writes.0.iter().zip(["a", "b"]) {
            let frame = std::str::from_utf8(frame).unwrap();
            assert!(frame.starts_with("\x1b[?2026h\x1b[?25l"));
            assert!(frame.ends_with("\x1b[?25h\x1b[5;4H\x1b[?2026l"));
            assert_eq!(frame.matches("\x1b[?25h").count(), 1);
            assert_eq!(frame.matches(text).count(), 200 * 50);
        }
    }
}
