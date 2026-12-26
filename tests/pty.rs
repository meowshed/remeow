// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use std::{
    fs,
    io::{self, Read},
    os::fd::{AsFd, AsRawFd, OwnedFd},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

use crossterm::{
    event::{Event, KeyCode, KeyModifiers, read},
    terminal::is_raw_mode_enabled,
};
use nix::{
    errno::Errno,
    fcntl::{FcntlArg, FdFlag, fcntl},
    poll::{PollFd, PollFlags, PollTimeout, poll},
    pty::{Winsize, openpty},
    sys::{
        signal::{Signal, kill},
        termios::{LocalFlags, Termios, cfgetispeed, cfgetospeed, tcgetattr},
    },
    unistd::{Pid, read as read_fd, write},
};
use remeow::{
    packet::LineRange,
    store::{DirectiveStatus, Retention, ReviewState, Store},
    ui::terminal::TerminalSession,
    vcs::{VcsBackend, git::GitBackend},
};

nix::ioctl_write_ptr_bad!(set_window_size, nix::libc::TIOCSWINSZ, Winsize);

const WAIT: Duration = Duration::from_secs(5);
// Repository reads can run alongside other Git and terminal fixtures.
const WORKSPACE_READY_WAIT: Duration = Duration::from_secs(15);
const PTY_COLUMNS: u16 = 100;
const PTY_ROWS: u16 = 25;
const ENTER_SCREEN: &[u8] = b"\x1b[?1049h";
const LEAVE_SCREEN: &[u8] = b"\x1b[?1049l";
const ENABLE_PASTE: &[u8] = b"\x1b[?2004h";
const DISABLE_PASTE: &[u8] = b"\x1b[?2004l";
const SHOW_CURSOR: &[u8] = b"\x1b[?25h";
static PTY_SPAWN: Mutex<()> = Mutex::new(());

struct Pty {
    master: Option<OwnedFd>,
    slave: OwnedFd,
    baseline: Termios,
    child: Child,
    output: Vec<u8>,
    /// Expected text was on the screen, so the program has opened its workspace.
    started: bool,
    _config_home: tempfile::TempDir,
}

impl Pty {
    fn spawn(command: &mut Command, capture_stderr: bool) -> io::Result<Self> {
        Self::spawn_with_color(command, capture_stderr, None)
    }

    fn spawn_with_color(
        command: &mut Command,
        capture_stderr: bool,
        color: Option<&str>,
    ) -> io::Result<Self> {
        // openpty does not set close-on-exec atomically. Keep other fixtures
        // from starting a child while either original descriptor is inheritable.
        let _spawn = PTY_SPAWN.lock().expect("PTY spawn lock");
        let opened = openpty(&size(PTY_COLUMNS, PTY_ROWS), None)?;
        for descriptor in [&opened.master, &opened.slave] {
            fcntl(descriptor, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC))?;
        }
        let baseline = tcgetattr(&opened.slave)?;
        let config_home = tempfile::tempdir()?;
        // Pure terminal fixtures must not scan the contributor checkout or
        // persist navigation to the contributor's real state directory.
        if command.get_current_dir().is_none() {
            command.current_dir(config_home.path());
        }
        if !command.get_envs().any(|(name, _)| name == "XDG_STATE_HOME") {
            command.env("XDG_STATE_HOME", config_home.path().join("state"));
        }
        let stderr = if capture_stderr {
            Stdio::piped()
        } else {
            Stdio::from(opened.slave.try_clone()?)
        };
        if !command.get_envs().any(|(name, _)| name == "NO_COLOR") {
            command.env_remove("NO_COLOR");
        }
        if let Some(color) = color {
            command.env("COLORTERM", color);
        } else {
            command.env_remove("COLORTERM");
        }
        // The fixtures use the letters of the Vim set.
        if command.get_program() == env!("CARGO_BIN_EXE_remeow")
            && !command.get_args().any(|argument| argument == "--keys")
            && !command
                .get_envs()
                .any(|(name, _)| name == "FIXTURE_FIRST_START")
        {
            command.args(["--keys", "vim"]);
        }
        let child = command
            .env("TERM", "xterm-256color")
            .env("XDG_CONFIG_HOME", config_home.path())
            .stdin(opened.slave.try_clone()?)
            .stdout(opened.slave.try_clone()?)
            .stderr(stderr)
            .spawn()?;
        Ok(Self {
            master: Some(opened.master),
            slave: opened.slave,
            baseline,
            child,
            output: Vec::new(),
            started: false,
            _config_home: config_home,
        })
    }

    fn resize(&self, width: u16, height: u16) -> io::Result<()> {
        // The slave is an open PTY and the ioctl borrows this initialized
        // winsize only for the duration of the system call.
        unsafe { set_window_size(self.slave.as_raw_fd(), &size(width, height))? };
        self.signal(Signal::SIGWINCH)
    }

    fn signal(&self, signal: Signal) -> io::Result<()> {
        let pid = Pid::from_raw(i32::try_from(self.child.id()).expect("Unix child PID fits pid_t"));
        kill(pid, signal).map_err(Into::into)
    }

    fn send(&self, mut bytes: &[u8]) -> io::Result<()> {
        let master = self.master.as_ref().expect("connected PTY");
        while !bytes.is_empty() {
            match write(master, bytes) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(written) => bytes = &bytes[written..],
                Err(Errno::EINTR) => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }

    fn receive(&mut self, timeout: Duration) -> io::Result<bool> {
        let Some(master) = self.master.as_ref() else {
            thread::sleep(timeout);
            return Ok(false);
        };
        let mut fds = [PollFd::new(master.as_fd(), PollFlags::POLLIN)];
        let timeout = PollTimeout::try_from(timeout).expect("short PTY polling timeout");
        match poll(&mut fds, timeout) {
            Ok(0) | Err(Errno::EINTR) => return Ok(false),
            Err(error) => return Err(error.into()),
            Ok(_) => {}
        }
        let mut buffer = [0; 4096];
        match read_fd(master, &mut buffer) {
            Ok(0) | Err(Errno::EIO | Errno::EINTR) => Ok(false),
            Ok(read) => {
                self.output.extend_from_slice(&buffer[..read]);
                Ok(true)
            }
            Err(error) => Err(error.into()),
        }
    }

    #[track_caller]
    fn expect(&mut self, bytes: &[u8], after: usize) -> io::Result<()> {
        let deadline = Instant::now() + self.patience(WAIT);
        while position(&self.output[after..], bytes).is_none() {
            assert!(
                Instant::now() < deadline,
                "PTY did not emit {:?}: {}",
                String::from_utf8_lossy(bytes),
                String::from_utf8_lossy(&self.output[after..])
            );
            self.receive(Duration::from_millis(20))?;
        }
        Ok(())
    }

    /// The first text waits for the repository to be read.
    fn patience(&self, wait: Duration) -> Duration {
        if self.started {
            wait
        } else {
            wait.max(WORKSPACE_READY_WAIT)
        }
    }

    #[track_caller]
    fn expect_visible(&mut self, text: &str) -> io::Result<()> {
        self.expect_screen(text, true)
    }

    #[track_caller]
    fn expect_visible_any(&mut self, texts: &[&str]) -> io::Result<()> {
        self.expect_screen_any_for(texts, true, WAIT)
    }

    #[track_caller]
    fn expect_workspace_ready(&mut self, text: &str) -> io::Result<()> {
        self.expect_screen_for(text, true, WORKSPACE_READY_WAIT)?;
        // The list of changed files comes before the review and has their names.
        self.expect_screen_for("Reading ", false, WORKSPACE_READY_WAIT)?;
        self.expect_screen_for("Checking…", false, WORKSPACE_READY_WAIT)?;
        self.expect_screen_for(text, true, WORKSPACE_READY_WAIT)
    }

    #[track_caller]
    fn expect_hidden(&mut self, text: &str) -> io::Result<()> {
        self.expect_screen(text, false)
    }

    #[track_caller]
    fn expect_screen(&mut self, text: &str, visible: bool) -> io::Result<()> {
        self.expect_screen_for(text, visible, WAIT)
    }

    #[track_caller]
    fn expect_screen_for(&mut self, text: &str, visible: bool, wait: Duration) -> io::Result<()> {
        self.expect_screen_any_for(&[text], visible, wait)
    }

    #[track_caller]
    fn expect_screen_any_for(
        &mut self,
        texts: &[&str],
        visible: bool,
        wait: Duration,
    ) -> io::Result<()> {
        self.expect_screen_at_size(texts, visible, wait, (PTY_COLUMNS, PTY_ROWS))
    }

    #[track_caller]
    fn expect_screen_at_size(
        &mut self,
        texts: &[&str],
        visible: bool,
        wait: Duration,
        (columns, rows): (u16, u16),
    ) -> io::Result<()> {
        let mut parser = vt100::Parser::new(rows, columns, 0);
        parser.process(&self.output);
        let deadline = Instant::now() + self.patience(wait);
        loop {
            let screen = parser.screen().contents();
            if texts.iter().any(|text| screen.contains(*text)) == visible {
                self.started |= visible;
                return Ok(());
            }
            assert!(
                Instant::now() < deadline,
                "PTY did not converge for {texts:?} (visible={visible}):\n{screen}"
            );
            let before = self.output.len();
            self.receive(Duration::from_millis(20))?;
            parser.process(&self.output[before..]);
        }
    }

    #[track_caller]
    fn finish(&mut self, success: bool) -> io::Result<()> {
        let deadline = Instant::now() + WAIT;
        let status: ExitStatus = loop {
            if let Some(status) = self.child.try_wait()? {
                break status;
            }
            assert!(
                Instant::now() < deadline,
                "PTY child {} did not exit (alternate screen released: {}, bracketed paste disabled: {})",
                self.child.id(),
                position(&self.output, LEAVE_SCREEN).is_some(),
                position(&self.output, DISABLE_PASTE).is_some()
            );
            self.receive(Duration::from_millis(20))?;
        };
        while self.master.is_some() && self.receive(Duration::ZERO)? {}
        let mut stderr = String::new();
        if let Some(mut pipe) = self.child.stderr.take() {
            pipe.read_to_string(&mut stderr)?;
        }
        assert_eq!(
            status.success(),
            success,
            "child exited with {status}: {stderr}"
        );
        Ok(())
    }

    fn restored(&self) -> io::Result<()> {
        let actual = tcgetattr(&self.slave)?;
        assert_eq!(actual.input_flags, self.baseline.input_flags);
        assert_eq!(actual.output_flags, self.baseline.output_flags);
        assert_eq!(actual.control_flags, self.baseline.control_flags);
        assert_eq!(
            session_flags(actual.local_flags),
            session_flags(self.baseline.local_flags)
        );
        // Linux's kernel termios ABI defines fewer control-character slots
        // than musl's libc representation. The unused tail is not restored
        // terminal state; compare every named Linux control character.
        #[cfg(all(target_os = "linux", target_env = "musl"))]
        {
            use nix::sys::termios::SpecialCharacterIndices::*;
            for character in [
                VINTR, VQUIT, VERASE, VKILL, VEOF, VTIME, VMIN, VSWTC, VSTART, VSTOP, VSUSP, VEOL,
                VREPRINT, VDISCARD, VWERASE, VLNEXT, VEOL2,
            ] {
                let index = character as usize;
                assert_eq!(
                    actual.control_chars[index], self.baseline.control_chars[index],
                    "control character {index}"
                );
            }
        }
        #[cfg(not(all(target_os = "linux", target_env = "musl")))]
        assert_eq!(actual.control_chars, self.baseline.control_chars);
        assert_eq!(cfgetispeed(&actual), cfgetispeed(&self.baseline));
        assert_eq!(cfgetospeed(&actual), cfgetospeed(&self.baseline));
        for marker in [
            ENTER_SCREEN,
            LEAVE_SCREEN,
            ENABLE_PASTE,
            DISABLE_PASTE,
            SHOW_CURSOR,
        ] {
            assert!(
                position(&self.output, marker).is_some(),
                "PTY did not emit {marker:?}"
            );
        }
        Ok(())
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn session_flags(flags: LocalFlags) -> LocalFlags {
    // Darwin may mark input pending when it crosses canonical modes. This
    // flag tracks kernel input state rather than a terminal mode setting.
    #[cfg(target_os = "macos")]
    let flags = flags & !LocalFlags::PENDIN;
    flags
}

fn size(width: u16, height: u16) -> Winsize {
    Winsize {
        ws_row: height,
        ws_col: width,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

fn position(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|slice| slice == needle)
}

fn fixture(mode: &str) -> io::Result<Pty> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(["--exact", "pty_fixture", "--ignored", "--nocapture"])
        .env("REMEOW_PTY_FIXTURE", mode);
    Pty::spawn(&mut command, false)
}

#[test]
fn shell_accepts_input_and_resize_then_restores_terminal() -> io::Result<()> {
    let mut terminal = Pty::spawn(&mut Command::new(env!("CARGO_BIN_EXE_remeow")), false)?;
    terminal.expect_workspace_ready("No Git or Jujutsu worktree found")?;
    assert!(
        !tcgetattr(&terminal.slave)?
            .local_flags
            .contains(LocalFlags::ICANON)
    );
    terminal.send(b" e")?;
    terminal.expect_visible("Sidebar")?;
    terminal.resize(42, 10)?;
    terminal.expect_visible("Esc back")?;
    terminal.expect_visible("Sidebar")?;
    terminal.send(b"\x0c")?;
    terminal.expect_hidden("Sidebar")?;
    terminal.send(b"?")?;
    terminal.expect_visible("Keys")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn nerd_fonts_are_applied_to_the_trusted_project_and_file_picker() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source.rs"), "fn main() {}\n")?;
    fs::create_dir(root.join(".remeow"))?;
    fs::write(
        root.join(".remeow/config.star"),
        "settings = config(theme = theme(nerd_fonts = True))\n",
    )?;
    fixture_git(&root, &["add", "--all"])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", area.path().join("state"))
        .arg("--trust-workspace-config");
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("No changed files")?;
    terminal.send(b" fsource.rs")?;
    terminal.expect_visible("󱘗 source.rs")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("fn main()")?;
    terminal.expect_visible("󱘗 source.rs")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn contextual_actions_launch_with_custom_keys_and_preserve_dirty_drafts() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source.rs"), "fn source_fixture() {}\n")?;
    fs::create_dir(root.join(".remeow"))?;
    fs::write(
        root.join(".remeow/config.star"),
        "settings = config(mouse_capture = True)\n",
    )?;
    fixture_git(&root, &["add", "--all"])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .arg("--trust-workspace-config")
        .arg("--leader")
        .arg(",");
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("No changed files")?;
    terminal.expect_visible("[, f] Find files")?;
    terminal.expect_visible("Compare with…")?;
    terminal.expect_visible("Main thread")?;
    terminal.send(b"\x1b[<0;5;4M\x1b[<0;5;4m")?;
    terminal.expect_visible("source.rs")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("No changed files")?;
    terminal.send(b":help \"go to definition\"\r")?;
    terminal.expect_visible("Configure a language server")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("Keys · actions")?;
    terminal.send(b":help \"find files\"\r")?;
    terminal.expect_visible(", f")?;
    terminal.expect_visible("Keys")?;
    terminal.send(b"\r")?;
    terminal.expect_hidden("Keys · actions")?;
    terminal.send(b"source.rs")?;
    terminal.expect_visible("source.rs")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("fn source_fixture()")?;
    terminal.send(b"cKEEP_THIS_DRAFT")?;
    terminal.expect_visible("KEEP_THIS_DRAFT")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("Draft kept for source.rs:1. [! Continue]")?;
    terminal.expect_hidden("KEEP_THIS_DRAFT")?;
    terminal.send(b"!")?;
    terminal.expect_visible("KEEP_THIS_DRAFT")?;
    // Without its text the draft is not needed any more.
    terminal.send(b"\x15\x1b")?;
    terminal.expect_visible("Draft discarded")?;
    terminal.expect_visible("fn source_fixture()")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn reading_long_lines_wraps_without_losing_source_position() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    let text = format!("{}界e\u{301} WRAPTAIL\n", "a".repeat(132));
    fs::write(root.join("source.txt"), &text)?;
    fixture_git(&root, &["add", "--all"])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("No changed files")?;
    terminal.send(b":open source.txt\r")?;
    terminal.expect_visible("Whole files")?;
    terminal.resize(39, 12)?;
    // The mode changes before the file is read, and only then has it a line.
    terminal.expect_visible("›1 │ aaaa")?;
    terminal.send(b"$")?;
    terminal.expect_visible("WRAPTAIL")?;
    terminal.expect_visible("‹")?;
    terminal.send(b"zw")?;
    terminal.expect_visible("↪")?;
    terminal.expect_visible("WRAPTAIL")?;
    terminal.send(b"0")?;
    terminal.expect_visible("aaaaaaaa")?;
    terminal.send(b"$")?;
    terminal.expect_visible("WRAPTAIL")?;
    terminal.send(b"zw")?;
    terminal.expect_visible("‹")?;
    terminal.expect_visible("WRAPTAIL")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn review_hidden_context_can_be_expanded_and_collapsed_without_mutating_the_patch() -> io::Result<()>
{
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    let original = (0..100)
        .map(|i| format!("SOURCE_{i:03} 界\n"))
        .collect::<String>();
    fs::write(root.join("source.txt"), &original)?;
    fixture_git(&root, &["add", "--all"])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    let current = original
        .replace("SOURCE_020", "CHANGE_020")
        .replace("SOURCE_080", "CHANGE_080");
    fs::write(root.join("source.txt"), &current)?;
    let patch = fixture_git(&root, &["diff", "--", "source.txt"])?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("17 unchanged lines hidden")?;
    terminal.send(b"jzo")?;
    terminal.expect_visible("Unchanged lines shown")?;
    terminal.expect_visible("SOURCE_000")?;
    terminal.send(b"j:review_source\r")?;
    terminal.expect_visible("Context")?;
    terminal.expect_visible("SOURCE_000")?;
    terminal.send(b"q")?;
    terminal.expect_visible("NORMAL  Main")?;
    terminal.send(b"]ca")?;
    terminal.send(b":show_accepted\r")?;
    terminal.expect_visible("[accepted]")?;
    terminal.send(b"gg]cjzo")?;
    terminal.expect_visible("33 unchanged lines hidden")?;
    terminal.send(b"zc")?;
    terminal.expect_visible("53 unchanged lines hidden")?;
    assert_eq!(fixture_git(&root, &["diff", "--", "source.txt"])?, patch);
    assert_eq!(fs::read_to_string(root.join("source.txt"))?, current);
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn legacy_tab_and_alt_i_arrive_as_distinct_keys() -> io::Result<()> {
    let mut terminal = fixture("keys")?;
    terminal.expect(b"KEYS_READY", 0)?;
    terminal.send(b"\t\x1bi")?;
    terminal.expect(b"KEYS_OK", 0)?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn editor_failure_resumes_the_shell_and_restores_modes_on_exit() -> io::Result<()> {
    let mut terminal = fixture("suspend")?;
    terminal.expect(b"RAW_RESTORED", 0)?;
    terminal.finish(true)?;
    terminal.restored()?;
    let cooked = position(&terminal.output, b"COOKED").expect("foreground operation ran");
    let leave = position(&terminal.output, LEAVE_SCREEN).expect("alternate screen was released");
    assert!(leave < cooked);
    for marker in [ENTER_SCREEN, LEAVE_SCREEN] {
        assert_eq!(
            terminal
                .output
                .windows(marker.len())
                .filter(|bytes| *bytes == marker)
                .count(),
            2
        );
    }
    Ok(())
}

#[test]
fn panic_restores_modes_before_reporting_the_error() -> io::Result<()> {
    let mut terminal = fixture("panic")?;
    terminal.finish(false)?;
    terminal.restored()?;
    let message =
        position(&terminal.output, b"terminal panic fixture").expect("panic was reported");
    let leave = position(&terminal.output, LEAVE_SCREEN).expect("alternate screen was released");
    assert!(leave < message);
    Ok(())
}

#[test]
fn terminal_disconnect_exits_the_shell() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let workspace = area.path().join("repo");
    fs::create_dir(&workspace)?;
    fixture_git(&workspace, &["init", "--initial-branch=main"])?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&workspace)
        .env("XDG_STATE_HOME", area.path().join("state"));
    let mut terminal = Pty::spawn(&mut command, true)?;
    terminal.expect_visible("NORMAL  Main")?;
    // This fixture has no controlling terminal to deliver SIGHUP.
    drop(terminal.master.take());
    terminal.finish(true)
}

fn fixture_git(root: &Path, args: &[&str]) -> io::Result<String> {
    let output = Command::new("git")
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args([
            "-c",
            "user.name=Remeow Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()?;
    assert!(
        output.status.success(),
        "Git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[test]
fn terminal_can_choose_a_git_base_and_switch_existing_worktrees() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("primary");
    let linked = temp.path().join("linked");
    fs::create_dir(&root)?;
    let git = |args: &[&str]| fixture_git(&root, args);
    git(&["init", "--initial-branch=main"])?;
    git(&["commit", "--allow-empty", "-m", "base"])?;
    git(&["branch", "comparison"])?;
    let earlier = git(&["rev-parse", "HEAD"])?;
    git(&["commit", "--allow-empty", "-m", "new head"])?;
    let head = git(&["rev-parse", "HEAD"])?;
    git(&[
        "worktree",
        "add",
        "-b",
        "linked",
        linked.to_str().unwrap(),
        "HEAD",
    ])?;
    let changed = root.join("review.rs");
    std::fs::write(&changed, "review sample line\n")?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready(&head[..12])?;
    terminal.expect(b"review sample line", 0)?;
    let after = terminal.output.len();
    terminal.send(b"z")?;
    terminal.expect(b"Unfold", after)?;
    terminal.send(b"R")?;

    let after = terminal.output.len();
    terminal.send(b"]ca")?;
    terminal.expect(b"Everything is accepted.", after)?;
    std::fs::write(&changed, "replacement diff content\n")?;
    let after = terminal.output.len();
    terminal.send(b"r")?;
    terminal.expect(b"replacement diff content", after)?;
    terminal.send(b":base comp\t\r")?;
    terminal.expect_visible("Base comparison (")?;
    let after = terminal.output.len();
    terminal.resize(98, 25)?;
    terminal.expect(&earlier.as_bytes()[..12], after)?;
    terminal.send(b":worktrees\r")?;
    terminal.expect(b"Worktrees", after)?;
    terminal.send(b"j\r")?;
    terminal.expect_visible("Base HEAD (")?;
    let after = terminal.output.len();
    terminal.resize(100, 25)?;
    terminal.expect(&head.as_bytes()[..12], after)?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()?;
    assert_eq!(git(&["rev-parse", "HEAD"])?, head);
    Ok(())
}

#[test]
fn the_file_list_opens_a_file_of_another_worktree() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("primary");
    let linked = temp.path().join("linked");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fixture_git(&root, &["commit", "--allow-empty", "-m", "base"])?;
    fixture_git(
        &root,
        &["worktree", "add", "-b", "topic", linked.to_str().unwrap()],
    )?;
    fs::write(root.join("here.rs"), "text of this worktree\n")?;
    fs::write(linked.join("first.rs"), "first text there\n")?;
    fs::write(linked.join("second.rs"), "second text there\n")?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("text of this worktree")?;
    terminal.send(b":all_worktrees\r")?;
    terminal.expect_visible("linked · topic")?;
    terminal.expect_hidden("second.rs")?;
    terminal.send(b"Gl")?;
    terminal.expect_visible("second.rs")?;
    terminal.send(b"G\r")?;
    // The other worktree is the current one now, and the tree stays.
    terminal.expect_visible("second text there")?;
    terminal.expect_visible("primary · main")?;
    terminal.expect_visible("here.rs")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn records_of_git_ask_for_a_refresh_only_when_the_review_would_change() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("live.txt"), "FIRST\n")?;
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "first"])?;
    fs::write(root.join("live.txt"), "SECOND_VERSION\n")?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("SECOND_VERSION")?;
    fixture_git(&root, &["branch", "side"])?;
    fixture_git(&root, &["worktree", "add", "../side-tree", "side"])?;
    // Longer than the watcher needs for one round.
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        terminal.receive(Duration::from_millis(50))?;
        terminal.expect_hidden("Refresh]")?;
    }
    terminal.send(b" v")?;
    terminal.expect_visible("side-tree")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("side-tree")?;
    fixture_git(&root, &["add", "."])?;
    terminal.expect_visible("Git has another commit or other staged changes.")?;
    terminal.send(b"r")?;
    terminal.expect_hidden("Git has another commit")?;
    fs::write(root.join("live.txt"), "THIRD_VERSION\n")?;
    terminal.expect_visible("1 file changed on disk.")?;
    terminal.send(b"r")?;
    terminal.expect_visible("THIRD_VERSION")
}

#[test]
fn watch_reports_external_changes_without_replacing_the_view_until_refresh() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    fixture_git(root, &["init", "--initial-branch=main"])?;
    let path = root.join("live.txt");
    fs::write(&path, "ORIGINAL_VISIBLE\n")?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(root);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("ORIGINAL_VISIBLE")?;
    terminal.expect_hidden("changed on disk")?;

    let after = terminal.output.len();
    let writer = thread::spawn(move || {
        let temporary = path.with_extension("tmp");
        for index in 0..32 {
            fs::write(&temporary, index.to_string())?;
            fs::rename(&temporary, &path)?;
        }
        fs::write(&path, "RELOADED_ON_DEMAND\n")
    });
    terminal.send(&b"jk".repeat(128))?;
    writer.join().expect("worktree writer")?;
    terminal.expect_visible("changed on disk")?;
    terminal.expect_visible("ORIGINAL_VISIBLE")?;
    terminal.expect_hidden("RELOADED_ON_DEMAND")?;
    terminal.send(b"r")?;
    terminal.expect(b"RELOADED", after)?;
    fs::remove_file(root.join("live.txt"))?;
    terminal.send(b"r")?;
    terminal.expect_visible("No changed files")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn agent_binding_connects_from_worktree_picker_and_survives_restart() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let area = temp.path().canonicalize()?;
    let root = area.join("repo");
    let linked = area.join("linked");
    let state_home = area.join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("base"), "fixture base\n")?;
    fixture_git(&root, &["add", "base"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fixture_git(
        &root,
        &[
            "worktree",
            "add",
            "-b",
            "agent-branch",
            linked.to_str().unwrap(),
        ],
    )?;
    fs::write(root.join("main.txt"), "MAIN_WORKTREE_SOURCE\n")?;
    fs::write(linked.join("linked.txt"), "LINKED_WORKTREE_SOURCE\n")?;
    for (worktree, name) in [(&root, "MAIN_AGENT"), (&linked, "SECOND_REVIEWER")] {
        fs::write(
            area.join(format!("{name}.json")),
            serde_json::to_vec(&serde_json::json!({
                "version": 1,
                "adapter": "fixture",
                "provider": "tmux",
                "instance": name,
                "label": name,
                "workspace": worktree,
                "target": {"id": "pane-1", "kind": "pane", "fields": {"pane":"%2"}}
            }))?,
        )?;
    }

    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state_home);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("MAIN_WORKTREE_SOURCE")?;
    terminal.send(b":agent_connect\r")?;
    terminal.expect_visible("Read a target file")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Target file:")?;
    terminal.send(format!("{}\r", area.join("MAIN_AGENT.json").display()).as_bytes())?;
    terminal.expect_visible("Connect this agent?")?;
    let after = terminal.output.len();
    terminal.send(b"\r")?;
    terminal.expect(b"MAIN_AGENT", after)?;
    terminal.send(b":worktrees\r")?;
    terminal.expect_visible("[u Connect agent]")?;
    terminal.send(b"j")?;
    // The path of the selected worktree stands under the list.
    terminal.expect_visible("/linked ")?;
    terminal.send(b"u")?;
    terminal.expect_visible("Read a target file")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Target file:")?;
    terminal.send(format!("{}\r", area.join("SECOND_REVIEWER.json").display()).as_bytes())?;
    terminal.expect_visible("Connect this agent?")?;
    let after = terminal.output.len();
    terminal.send(b"\r")?;
    terminal.expect(b"SECOND_REVIEWER", after)?;
    terminal.send(b":worktree 2\r")?;
    terminal.expect_workspace_ready("LINKED_WORKTREE_SOURCE")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()?;

    let mut restarted = Pty::spawn(&mut command, false)?;
    restarted.expect_workspace_ready("LINKED_WORKTREE_SOURCE")?;
    restarted.expect_visible("SECOND_REVIEWER")?;
    restarted.send(b":previous_worktree\r")?;
    restarted.expect_workspace_ready("MAIN_WORKTREE_SOURCE")?;
    restarted.expect_visible("MAIN_AGENT")?;
    restarted.send(b":worktree 2\r")?;
    restarted.expect_workspace_ready("LINKED_WORKTREE_SOURCE")?;
    let workspace = GitBackend
        .discover(&linked)?
        .expect("fixture linked worktree");
    let store = Store::open_in(&state_home.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let binding = store
        .active_agent("default")
        .map_err(io::Error::other)?
        .unwrap();
    assert_eq!(binding.observation.label, "SECOND_REVIEWER");
    restarted.send(b"\x03\x03")?;
    restarted.finish(true)?;
    restarted.restored()
}

#[test]
fn opencode_wakes_queued_reviews_and_chat_in_the_bound_native_session() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let base = area.path().canonicalize()?;
    let root = base.join("primary");
    let state = base.join("state");
    let binary = base.join("opencode");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source"), "before wake\n")?;
    fixture_git(&root, &["add", "source"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(root.join("source"), "AFTER_WAKE_FIXTURE\n")?;
    fs::write(&binary, include_str!("fixtures/opencode.py"))?;
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700))?;
    let helper = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/agents/remeow-opencode");
    let config = base.join("config.star");
    fs::write(
        &config,
        include_str!("../examples/adapters/opencode-config.star")
            .replace("notify = False", "notify = True")
            .replace("\"remeow-opencode\"", &serde_json::to_string(&helper)?),
    )?;
    fs::write(
        base.join("opencode.star"),
        include_str!("../examples/adapters/opencode.star"),
    )?;
    let fixture_command = |executable: &Path| {
        let mut command = Command::new(executable);
        command
            .current_dir(&root)
            .env("XDG_CONFIG_HOME", base.join("config"))
            .env("XDG_STATE_HOME", &state)
            .env("REMEOW_OPENCODE_BINARY", &binary)
            .env("REMEOW_BINARY", env!("CARGO_BIN_EXE_remeow"))
            .env("OPENCODE_PASSWORD", "fixture-only")
            .env_remove("REMEOW_OPENCODE_PASSWORD_FILE");
        command
    };
    let target = fixture_command(&helper)
        .args(["--server", "http://127.0.0.1:4096", "--workspace"])
        .arg(&root)
        .args(["observe", "ses_primary"])
        .output()?;
    assert!(
        target.status.success(),
        "{}",
        String::from_utf8_lossy(&target.stderr)
    );
    let observation =
        remeow::agent::Observation::read(target.stdout.as_slice()).map_err(io::Error::other)?;
    let workspace = GitBackend.discover(&root)?.expect("native wake worktree");
    let mut store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let baseline = GitBackend.resolve_base(&workspace, "HEAD")?;
    store
        .open_session("default", &baseline)
        .map_err(io::Error::other)?;
    store
        .connect_agent("default", &observation)
        .map_err(io::Error::other)?;

    let mut command = fixture_command(Path::new(env!("CARGO_BIN_EXE_remeow")));
    command.arg("--config").arg(&config);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("AFTER_WAKE_FIXTURE")?;
    terminal.send(b"SWake the bound OpenCode review")?;
    terminal.expect_visible("[Enter Send now]")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Review sent to")?;
    let handoff = store.queued_handoffs("default").map_err(io::Error::other)?;
    assert_eq!(handoff.len(), 1);
    assert!(!handoff[0].acknowledged);

    terminal.send(b":thread general\r")?;
    terminal.expect_visible("[c Reply]")?;
    terminal.send(b"cFollow up from the workbench\r")?;
    terminal.expect_visible("Follow up from the workbench")?;
    terminal.expect_visible("[r Notify again] chat-")?;
    terminal.expect_visible("Sent. The agent was told.")?;
    let first = store
        .conversation("default", remeow::store::GENERAL_THREAD)
        .map_err(io::Error::other)?;
    let chat = first.lines[0].receipt.as_ref().unwrap();
    assert!(!chat.acknowledged);
    let already_notified = format!(
        "ReMeow delivery {}\nReMeow delivery {}\n",
        handoff[0].packet_id, chat.delivery_id
    );
    assert_eq!(fs::read_to_string(base.join("wake-log"))?, already_notified);

    fs::write(base.join("fault"), "permission")?;
    terminal.send(b"cQueue while a permission is pending\r")?;
    terminal.expect_visible("Not delivered:")?;
    terminal.expect_visible("Queue while a permission is pending")?;
    let conversation = store
        .conversation("default", remeow::store::GENERAL_THREAD)
        .map_err(io::Error::other)?;
    assert_eq!(conversation.lines.len(), 2);
    assert!(!conversation.lines[1].receipt.as_ref().unwrap().acknowledged);
    assert_eq!(fs::read_to_string(base.join("wake-log"))?, already_notified);
    let failed = conversation.lines[1].receipt.as_ref().unwrap();
    terminal.send(b"\x1b")?;
    terminal.expect_visible("AFTER_WAKE_FIXTURE")?;
    fs::write(root.join("source"), "AFTER_WAKE_EXTRA_CHANGE\n")?;
    let access = remeow::store::CommentAccess {
        session: "default",
        binding: failed.binding,
        observed: &observation,
    };
    store
        .post_comment(
            &access,
            &remeow::store::CommentPost {
                id: "activity-fixture-reply".into(),
                target: remeow::store::CommentTarget::General,
                body: "UNREAD_ACTIVITY_REPLY".into(),
                reply_to: None,
                delivery_id: None,
                artifacts: Vec::new(),
            },
        )
        .map_err(io::Error::other)?;
    // The result of the message says the same until the next action. It stays
    // when the count of failed deliveries came before the thread was closed.
    terminal.send(b"k")?;
    terminal.expect_visible("Failed: 1 delivery to the agent.")?;
    terminal.send(b":messages\r")?;
    terminal.expect_visible("╭Messages")?;
    terminal.expect_visible("Sent reviews · 3 waiting · 1 failed")?;
    terminal.send(b"jjjj")?;
    terminal.expect_visible("the agent was not told")?;
    terminal.resize(40, 12)?;
    terminal.expect_visible("╭Messages")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("Failed: 1")?;
    store
        .acknowledge_message(&access, &failed.delivery_id)
        .map_err(io::Error::other)?;
    terminal.expect_hidden("Failed: 1")?;
    terminal.expect_visible("1 new message.")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn send_preview_queues_current_source_and_keeps_context_after_restart() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?.join("repo");
    let state_home = temp.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("design.md"), "# WORKFLOW_FIXTURE\n")?;
    fs::write(root.join(".gitignore"), "ignored.md\n")?;
    fs::write(root.join("ignored.md"), "WORKFLOW_FIXTURE\n")?;
    fixture_git(&root, &["add", "design.md", ".gitignore"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    let workspace = GitBackend.discover(&root)?.expect("fixture worktree");
    let mut store = Store::open_in(&state_home.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let base = GitBackend.resolve_base(&workspace, "HEAD")?;
    store
        .open_session("default", &base)
        .map_err(io::Error::other)?;
    let target = serde_json::json!({
        "version": 1, "adapter": "fixture", "provider": "tmux", "instance": "unique",
        "label": "REVIEW_RECEIVER", "workspace": root,
        "target": {"id": "pane-fixture", "kind": "pane", "fields": {"pane":"%2"}}
    });
    let target = remeow::agent::Observation::read(serde_json::to_vec(&target)?.as_slice())
        .map_err(io::Error::other)?;
    let binding = store
        .connect_agent("default", &target)
        .map_err(io::Error::other)?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state_home);
    let mut terminal = Pty::spawn(&mut command, false)?;
    let revision = &base.revision.as_ref().unwrap().id[..12];
    terminal.expect_workspace_ready(revision)?;
    terminal.send(b" /WORKFLOW_FIXTURE")?;
    terminal.expect(b"Current", 0)?;
    terminal.send(b"\tp")?;
    terminal.expect(b"Pinned", 0)?;
    terminal.send(b":open design.md\r")?;
    terminal.expect_visible("Whole files")?;
    terminal.expect_visible("WORKFLOW_FIXTURE")?;
    terminal.send(b"cVERIFY_WORKFLOW\r")?;
    let deadline = Instant::now() + WAIT;
    loop {
        let session = store.session("default").map_err(io::Error::other)?.unwrap();
        if session.state.directives.len() == 1 && session.state.pins.len() == 1 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "pin and directive must be stored before preview"
        );
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.resize(45, 16)?;
    terminal.expect_visible("Whole files")?;
    terminal.send(b"SMaintain the rule")?;
    terminal.expect_visible("[Enter Send now]")?;
    assert!(
        store
            .queued_handoffs("default")
            .map_err(io::Error::other)?
            .is_empty()
    );
    terminal.send(b"\r")?;
    let deadline = Instant::now() + WAIT;
    while store
        .queued_handoffs("default")
        .map_err(io::Error::other)?
        .is_empty()
    {
        assert!(
            Instant::now() < deadline,
            "confirmed handoff must be queued"
        );
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    let queue = store.queued_handoffs("default").map_err(io::Error::other)?;
    let [receipt] = queue.as_slice() else {
        panic!("one staged receipt expected");
    };
    assert!(!receipt.acknowledged);
    let claim = store
        .claim_handoff(
            "default",
            binding.id,
            &target,
            &receipt.packet_id,
            "fixture",
        )
        .map_err(io::Error::other)?;
    let packet = claim.packet.content();
    assert_eq!(packet.instruction.as_deref(), Some("Maintain the rule"));
    assert_eq!(packet.directives[0].instruction, "VERIFY_WORKFLOW");
    let [pin] = packet.pins.as_slice() else {
        panic!("one verified search pin expected")
    };
    assert_eq!(pin.location.path.display(), "design.md");
    assert_eq!(pin.location.range, Some(LineRange { start: 1, end: 1 }));
    assert_eq!(
        pin.location.excerpt.as_deref(),
        Some("# WORKFLOW_FIXTURE\n")
    );
    let mut restarted = Pty::spawn(&mut command, false)?;
    restarted.expect_visible("Whole files")?;
    restarted.expect_visible("WORKFLOW_FIXTURE")?;
    restarted.send(b" x")?;
    restarted.expect_visible(revision)?;
    restarted.send(b":sent_reviews\r")?;
    restarted.expect_visible("Being read")?;
    restarted.send(b"\x03\x03")?;
    restarted.finish(true)?;
    restarted.restored()
}

#[test]
fn review_round_records_exact_outcomes_and_rejects_stale_comparisons() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    let file = root.join("round.rs");
    fs::write(&file, "ORIGINAL_ROUND\n")?;
    fixture_git(&root, &["add", "round.rs"])?;
    fixture_git(&root, &["commit", "-m", "original"])?;
    let base = fixture_git(&root, &["rev-parse", "HEAD"])?;
    fs::write(&file, "FIRST_ROUND\n")?;
    let workspace = GitBackend.discover(&root)?.expect("fixture workspace");
    let store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", &state);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("FIRST_ROUND")?;
    terminal.send(b":finish_review\r")?;
    terminal.expect_visible("(*) Ask for changes")?;
    terminal.send(b"\t\r")?;
    terminal.expect_visible("before you approve.")?;
    terminal.send(b"\tNEEDS_ANOTHER_PASS\r")?;
    terminal.expect_visible(" is finished.")?;
    let (first, record) = store
        .latest_round("default")
        .map_err(io::Error::other)?
        .unwrap();
    assert_eq!(record.verdict, remeow::store::Verdict::RequestChanges);
    assert_eq!(record.summary, "NEEDS_ANOTHER_PASS");
    assert_eq!(record.baseline.revision.unwrap().id, base);
    assert_eq!(record.reviewed_hunks, 0);
    terminal.expect_visible("FIRST_ROUND")?;
    terminal.send(b":checkpoint review-round\r")?;
    terminal.expect_visible("Captured checkpoint")?;
    let checkpoint = store
        .snapshots("default")
        .map_err(io::Error::other)?
        .last()
        .unwrap()
        .id;
    fs::write(&file, "SECOND_ROUND\n")?;
    fixture_git(&root, &["commit", "-am", "agent second round"])?;
    terminal.send(format!(":use_checkpoint {checkpoint}\r").as_bytes())?;
    terminal.expect_visible("SECOND_ROUND")?;
    terminal.send(b":finish_review\r")?;
    terminal.expect_visible("(*) Ask for changes")?;
    fs::write(&file, "THIRD_ROUND\n")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("The files changed.")?;
    assert_eq!(
        store
            .latest_round("default")
            .map_err(io::Error::other)?
            .unwrap()
            .0,
        first
    );
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("Finish review")?;
    terminal.send(b"r")?;
    terminal.expect_visible("THIRD_ROUND")?;
    // Accept what is left from the window itself.
    terminal.send(b":finish_review\r")?;
    terminal.expect_visible("(*) Ask for changes")?;
    terminal.send(b"\x01")?;
    terminal.expect_visible("(*) Approve")?;
    terminal.send(b"VERIFIED_ROUND\r")?;
    terminal.expect_visible(" is finished.")?;
    let (second, record) = store
        .latest_round("default")
        .map_err(io::Error::other)?
        .unwrap();
    assert!(second > first);
    assert_eq!(record.verdict, remeow::store::Verdict::Reviewed);
    assert_eq!(record.checkpoint, Some(checkpoint));
    assert_eq!(record.reviewed_hunks, 1);
    assert_eq!(record.accepted.len(), 1);
    // The approved files are the base now.
    terminal.expect_visible("No changed files")?;
    fs::write(&file, "THIRD_ROUND\nAFTER_THE_REVIEW\n")?;
    terminal.expect_visible("changed on disk")?;
    terminal.send(b"r")?;
    terminal.expect_visible("+         2 │ AFTER_THE_REVIEW")?;
    assert_eq!(
        fixture_git(&root, &["status", "--porcelain=v1"])?,
        "M round.rs"
    );
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn historical_review_keeps_live_position_index_and_revision_anchors() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?.join("repo");
    let state_home = temp.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    let file = root.join("a.rs");
    fs::write(&file, "ORIGINAL_CONTENT\n")?;
    fixture_git(&root, &["add", "a.rs"])?;
    fixture_git(&root, &["commit", "-m", "initial fixture"])?;
    let base = fixture_git(&root, &["rev-parse", "HEAD"])?;
    fs::write(&file, "HISTORICAL_CHANGE\n")?;
    fixture_git(&root, &["commit", "-am", "historical fixture"])?;
    let target = fixture_git(&root, &["rev-parse", "HEAD"])?;
    fs::write(&file, "HEAD_CONTENT\n")?;
    fixture_git(&root, &["commit", "-am", "latest fixture"])?;
    let head = fixture_git(&root, &["rev-parse", "HEAD"])?;
    fs::write(&file, "LIVE_WORKING\n")?;
    fs::write(root.join("staged.txt"), "STAGED_LIVE\n")?;
    fixture_git(&root, &["add", "staged.txt"])?;
    fs::write(root.join("untracked.txt"), "UNTRACKED_LIVE\n")?;
    let index = fixture_git(&root, &["ls-files", "--stage"])?;
    let status = fixture_git(&root, &["status", "--porcelain=v1"])?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state_home);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("LIVE_WORKING")?;
    terminal.send(b"/LIVE_WORKING\r")?;
    terminal.expect_hidden("Search in view")?;
    terminal.send(b":compare_commit\r")?;
    terminal.expect_visible("Compare with › A commit")?;
    terminal.send(b"historical fixture\r")?;
    terminal.expect_visible("Historical")?;
    terminal.expect_visible("HISTORICAL_CHANGE")?;
    terminal.expect_hidden("LIVE_WORKING")?;
    terminal.expect_hidden("STAGED_LIVE")?;
    terminal.send(b"/HISTORICAL_CHANGE\r")?;
    terminal.expect_hidden("Search in view")?;
    terminal.send(b"x\x1bsa")?;
    terminal.send(b"cCHECK_HISTORY\r")?;
    terminal.expect_visible("Comment saved, not sent.")?;
    terminal.send(b":compare\r")?;
    terminal.expect_visible("LIVE_WORKING")?;
    terminal.expect_hidden("Historical ·")?;
    terminal.send(b"cCHECK_LIVE\r")?;
    terminal.expect_visible("Comment saved, not sent.")?;
    terminal.send(format!(":compare_range {base} {target}\r").as_bytes())?;
    terminal.expect_visible("HISTORICAL_CHANGE")?;
    terminal.send(b":compare\r")?;
    terminal.expect_visible("LIVE_WORKING")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()?;
    let workspace = GitBackend.discover(&root)?.expect("fixture workspace");
    let store = Store::open_in(&state_home.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let saved = store.session("default").map_err(io::Error::other)?.unwrap();
    assert_eq!(saved.baseline.revision.unwrap().id, head);
    let historical = saved
        .state
        .directives
        .iter()
        .find(|entry| entry.directive.instruction == "CHECK_HISTORY")
        .unwrap();
    assert_eq!(
        historical.directive.location.side,
        remeow::packet::Side::Revision
    );
    assert!(
        historical
            .directive
            .location
            .source_generation
            .starts_with(&target)
    );
    assert_eq!(
        historical.directive.location.excerpt.as_deref(),
        Some("HISTORICAL_CHANGE\n")
    );
    let live = saved
        .state
        .directives
        .iter()
        .find(|entry| entry.directive.instruction == "CHECK_LIVE")
        .unwrap();
    assert_eq!(live.directive.location.side, remeow::packet::Side::Current);
    assert_eq!(
        live.directive.location.excerpt.as_deref(),
        Some("LIVE_WORKING\n")
    );
    assert!(saved.state.marks.is_empty());
    assert_eq!(fixture_git(&root, &["ls-files", "--stage"])?, index);
    assert_eq!(fixture_git(&root, &["status", "--porcelain=v1"])?, status);
    assert_eq!(fs::read_to_string(&file)?, "LIVE_WORKING\n");
    Ok(())
}

#[test]
fn review_tab_uses_a_named_checkpoint_after_an_agent_commit() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?.join("repo");
    let state_home = temp.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    let file = root.join("design.md");
    fs::write(&file, "# BEFORE_CHECKPOINT\n")?;
    fixture_git(&root, &["add", "design.md"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    let head = fixture_git(&root, &["rev-parse", "HEAD"])?;
    let workspace = GitBackend.discover(&root)?.expect("fixture worktree");
    let mut store = Store::open_in(&state_home.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let config = temp.path().join("checkpoints.star");
    fs::write(
        &config,
        r#"settings = config(keymap = keymap(bindings = {"Ctrl-b": "base HEAD^", "Ctrl-y": "use_checkpoint 1"}))"#,
    )?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.arg("--config").arg(config);
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state_home);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready(&head[..12])?;
    terminal.send(b":checkpoint \"Design draft\"\r")?;
    let deadline = Instant::now() + WAIT;
    while store
        .snapshots("default")
        .map_err(io::Error::other)?
        .is_empty()
    {
        assert!(Instant::now() < deadline, "manual checkpoint persisted");
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    assert_eq!(
        store
            .checkpoint_metadata("default", 1)
            .map_err(io::Error::other)?
            .unwrap()
            .label,
        "Design draft"
    );

    fs::write(&file, "# NEW_AGENT_REVISION\n")?;
    let image = |text: &str| remeow::vcs::snapshot::SnapshotFile::Regular {
        permissions: 0o644,
        bytes: std::sync::Arc::from(text.as_bytes()),
    };
    store
        .record_editor_window(
            "default",
            Path::new("design.md"),
            image("# BEFORE_CHECKPOINT\n"),
            image("# NEW_AGENT_REVISION\n"),
        )
        .map_err(io::Error::other)?;
    fixture_git(&root, &["add", "design.md"])?;
    fixture_git(&root, &["commit", "-m", "agent update"])?;
    let committed = fixture_git(&root, &["rev-parse", "HEAD"])?;
    let mut restarted = Pty::spawn(&mut command, false)?;
    restarted.expect_workspace_ready(&committed[..12])?;
    restarted.send(b":compare\r")?;
    restarted.expect(b"NEW_AGENT_REVISION", 0)?;
    restarted.send(b"]c:reject\r")?;
    restarted.expect(b"counterpart", 0)?;
    restarted.send(b"\x1b")?;
    thread::sleep(Duration::from_millis(60));
    let before = restarted.output.len();
    // The title contains the selector after the scan. Comparing a raw SHA
    // can fail when an unchanged cell splits its incremental terminal write.
    restarted.send(b"\x02")?;
    restarted.expect(b"HEAD^", before)?;
    let before = restarted.output.len();
    restarted.send(b"\x19")?;
    restarted.expect(b"Design", before)?;
    restarted.send(b"]c:reject\r")?;
    restarted.expect(b":reject_patch", before)?;
    let patch = temp.path().join("iteration.patch");
    restarted.send(format!(":reject_patch {}\r", patch.display()).as_bytes())?;
    restarted.expect(b"Patch saved", before)?;
    let contents = fs::read_to_string(&patch)?;
    assert!(contents.contains("-# NEW_AGENT_REVISION\n+# BEFORE_CHECKPOINT\n"));
    fixture_git(&root, &["apply", "--check", patch.to_str().unwrap()])?;
    restarted.send(b"\x03\x03")?;
    restarted.finish(true)?;
    restarted.restored()
}

#[test]
fn foreground_editor_records_observed_changes_with_a_concurrent_writer() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let area = temp.path().canonicalize()?;
    let root = area.join("repo");
    let state_home = area.join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    let file = root.join("design.md");
    fs::write(&file, "EDITOR_WINDOW_START\n")?;
    fixture_git(&root, &["add", "design.md"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    let head = fixture_git(&root, &["rev-parse", "HEAD"])?;
    let config = area.join("config.star");
    fs::write(
        &config,
        "settings = config(storage = storage(observe_editor = True))",
    )?;
    let editor = area.join("editor.sh");
    fs::write(
        &editor,
        "#!/bin/sh\ntouch \"$REMEOW_EDITOR_READY\"\nwhile [ ! -f \"$REMEOW_EDITOR_DONE\" ]; do sleep 0.02; done\nprintf 'foreground change\\n' >> \"$2\"\n",
    )?;
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o700))?;
    let ready = area.join("ready");
    let done = area.join("done");
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state_home)
        .env("VISUAL", &editor)
        .env("REMEOW_EDITOR_READY", &ready)
        .env("REMEOW_EDITOR_DONE", &done)
        .arg("--config")
        .arg(&config);

    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready(&head[..12])?;
    terminal.send(b":open design.md\r")?;
    terminal.expect_visible("EDITOR_WINDOW_START")?;
    terminal.send(b":open_editor\r")?;
    let deadline = Instant::now() + WAIT;
    while !ready.exists() {
        assert!(
            Instant::now() < deadline,
            "editor fixture entered foreground"
        );
        terminal.receive(Duration::from_millis(20))?;
    }
    fs::write(&file, "concurrent change\n")?;
    fs::write(&done, "")?;
    let workspace = GitBackend.discover(&root)?.expect("fixture worktree");
    let store = Store::open_in(&state_home.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let windows = loop {
        let windows = store.editor_windows("default").map_err(io::Error::other)?;
        if !windows.is_empty() {
            break windows;
        }
        assert!(
            Instant::now() < deadline,
            "editor-window evidence persisted"
        );
        terminal.receive(Duration::from_millis(20))?;
    };
    let [window] = windows.as_slice() else {
        panic!("one editor window expected");
    };
    for (id, expected) in [
        (window.before, "EDITOR_WINDOW_START\n"),
        (window.after, "concurrent change\nforeground change\n"),
    ] {
        let snapshot = store.snapshot("default", id).map_err(io::Error::other)?;
        let entry = snapshot.manifest.get(Path::new("design.md")).unwrap();
        let remeow::vcs::snapshot::SnapshotFile::Regular { bytes, .. } = entry else {
            panic!("text file expected");
        };
        assert_eq!(bytes.as_ref(), expected.as_bytes());
    }
    assert_eq!(
        store
            .previous_iteration("default")
            .map_err(io::Error::other)?,
        None
    );
    terminal.expect(b"foreground", 0)?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn review_saves_directives_and_marks_and_reanchors_an_edited_document() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("repo");
    let state_home = temp.path().join("state");
    fs::create_dir(&root)?;
    let specification = root.join("design.md");
    fs::write(&specification, "ORIGINAL_SECTION\n")?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fixture_git(&root, &["add", "--", "design.md"])?;
    fixture_git(&root, &["commit", "-m", "specification"])?;
    fs::write(root.join("implementation.rs"), "implementation_fixture\n")?;

    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state_home);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("implementation_fixture")?;
    terminal.send(b":open design.md\r")?;
    terminal.expect_visible("ORIGINAL_SECTION")?;
    terminal.send(b"cCHECK_DIRECTIVE\r")?;
    terminal.expect_visible("Comment saved, not sent.")?;
    let after = terminal.output.len();
    terminal.send(b" x]ca")?;
    terminal.expect(b"Everything is accepted.", after)?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()?;

    let workspace = GitBackend.discover(&root)?.expect("fixture workspace");
    let store = Store::open_in(&state_home.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let saved = store.session("default").map_err(io::Error::other)?.unwrap();
    let [entry] = saved.state.directives.as_slice() else {
        panic!("one saved directive expected");
    };
    assert_eq!(
        entry.directive.location.range,
        Some(LineRange { start: 1, end: 1 })
    );
    assert_eq!(
        entry.directive.location.excerpt.as_deref(),
        Some("ORIGINAL_SECTION\n")
    );
    assert_eq!(entry.directive.instruction, "CHECK_DIRECTIVE");
    assert!(matches!(saved.state.marks.as_slice(), [mark] if mark.state == ReviewState::Accepted));
    let id = entry.directive.id.clone();

    fs::write(&specification, "REWRITTEN_SECTION\n")?;
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("1 of 2 files")?;
    terminal.send(b":comments\r")?;
    terminal.expect_visible("Code changed: Not sent: CHECK_DIRECTIVE")?;
    terminal.send(format!("q:comment_history {id}\r").as_bytes())?;
    terminal.expect_visible("Comment history")?;
    // The comment stays at the place of the new text and shows the old one.
    terminal.send(b"q:comments\r")?;
    terminal.expect_visible("CHECK_DIRECTIVE")?;
    terminal.expect_visible("○REWRITTEN_SECTION")?;
    terminal.send(b"q:thread 2\r")?;
    terminal.expect_visible("The code changed. It was:")?;
    terminal.expect_visible("  ORIGINAL_SECTION")?;
    terminal.send(b"q:comments\r")?;
    terminal.expect_visible("Code changed: Not sent: CHECK_DIRECTIVE")?;
    terminal.send(b"jd")?;
    terminal.expect_visible("Done   design.md")?;
    terminal.send(b"q:open design.md\r")?;
    terminal.expect_visible("Whole files")?;
    terminal.expect_visible("REWRITTEN_SECTION")?;
    terminal.send(format!(":comment_move {id}\r").as_bytes())?;
    terminal.expect_visible("Comment moved.")?;
    fs::write(root.join("implementation.rs"), "NEW_IMPLEMENTATION\n")?;
    terminal.expect_visible("changed on disk")?;
    terminal.send(b" xr")?;
    terminal.expect_visible("NEW_IMPLEMENTATION")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()?;

    let saved = store.session("default").map_err(io::Error::other)?.unwrap();
    assert!(saved.state.marks.is_empty());
    let entry = &saved.state.directives[0];
    assert_eq!(entry.directive.id, id);
    assert_eq!(entry.status, DirectiveStatus::Resolved);
    assert_eq!(
        entry.directive.location.excerpt.as_deref(),
        Some("REWRITTEN_SECTION\n")
    );
    assert_eq!(
        entry
            .original_location
            .as_ref()
            .and_then(|location| location.excerpt.as_deref()),
        Some("ORIGINAL_SECTION\n")
    );
    Ok(())
}

#[test]
fn explore_restores_navigation_and_persists_pins_across_terminal_runs() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("repo");
    let state_home = temp.path().join("state");
    fs::create_dir(&root)?;
    let root = root.canonicalize()?;
    let path = root.join("notes draft.txt");
    fs::write(&path, "PIN_SOURCE_FIRST\nPIN_SOURCE_SECOND\nLAST_LINE\n")?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fixture_git(&root, &["add", "--", "notes draft.txt"])?;
    fixture_git(&root, &["commit", "-m", "source"])?;

    let editor = temp.path().join("fixture editor");
    let editor_args = temp.path().join("editor-arguments");
    fs::write(
        &editor,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$REMEOW_TEST_EDITOR_ARGS\"\nexit 7\n",
    )?;
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o700))?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state_home)
        .env(
            "VISUAL",
            format!("\"{}\" \"one argument\"", editor.display()),
        )
        .env("REMEOW_TEST_EDITOR_ARGS", &editor_args);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.resize(68, 25)?;
    terminal.expect_workspace_ready("changed")?;
    terminal.send(b" x fnotes\r")?;
    terminal.expect_visible("PIN_SOURCE_FIRST")?;

    let after = terminal.output.len();
    terminal.send(b"Vjp:pinned\r")?;
    terminal.expect(b"draft.txt:1-2", after)?;
    terminal.send(b"q")?;
    let after = terminal.output.len();
    terminal.send(b" x")?;
    terminal.expect(b"changed", after)?;
    terminal.send(b"\x0f")?;
    terminal.expect_visible("PIN_SOURCE_SECOND")?;
    let after = terminal.output.len();
    terminal.send(b":open_editor\r")?;
    terminal.expect(b"exited", after)?;
    assert_eq!(
        fs::read_to_string(&editor_args)?
            .lines()
            .collect::<Vec<_>>(),
        ["one argument", "+2", path.to_str().unwrap()]
    );
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()?;

    let workspace = GitBackend.discover(&root)?.expect("fixture workspace");
    let store = Store::open_in(&state_home.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let session = store.session("default").map_err(io::Error::other)?.unwrap();
    let [pin] = session.state.pins.as_slice() else {
        panic!("one saved pin expected");
    };
    assert_eq!(pin.location.range, Some(LineRange { start: 1, end: 2 }));
    assert_eq!(
        pin.location.excerpt.as_deref(),
        Some("PIN_SOURCE_FIRST\nPIN_SOURCE_SECOND\n")
    );
    let head = fixture_git(&root, &["rev-parse", "HEAD"])?;
    assert_eq!(
        pin.location.source_generation.split_once(':').unwrap().0,
        head
    );

    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("changed")?;
    terminal.send(b":pinned\r")?;
    terminal.expect(b"draft.txt:1-2", 0)?;
    terminal.send(b"\r")?;
    terminal.expect_visible("PIN_SOURCE_FIRST")?;
    fs::remove_file(&path)?;
    let after = terminal.output.len();
    terminal.send(b"r")?;
    terminal.expect(b"draft.txt:", after)?;
    terminal.send(b":pinned\r")?;
    terminal.expect(b"(not here now)", after)?;
    terminal.send(b"x")?;
    terminal.expect_visible("Nothing is pinned yet.")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()?;
    let session = store.session("default").map_err(io::Error::other)?.unwrap();
    assert!(session.state.pins.is_empty());
    Ok(())
}

#[test]
fn terminal_reloads_valid_starlark_and_keeps_settings_on_failure() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("config.star");
    std::fs::write(
        &source,
        r#"settings = config(
        keymap = keymap(bindings = {"x": "help", "?": None}),
        theme = theme(colors = {"accent": "yellow"}),
        mouse_capture = True,
    )"#,
    )?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(temp.path())
        .arg("--config")
        .arg(&source);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect(b"\x1b[?1000h", 0)?;
    terminal.expect_visible("NORMAL  Main")?;

    std::fs::write(&source, "settings = config(version = 99)")?;
    terminal.send(b":reload\r")?;
    terminal.expect_visible("Problem in the settings")?;
    // The path before the text can be long, so the text can start a new row.
    terminal.expect_visible("unsupported")?;
    terminal.expect_visible("The settings from before are still used.")?;
    let after = terminal.output.len();
    terminal.send(b"qx")?;
    terminal.expect(b"Keys", after)?;

    std::fs::write(
        &source,
        r#"settings = config(
        keymap = keymap(bindings = {"Y": "help", "?": None}),
        mouse_capture = False,
    )"#,
    )?;
    let after = terminal.output.len();
    terminal.send(b"q:reload\r")?;
    terminal.expect(b"\x1b[?1000l", after)?;
    terminal.expect_visible("Settings loaded")?;
    let after = terminal.output.len();
    terminal.send(b"Y")?;
    terminal.expect(b"Keys", after)?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
#[ignore = "subprocess fixture for the PTY integration tests"]
fn pty_fixture() -> io::Result<()> {
    let mut terminal = TerminalSession::enter()?;
    let result = match std::env::var("REMEOW_PTY_FIXTURE").as_deref() {
        Ok("keys") => {
            println!("KEYS_READY");
            let Event::Key(tab) = read()? else {
                panic!("expected Tab");
            };
            assert_eq!(tab.code, KeyCode::Tab);
            let Event::Key(fallback) = read()? else {
                panic!("expected Alt-i");
            };
            assert_eq!(fallback.code, KeyCode::Char('i'));
            assert_eq!(fallback.modifiers, KeyModifiers::ALT);
            println!("KEYS_OK");
            Ok(())
        }
        Ok("suspend") => {
            assert!(is_raw_mode_enabled()?);
            let failed = terminal.suspend(|| -> io::Result<()> {
                assert!(!is_raw_mode_enabled()?);
                println!("COOKED");
                Err(io::Error::other("editor failure fixture"))
            });
            assert_eq!(failed.unwrap_err().to_string(), "editor failure fixture");
            assert!(is_raw_mode_enabled()?);
            println!("RAW_RESTORED");
            Ok(())
        }
        Ok("panic") => panic!("terminal panic fixture"),
        _ => Err(io::Error::other("missing PTY fixture mode")),
    };
    drop(terminal);
    result
}

#[test]
fn native_provider_focus_uses_the_bound_identity_from_conversation() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    let focus = area.path().join("focus.sh");
    let log = area.path().join("focused");
    let config = area.path().join("config.star");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source"), "NATIVE_FOCUS_SOURCE\n")?;
    fixture_git(&root, &["add", "source"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(
        &focus,
        "#!/bin/sh\nset -eu\nprintf '%s\\n' \"$1\" > \"$2\"\n",
    )?;
    fs::set_permissions(&focus, fs::Permissions::from_mode(0o700))?;
    fs::write(area.path().join("native.star"), "api_version = 1\n")?;
    fs::write(
        &config,
        format!(
            r#"
settings = config(
    command_profiles = [command_profile(id = "native-focus", purpose = "focus", target_kind = "native", argv = [{:?}, "{{target.session}}", {:?}])],
    adapters = [adapter(id = "native", module = "native.star", review_delivery = False, agents = {{"native": {{"provider": "native"}}}}, lifecycle = {{"focus_profile": "native-focus", "focus_from_binding": True}})],
)
"#,
            focus.to_string_lossy(),
            log.to_string_lossy()
        ),
    )?;
    let workspace = GitBackend.discover(&root)?.expect("focus worktree");
    let mut store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    store
        .open_session("default", &GitBackend.resolve_base(&workspace, "HEAD")?)
        .map_err(io::Error::other)?;
    let target = serde_json::json!({"version":1,"adapter":"native","provider":"native","instance":"native-session","label":"NATIVE_FOCUS_AGENT","workspace":root,"target":{"id":"native-session","kind":"native","fields":{"session":"native-session"}}});
    let observation = remeow::agent::Observation::read(serde_json::to_vec(&target)?.as_slice())
        .map_err(io::Error::other)?;
    store
        .connect_agent("default", &observation)
        .map_err(io::Error::other)?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state)
        .arg("--config")
        .arg(config);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("NATIVE_FOCUS_AGENT")?;
    terminal.send(b":thread general\r")?;
    terminal.expect_visible("Open agent terminal")?;
    terminal.send(b":open_agent_terminal\r")?;
    terminal.expect_visible("Opened agent terminal")?;
    assert_eq!(fs::read_to_string(log)?.trim(), "native-session");
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn publishing_wakes_the_bound_native_agent_without_an_observation_file() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    let wake = area.path().join("wake.sh");
    let log = area.path().join("woken");
    let config = area.path().join("config.star");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source"), "before\n")?;
    fixture_git(&root, &["add", "source"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(root.join("source"), "NATIVE_WAKE_SOURCE\n")?;
    fs::write(
        &wake,
        "#!/bin/sh\nset -eu\n[ ! -e \"$3.fault\" ] || { echo 'WAKE_FAULT' >&2; exit 3; }\n[ \"$2\" != check ] || exit 0\nprintf '%s %s\\n' \"$1\" \"$2\" >> \"$3\"\n",
    )?;
    fs::set_permissions(&wake, fs::Permissions::from_mode(0o700))?;
    fs::write(area.path().join("native.star"), "api_version = 1\n")?;
    fs::write(
        &config,
        format!(
            r#"
settings = config(
    command_profiles = [command_profile(id = "native-wake", purpose = "wake", target_kind = "native", parameters = {{"delivery": "token"}}, argv = [{:?}, "{{target.session}}", "{{arg.delivery}}", {:?}])],
    adapters = [adapter(id = "native", module = "native.star", review_delivery = False, agents = {{"native": {{"provider": "native"}}}}, lifecycle = {{"review_wake_profile": "native-wake", "wake_from_binding": True}})],
)
"#,
            wake.to_string_lossy(),
            log.to_string_lossy()
        ),
    )?;
    let workspace = GitBackend.discover(&root)?.expect("wake worktree");
    let mut store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    store
        .open_session("default", &GitBackend.resolve_base(&workspace, "HEAD")?)
        .map_err(io::Error::other)?;
    let target = serde_json::json!({"version":1,"adapter":"native","provider":"native","instance":"native-session","label":"NATIVE_WAKE_AGENT","workspace":root,"target":{"id":"native-session","kind":"native","fields":{"session":"native-session"}}});
    let observation = remeow::agent::Observation::read(serde_json::to_vec(&target)?.as_slice())
        .map_err(io::Error::other)?;
    store
        .connect_agent("default", &observation)
        .map_err(io::Error::other)?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state)
        .arg("--config")
        .arg(config);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("NATIVE_WAKE_SOURCE")?;
    terminal.send(b"SWake the native agent")?;
    terminal.expect_visible("[Enter Send now]")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Review sent to")?;
    let queue = store.queued_handoffs("default").map_err(io::Error::other)?;
    assert_eq!(queue.len(), 1);
    assert!(!queue[0].acknowledged);
    assert_eq!(
        fs::read_to_string(&log)?,
        format!("native-session {}\n", queue[0].packet_id)
    );

    // A review that did not arrive gives the reason and can be sent again.
    let fault = area.path().join("woken.fault");
    fs::write(&fault, "")?;
    terminal.send(b"SSecond review")?;
    terminal.expect_visible("Second review")?;
    // The form says it before, and sending stays possible.
    terminal.expect_visible("The agent will not notice this.")?;
    terminal.expect_visible("WAKE_FAULT")?;
    terminal.expect_visible("[Enter Send now]")?;
    terminal.send(b"\r")?;
    // The details of what did not arrive open by themselves.
    terminal.expect_visible("Failed: ")?;
    terminal.expect_visible("[r Retry]")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("› Review 2   Not delivered  NATIVE_WAKE_AGENT  Second review")?;
    terminal
        .expect_visible("Review 1   Waiting        NATIVE_WAKE_AGENT  Wake the native agent")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Failed: ")?;
    terminal.expect_visible("[r Retry]")?;
    fs::remove_file(&fault)?;
    terminal.send(b"r")?;
    terminal.expect_visible("NATIVE_WAKE_AGENT was told about this review")?;
    let queue = store.queued_handoffs("default").map_err(io::Error::other)?;
    assert_eq!(queue.len(), 2);
    assert!(fs::read_to_string(&log)?.ends_with(&format!("{}\n", queue[1].packet_id)));
    terminal.send(b"\x1b")?;
    terminal.expect_visible("› Review 2   Waiting")?;
    terminal.send(b"\rs")?;
    terminal.expect_visible("Read a target file")?;
    // The review counts as the last one although the agent did not confirm it.
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("Read a target file")?;
    terminal.send(b" d")?;
    terminal.expect_visible("› Last commit")?;
    terminal.expect_visible("My last review                                checkpoint 2")?;
    terminal.send(b"j\r")?;
    terminal.expect_visible("Checkpoint #2")?;
    terminal.send(b":comparison\r")?;
    terminal.expect_visible("My last review → files on disk")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Compare with")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn worktree_conversation_reads_live_cli_replies_without_switching_terminals() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state_home = area.path().join("state");
    let observed = area.path().join("target.json");
    let focused = area.path().join("focused");
    let focus_script = area.path().join("focus.sh");
    let config = area.path().join("config.star");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("design.md"), "# CONVERSATION_SOURCE\n")?;
    fixture_git(&root, &["add", "design.md"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(
        &focus_script,
        "#!/bin/sh\nset -eu\nprintf '%s\\n' \"$1\" >> \"$2\"\n",
    )?;
    fs::set_permissions(&focus_script, fs::Permissions::from_mode(0o700))?;
    fs::write(
        &config,
        format!(
            "settings = config(command_profiles = [command_profile(id = \"fixture-focus\", purpose = \"focus\", target_kind = \"pane\", argv = [{:?}, \"{{target.pane}}\", {:?}])])\n",
            focus_script.to_string_lossy(),
            focused.to_string_lossy(),
        ),
    )?;
    let workspace = GitBackend.discover(&root)?.expect("conversation worktree");
    let mut store = Store::open_in(&state_home.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let base = GitBackend.resolve_base(&workspace, "HEAD")?;
    store
        .open_session("default", &base)
        .map_err(io::Error::other)?;
    let target = serde_json::json!({
        "version": 1, "adapter": "fixture", "provider": "tmux", "instance": "unique",
        "label": "CONVERSATION_AGENT", "workspace": root,
        "target": {"id": "pane-fixture", "kind": "pane", "fields": {
            "pane": "%27", "observation_file": observed
        }}
    });
    let target_bytes = serde_json::to_vec(&target)?;
    fs::write(&observed, &target_bytes)?;
    let observation =
        remeow::agent::Observation::read(target_bytes.as_slice()).map_err(io::Error::other)?;
    let binding = store
        .connect_agent("default", &observation)
        .map_err(io::Error::other)?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state_home)
        .arg("--config")
        .arg(&config);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect(b"CONVERSATION_AGENT", 0)?;
    terminal.send(b" t")?;
    terminal.expect_visible("[Enter Open]")?;
    terminal.expect_visible("Main thread")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Reply")?;
    terminal.resize(40, 12)?;
    terminal.expect_visible("[Esc Back]")?;
    terminal.send(b"cFIRST_")?;
    terminal.expect_visible("[Enter Send now]")?;
    terminal.resize(45, 16)?;
    terminal.expect_visible("FIRST_")?;
    terminal.send(b"QUESTION\x1b[H\x1b[200~WRONG_\x1b[201~\x1a\x1b[F")?;
    terminal.expect_visible("FIRST_QUESTION")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("Draft kept")?;
    terminal.send(b"c")?;
    terminal.expect_visible("FIRST_QUESTION")?;
    terminal.send(b"\x13")?;
    terminal.resize(PTY_COLUMNS, PTY_ROWS)?;
    let deadline = Instant::now() + WAIT;
    let delivery = loop {
        if let Some(line) = store
            .conversation("default", 1)
            .map_err(io::Error::other)?
            .lines
            .last()
        {
            assert_eq!(line.message.body, "FIRST_QUESTION");
            break line.receipt.as_ref().unwrap().delivery_id.clone();
        }
        assert!(Instant::now() < deadline, "reviewer message was not queued");
        terminal.receive(Duration::from_millis(20))?;
    };
    let run = |subcommand: &str, args: &[&str]| -> io::Result<serde_json::Value> {
        let output = Command::new(env!("CARGO_BIN_EXE_remeow"))
            .current_dir(&root)
            .env("XDG_STATE_HOME", &state_home)
            .args([
                "comments",
                "--binding",
                &binding.id.to_string(),
                "--observed",
            ])
            .arg(&observed)
            .arg("--json")
            .arg(subcommand)
            .args(args)
            .output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(serde_json::from_slice(&output.stdout)?)
    };
    let page = run("list", &[])?;
    assert_eq!(page["events"][0]["message"]["delivery_id"], delivery);
    run("ack", &[&delivery])?;
    let after = terminal.output.len();
    let reply = area.path().join("post.json");
    fs::write(
        &reply,
        serde_json::to_vec(&serde_json::json!({
            "id": "reply", "target": {"kind": "general"},
            "body": "AGENT_RESPONSE", "delivery_id": delivery
        }))?,
    )?;
    run("post", &["--input", reply.to_str().unwrap()])?;
    terminal.expect(b"AGENT_RESPONSE", after)?;
    terminal.send(b"cFOLLOWUP_MESSAGE\r")?;
    let followup = format!(
        "chat-{}",
        page["events"][0]["message"]["id"].as_i64().unwrap() + 2
    );
    terminal.expect(followup.as_bytes(), after)?;
    let delta = run("list", &["--after", page["next_cursor"].as_str().unwrap()])?;
    assert!(
        delta["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["message"]["body"] == "FOLLOWUP_MESSAGE")
    );
    assert!(
        store
            .queued_handoffs("default")
            .map_err(io::Error::other)?
            .is_empty()
    );

    terminal.send(b"\x1b")?;
    let source = run("source", &["design.md"])?;
    fs::write(
        &reply,
        serde_json::to_vec(&serde_json::json!({
            "id": "code-question", "target": {"kind": "code", "path": "design.md", "start": 1,
                "source_version": source["source_version"]},
            "body": "INLINE_RESPONSE",
        }))?,
    )?;
    let receipt = run("post", &["--input", reply.to_str().unwrap()])?;
    let thread = receipt["thread_id"].as_i64().unwrap();
    let after = terminal.output.len();
    terminal.send(format!(":thread {thread}\r").as_bytes())?;
    terminal.expect(b"INLINE_RESPONSE", after)?;
    let last = store
        .conversation("default", thread)
        .map_err(io::Error::other)?
        .lines
        .last()
        .unwrap()
        .message
        .id;
    let deadline = Instant::now() + WAIT;
    while store
        .reviewer_read_position("default", thread)
        .map_err(io::Error::other)?
        .is_none_or(|position| position < last)
    {
        assert!(
            Instant::now() < deadline,
            "source thread was not marked read"
        );
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.send(b"q:open design.md\r")?;
    terminal.expect_visible("CONVERSATION_SOURCE")?;
    terminal.expect_visible("○")?;
    fs::write(
        &reply,
        serde_json::to_vec(&serde_json::json!({
            "id": "code-followup", "target": {"kind": "thread", "thread": thread},
            "body": "SOURCE_LOCAL_REPLY",
        }))?,
    )?;
    let after = terminal.output.len();
    run("post", &["--input", reply.to_str().unwrap()])?;
    terminal.expect("●".as_bytes(), after)?;
    // Opening the same source-local thread proves its caret anchor survived
    // the asynchronous reply, independently of terminal frame coalescing.
    terminal.send(b"gc")?;
    terminal.expect_visible("Threads here")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("SOURCE_LOCAL_REPLY")?;
    let last = store
        .conversation("default", thread)
        .map_err(io::Error::other)?
        .lines
        .last()
        .unwrap()
        .message
        .id;
    let deadline = Instant::now() + WAIT;
    while store
        .reviewer_read_position("default", thread)
        .map_err(io::Error::other)?
        .is_none_or(|position| position < last)
    {
        assert!(
            Instant::now() < deadline,
            "source reply was not marked read"
        );
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.send(b"\x1br")?;
    terminal.expect_visible("Thread resolved")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("✓")?;
    let original = store
        .conversation("default", thread)
        .map_err(io::Error::other)?
        .thread
        .original_anchor;
    fs::write(root.join("design.md"), "# REATTACHED_SOURCE\n")?;
    terminal.send(b":open design.md\r")?;
    terminal.expect_visible("REATTACHED_SOURCE")?;
    terminal.send(format!(":thread_place {thread}\r").as_bytes())?;
    terminal.expect_visible("Original: design.md:1")?;
    terminal.expect_visible("CONVERSATION_SOURCE")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("SOURCE_LOCAL_REPLY")?;
    terminal.send(b"q")?;
    terminal.expect_visible("REATTACHED_SOURCE")?;
    terminal.send(format!(":thread_move {thread}\r").as_bytes())?;
    let deadline = Instant::now() + WAIT;
    loop {
        let room = store
            .conversation("default", thread)
            .map_err(io::Error::other)?;
        assert_eq!(room.thread.original_anchor, original);
        if room
            .thread
            .confirmed_anchor
            .as_ref()
            .and_then(|anchor| anchor.location.excerpt.as_deref())
            == Some("# REATTACHED_SOURCE\n")
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "manual reattachment was not committed"
        );
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.send(b" /\x13\x13\x13\x13SOURCE_LOCAL_REPLY")?;
    terminal.expect_visible("Find text · Threads")?;
    terminal.expect_visible("1 match")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("SOURCE_LOCAL_REPLY")?;
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs()
        .to_string();
    let activity = Command::new(env!("CARGO_BIN_EXE_remeow"))
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state_home)
        .args(["agent", "activity", &binding.id.to_string(), "--observed"])
        .arg(&observed)
        .args([
            "--state",
            "needs_attention",
            "--sequence",
            "1",
            "--observed-at",
            &timestamp,
        ])
        .output()?;
    assert!(
        activity.status.success(),
        "{}",
        String::from_utf8_lossy(&activity.stderr)
    );
    terminal.expect(b"needs_attention", after)?;
    terminal.send(b":open_agent_terminal\r")?;
    let deadline = Instant::now() + WAIT;
    while !focused.is_file() {
        assert!(Instant::now() < deadline, "host focus profile did not run");
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.expect(b"Opened", after)?;
    assert_eq!(fs::read_to_string(&focused)?, "%27\n");
    let mut stale = target.clone();
    stale["instance"] = serde_json::json!("replacement");
    fs::write(&observed, serde_json::to_vec(&stale)?)?;
    terminal.send(b":open_agent_terminal\r")?;
    terminal.expect_visible("saved agent instance")?;
    assert_eq!(fs::read_to_string(&focused)?, "%27\n");
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    fs::write(&observed, target_bytes)?;

    let mut restarted = Pty::spawn(&mut command, false)?;
    restarted.expect(b"CONVERSATION_AGENT", 0)?;
    restarted.send(b":thread general\r")?;
    restarted.expect_visible("FOLLOWUP_MESSAGE")?;
    restarted.send(b"\x03\x03")?;
    restarted.finish(true)?;
    restarted.restored()
}

#[test]
fn terminal_reloads_private_project_settings_and_keeps_them_in_linked_worktree() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let linked = area.path().canonicalize()?.join("linked");
    let state_home = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::create_dir(root.join(".remeow"))?;
    fs::write(
        root.join(".remeow/config.star"),
        "fail(\"untrusted config ran\")\n",
    )?;
    fs::write(root.join("base"), "project base\n")?;
    fixture_git(&root, &["add", "--all"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fixture_git(
        &root,
        &[
            "worktree",
            "add",
            "-b",
            "secondary",
            linked.to_str().unwrap(),
        ],
    )?;
    fs::write(root.join("first.txt"), "ROOT_WORKTREE_FIXTURE\n")?;
    fs::write(linked.join("second.txt"), "SECONDARY_SOURCE\n")?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state_home);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("ROOT_WORKTREE_FIXTURE")?;
    let output = Command::new(env!("CARGO_BIN_EXE_remeow"))
        .current_dir(&root)
        .env("XDG_CONFIG_HOME", terminal._config_home.path())
        .args(["config", "project-path"])
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let path = std::path::PathBuf::from(
        String::from_utf8(output.stdout)
            .map_err(io::Error::other)?
            .trim(),
    );
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, "settings = config(mouse_capture = False)\n")?;
    let after = terminal.output.len();
    terminal.send(b":reload\r")?;
    terminal.expect(b"\x1b[?1000l", after)?;
    let after = terminal.output.len();
    terminal.send(b":worktree 2\r")?;
    terminal.expect(b"second", after)?;
    terminal.expect(b"\x1b[?1000l", after)?;
    let after = terminal.output.len();
    fs::write(&path, "settings = config(version = 99)\n")?;
    terminal.send(b":reload\r")?;
    terminal.expect_visible("Problem in the settings")?;
    // The path before the text can be long, so the text can start a new row.
    terminal.expect_visible("unsupported")?;
    terminal.expect_visible("The settings from before are still used.")?;
    assert!(position(&terminal.output[after..], b"\x1b[?1000h").is_none());
    fs::write(&path, "settings = config(mouse_capture = True)\n")?;
    let after = terminal.output.len();
    terminal.send(b"q:reload\r")?;
    terminal.expect(b"\x1b[?1000h", after)?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn popups_work_with_the_keyboard_in_a_compact_terminal() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source"), "before\n")?;
    fixture_git(&root, &["add", "source"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(root.join("source"), "POPUP_MENU_SOURCE\n")?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", &state);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("POPUP_MENU_SOURCE")?;
    terminal.send(b":agent_status\r")?;
    terminal.expect_visible("› Start an agent…")?;
    terminal.send(b"j")?;
    terminal.expect_visible("› Use a running agent…")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Read a target file")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("Read a target file")?;
    terminal.send(b":worktrees\r")?;
    terminal.expect_visible("[u Connect agent]")?;
    terminal.expect_visible("[/ Filter]")?;
    terminal.resize(40, 12)?;
    terminal.expect_visible("[Enter Open]")?;
    terminal.expect_visible("[u Connect agent]")?;
    terminal.send(b"u")?;
    terminal.expect_visible("Read a target file")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn conversation_keyboard_discovers_and_confirms_existing_agent() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let base = area.path().canonicalize()?;
    let root = base.join("workspace");
    let state = base.join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source"), "before\n")?;
    fixture_git(&root, &["add", "source"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(root.join("source"), "DISCOVERY_SOURCE\n")?;
    let process = base.join("discover.sh");
    let log = base.join("observations.json");
    let observations: Vec<_> = ["FIRST_SESSION", "SECOND_SESSION"].into_iter().map(|name| serde_json::json!({
        "version": 1, "adapter": "local", "provider": "fixture", "instance": name,
        "label": name, "workspace": root, "target": {"id": name, "kind": "terminal", "fields": {"name": name}}
    })).collect();
    fs::write(&log, b"[]")?;
    fs::write(&process, "#!/bin/sh\nset -eu\ncat \"$1\"\n")?;
    fs::set_permissions(&process, fs::Permissions::from_mode(0o700))?;
    fs::write(
        base.join("discover.star"),
        "api_version = 1\ndef discover(request, context):\n    return {\"profile\": \"fixture-discover\"}\n",
    )?;
    let config = base.join("config.star");
    fs::write(
        &config,
        format!(
            r#"
settings = config(
    command_profiles = [command_profile(id = "fixture-discover", purpose = "discover", target_kind = "workspace", argv = [{:?}, {:?}, "{{target.path}}"])],
    adapters = [adapter(id = "local", module = "discover.star", review_delivery = False, agents = {{"console": {{"provider": "fixture"}}}}, lifecycle = {{"discover": "discover", "profiles": ["fixture-discover"]}})],
)
"#,
            process.to_string_lossy(),
            log.to_string_lossy()
        ),
    )?;
    let workspace = GitBackend.discover(&root)?.expect("fixture workspace");
    let mut store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let baseline = GitBackend.resolve_base(&workspace, "HEAD")?;
    store
        .open_session("default", &baseline)
        .map_err(io::Error::other)?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state)
        .arg("--config")
        .arg(config);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("DISCOVERY_SOURCE")?;
    terminal.send(b":thread general\r")?;
    terminal.expect_visible("› Connect agent")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("› Look for local sessions")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("No sessions found for this folder.")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("› Look for local sessions")?;
    fs::write(&log, serde_json::to_vec(&observations[..1])?)?;
    terminal.send(b"\r")?;
    terminal.expect_visible("FIRST_SESSION")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("› Look for local sessions")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("› Connect agent")?;
    assert!(
        store
            .active_agent("default")
            .map_err(io::Error::other)?
            .is_none()
    );
    fs::write(&log, serde_json::to_vec(&observations)?)?;
    terminal.send(b"\r")?;
    terminal.expect_visible("› Look for local sessions")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("FIRST_SESSION")?;
    terminal.expect_visible("SECOND_SESSION")?;
    terminal.send(b"j\r")?;
    terminal.expect_hidden("FIRST_SESSION")?;
    terminal.expect_visible("SECOND_SESSION")?;
    assert_eq!(
        store
            .active_agent("default")
            .map_err(io::Error::other)?
            .unwrap()
            .observation
            .instance,
        "SECOND_SESSION"
    );
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn starting_an_agent_connects_it_and_keeps_the_task_and_the_old_agent_on_failure() -> io::Result<()>
{
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    let config = area.path().join("config.star");
    let module = area.path().join("launcher.star");
    let process = area.path().join("launch.sh");
    let log = area.path().join("launch-log");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("base"), "launch fixture\n")?;
    fixture_git(&root, &["add", "base"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(root.join("new.txt"), "LAUNCH_WORKTREE_SOURCE\n")?;
    fs::write(
        &module,
        r#"
api_version = 1

def launch(request, context):
    return {"profile": "fixture-launch", "args": {"model": request["model"]}}
"#,
    )?;
    fs::write(
        &process,
        r#"#!/bin/sh
set -eu
printf '%s %s\n' "$1" "$2" >> "$3"
if [ "$2" = broken ]; then
    printf '%s\n' FIXTURE_PROVIDER_UNAVAILABLE >&2
    exit 7
fi
while [ -e "$3.hold" ]; do sleep 0.05; done
case "$2" in
  chosen) label=BRAVO ;;
  second) label=ZULU ;;
esac
printf '{"version":1,"adapter":"local","provider":"fixture","instance":"%s","label":"%s","workspace":"%s","target":{"id":"fixture-agent","kind":"terminal","fields":{"name":"%s"}}}\n' "$2" "$label" "$1" "$2"
"#,
    )?;
    fs::set_permissions(&process, fs::Permissions::from_mode(0o700))?;
    fs::write(
        &config,
        format!(
            r#"
settings = config(
    agent_defaults = {{"adapter": "local", "agent": "console", "model": "chosen"}},
    command_profiles = [command_profile(
        id = "fixture-launch", purpose = "launch", target_kind = "workspace",
        parameters = {{"model": "token"}},
        argv = [{:?}, "{{target.path}}", "{{arg.model}}", {:?}],
    )],
    adapters = [adapter(
        id = "local", module = "launcher.star", review_delivery = False,
        agents = {{"console": {{"provider": "fixture", "models": ["second", "chosen", "broken"]}}}},
        lifecycle = {{"launch": "launch", "profiles": ["fixture-launch"]}},
    )],
)
"#,
            process.to_string_lossy(),
            log.to_string_lossy()
        ),
    )?;
    let workspace = GitBackend
        .discover(&root)?
        .expect("launch fixture worktree");
    let store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state)
        .arg("--config")
        .arg(config);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect(b"LAUNCH_WORKTREE_SOURCE", 0)?;
    terminal.send(b":new_agent\r")?;
    terminal.expect_visible("Start an agent")?;
    terminal.expect_visible("‹ chosen ›")?;
    // The exact command is there to read and starts nothing.
    terminal.send(b"\x1bx")?;
    terminal.expect_visible("Start runs this command in the folder below.")?;
    assert!(!log.exists());
    terminal.send(b"\x1b")?;
    terminal.expect_visible("[Enter Start]")?;
    let before_binding = terminal.output.len();
    terminal.send(b"FIRST_TASK\r")?;

    let wait_binding = |terminal: &mut Pty, instance: &str| -> io::Result<i64> {
        let deadline = Instant::now() + WAIT;
        loop {
            let bound = store.active_agent("default").map_err(io::Error::other)?;
            if let Some(binding) = bound
                && binding.observation.instance == instance
            {
                return Ok(binding.id);
            }
            assert!(
                Instant::now() < deadline,
                "the selected provider instance was not bound"
            );
            terminal.receive(Duration::from_millis(20))?;
        }
    };
    let initial = wait_binding(&mut terminal, "chosen")?;
    terminal.expect(b"BRAVO", before_binding)?;
    // The task comes back to be sent, with everything that goes with it.
    terminal.expect_visible("Send review")?;
    terminal.expect_visible("To        BRAVO")?;
    terminal.expect_visible("FIRST_TASK")?;
    assert_eq!(
        fs::read_to_string(&log)?,
        format!("{} chosen\n", root.display())
    );
    terminal.send(b"\x15\x1b")?;
    terminal.expect_hidden("Send review")?;
    terminal.send(b":open base\r")?;
    terminal.expect_visible("Whole files")?;
    terminal.send(b"cACTUAL_DIRECTIVE_FEEDBACK\r")?;
    terminal.expect_visible("Comment saved, not sent.")?;
    assert_eq!(
        store
            .active_agent("default")
            .map_err(io::Error::other)?
            .unwrap()
            .id,
        initial
    );
    terminal.send(b":new_agent\r")?;
    terminal.expect_visible("Replaces  BRAVO. It keeps its reviews.")?;
    terminal.send(b"\x1b[Z\x1b[Z")?;
    terminal.expect_visible("› Model")?;
    terminal.send(b"\x1b[C")?;
    terminal.expect_visible("‹ second ›")?;
    let before_binding = terminal.output.len();
    terminal.send(b"\r")?;
    let next = wait_binding(&mut terminal, "second")?;
    assert_ne!(initial, next);
    terminal.expect(b"ZULU", before_binding)?;

    // Another agent was connected while this one started. That needs an answer.
    let hold = area.path().join("launch-log.hold");
    fs::write(&hold, "")?;
    terminal.send(b":new_agent\r")?;
    terminal.expect_visible("Replaces  ZULU. It keeps its reviews.")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Waiting for the session of console")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("Starting console…")?;
    let deadline = Instant::now() + WAIT;
    while fs::read_to_string(&log)?.lines().count() < 3 {
        assert!(Instant::now() < deadline, "the launcher did not run");
        terminal.receive(Duration::from_millis(20))?;
    }
    let other = serde_json::json!({"version":1,"adapter":"local","provider":"fixture","instance":"other","label":"OTHER_AGENT","workspace":root,"target":{"id":"other","kind":"terminal","fields":{"name":"other"}}});
    let other = remeow::agent::Observation::read(serde_json::to_vec(&other)?.as_slice())
        .map_err(io::Error::other)?;
    let mut writer = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let next = writer
        .connect_agent("default", &other)
        .map_err(io::Error::other)?
        .id;
    fs::remove_file(&hold)?;
    terminal.expect_visible("Connect this agent?")?;
    terminal.expect_visible("The connection changed while this agent started.")?;
    terminal.expect_visible("Replaces  OTHER_AGENT. It keeps its reviews.")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("Connect this agent?")?;
    assert_eq!(
        store
            .active_agent("default")
            .map_err(io::Error::other)?
            .unwrap()
            .id,
        next
    );
    writer
        .connect_agent("default", &other)
        .map_err(io::Error::other)?;
    let next = store
        .active_agent("default")
        .map_err(io::Error::other)?
        .unwrap()
        .id;

    terminal.send(b":new_agent\r")?;
    terminal.expect_visible("[Enter Start]")?;
    terminal.send(b"KEPT_TASK\x1b[Z\x1b[Z\x1b[D")?;
    terminal.expect_visible("‹ broken ›")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("FIXTURE_PROVIDER_UNAVAILABLE")?;
    terminal.expect_visible("KEPT_TASK")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("OTHER_AGENT")?;
    terminal.send(b":new_agent\r")?;
    terminal.expect_visible("It is not known whether")?;
    terminal.expect_visible("KEPT_TASK")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("Start an agent")?;
    terminal.send(b":forget_launch confirm\r")?;
    terminal.expect_visible("Previous launch recovery cleared")?;
    assert_eq!(
        store
            .active_agent("default")
            .map_err(io::Error::other)?
            .unwrap()
            .id,
        next
    );
    assert_eq!(
        fs::read_to_string(&log)?,
        format!(
            "{0} chosen\n{0} second\n{0} chosen\n{0} broken\n",
            root.display()
        )
    );
    assert!(
        store
            .queued_handoffs("default")
            .map_err(io::Error::other)?
            .is_empty()
    );
    assert!(
        store
            .previous_iteration("default")
            .map_err(io::Error::other)?
            .is_none()
    );
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn editor_adapter_preserves_location_and_detaches_or_suspends_by_plan() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let config = area.path().join("config.star");
    let module = area.path().join("editor.star");
    let script = area.path().join("editor.sh");
    let log = area.path().join("editor-log");
    let ready = area.path().join("profile-ready");
    let release = area.path().join("release");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    let source = root.join("file name.rs");
    fs::write(&source, "let first = 1;\nlet editor_line = 2;\n")?;
    fixture_git(&root, &["add", "file name.rs"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(
        &script,
        r#"#!/bin/sh
set -eu
printf '%s\n%s\n%s\n' "$PWD" "$1" "$2" >> "$3"
case "$4" in
  detach)
    : > "$5"
    while [ ! -e "$6" ]; do sleep 0.05; done ;;
  fail) exit 7 ;;
esac
"#,
    )?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700))?;
    fs::write(
        &config,
        format!(
            r#"
settings = config(editor = editor(module = "editor.star", profiles = ["terminal-editor"]),
    command_profiles = [command_profile(
        id = "terminal-editor", purpose = "editor", target_kind = "source",
        parameters = {{"behavior": "token"}},
        argv = [{:?}, "{{target.path}}", "{{target.line}}", {:?}, "{{arg.behavior}}", {:?}, {:?}],
    )],
)
"#,
            script.to_string_lossy(),
            log.to_string_lossy(),
            ready.to_string_lossy(),
            release.to_string_lossy()
        ),
    )?;
    let recipe = |mode: &str, behavior: &str, destination: &str| {
        fs::write(
            &module,
            format!(
                r#"
api_version = 1
def open_editor(location, context):
    if location["relative_path"] != "file name.rs" or location["line"] != 2 or location["column"] != 1:
        fail("wrong editor location")
    return {{"mode": "{mode}", "profile": "terminal-editor", "destination": "{destination}",
        "args": {{"behavior": "{behavior}"}}}}
"#
            ),
        )
    };
    recipe("detached", "detach", "ALT_HOST_EDITOR")?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", area.path().join("state"))
        .arg("--config")
        .arg(config);
    let mut terminal = Pty::spawn(&mut command, false)?;
    let revision = fixture_git(&root, &["rev-parse", "HEAD"])?;
    terminal.expect_workspace_ready(&revision[..12])?;
    terminal.send(b":open \"file name.rs\"\r")?;
    terminal.expect_visible("editor_line")?;
    let after = terminal.output.len();
    terminal.send(b"j:open_editor\r")?;
    let deadline = Instant::now() + WAIT;
    while !ready.exists() {
        assert!(Instant::now() < deadline, "editor profile did not start");
        terminal.receive(Duration::from_millis(20))?;
    }
    assert_eq!(
        fs::read_to_string(&log)?,
        format!("{}\n{}\n2\n", root.display(), source.display())
    );
    terminal.send(b":help\r")?;
    terminal.expect(b"Keys", after)?;
    assert!(position(&terminal.output[after..], LEAVE_SCREEN).is_none());
    fs::write(&release, "")?;
    terminal.send(b"q")?;
    terminal.expect(b"ALT_HOST_EDITOR", after)?;

    recipe("foreground", "foreground", "Foreground fixture")?;
    let after = terminal.output.len();
    terminal.send(b":open_editor\r")?;
    terminal.expect(LEAVE_SCREEN, after)?;
    terminal.expect(ENTER_SCREEN, after)?;
    assert_eq!(fs::read_to_string(&log)?.lines().count(), 6);

    recipe("foreground", "fail", "Foreground fixture")?;
    let after = terminal.output.len();
    terminal.send(b":open_editor\r")?;
    terminal.expect(b"exited", after)?;
    assert_eq!(fs::read_to_string(&log)?.lines().count(), 9);

    recipe("detached", "fail", "")?;
    let after = terminal.output.len();
    terminal.send(b":open_editor\r")?;
    terminal.expect(b"Invalid", after)?;
    assert_eq!(fs::read_to_string(&log)?.lines().count(), 9);
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn create_worktree_and_send_task_keeps_checkout_binding_and_context_distinct() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let linked = area.path().canonicalize()?.join("work-fixture");
    let state = area.path().join("state");
    let config = area.path().join("config.star");
    let shell = area.path().join("launch.sh");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("design.md"), "# TASK_CONTEXT_PIN\n")?;
    fixture_git(&root, &["add", "design.md"])?;
    fixture_git(&root, &["commit", "-m", "task base"])?;
    let base = fixture_git(&root, &["rev-parse", "HEAD"])?;
    fs::write(root.join("later"), "absent at selected base\n")?;
    fixture_git(&root, &["add", "later"])?;
    fixture_git(&root, &["commit", "-m", "later source change"])?;
    fs::write(root.join("staged"), "source index stays intact\n")?;
    fixture_git(&root, &["add", "staged"])?;
    let source_index = fixture_git(&root, &["diff", "--cached", "--raw"])?;
    fs::write(
        &shell,
        r#"#!/bin/sh
set -eu
printf '{"version":1,"adapter":"local","provider":"fixture","instance":"%s","label":"WORKTREE_FIXTURE_AGENT","workspace":"%s","target":{"id":"fixture-agent","kind":"terminal","fields":{"name":"%s"}}}\n' "$2" "$1" "$2"
"#,
    )?;
    fs::set_permissions(&shell, fs::Permissions::from_mode(0o700))?;
    fs::write(
        area.path().join("launch.star"),
        r#"
api_version = 1

def launch(request, context):
    return {"profile": "fixture-launch", "args": {"model": request["model"]}}
"#,
    )?;
    fs::write(
        &config,
        format!(
            r#"
settings = config(
    agent_defaults = {{"adapter": "local", "agent": "console", "model": "worktree-model", "worktree_base": "HEAD^"}},
    command_profiles = [command_profile(
        id = "fixture-launch", purpose = "launch", target_kind = "workspace",
        parameters = {{"model": "token"}},
        argv = [{:?}, "{{target.path}}", "{{arg.model}}"],
    )],
    adapters = [adapter(
        id = "local", module = "launch.star", review_delivery = False,
        agents = {{"console": {{"provider": "fixture", "models": ["worktree-model"]}}}},
        lifecycle = {{"launch": "launch", "profiles": ["fixture-launch"]}},
    )],
)
"#,
            shell.to_string_lossy()
        ),
    )?;
    let workspace = GitBackend
        .discover(&root)?
        .expect("origin fixture worktree");
    let original = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state)
        .arg("--config")
        .arg(config);
    let mut terminal = Pty::spawn(&mut command, false)?;
    let head = fixture_git(&root, &["rev-parse", "HEAD"])?;
    terminal.expect_workspace_ready(&head[..12])?;
    terminal.send(b":open design.md\r")?;
    terminal.expect(b"TASK_CONTEXT_PIN", 0)?;
    terminal.send(b"Vp")?;
    let deadline = Instant::now() + WAIT;
    while !original
        .session("default")
        .map_err(io::Error::other)?
        .is_some_and(|session| !session.state.pins.is_empty())
    {
        assert!(Instant::now() < deadline, "source pin was not saved");
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.send(b":open later\r")?;
    terminal.expect_visible("absent at selected base")?;
    terminal.send(b"p")?;
    let deadline = Instant::now() + WAIT;
    while !original
        .session("default")
        .map_err(io::Error::other)?
        .is_some_and(|session| session.state.pins.len() == 2)
    {
        assert!(Instant::now() < deadline, "second source pin was not saved");
        terminal.receive(Duration::from_millis(20))?;
    }
    let after = terminal.output.len();
    terminal.send(b":new_task_worktree work/fixture\r")?;
    terminal.expect(b"New worktree with a task", after)?;
    terminal.send(b"synthetic task\x1b[HImplement the \x13")?;
    terminal.expect_visible("Create this worktree?")?;
    assert!(!linked.exists(), "worktree preview created files");
    terminal.send(b"\r")?;
    terminal.expect_visible("Start an agent")?;
    terminal.expect_visible("Task      Implement the synthetic task")?;
    assert_eq!(fixture_git(&linked, &["rev-parse", "HEAD"])?, base);
    assert!(!linked.join("later").exists());
    terminal.send(b"\r")?;
    terminal.expect_visible("To        WORKTREE_FIXTURE_AGENT")?;
    terminal.expect_visible("[Enter Send now]")?;
    terminal.send(b"\r")?;

    let destination = GitBackend.discover(&linked)?.expect("created worktree");
    let mut opened = Store::open_in(&state.join("remeow"), &destination, Retention::default())
        .map_err(io::Error::other)?;
    let limit = Instant::now() + WAIT;
    let receipt = loop {
        if let Some(receipt) = opened
            .queued_handoffs("default")
            .map_err(io::Error::other)?
            .first()
        {
            break receipt.clone();
        }
        assert!(Instant::now() < limit, "worktree task was not published");
        terminal.receive(Duration::from_millis(20))?;
    };
    let agent = opened
        .active_agent("default")
        .map_err(io::Error::other)?
        .unwrap();
    assert_eq!(agent.observation.instance, "worktree-model");
    let snapshot = opened
        .previous_iteration("default")
        .map_err(io::Error::other)?;
    assert_eq!(snapshot, Some(receipt.snapshot_id));
    let claim = opened
        .claim_handoff(
            "default",
            agent.id,
            &agent.observation,
            &receipt.packet_id,
            "fixture",
        )
        .map_err(io::Error::other)?;
    assert_eq!(
        claim.packet.content().instruction.as_deref(),
        Some("Implement the synthetic task")
    );
    assert_eq!(claim.packet.content().pins.len(), 1);
    assert_eq!(
        claim.packet.content().pins[0].location.excerpt.as_deref(),
        Some("# TASK_CONTEXT_PIN\n")
    );
    assert!(claim.packet.content().exclusions.iter().any(|entry| matches!(entry,
        remeow::packet::Exclusion::Item { reason: remeow::packet::OmissionReason::Stale, path: Some(path), .. }
            if path.display() == "later"
    )));
    terminal.expect_visible("Review saved for")?;
    terminal.send(b":worktree 1\r")?;
    terminal.expect_visible("Whole files")?;
    terminal.expect_visible("later")?;
    terminal.send(b" x")?;
    terminal.expect_visible("staged")?;
    terminal.send(b":send_agent_task 2\r")?;
    terminal.expect_visible("Message")?;
    terminal.send(b"Follow-up in checkout\x1b[1;5Dexisting ")?;
    terminal.expect_visible("[Enter Send now]")?;
    terminal.send(b"\r")?;
    let limit = Instant::now() + WAIT;
    loop {
        let queue = opened
            .queued_handoffs("default")
            .map_err(io::Error::other)?;
        if let [_, second] = queue.as_slice() {
            assert_eq!(second.binding_id, agent.id);
            let claim = opened
                .claim_handoff(
                    "default",
                    agent.id,
                    &agent.observation,
                    &second.packet_id,
                    "fixture",
                )
                .map_err(io::Error::other)?;
            assert_eq!(
                claim.packet.content().instruction.as_deref(),
                Some("Follow-up in existing checkout")
            );
            break;
        }
        assert!(
            Instant::now() < limit,
            "existing worktree task did not reach its bound agent"
        );
        terminal.receive(Duration::from_millis(20))?;
    }
    assert!(
        original
            .queued_handoffs("default")
            .map_err(io::Error::other)?
            .is_empty()
    );
    assert_eq!(
        fixture_git(&root, &["diff", "--cached", "--raw"])?,
        source_index
    );
    assert!(fixture_git(&linked, &["diff", "--cached", "--raw"])?.is_empty());
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn explicit_folder_reviews_checkpoints_and_restores_pins_across_switches() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let plain = root.join("review folder");
    let other = area.path().canonicalize()?.join("another");
    let state = area.path().join("state");
    let config = area.path().join("config.star");
    let foreign = area.path().join("external");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("parent.txt"), "PARENT_REPOSITORY_SENTINEL\n")?;
    fixture_git(&root, &["add", "parent.txt"])?;
    fixture_git(&root, &["commit", "-m", "parent fixture"])?;
    for directory in [&plain, &other, &foreign] {
        fs::create_dir(directory)?;
    }
    fs::write(plain.join("edit.txt"), "ORIGINAL_FOLDER_CONTENT\n")?;
    fs::write(plain.join("delete.txt"), "DELETE_FOLDER_CONTENT\n")?;
    fs::write(plain.join("pin.txt"), "DIRECTORY_PIN\n")?;
    fs::write(plain.join("ignored.txt"), "IGNORED_FOLDER_CONTENT\n")?;
    fs::write(other.join("other.txt"), "OTHER_FOLDER_FILE\n")?;
    fs::write(foreign.join("external.txt"), "EXTERNAL_ONLY_CONTENT\n")?;
    std::os::unix::fs::symlink(&foreign, plain.join("outside"))?;
    fs::write(
        &config,
        "settings = config(storage = storage(exclude = [\"ignored.txt\"]))\n",
    )?;
    let workspace = remeow::vcs::discover_workspace(&root, Some(&plain))?;
    let store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state)
        .arg("--directory")
        .arg(&plain)
        .arg("--config")
        .arg(&config);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("Directory")?;
    terminal.send(b":base HEAD\r")?;
    terminal.expect_visible(":base: This folder is not in Git.")?;
    terminal.send(b":open pin.txt\r")?;
    terminal.expect_visible("DIRECTORY_PIN")?;
    terminal.send(b"p")?;
    let deadline = Instant::now() + WAIT;
    while !store
        .session("default")
        .map_err(io::Error::other)?
        .is_some_and(|session| session.state.pins.len() == 1)
    {
        assert!(Instant::now() < deadline, "directory pin was not saved");
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.send(b":checkpoint \"Before folder edits\"\r")?;
    let deadline = Instant::now() + WAIT;
    let snapshot = loop {
        if let Some(snapshot) = store
            .snapshots("default")
            .map_err(io::Error::other)?
            .first()
        {
            break snapshot.id;
        }
        assert!(
            Instant::now() < deadline,
            "directory checkpoint was not saved"
        );
        terminal.receive(Duration::from_millis(20))?;
    };
    fs::write(plain.join("edit.txt"), "CHANGED_FOLDER_BODY\n")?;
    fs::write(plain.join("add.txt"), "ADDED_FOLDER_FILE\n")?;
    fs::remove_file(plain.join("delete.txt"))?;
    fs::write(plain.join("ignored.txt"), "IGNORED_REWRITTEN_BODY\n")?;
    fs::write(foreign.join("external.txt"), "EXTERNAL_CHANGED_BODY\n")?;
    let cli = Command::new(env!("CARGO_BIN_EXE_remeow"))
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state)
        .arg("--directory")
        .arg(&plain)
        .arg("--config")
        .arg(&config)
        .args(["state", "diff", &snapshot.to_string()])
        .output()?;
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&cli.stdout)
            .lines()
            .collect::<Vec<_>>(),
        ["A add.txt", "D delete.txt", "M edit.txt"]
    );
    let after = terminal.output.len();
    terminal.send(format!(":open_folder \"{}\"\r", other.display()).as_bytes())?;
    terminal.expect(b"Create a checkpoint", after)?;
    terminal.send(b":open other.txt\r")?;
    terminal.expect_visible("OTHER_FOLDER_FILE")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect(b"CHANGED_FOLDER_BODY", 0)?;
    terminal.expect(b"ADDED_FOLDER_FILE", 0)?;
    assert!(position(&terminal.output, b"PARENT_REPOSITORY_SENTINEL").is_none());
    assert!(position(&terminal.output, b"EXTERNAL_CHANGED_BODY").is_none());
    let after = terminal.output.len();
    terminal.send(b":pinned\r")?;
    terminal.expect(b"pin.txt", after)?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()?;
    assert!(!plain.join(".git").exists());
    Ok(())
}

#[test]
fn reverse_patch_is_exact_and_preserves_a_concurrent_edit_and_the_index() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    let patch = area.path().join("reverse.patch");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    let source = root.join("design draft.md");
    let spacer = (0..10)
        .map(|n| format!("context {n}\r\n"))
        .collect::<String>();
    let original = format!("BEFORE_VERSION\r\n{spacer}original tail");
    let current = format!("CURRENT_VERSION\r\n{spacer}changed tail");
    fs::write(&source, &original)?;
    fixture_git(&root, &["add", "design draft.md"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(root.join("staged.txt"), "staged change\n")?;
    fixture_git(&root, &["add", "staged.txt"])?;
    let index = fs::read(root.join(".git/index"))?;
    fs::write(&source, &current)?;

    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", state);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect(b"CURRENT_VERSION", 0)?;
    terminal.send(b"]c:reject\r")?;
    terminal.expect(b":reject_patch", 0)?;
    let export = format!(":reject_patch {}\r", patch.display());
    terminal.send(export.as_bytes())?;
    terminal.expect(b"Patch saved", 0)?;
    let contents = fs::read_to_string(&patch)?;
    assert!(contents.contains("-CURRENT_VERSION\r\n+BEFORE_VERSION\r\n"));
    assert!(!contents.contains("changed tail"));
    fixture_git(&root, &["apply", "--check", patch.to_str().unwrap()])?;
    assert_eq!(fs::read_to_string(&source)?, current);
    assert_eq!(fs::read(root.join(".git/index"))?, index);

    terminal.send(b"\x1b")?;
    thread::sleep(Duration::from_millis(60));
    let before = terminal.output.len();
    terminal.send(export.as_bytes())?;
    terminal.expect(b"destination", before)?;
    assert_eq!(fs::read_to_string(&patch)?, contents);

    terminal.send(b"\x1b")?;
    thread::sleep(Duration::from_millis(60));
    let new_source = format!("EXTERNAL_VERSION\r\n{spacer}changed tail");
    fs::write(&source, &new_source)?;
    let refused = area.path().join("stale.patch");
    terminal.send(format!(":reject_patch {}\r", refused.display()).as_bytes())?;
    terminal.expect_visible("source changed since the preview")?;
    assert!(!refused.exists());
    assert_eq!(fs::read_to_string(&source)?, new_source);

    terminal.send(b"\x1b")?;
    terminal.expect_hidden("source changed since the preview")?;
    terminal.send(b":undo_reject\r")?;
    terminal.expect_visible("Files written by ReMeow")?;
    assert_eq!(fs::read(root.join(".git/index"))?, index);
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn reverse_patch_can_describe_whole_file_changes() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    let removed = root.join("a-removed.sh");
    let new = root.join("z-untracked.txt");
    fs::write(&removed, "#!/bin/sh\nprintf fixture")?;
    fs::set_permissions(&removed, fs::Permissions::from_mode(0o755))?;
    fixture_git(&root, &["add", "a-removed.sh"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::remove_file(&removed)?;
    fs::write(&new, "untracked without newline")?;

    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", area.path().join("state"));
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect(b"untracked without newline", 0)?;
    for (name, mode) in [
        ("restore.patch", "new file mode 100755"),
        ("delete.patch", "deleted file mode 100644"),
    ] {
        let path = area.path().join(name);
        let before = terminal.output.len();
        terminal.send(b"]c:reject\r")?;
        terminal.expect(b":reject_patch", before)?;
        terminal.send(format!(":reject_patch {}\r", path.display()).as_bytes())?;
        terminal.expect(b"Patch saved", before)?;
        let patch = fs::read_to_string(&path)?;
        assert!(patch.contains(mode));
        assert!(patch.contains("\\ No newline at end of file\n"));
        fixture_git(&root, &["apply", "--check", path.to_str().unwrap()])?;
        terminal.send(b"\x1b")?;
        thread::sleep(Duration::from_millis(60));
    }
    assert!(!removed.exists());
    assert_eq!(fs::read_to_string(new)?, "untracked without newline");
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn explicit_protection_survives_commit_and_restores_only_the_selected_text() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    let ordinary = root.join("ordinary.txt");
    let spec = root.join("spec.md");
    let original =
        "first context\nsecond context\nKEEP_THIS_REQUIREMENT\nfirst suffix\nsecond suffix\n";
    fs::write(&ordinary, "original implementation\n")?;
    fs::write(&spec, format!("{original}original note\n"))?;
    fixture_git(&root, &["add", "--all"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(&ordinary, "ACCEPTED_IMPLEMENTATION\n")?;
    let workspace = GitBackend.discover(&root)?.expect("fixture worktree");
    let base = GitBackend.resolve_base(&workspace, "HEAD")?;
    let mut store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    store
        .open_session("default", &base)
        .map_err(io::Error::other)?;
    let target = remeow::agent::Observation::read(
        serde_json::to_vec(&serde_json::json!({
            "version": 1, "adapter": "fixture", "provider": "tmux", "instance": "unique",
            "label": "REVIEW_RECEIVER", "workspace": root,
            "target": {"id": "pane-fixture", "kind": "pane", "fields": {"pane":"%2"}}
        }))?
        .as_slice(),
    )
    .map_err(io::Error::other)?;
    let binding = store
        .connect_agent("default", &target)
        .map_err(io::Error::other)?;

    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", &state);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect(b"ACCEPTED_IMPLEMENTATION", 0)?;
    terminal.send(b"]ca")?;
    terminal.expect_visible("Accepted. Your files are not changed.")?;
    terminal.send(b":open spec.md\r")?;
    terminal.expect(b"KEEP_THIS_REQUIREMENT", 0)?;
    terminal.send(b"jj:protect\r")?;
    let deadline = Instant::now() + WAIT;
    let id = loop {
        let session = store.session("default").map_err(io::Error::other)?.unwrap();
        if let Some(protected) = session.state.protections.first() {
            assert_eq!(
                protected.region.location.excerpt.as_deref(),
                Some("KEEP_THIS_REQUIREMENT\n")
            );
            assert!(
                session
                    .state
                    .marks
                    .iter()
                    .any(|mark| mark.state == ReviewState::Accepted)
            );
            break protected.region.id.clone();
        }
        assert!(Instant::now() < deadline, "protection was not saved");
        terminal.receive(Duration::from_millis(20))?;
    };
    terminal.send(b"SPreserve the spec while updating the implementation")?;
    terminal.expect_visible("[Enter Send now]")?;
    terminal.send(b"\r")?;
    let deadline = Instant::now() + WAIT;
    let receipt = loop {
        let queue = store.queued_handoffs("default").map_err(io::Error::other)?;
        if let Some(receipt) = queue.into_iter().next() {
            break receipt;
        }
        assert!(
            Instant::now() < deadline,
            "protection handoff was not published"
        );
        terminal.receive(Duration::from_millis(20))?;
    };
    let claim = store
        .claim_handoff(
            "default",
            binding.id,
            &target,
            &receipt.packet_id,
            "fixture",
        )
        .map_err(io::Error::other)?;
    let packet = claim.packet.content();
    assert!(packet.accepted.is_empty());
    assert_eq!(packet.protected.len(), 1);
    assert_eq!(packet.protected[0].id, id);
    assert!(
        claim
            .packet
            .to_markdown()
            .contains("Keep these explicitly protected regions unchanged.")
    );
    let json: serde_json::Value =
        serde_json::from_slice(&claim.packet.to_json().map_err(io::Error::other)?)?;
    assert_eq!(json["schema_version"], 2);
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;

    fs::write(&ordinary, "UPDATED_IMPLEMENTATION\n")?;
    let changed = original.replace("KEEP_THIS_REQUIREMENT", "INCORRECT_REQUIREMENT");
    fs::write(&spec, format!("{changed}UNRELATED_NOTE\n"))?;
    fixture_git(&root, &["add", "--all"])?;
    fixture_git(&root, &["commit", "-m", "agent changes"])?;
    let index = fs::read(root.join(".git/index"))?;
    let mut terminal = Pty::spawn(&mut command, false)?;
    // The file that was open before returns by itself.
    terminal.expect_workspace_ready("INCORRECT_REQUIREMENT")?;
    terminal.send(b":protections\r")?;
    terminal.expect_visible("› Changed       ")?;
    let before = terminal.output.len();
    terminal.send(b"\r")?;
    terminal.expect_visible(&format!("ID      {id}"))?;
    terminal.expect(b"INCORRECT_REQUIREMENT", before)?;
    terminal.expect(b"KEEP_THIS_REQUIREMENT", before)?;
    terminal.expect_visible("[r Patch to restore]")?;
    terminal.send(b"r")?;
    terminal.expect(b":reject_patch", before)?;
    let patch = area.path().join("restore.patch");
    terminal.send(format!(":reject_patch {}\r", patch.display()).as_bytes())?;
    terminal.expect(b"Patch saved", before)?;
    let contents = fs::read_to_string(&patch)?;
    assert!(contents.contains("-INCORRECT_REQUIREMENT\n+KEEP_THIS_REQUIREMENT\n"));
    assert!(!contents.contains("-UNRELATED_NOTE"));
    fixture_git(&root, &["apply", "--check", patch.to_str().unwrap()])?;
    assert_eq!(
        fs::read_to_string(&spec)?,
        format!("{changed}UNRELATED_NOTE\n")
    );
    assert_eq!(fs::read(root.join(".git/index"))?, index);
    let updated = format!("{changed}UNRELATED_NOTE\nChange after restore preview\n");
    fs::write(&spec, &updated)?;
    terminal.send(b"\x1b")?;
    thread::sleep(Duration::from_millis(60));
    let before = terminal.output.len();
    let stale = area.path().join("stale-restore.patch");
    terminal.send(format!(":reject_patch {}\r", stale.display()).as_bytes())?;
    terminal.expect(b"This change cannot be reversed", before)?;
    assert!(!stale.exists());
    assert_eq!(fs::read_to_string(&spec)?, updated);
    terminal.send(b"\x1b")?;
    thread::sleep(Duration::from_millis(60));
    terminal.send(format!(":unprotect {id}\r").as_bytes())?;
    let deadline = Instant::now() + WAIT;
    while !store
        .session("default")
        .map_err(io::Error::other)?
        .unwrap()
        .state
        .protections
        .is_empty()
    {
        assert!(Instant::now() < deadline, "protection was not removed");
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn context_file_keeps_the_historical_review_cursor_in_a_real_terminal() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    let source = root.join("source.txt");
    fs::write(&source, "HISTORICAL_SOURCE\n")?;
    fs::write(root.join("design.md"), "# ADJACENT_DESIGN_SPEC\n")?;
    fixture_git(&root, &["add", "--all"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(&source, "CURRENT_SOURCE\n")?;

    let workspace = GitBackend.discover(&root)?.expect("fixture worktree");
    let store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", &state);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect(b"CURRENT_SOURCE", 0)?;
    terminal.send(b"]cj:side_by_side\r:context_file design.md\r")?;
    terminal.expect(b"ADJACENT_DESIGN", 0)?;
    terminal.send(b"qcCHECK_HISTORICAL_LINE\r")?;
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(session) = store.session("default").map_err(io::Error::other)?
            && let Some(entry) = session.state.directives.first()
        {
            assert_eq!(
                entry.directive.location.side,
                remeow::packet::Side::Baseline
            );
            assert_eq!(
                entry.directive.location.excerpt.as_deref(),
                Some("HISTORICAL_SOURCE\n")
            );
            assert_eq!(entry.directive.instruction, "CHECK_HISTORICAL_LINE");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "directive was not saved at the historical cursor"
        );
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn no_color_keeps_the_source_caret_visible_in_a_real_terminal() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source.rs"), "fn ACCESSIBLE_SOURCE() {}\n")?;
    fixture_git(&root, &["add", "--all"])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", area.path().join("state"))
        .env("NO_COLOR", "1")
        .env("COLORTERM", "truecolor");
    let mut terminal = Pty::spawn_with_color(&mut command, false, Some("truecolor"))?;
    terminal.expect_visible("No changed files")?;
    terminal.send(b":open source.rs\r")?;
    terminal.expect_visible("fn ACCESSIBLE_SOURCE")?;
    let mut parser = vt100::Parser::new(PTY_ROWS, PTY_COLUMNS, 0);
    parser.process(&terminal.output);
    let screen = parser.screen();
    assert!((0..PTY_ROWS).all(|row| (0..PTY_COLUMNS).all(|column| {
        screen.cell(row, column).is_none_or(|cell| {
            cell.fgcolor() == vt100::Color::Default && cell.bgcolor() == vt100::Color::Default
        })
    })));
    let source_row = screen
        .contents()
        .lines()
        .position(|line| line.contains("fn ACCESSIBLE_SOURCE"))
        .unwrap() as u16;
    assert!((0..PTY_COLUMNS).any(|column| {
        screen
            .cell(source_row, column)
            .is_some_and(|cell| cell.inverse())
    }));
    terminal.send(b"w\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn markdown_pointer_selects_the_exact_link_after_wide_text() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    let document = "# SPEC_TITLE\n\n- [x] 界 [first](./a.rs) [second](./b.rs)\n\n[LOCAL_REFERENCE](#target-heading)\n\n## Target heading\n";
    fs::write(root.join("spec.md"), document)?;
    fs::write(root.join("a.rs"), "FIRST_DESTINATION\n")?;
    fs::write(root.join("b.rs"), "SECOND_DESTINATION\n")?;
    fixture_git(&root, &["add", "--all"])?;
    fixture_git(&root, &["commit", "-m", "spec"])?;
    let config = area.path().join("config.star");
    fs::write(&config, "settings = config(mouse_capture = True)\n")?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", area.path().join("state"))
        .arg("--config")
        .arg(config);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("No changed files")?;
    terminal.send(b":open spec.md\r")?;
    terminal.expect_visible("- [x] 界")?;
    terminal.expect_visible("[second](./b.rs)")?;
    let click_second = |terminal: &mut Pty| -> io::Result<()> {
        let mut parser = vt100::Parser::new(PTY_ROWS, PTY_COLUMNS, 0);
        parser.process(&terminal.output);
        let contents = parser.screen().contents();
        let (row, column) = contents
            .lines()
            .enumerate()
            .find_map(|(row, text)| {
                let byte = text.find("[second]")? + 1;
                Some((
                    row + 1,
                    unicode_width::UnicodeWidthStr::width(&text[..byte]) + 1,
                ))
            })
            .expect("rendered second link");
        terminal.send(format!("\x1b[<0;{column};{row}M\x1b[<0;{column};{row}mgd").as_bytes())
    };
    click_second(&mut terminal)?;
    terminal.expect_visible("SECOND_DESTINATION")?;
    terminal.send(b"\x0f")?;
    terminal.expect_visible("[second](./b.rs)")?;
    terminal.expect_visible("- [x] 界")?;
    click_second(&mut terminal)?;
    terminal.expect_visible("SECOND_DESTINATION")?;
    terminal.send(b" x:compare_commit HEAD\r")?;
    terminal.expect_visible("Historical")?;
    terminal.expect_visible("LOCAL_REFERENCE")?;
    terminal.send(b"/LOCAL_REFERENCE\rgdcHISTORICAL_HEADING\r")?;
    terminal.expect_visible("Comment saved, not sent.")?;
    let workspace = GitBackend.discover(&root)?.expect("fixture worktree");
    let store = Store::open_in(
        &area.path().join("state/remeow"),
        &workspace,
        Retention::default(),
    )
    .map_err(io::Error::other)?;
    let session = store.session("default").map_err(io::Error::other)?.unwrap();
    let directive = &session.state.directives[0].directive;
    assert_eq!(directive.location.side, remeow::packet::Side::Revision);
    assert_eq!(
        directive.location.excerpt.as_deref(),
        Some("## Target heading\n")
    );

    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn markdown_spec_round_trip_preserves_source_ranges_and_discussion() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    let design = root.join("design.md");
    let baseline = concat!(
        "# DESIGN_SPEC\n\n## CONTRACT_SECTION\n\n",
        "REVIEW_OLD_RULE\n\n",
        "For implementation see [code](./engine.rs#symbol=run).\n\n",
        "Boundary context one.\n\nBoundary context two.\n\n",
        "Boundary context three.\n\nBoundary context four.\n\n",
        "## OTHER_SECTION\n\nOTHER_OLD_RULE\n",
    );
    fs::write(&design, baseline)?;
    fs::write(root.join("engine.rs"), "fn run() { let run = 1; }\n")?;
    fs::write(
        root.join("references.md"),
        "# REFERENCES\n\nSee [range](./design.md#L5-L7).\n",
    )?;
    fixture_git(&root, &["add", "--all"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    let current = baseline
        .replace("REVIEW_OLD_RULE", "REVIEW_NEW_RULE")
        .replace("OTHER_OLD_RULE", "OTHER_NEW_RULE");
    fs::write(&design, &current)?;
    fs::write(
        root.join("engine.rs"),
        "fn run() { let RUST_CHANGES_MARKER = 2; }\n",
    )?;
    let workspace = GitBackend.discover(&root)?.expect("fixture worktree");
    let mut store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let base = GitBackend.resolve_base(&workspace, "HEAD")?;
    store
        .open_session("default", &base)
        .map_err(io::Error::other)?;
    let observed = serde_json::json!({
        "version": 1, "adapter": "fixture", "provider": "tmux", "instance": "unique",
        "label": "SPEC_RECEIVER", "workspace": root,
        "target": {"id": "pane-fixture", "kind": "pane", "fields": {"pane":"%2"}}
    });
    let observed = remeow::agent::Observation::read(serde_json::to_vec(&observed)?.as_slice())
        .map_err(io::Error::other)?;
    let binding = store
        .connect_agent("default", &observed)
        .map_err(io::Error::other)?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", &state);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect(b"REVIEW_NEW_RULE", 0)?;
    terminal.send(b"/REVIEW_NEW_RULE\r:accept_section\r")?;
    terminal.expect_visible("Accepts 1 change")?;
    terminal.send(b"\r")?;
    let deadline = Instant::now() + WAIT;
    loop {
        let session = store.session("default").map_err(io::Error::other)?.unwrap();
        if !session.state.marks.is_empty() {
            assert_eq!(session.state.marks.len(), 1);
            break;
        }
        assert!(
            Instant::now() < deadline,
            "section acceptance was not persisted"
        );
        terminal.receive(Duration::from_millis(20))?;
    }

    terminal.send(b":open design.md\r")?;
    terminal.expect_visible("Whole files")?;
    terminal.send(b":outline\r")?;
    terminal.expect_visible("Outline")?;
    terminal.send(b"j\r")?;
    terminal.send(b":pin_section\r")?;
    terminal.expect_visible("Pinned. It goes with")?;
    let pin = store
        .session("default")
        .map_err(io::Error::other)?
        .unwrap()
        .state
        .pins
        .remove(0);
    assert_eq!(pin.location.range, Some(LineRange { start: 3, end: 16 }));
    terminal.send(b"zaza")?;
    terminal.send(b":open references.md\r")?;
    terminal.expect_visible("REFERENCES")?;
    let after = terminal.output.len();
    terminal.send(b"G0wgd")?;
    terminal.expect(b"VISU", after)?;
    terminal.send(b"cSPEC_KEEP_CONTRACT\r")?;
    let deadline = Instant::now() + WAIT;
    let id = loop {
        let session = store.session("default").map_err(io::Error::other)?.unwrap();
        if let Some(entry) = session.state.directives.first() {
            assert_eq!(
                entry.directive.location.range,
                Some(LineRange { start: 5, end: 7 })
            );
            assert_eq!(entry.directive.location.path.display(), "design.md");
            break entry.directive.id.clone();
        }
        assert!(
            Instant::now() < deadline,
            "range-directed feedback was not persisted"
        );
        terminal.receive(Duration::from_millis(20))?;
    };
    terminal.send(b"SSpec review round one")?;
    terminal.expect_visible("[Enter Send now]")?;
    terminal.send(b"\r")?;
    let deadline = Instant::now() + WAIT;
    let receipt = loop {
        let receipts = store.queued_handoffs("default").map_err(io::Error::other)?;
        if let Some(receipt) = receipts.into_iter().next() {
            break receipt;
        }
        assert!(Instant::now() < deadline, "spec handoff was not published");
        terminal.receive(Duration::from_millis(20))?;
    };
    terminal.expect_visible("Review saved for")?;
    let claim = store
        .claim_handoff("default", binding.id, &observed, &receipt.packet_id, "spec")
        .map_err(io::Error::other)?;
    assert_eq!(claim.packet.content().pins.len(), 1);
    assert_eq!(claim.packet.content().directives[0].id, id);
    let before = store
        .directive_thread("default", &id)
        .map_err(io::Error::other)?;
    let messages = store
        .latest_thread_messages("default", before.id, 128)
        .map_err(io::Error::other)?;
    let revision = current.replace(
        "REVIEW_NEW_RULE\n\nFor implementation see [code](./engine.rs#symbol=run).",
        "AGENT_REVISED_CONTRACT\n\nUse the new implementation.",
    );
    fs::write(&design, &revision)?;
    fixture_git(&root, &["add", "design.md"])?;
    fixture_git(&root, &["commit", "-m", "second spec revision"])?;
    let after = terminal.output.len();
    terminal.send(b" x:compare\r")?;
    terminal.expect(b"Checkpoint", after)?;
    terminal.expect_visible("AGENT_REVISED_CONTRACT")?;
    let checkpoint = after + position(&terminal.output[after..], b"Checkpoint").unwrap();
    assert!(position(&terminal.output[checkpoint..], b"OTHER_NEW_RULE").is_none());
    terminal.send(format!(":comment_history {id}\r").as_bytes())?;
    terminal.expect_visible("New text between the same lines")?;
    terminal.send(b"\x1bt")?;
    let deadline = Instant::now() + WAIT;
    loop {
        let thread = store
            .directive_thread("default", &id)
            .map_err(io::Error::other)?;
        if thread.confirmed_anchor != before.confirmed_anchor {
            assert_eq!(thread.id, before.id);
            assert_eq!(thread.original_anchor, before.original_anchor);
            let anchor = thread.confirmed_anchor.unwrap();
            assert_eq!(anchor.location.range, Some(LineRange { start: 5, end: 7 }));
            assert!(
                anchor
                    .location
                    .excerpt
                    .unwrap()
                    .contains("AGENT_REVISED_CONTRACT")
            );
            break;
        }
        assert!(
            Instant::now() < deadline,
            "explicit candidate repair was not persisted"
        );
        terminal.receive(Duration::from_millis(20))?;
    }
    assert_eq!(
        store
            .latest_thread_messages("default", before.id, 128)
            .map_err(io::Error::other)?,
        messages
    );
    terminal.send(b":compare\r")?;
    terminal.expect_visible("Base HEAD")?;
    terminal.send(b"/RUST_CHANGES_MARKER\r")?;
    terminal.expect_visible("RUST_CHANGES_MARKER")?;
    let after = terminal.output.len();
    terminal.send(b":context_file design.md\r")?;
    terminal.expect(b"DESIGN_SPEC", after)?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn explicit_stage_preserves_existing_index_and_neighboring_worktree_changes() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fixture_git(&root, &["config", "core.autocrlf", "false"])?;
    let source = root.join("source file.txt");
    let spacer = |side| {
        (0..10)
            .map(|n| format!("{side} context {n}\n"))
            .collect::<String>()
    };
    let (a, b) = (spacer("first"), spacer("second"));
    let base = format!("Base top\n{a}Base middle\n{b}Base end\n");
    let initially_staged = format!("PREEXISTING_INDEX\n{a}Base middle\n{b}Base end\n");
    let current = format!("PREEXISTING_INDEX\n{a}ACCEPT_THIS_CHANGE\n{b}UNREVIEWED_NEIGHBOR\n");
    let final_index = format!("PREEXISTING_INDEX\n{a}ACCEPT_THIS_CHANGE\n{b}Base end");
    fs::write(&source, &base)?;
    fixture_git(&root, &["add", "--", "source file.txt"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(&source, &initially_staged)?;
    fixture_git(&root, &["add", "--", "source file.txt"])?;
    fs::write(&source, &current)?;
    let index = fs::read(root.join(".git/index"))?;
    let workspace = GitBackend.discover(&root)?.expect("fixture worktree");
    let store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;

    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", &state);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect(b"ACCEPT_THIS_CHANGE", 0)?;
    terminal.send(b"]c]ca:stage_accepted\r")?;
    terminal.expect(b"+ACCEPT_THIS_CHANGE", 0)?;
    let changed = current.replace("ACCEPT_THIS_CHANGE", "EXTERNAL_WORKTREE_EDIT");
    fs::write(&source, &changed)?;
    terminal.send(b"s")?;
    terminal.expect_visible("Not staged")?;
    assert_eq!(fs::read(root.join(".git/index"))?, index);
    assert_eq!(fs::read_to_string(&source)?, changed);
    assert!(
        store
            .session("default")
            .map_err(io::Error::other)?
            .unwrap()
            .state
            .marks
            .iter()
            .any(|entry| entry.state == ReviewState::Accepted)
    );

    fs::write(&source, &current)?;
    terminal.send(b"\x1b")?;
    thread::sleep(Duration::from_millis(60));
    let before = terminal.output.len();
    terminal.send(b":stage_accepted\r")?;
    terminal.expect(b"+ACCEPT_THIS_CHANGE", before)?;
    // Enter stands on Cancel, so it never changes Git.
    terminal.expect_visible("[s Stage]")?;
    terminal.send(b"\r")?;
    terminal.expect_hidden("[s Stage]")?;
    assert_eq!(fs::read(root.join(".git/index"))?, index);
    terminal.send(b":stage_accepted\r")?;
    terminal.expect_visible("[s Stage]")?;
    terminal.send(b"s")?;
    terminal.expect_visible("Staged in Git")?;
    let deadline = Instant::now() + WAIT;
    loop {
        if fixture_git(&root, &["show", ":source file.txt"])? == final_index {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "accepted hunk did not reach the index"
        );
        terminal.receive(Duration::from_millis(20))?;
    }
    assert_eq!(fs::read_to_string(&source)?, current);
    assert!(!root.join(".git/index.lock").exists());
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn syntax_objects_work_in_explore_and_keep_the_old_side_in_review() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    let source = root.join("source.rs");
    let original = "fn plan() {\n    let rule = \"HISTORICAL_RULE\";\n}\nfn neighboring() {}\n";
    fs::write(&source, original)?;
    fixture_git(&root, &["add", "source.rs"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(&source, original.replace("HISTORICAL_RULE", "CURRENT_RULE"))?;
    let workspace = GitBackend.discover(&root)?.expect("fixture worktree");
    let store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;

    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", &state);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect(b"CURRENT_RULE", 0)?;
    terminal.send(b":open source.rs\r")?;
    terminal.expect_visible("Whole files")?;
    terminal.send(b"zajkzRVifp")?;
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(session) = store.session("default").map_err(io::Error::other)?
            && let Some(pin) = session.state.pins.first()
        {
            assert_eq!(pin.location.symbol.as_deref(), Some("plan"));
            assert_eq!(
                pin.location.excerpt.as_deref(),
                Some("    let rule = \"CURRENT_RULE\";\n")
            );
            break;
        }
        assert!(
            Instant::now() < deadline,
            "syntax-selected context was not pinned"
        );
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.send(b"V x:review_row 4\rVifcKEEP_OLD_CONTRACT\r")?;
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(session) = store.session("default").map_err(io::Error::other)?
            && let Some(entry) = session.state.directives.first()
        {
            let location = &entry.directive.location;
            assert_eq!(location.side, remeow::packet::Side::Baseline);
            assert_eq!(location.symbol.as_deref(), Some("plan"));
            assert_eq!(
                location.excerpt.as_deref(),
                Some("    let rule = \"HISTORICAL_RULE\";\n")
            );
            assert!(
                entry
                    .evidence
                    .as_ref()
                    .and_then(|item| item.syntax_key.as_ref())
                    .is_some()
            );
            break;
        }
        assert!(
            Instant::now() < deadline,
            "directive was not attached to the historical function"
        );
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn picker_quickfix_opens_folded_left_side_and_rejects_stale_live_results() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    let path = root.join("plan file.md");
    fs::write(&path, "# Title\nPICKER_HISTORICAL_LINE\n")?;
    fixture_git(&root, &["add", "plan file.md"])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    fs::write(&path, "# Title\nPICKER_LIVE_LINE\n")?;
    let workspace = GitBackend.discover(&root)?.expect("fixture workspace");
    let store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", &state);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect(b"PICKER_LIVE_LINE", 0)?;
    terminal.send(b"]ca")?;
    let deadline = Instant::now() + WAIT;
    loop {
        if store
            .session("default")
            .map_err(io::Error::other)?
            .is_some_and(|session| {
                session
                    .state
                    .marks
                    .iter()
                    .any(|entry| entry.state == ReviewState::Accepted)
            })
        {
            break;
        }
        assert!(Instant::now() < deadline, "review hunk was accepted");
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.resize(40, 12)?;
    terminal.expect_visible("NORMAL  Main")?;
    let before = terminal.output.len();
    terminal.send(b" /\x13\x13HISTORICAL_LINE")?;
    // The result has these words as well, before all of them are typed.
    terminal.expect_visible("Search: HISTORICAL_LINE")?;
    terminal.expect_visible("1 match")?;
    terminal.send(b"\x11")?;
    terminal.expect(b"Quickfix", before)?;
    terminal.send(b"]qcCHECK_PICKER_HISTORY\r")?;
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(session) = store.session("default").map_err(io::Error::other)?
            && let Some(annotation) = session.state.directives.first()
        {
            assert_eq!(
                annotation.directive.location.side,
                remeow::packet::Side::Baseline
            );
            assert_eq!(
                annotation.directive.location.range,
                Some(LineRange { start: 2, end: 2 })
            );
            assert_eq!(
                annotation.directive.location.excerpt.as_deref(),
                Some("PICKER_HISTORICAL_LINE\n")
            );
            break;
        }
        assert!(
            Instant::now() < deadline,
            "saved directive from the historical Quickfix row"
        );
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.resize(120, 30)?;
    let before = terminal.output.len();
    terminal.send(b" /LIVE_LINE")?;
    terminal.expect(b"Current", before)?;
    fs::write(&path, "# Title\nInserted line\nPICKER_LIVE_LINE\n")?;
    terminal.send(b"\r")?;
    terminal.expect(b"again", before)?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn configured_language_server_launches_from_preview_and_feeds_the_source_pickers() -> io::Result<()>
{
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source.c"), "first();\nfirst(); second();\n")?;
    fixture_git(&root, &["add", "source.c"])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lsp_server.py");
    let log = area.path().join("mock-lsp.jsonl");
    let declaration = |workspace| {
        format!(
            "settings = config(language_servers = [language_server(id = \"fixture-lsp\", argv = [\"python3\", {:?}, {:?}, \"utf-16\"], filetypes = [\"c\"], workspace_opt_in = {workspace})])",
            fixture.to_str().unwrap(),
            log.to_str().unwrap(),
        )
    };
    let config = area.path().join("lsp.star");
    fs::write(&config, declaration("[]"))?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state)
        .arg("--config")
        .arg(&config)
        .arg("--trust-workspace-config");
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("changed")?;
    terminal.send(b":open source.c\r")?;
    terminal.expect(b"second", 0)?;
    terminal.send(b":lsp_start\r")?;
    terminal.expect(b"opt-in", 0)?;
    assert!(!log.exists());

    fs::create_dir(root.join(".remeow"))?;
    fs::write(root.join(".remeow/config.star"), declaration(r#"["."]"#))?;
    terminal.send(b":reload\r")?;
    terminal.expect_visible("Settings loaded")?;
    terminal.expect_visible("Program    ")?;
    assert!(!log.exists());
    terminal.send(b"\r")?;
    terminal.expect_visible("Language server ready")?;
    let before = terminal.output.len();
    terminal.send(b"j2wK")?;
    terminal.expect(b"MOCK_HOVER", before)?;
    terminal.send(b"\x1b")?;
    thread::sleep(Duration::from_millis(60));
    let before = terminal.output.len();
    terminal.send(b"gD")?;
    terminal.expect(b"Context", before)?;
    let before = terminal.output.len();
    terminal.send(b" sMOCK_SYM")?;
    terminal.expect(b"MOCK_SYMBOL", before)?;
    terminal.send(b"\x11")?;
    terminal.expect(b"Quickfix", before)?;
    terminal.send(b"]q")?;
    let deadline = Instant::now() + WAIT;
    while !fs::read_to_string(&log)
        .unwrap_or_default()
        .contains("definition")
    {
        assert!(
            Instant::now() < deadline,
            "mock server received the definition request"
        );
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    let records = fs::read_to_string(log)?;
    assert!(records.contains("shutdown"));
    assert!(
        records
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .any(|record| record["definition"] == serde_json::json!({"line": 1, "character": 9})),
        "{records}"
    );
    terminal.restored()
}

#[test]
fn risk_views_keep_unresolved_directives_and_drill_back_to_full_review() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("details.md"), "# EXISTING_REQUIREMENT\n")?;
    fs::write(root.join("extra.rs"), "fn caller() { api(); }\n")?;
    fs::write(root.join("test.rs"), "#[test]\nfn t() { assert!(ok()); }\n")?;
    fs::write(root.join("api.rs"), "pub fn api() -> u32 { 0 }\n")?;
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    fs::write(root.join("details.md"), "# UPDATED_REQUIREMENT\n")?;
    fs::write(root.join("test.rs"), "#[test]\nfn t() {}\n")?;
    fs::write(root.join("api.rs"), "pub fn api() -> u64 { 0 }\n")?;
    let workspace = GitBackend.discover(&root)?.expect("fixture workspace");
    let store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let config = area.path().join("risk.star");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lsp_server.py");
    let log = area.path().join("mock-risk-lsp.jsonl");
    fs::write(
        &config,
        format!(
            r#"settings = config(language_servers = [language_server(
        id = "risk-lsp", argv = ["python3", {:?}, {:?}, "utf-16"], filetypes = ["rust"],
        workspace_opt_in = [{:?}], initialization_options = {{"testReferences": True}}
    )])"#,
            fixture.to_str().unwrap(),
            log.to_str().unwrap(),
            root.to_str().unwrap()
        ),
    )?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state)
        .arg("--config")
        .arg(config);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("Public interface")?;
    terminal.expect_visible("Program    ")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Language server ready")?;
    terminal.send(b":blast_radius\r")?;
    terminal.expect_visible("is used in")?;
    assert!(fs::read_to_string(&log)?.contains("\"references\": false"));
    terminal.send(b"\x1b")?;
    thread::sleep(Duration::from_millis(60));
    terminal.send(b":risk_filter\r")?;
    terminal.expect(b"hidden", 0)?;
    terminal.send(b":open details.md\r")?;
    terminal.expect_visible("Whole files")?;
    terminal.send(b"cREVISIT_REQUIREMENT\r")?;
    terminal.expect_visible("Comment saved, not sent.")?;
    let deadline = Instant::now() + WAIT;
    loop {
        if store
            .session("default")
            .map_err(io::Error::other)?
            .is_some_and(|session| !session.state.directives.is_empty())
        {
            break;
        }
        assert!(Instant::now() < deadline, "directive written from Explore");
        terminal.receive(Duration::from_millis(20))?;
    }
    let before = terminal.output.len();
    terminal.send(b" x")?;
    terminal.expect(b"open comments", before)?;
    let before = terminal.output.len();
    terminal.send(b":risk_summary\r")?;
    terminal.expect(b"Findings", before)?;
    terminal.expect(b"REVISIT_REQUIREMENT", before)?;
    terminal.expect_visible("Weaker test       test.rs:2 (old)")?;
    terminal.send(b"j\rgg]r]rcVERIFY_RISK_JUMP\r")?;
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(session) = store.session("default").map_err(io::Error::other)?
            && let Some(annotation) = session
                .state
                .directives
                .iter()
                .find(|entry| entry.directive.instruction == "VERIFY_RISK_JUMP")
        {
            assert_eq!(annotation.directive.location.path.display(), "test.rs");
            assert_eq!(
                annotation.directive.location.side,
                remeow::packet::Side::Baseline
            );
            break;
        }
        assert!(
            Instant::now() < deadline,
            "risk jump selected the original assertion"
        );
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn github_issue_worktrees_keep_the_manual_flow_and_reopen_cached_issues() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let manual = root.with_file_name("manual-fixture");
    let linked = root.with_file_name("issue-42-fix-router-fixture");
    let state = area.path().join("state");
    let bin = area.path().join("bin");
    let log = area.path().join("gh.log");
    let offline = area.path().join("offline");
    fs::create_dir(&root)?;
    fs::create_dir(&bin)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("design.md"), "# Worktree fixture\n")?;
    fixture_git(&root, &["add", "design.md"])?;
    fixture_git(&root, &["commit", "-m", "worktree fixture"])?;
    fixture_git(
        &root,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/example/project.git",
        ],
    )?;
    fs::write(&offline, "")?;
    let gh = bin.join("gh");
    fs::write(
        &gh,
        r#"#!/bin/sh
set -eu
printf '%s\n' "$*" >> "$TRACKER_LOG"
[ ! -f "$TRACKER_OFFLINE" ] || { printf 'fixture tracker unavailable\n' >&2; exit 1; }
case "$*" in
    "issue list --state open --limit 30 --json number,title,url,state --search=router in:title --repo github.com/example/project")
        printf '%s\n' '[{"number":42,"title":"Fix router fixture","url":"https://github.com/example/project/issues/42","state":"OPEN"}]'
        ;;
    "issue view 42 --json number,title,url,state,body --repo github.com/example/project")
        printf '%s\n' '{"number":42,"title":"Fix router fixture","url":"https://github.com/example/project/issues/42","state":"CLOSED","body":"TRACKER_CRITERION"}'
        ;;
    *) exit 2 ;;
esac
"#,
    )?;
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700))?;
    let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    )))
    .map_err(io::Error::other)?;
    let spawn = |workspace: &Path| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
        command
            .current_dir(workspace)
            .env("XDG_STATE_HOME", &state)
            .env("PATH", &path)
            .env("TRACKER_LOG", &log)
            .env("TRACKER_OFFLINE", &offline);
        Pty::spawn(&mut command, false)
    };
    let head = fixture_git(&root, &["rev-parse", "HEAD"])?;
    let mut terminal = spawn(&root)?;
    terminal.expect_visible(&head[..12])?;
    terminal.send(b":worktrees\r")?;
    terminal.expect_visible("[n New]")?;
    terminal.expect_visible("[i New from an issue]")?;
    terminal.send(b"\x1b")?;
    thread::sleep(Duration::from_millis(60));
    terminal.send(b":new_worktree manual-fixture\r")?;
    terminal.expect_visible("  Folder ")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Create this worktree?")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("created")?;
    assert_eq!(fixture_git(&manual, &["rev-parse", "HEAD"])?, head);
    assert!(!log.exists(), "manual workflow called the issue tracker");
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;

    fs::remove_file(&offline)?;
    let mut terminal = spawn(&root)?;
    terminal.expect_visible(&head[..12])?;
    terminal.send(b":new_issue_worktree router\r")?;
    terminal.expect_visible("› #42 ")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("TRACKER_CRITERION")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("[Tab Next field]")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Create this worktree?")?;
    assert!(!linked.exists(), "worktree preview created files");
    terminal.send(b"\x1b")?;
    terminal.expect_visible("[Tab Next field]")?;
    assert!(!linked.exists(), "cancelling the preview created files");
    terminal.send(b"\r")?;
    terminal.expect_visible("Create this worktree?")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("created")?;
    assert_eq!(fixture_git(&linked, &["rev-parse", "HEAD"])?, head);
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;

    fs::write(&offline, "")?;
    let mut terminal = spawn(&linked)?;
    terminal.expect_visible(&head[..12])?;
    terminal.send(b":worktree_issue\r")?;
    terminal.expect_visible("TRACKER_CRITERION")?;
    terminal.expect_visible("[ ] Send the description too")?;
    terminal.send(b"r")?;
    terminal.expect_visible("This is the saved copy.")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;

    fs::remove_file(&offline)?;
    let mut terminal = spawn(&manual)?;
    terminal.expect_visible(&head[..12])?;
    terminal.send(b":new_issue_worktree https://github.com/example/project/issues/42\r")?;
    terminal.expect_visible("TRACKER_CRITERION")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("[Tab Next field]")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("This issue has a worktree already")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    let calls = fs::read_to_string(log)?;
    assert_eq!(calls.lines().count(), 4, "{calls}");
    Ok(())
}

#[test]
fn configured_tracker_can_create_and_refresh_a_linked_worktree() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let linked = root.with_file_name("issue-task-7-check-fixture");
    let state = area.path().join("state");
    let config = area.path().join("config.star");
    let source = area.path().join("tracker-data");
    let read = area.path().join("fixture-read");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("design.md"), "# Worktree fixture\n")?;
    fixture_git(&root, &["add", "design.md"])?;
    fixture_git(&root, &["commit", "-m", "worktree fixture"])?;
    fs::write(&source, "CRITERIA_BEFORE_REFRESH")?;
    fs::write(
        &read,
        "#!/bin/sh\n[ \"$1\" = example ] && exec /bin/cat \"$2\"\n",
    )?;
    fs::set_permissions(&read, fs::Permissions::from_mode(0o700))?;
    fs::write(
        &config,
        format!(
            r#"
settings = config(
    command_profiles = [command_profile(
        id = "fixture-read", purpose = "tracker_read", target_kind = "tracker",
        argv = [{:?}, "{{target.project}}", {:?}],
    )],
    adapters = [adapter(
        id = "fixture", module = "tracker.star", review_delivery = False,
        tracker = {{"prepare": "prepare", "decode": "decode", "profiles": ["fixture-read"]}},
    )],
)
"#,
            read.to_string_lossy(),
            source.to_string_lossy()
        ),
    )?;
    fs::write(
        area.path().join("tracker.star"),
        r#"
api_version = 1

def prepare(request, context):
    if request["project"] != "example" or request["selection"]["value"] != "task-7":
        fail("unexpected task lookup")
    return {"profile": "fixture-read"}

def decode(result, context):
    request = result["request"]
    return [{
        "key": {"provider": "fixture", "project": "example", "issue": "task-7"},
        "title": "Check fixture",
        "url": "https://tracker.example/tasks/task-7",
        "status": "in progress",
        "description": result["stdout"],
    }]
"#,
    )?;

    let spawn = |workspace: &Path| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
        command
            .current_dir(workspace)
            .env("XDG_STATE_HOME", &state)
            .arg("--config")
            .arg(&config);
        Pty::spawn(&mut command, false)
    };
    let head = fixture_git(&root, &["rev-parse", "HEAD"])?;
    let mut terminal = spawn(&root)?;
    terminal.expect_screen_for(&head[..12], true, WORKSPACE_READY_WAIT)?;
    terminal.send(b":new_issue_worktree\r")?;
    terminal.expect_visible("  Tracker ")?;
    terminal.send(b"=task-7\t\x15fixture\texample\r")?;
    terminal.expect_visible("CRITERIA_BEFORE_REFRESH")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("[Tab Next field]")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Create this worktree?")?;
    terminal.send(b"\r")?;
    terminal.expect_screen_for("created", true, WORKSPACE_READY_WAIT)?;
    assert_eq!(fixture_git(&linked, &["rev-parse", "HEAD"])?, head);
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;

    fs::write(&source, "CRITERIA_REFRESHED")?;
    let mut terminal = spawn(&linked)?;
    terminal.expect_screen_for(&head[..12], true, WORKSPACE_READY_WAIT)?;
    terminal.send(b":worktree_issue\r")?;
    terminal.expect_visible("CRITERIA_BEFORE_REFRESH")?;
    terminal.send(b"r")?;
    terminal.expect_visible("CRITERIA_REFRESHED")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;

    let mut terminal = spawn(&linked)?;
    terminal.expect_screen_for(&head[..12], true, WORKSPACE_READY_WAIT)?;
    terminal.send(b":worktree_issue\r")?;
    terminal.expect_visible("CRITERIA_REFRESHED")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)
}

#[test]
fn jujutsu_review_previews_reverse_patch_and_preserves_a_stale_workspace() -> io::Result<()> {
    if !Command::new("jj")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
    {
        eprintln!("Jujutsu compatibility fixture requires jj on PATH");
        return Ok(());
    }
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let linked = root.with_file_name("linked");
    fs::create_dir(&root)?;
    let jj = |directory: &Path, args: &[&str]| -> io::Result<String> {
        let output = Command::new("jj")
            .current_dir(directory)
            .args([
                "--no-pager",
                "--color=never",
                "--config=user.name=Fixture",
                "--config=user.email=fixture@example.com",
            ])
            .args(args)
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other(String::from_utf8_lossy(&output.stderr)));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    };
    jj(&root, &["git", "init", "--no-colocate"])?;
    fs::write(root.join("tracked.txt"), "JJ_BASE_VERSION\n")?;
    jj(&root, &["new", "-m", "Working copy fixture"])?;
    jj(
        &root,
        &[
            "workspace",
            "add",
            "-r",
            "@-",
            "--name",
            "linked",
            linked.to_str().unwrap(),
        ],
    )?;
    fs::write(linked.join("tracked.txt"), "JJ_CURRENT_VERSION\n")?;
    let state = area.path().join("state");
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&linked)
        .env("XDG_STATE_HOME", &state)
        .env_remove("REMEOW_VCS");
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("JJ_CURRENT_VERSION")?;
    terminal.send(b"]c:reject\r")?;
    terminal.expect_visible(":reject_patch")?;
    let patch = area.path().join("reverse.patch");
    terminal.send(format!(":reject_patch {}\r", patch.display()).as_bytes())?;
    terminal.expect_visible("Patch saved")?;
    assert!(fs::read_to_string(patch)?.contains("-JJ_CURRENT_VERSION\n+JJ_BASE_VERSION"));
    assert_eq!(
        fs::read_to_string(linked.join("tracked.txt"))?,
        "JJ_CURRENT_VERSION\n"
    );
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()?;

    jj(
        &root,
        &[
            "--ignore-working-copy",
            "rebase",
            "-r",
            "linked@",
            "-d",
            "root()",
        ],
    )?;
    let local_state = linked.join(".jj/working_copy/checkout");
    let before = fs::read(&local_state)?;
    let operation = [
        "--at-operation=@",
        "--ignore-working-copy",
        "op",
        "log",
        "-n",
        "1",
        "--no-graph",
        "-T",
        "id",
    ];
    let head = jj(&linked, &operation)?;
    let mut resumed = Pty::spawn(&mut command, false)?;
    resumed.expect_visible("JJ_CURRENT_VERSION")?;
    resumed.expect_visible("Jujutsu workspace is stale")?;
    resumed.send(b":base root()\r")?;
    resumed.expect_visible("root()")?;
    resumed.send(b"\x03\x03")?;
    resumed.finish(true)?;
    resumed.restored()?;
    assert_eq!(fs::read(&local_state)?, before);
    assert_eq!(jj(&linked, &operation)?, head);
    assert_eq!(
        fs::read_to_string(linked.join("tracked.txt"))?,
        "JJ_CURRENT_VERSION\n"
    );
    Ok(())
}

#[test]
fn worktree_picker_restores_the_pinned_base_and_source_position() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let other = root.with_file_name("linked checkout");
    let third = root.with_file_name("third-checkout");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(
        root.join("reader.md"),
        "FIRST_LINE\nSECOND_LINE\nTHIRD_LINE\n",
    )?;
    fs::write(root.join("tracked.txt"), "BASE_VERSION\n")?;
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "base"])?;
    let base = fixture_git(&root, &["rev-parse", "HEAD"])?;
    fs::write(root.join("tracked.txt"), "HEAD_VERSION\n")?;
    fixture_git(&root, &["commit", "-am", "second revision"])?;
    for (branch, path, text) in [
        ("other-topic", &other, "OTHER_CHECKOUT"),
        ("third-topic", &third, "THIRD_CHECKOUT"),
    ] {
        fixture_git(
            &root,
            &["worktree", "add", "-b", branch, path.to_str().unwrap()],
        )?;
        fs::write(path.join("tracked.txt"), text)?;
    }
    let other_workspace = GitBackend.discover(&other)?.expect("other worktree");
    let other_base = GitBackend.resolve_base(&other_workspace, "HEAD")?;
    Store::open_in(
        &state.join("remeow"),
        &other_workspace,
        Retention::default(),
    )
    .and_then(|mut store| store.open_session("default", &other_base))
    .map_err(io::Error::other)?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", &state);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("No changed files")?;
    terminal.send(b":base HEAD^\r")?;
    terminal.expect_visible(&base[..12])?;
    terminal.send(b":open reader.md\r")?;
    terminal.expect_visible("FIRST_LINE")?;
    terminal.send(b"jj:worktrees\r")?;
    terminal.expect_visible("here")?;
    terminal.send(b"/other-topic\r")?;
    terminal.expect_visible("OTHER_CHECKOUT")?;
    terminal.send(b":worktrees\r")?;
    terminal.expect_visible("here")?;
    terminal.send(b"/third-checkout\r")?;
    terminal.expect_visible("THIRD_CHECKOUT")?;
    terminal.send(b":previous_worktree\r")?;
    terminal.expect_visible("OTHER_CHECKOUT")?;
    terminal.send(b":worktree main\r")?;
    terminal.expect_visible("THIRD_LINE")?;
    terminal.send(b"cRESTORED_READER_POSITION\r")?;
    terminal.expect_visible("Comment saved, not sent.")?;
    let workspace = GitBackend.discover(&root)?.expect("main worktree");
    let store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let session = store.session("default").map_err(io::Error::other)?.unwrap();
    let directive = &session.state.directives[0].directive;
    assert_eq!(directive.location.path.display(), "reader.md");
    assert_eq!(directive.location.range.as_ref().unwrap().start, 3);
    terminal.send(b" x")?;
    terminal.expect_visible(&base[..12])?;

    terminal.send(b":worktree third-topic\r:worktree other-topic\r")?;
    terminal.expect_visible("OTHER_CHECKOUT")?;
    terminal.send(b":thread general\r")?;
    terminal.expect_visible("Main thread")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()?;

    let mut resumed = Pty::spawn(&mut command, false)?;
    resumed.expect_visible("Main thread")?;
    resumed.send(b"\x1b")?;
    resumed.expect_hidden("Main thread")?;
    resumed.expect_visible("OTHER_CHECKOUT")?;
    resumed.send(b"\x03\x03")?;
    resumed.finish(true)?;
    resumed.restored()?;

    fixture_git(
        &root,
        &["worktree", "remove", "--force", other.to_str().unwrap()],
    )?;
    let mut restarted = Pty::spawn(&mut command, false)?;
    restarted.expect_visible(&base[..12])?;
    restarted.send(b":worktree third-topic\r")?;
    restarted.expect_visible("THIRD_CHECKOUT")?;
    restarted.send(b"\x03\x03")?;
    restarted.finish(true)?;
    restarted.restored()
}

#[test]
fn saved_workspace_sessions_restore_independent_layouts_and_missing_rows() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("workspace-project");
    let linked = root.with_file_name("linked-topic");
    let missing = root.with_file_name("missing-topic");
    let separate = root.with_file_name("separate-project");
    let state = area.path().join("state");
    fs::create_dir(&separate)?;
    fixture_git(&separate, &["init", "--initial-branch=main"])?;
    fixture_git(&separate, &["commit", "--allow-empty", "-m", "separate"])?;
    fs::write(separate.join("other"), "SEPARATE_WORKTREE_CONTENT\n")?;
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source"), "ORIGINAL_SOURCE\n")?;
    fixture_git(&root, &["add", "source"])?;
    fixture_git(&root, &["commit", "-m", "original"])?;
    for (branch, path) in [("linked-topic", &linked), ("missing-topic", &missing)] {
        fixture_git(
            &root,
            &["worktree", "add", "-b", branch, path.to_str().unwrap()],
        )?;
    }
    fs::write(root.join("source"), "PRIMARY_WORKTREE_CONTENT\n")?;
    fs::write(linked.join("source"), "LINKED_WORKTREE_CONTENT\n")?;
    fs::write(missing.join("source"), "MISSING_WORKTREE_CONTENT\n")?;
    let linked_workspace = GitBackend.discover(&linked)?.expect("linked worktree");
    let linked_base = GitBackend.resolve_base(&linked_workspace, "HEAD")?;
    let mut store = Store::open_in(
        &state.join("remeow"),
        &linked_workspace,
        Retention::default(),
    )
    .map_err(io::Error::other)?;
    store
        .open_session("default", &linked_base)
        .map_err(io::Error::other)?;
    let target = serde_json::to_vec(&serde_json::json!({
        "version": 1, "adapter": "fixture", "provider": "tmux", "instance": "unique",
        "label": "SAVED_AGENT", "workspace": linked,
        "target": {"id": "pane-fixture", "kind": "pane", "fields": {"pane": "%27"}}
    }))?;
    let observation =
        remeow::agent::Observation::read(target.as_slice()).map_err(io::Error::other)?;
    let binding = store
        .connect_agent("default", &observation)
        .map_err(io::Error::other)?;

    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", &state);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("PRIMARY_WORKTREE_CONTENT")?;
    terminal.send(b":save_layout Alpha\r")?;
    terminal.expect_visible("Layout saved")?;
    terminal.send(b":worktree missing-topic\r")?;
    terminal.expect_workspace_ready("MISSING_WORKTREE_CONTENT")?;
    terminal.send(b":worktree linked-topic\r")?;
    terminal.expect_workspace_ready("LINKED_WORKTREE_CONTENT")?;
    terminal.expect_visible("SAVED_AGENT")?;
    terminal.send(b":save_layout Beta\r")?;
    terminal.expect_visible("Layout saved · Beta")?;
    terminal.send(format!(":layout_add {}\r", separate.display()).as_bytes())?;
    terminal.expect_visible("SEPARATE_WORKTREE_CONTENT")?;
    terminal.send(format!(":layout_add {}\r", root.display()).as_bytes())?;
    terminal.expect_visible("PRIMARY_WORKTREE_CONTENT")?;
    terminal.send(b":layout\r")?;
    terminal.expect_visible("Layout · Beta")?;
    terminal.expect_visible("* main")?;
    terminal.expect_visible("separate-project")?;
    terminal.send(b"k\r")?;
    terminal.expect_visible("+ ")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;

    fixture_git(
        &root,
        &["worktree", "remove", "--force", missing.to_str().unwrap()],
    )?;
    let mut resumed = Pty::spawn(&mut command, false)?;
    resumed.expect_visible("PRIMARY_WORKTREE_CONTENT")?;
    resumed.send(b":layouts\r")?;
    resumed.expect_visible("Saved layouts")?;
    resumed.expect_visible("Beta")?;
    resumed.expect_visible("Alpha")?;
    resumed.send(b"\r")?;
    resumed.expect_visible("Layout · Beta")?;
    resumed.expect_visible("+ ")?;
    resumed.expect_visible("separate-project")?;
    resumed.send(b"\x1b")?;
    resumed.expect_hidden("Layout · Beta")?;
    resumed.expect_visible("PRIMARY_WORKTREE_CONTENT")?;
    resumed.send(b":open_layout Alpha\r")?;
    resumed.expect_visible("LINKED_WORKTREE_CONTENT")?;
    resumed.expect_visible("SAVED_AGENT")?;
    resumed.send(b":layout\r")?;
    resumed.expect_visible("Layout · Alpha")?;
    resumed.expect_visible("unavailable · missing-topic")?;
    resumed.expect_visible("* linked-topic")?;
    resumed.expect_hidden("separate-project")?;
    let before_resize = resumed.output.len();
    resumed.resize(48, 14)?;
    resumed.expect(b"missing-topic", before_resize)?;
    resumed.expect_visible("Layout · Alpha")?;
    resumed.expect_visible("missing-topic")?;
    assert_eq!(
        store.active_agent("default").map_err(io::Error::other)?,
        Some(binding),
    );
    let before_close = resumed.output.len();
    resumed.send(b"\x1b")?;
    resumed.expect(b"LINKED_WORKTREE_CONTENT", before_close)?;
    resumed.expect_hidden("Layout · Alpha")?;
    resumed.send(b":")?;
    resumed.expect_visible("Tab complete")?;
    resumed.send(b"thread general\r")?;
    resumed.expect_visible("Main thread")?;
    resumed.send(b"\x03\x03")?;
    resumed.finish(true)?;
    resumed.restored()?;

    let mut again = Pty::spawn(&mut command, false)?;
    again.expect_visible("PRIMARY_WORKTREE_CONTENT")?;
    again.send(b":open_layout\r")?;
    again.expect_visible("Main thread")?;
    again.expect_visible("SAVED_AGENT")?;
    again.send(b"\x03\x03")?;
    again.finish(true)?;
    again.restored()
}

#[test]
fn dashboard_startup_and_profile_selection_open_the_exact_worktree() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let linked = root.with_file_name("linked");
    let state = area.path().join("state");
    let config = area.path().join("dashboard.star");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fixture_git(
        &root,
        &["commit", "--allow-empty", "-m", "dashboard fixture"],
    )?;
    fixture_git(
        &root,
        &[
            "worktree",
            "add",
            "-b",
            "feature-linked",
            linked.to_str().unwrap(),
        ],
    )?;
    fs::write(linked.join("link.txt"), "LINKED_DASHBOARD_TARGET\n")?;
    fs::write(
        &config,
        r#"settings = config(start_page = {
        "startup": True,
        "profile": "review",
        "profiles": {
            "review": [{"widget": "review"}],
            "workspace": [{"widget": "worktrees"}, {"widget": "sessions", "hide_empty": True}],
        },
    })"#,
    )?;

    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state)
        .arg("--config")
        .arg(config);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("Start page · review")?;
    terminal.expect_visible("Where you were")?;
    terminal.send(b":start_page_profile workspace\r")?;
    terminal.expect_visible("Worktrees")?;
    let before_resize = terminal.output.len();
    terminal.resize(50, 16)?;
    terminal.expect(b"feature-linked", before_resize)?;
    terminal.expect_hidden("Saved layouts")?;
    terminal.send(b"/feature-linked")?;
    terminal.expect_visible("Filter: feature-linked")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("LINKED_DASHBOARD_TARGET")?;
    terminal.expect_hidden("Start page · workspace")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn live_workspace_status_follows_an_inactive_worktree_and_its_binding() -> io::Result<()> {
    use remeow::store::{Activity, ActivityReport, CommentAccess, GENERAL_THREAD, MessageDraft};
    use std::time::{SystemTime, UNIX_EPOCH};

    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let linked = root.with_file_name("live-topic");
    let state = area.path().join("state");
    let config = area.path().join("config.star");
    let panel = area.path().join("status.star");

    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source"), "ORIGINAL_SOURCE\n")?;
    fixture_git(&root, &["add", "source"])?;
    fixture_git(&root, &["commit", "-m", "status fixture"])?;
    fixture_git(
        &root,
        &[
            "worktree",
            "add",
            "-b",
            "live-topic",
            linked.to_str().unwrap(),
        ],
    )?;
    fs::write(root.join("source"), "PRIMARY_WORKTREE_CONTENT\n")?;
    fs::write(linked.join("source"), "LINKED_WORKTREE_CONTENT\n")?;
    fs::write(
        &config,
        r#"
settings = config(
    start_page = {"profiles": {
        "default": [{"widget": "live"}, {"widget": "worktrees"}],
        "attention": [{"widget": "attention"}],
    }},
    start_page_widgets = [start_page_widget(
        id = "live", title = "Custom status", module = "status.star", inputs = ["status"],
    )],
)
"#,
    )?;
    fs::write(
        &panel,
        r#"
api_version = 1

def render(data, context):
    for entry in data["status"]:
        if entry["path"].endswith("/live-topic") and entry["inbox"] != None and entry["files"] != None:
            inbox = entry["inbox"]
            agent = inbox["agent"]
            state = "unknown" if agent == None else ("stale " if agent["stale"] else "") + agent["state"]
            return [
                {"kind": "text", "id": "observed", "text": "Status " + state},
                {"kind": "counter", "id": "files", "label": "Files", "value": entry["files"]["count"] or 0},
                {"kind": "counter", "id": "replies", "label": "Replies", "value": inbox["unread"]},
            ]
    return []
"#,
    )?;

    let workspace = GitBackend.discover(&linked)?.expect("linked workspace");
    let mut store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    store
        .open_session("default", &GitBackend.resolve_base(&workspace, "HEAD")?)
        .map_err(io::Error::other)?;
    let target = |instance: &str| {
        let bytes = serde_json::to_vec(&serde_json::json!({
            "version": 1, "adapter": "fixture", "provider": "tmux", "instance": instance,
            "label": "STATUS_AGENT", "workspace": linked,
            "target": {"id": "status-agent", "kind": "pane", "fields": {"pane": "%27"}}
        }))?;
        remeow::agent::Observation::read(bytes.as_slice()).map_err(io::Error::other)
    };
    let observed = target("first")?;
    let binding = store
        .connect_agent("default", &observed)
        .map_err(io::Error::other)?;
    let access = CommentAccess {
        session: "default",
        binding: binding.id,
        observed: &observed,
    };
    let report = |sequence, state, ttl| ActivityReport {
        sequence,
        state,
        ttl,
        observed_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64,
    };

    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state)
        .arg("--config")
        .arg(config);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("PRIMARY_WORKTREE_CONTENT")?;
    terminal.send(b":worktree live-topic\r")?;
    terminal.expect_workspace_ready("LINKED_WORKTREE_CONTENT")?;
    terminal.send(b":worktree main\r")?;
    terminal.expect_workspace_ready("PRIMARY_WORKTREE_CONTENT")?;
    terminal.send(b":start_page\r")?;
    // The initial dashboard observation requires polling and discovering
    // both worktrees; wait for its actual readiness rather than a UI frame.
    terminal.expect_screen_for("Status unknown", true, WORKSPACE_READY_WAIT)?;
    terminal.expect_visible("Files · 0")?;

    fs::write(linked.join("source"), "INACTIVE_WORKTREE_CHANGED\n")?;
    terminal.expect_visible("Files · 1")?;
    terminal.expect_visible("Status unknown")?;
    store
        .post_agent_message(
            "default",
            binding.id,
            &observed,
            GENERAL_THREAD,
            &MessageDraft {
                body: "A new reply from the other checkout".into(),
                reply_to: None,
                delivery_id: None,
            },
        )
        .map_err(io::Error::other)?;
    store
        .report_agent_activity_detail(
            &access,
            report(1, Activity::NeedsAttention, 60),
            Some("Permission prompt"),
        )
        .map_err(io::Error::other)?;
    terminal.expect_visible("Replies · 1")?;
    terminal.expect_visible("Status needs_attention")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("Status needs_attention")?;
    terminal.expect_visible("PRIMARY_WORKTREE_CONTENT")?;
    terminal.send(b":layout\r")?;
    terminal.expect_visible("Layout")?;
    terminal.expect_visible("1 need attention")?;
    // The native watcher can lose the exact count after observing the file change.
    terminal.expect_visible_any(&[
        "needs_attention · +1 file",
        "needs_attention · files changed",
    ])?;

    store
        .report_agent_activity(&access, report(2, Activity::Offline, 30))
        .map_err(io::Error::other)?;
    terminal.expect_visible_any(&["offline · +1 file", "offline · files changed"])?;
    store
        .report_agent_activity(&access, report(3, Activity::Working, 2))
        .map_err(io::Error::other)?;
    terminal.expect_visible("stale working")?;
    store
        .connect_agent("default", &target("replacement")?)
        .map_err(io::Error::other)?;
    assert!(
        store
            .report_agent_activity(&access, report(4, Activity::NeedsAttention, 60))
            .is_err()
    );
    terminal.expect_visible_any(&["unknown · +1 file", "unknown · files changed"])?;
    terminal.expect_hidden("stale working")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("Layout")?;
    terminal.expect_visible("PRIMARY_WORKTREE_CONTENT")?;
    terminal.send(b":start_page_profile attention\r")?;
    terminal.expect_visible("Start page · attention")?;
    terminal.expect_visible("live-topic · Replied · 1 new")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Main thread")?;
    terminal.expect_visible("INACTIVE_WORKTREE_CHANGED")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn needs_you_keeps_a_worktree_whose_state_cannot_be_read() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let linked = root.with_file_name("other-topic");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source"), "ORIGINAL_SOURCE\n")?;
    fixture_git(&root, &["add", "source"])?;
    fixture_git(&root, &["commit", "-m", "needs fixture"])?;
    let target = linked.to_str().unwrap();
    fixture_git(&root, &["worktree", "add", "-b", "other-topic", target])?;
    fs::write(root.join("source"), "PRIMARY_WORKTREE_CONTENT\n")?;
    let workspace = GitBackend.discover(&linked)?.expect("linked workspace");
    let store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let folder = state
        .join("remeow")
        .join(store.packet_workspace().workspace_id);
    drop(store);
    fs::write(folder.join("state.sqlite3"), "not a database")?;

    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", &state);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("PRIMARY_WORKTREE_CONTENT")?;
    terminal.send(b" n")?;
    terminal.expect_visible("Not readable")?;
    terminal.expect_visible("other-topic")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn needs_you_finds_a_reply_in_a_worktree_that_was_never_opened() -> io::Result<()> {
    use remeow::store::{GENERAL_THREAD, MessageDraft};

    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let linked = root.with_file_name("other-topic");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source"), "ORIGINAL_SOURCE\n")?;
    fixture_git(&root, &["add", "source"])?;
    fixture_git(&root, &["commit", "-m", "needs fixture"])?;
    fixture_git(
        &root,
        &[
            "worktree",
            "add",
            "-b",
            "other-topic",
            linked.to_str().unwrap(),
        ],
    )?;
    fs::write(root.join("source"), "PRIMARY_WORKTREE_CONTENT\n")?;
    fs::write(linked.join("source"), "LINKED_WORKTREE_CONTENT\n")?;

    let workspace = GitBackend.discover(&linked)?.expect("linked workspace");
    let mut store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    store
        .open_session("default", &GitBackend.resolve_base(&workspace, "HEAD")?)
        .map_err(io::Error::other)?;
    let bytes = serde_json::to_vec(&serde_json::json!({
        "version": 1, "adapter": "fixture", "provider": "tmux", "instance": "first",
        "label": "OTHER_AGENT", "workspace": linked,
        "target": {"id": "other-agent", "kind": "pane", "fields": {"pane": "%27"}}
    }))?;
    let observed = remeow::agent::Observation::read(bytes.as_slice()).map_err(io::Error::other)?;
    let binding = store
        .connect_agent("default", &observed)
        .map_err(io::Error::other)?;

    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", &state);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("PRIMARY_WORKTREE_CONTENT")?;
    terminal.send(b" n")?;
    terminal.expect_visible("Needs you")?;
    terminal.expect_visible("repo (here)")?;
    terminal.expect_visible("No agent")?;
    terminal.expect_visible("OTHER_AGENT")?;
    terminal.expect_hidden("Replied")?;
    terminal.expect_hidden("[Needs you 1]")?;

    store
        .post_agent_message(
            "default",
            binding.id,
            &observed,
            GENERAL_THREAD,
            &MessageDraft {
                body: "A reply nobody has seen".into(),
                reply_to: None,
                delivery_id: None,
            },
        )
        .map_err(io::Error::other)?;
    terminal.expect_screen_for("[Needs you 1]", true, WORKSPACE_READY_WAIT)?;
    terminal.expect_visible("Replied")?;
    // The start page knows the same worktrees. The one that waits comes first
    // in both, so Enter opens it.
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("OTHER_AGENT")?;
    terminal.send(b":start_page\r")?;
    terminal.expect_visible("Start page")?;
    terminal.expect_visible("› other-topic · Replied · 1 new")?;
    terminal.send(b"\r")?;
    terminal.expect_screen_for("Threads", true, WORKSPACE_READY_WAIT)?;
    terminal.expect_visible("LINKED_WORKTREE_CONTENT")?;
    terminal.expect_visible("Main thread")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("A reply nobody has seen")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn checks_keep_git_commits_distinct_from_working_files_and_local_evidence() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let bin = area.path().join("bin");
    let state = area.path().join("state");
    let config = area.path().join("config.star");
    let provider = area.path().join("checks.star");
    fs::create_dir(&root)?;
    fs::create_dir(&bin)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fixture_git(
        &root,
        &["remote", "add", "origin", "https://github.com/fixture/repo"],
    )?;
    fs::write(root.join("source"), "ORIGINAL_SOURCE\n")?;
    fixture_git(&root, &["add", "source"])?;
    fixture_git(&root, &["commit", "-m", "base"])?;
    let base = fixture_git(&root, &["rev-parse", "HEAD"])?;
    fs::write(root.join("source"), "COMMITTED_SOURCE\n")?;
    fixture_git(&root, &["commit", "-am", "current"])?;
    let head = fixture_git(&root, &["rev-parse", "HEAD"])?;
    fs::write(root.join("source"), "DIRTY_SOURCE\n")?;

    let gh = bin.join("gh");
    fs::write(
        &gh,
        format!(
            r#"#!/bin/sh
set -eu
[ "$1" = api ] && [ "$2" = --hostname ] && [ "$3" = github.com ] && [ "$4" = --method ] && [ "$5" = GET ]
case "$6" in
    "repos/fixture/repo/commits/{head}/check-runs?per_page=30")
        printf '%s\n' '{{"check_runs":[{{"id":5,"name":"Current integration","head_sha":"{head}","status":"completed","conclusion":"success","html_url":"https://github.com/fixture/repo/actions/runs/99/job/5"}},{{"id":6,"name":"Queued fixture","head_sha":"{head}","status":"queued"}},{{"id":7,"name":"Running fixture","head_sha":"{head}","status":"in_progress"}}]}}'
        ;;
    "repos/fixture/repo/commits/{base}/check-runs?per_page=30")
        printf '%s\n' '{{"check_runs":[{{"id":4,"name":"Earlier integration","head_sha":"{base}","status":"completed","conclusion":"failure","output":{{"summary":"Earlier job failed"}}}}]}}'
        ;;
    *) exit 11 ;;
esac
"#
        ),
    )?;
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700))?;
    fs::write(
        &config,
        r#"
settings = config(
    command_profiles = [command_profile(
        id = "fixture-check", purpose = "check_read", target_kind = "checks",
        argv = ["/bin/echo", "{target.endpoint}"],
    )],
    adapters = [adapter(
        id = "fixture", module = "checks.star", review_delivery = False,
        checks = {"prepare": "prepare", "decode": "decode", "profiles": ["fixture-check"]},
    )],
)
"#,
    )?;
    fs::write(
        &provider,
        r#"
api_version = 1

def prepare(request, context):
    return {"profile": "fixture-check"}

def decode(result, context):
    request = result["request"]
    return [{
        "id": "local-run",
        "name": "Local external test",
        "provider": request["provider"],
        "project": request["project"],
        "endpoint": {"kind": "unknown"},
        "state": "unavailable",
    }, {
        "id": "local-source",
        "name": "Checked source location",
        "provider": request["provider"],
        "project": request["project"],
        "endpoint": request["endpoint"],
        "state": "completed",
        "conclusion": "failure",
        "location": {"path": [{"encoding": "utf8", "value": "source"}], "line": 1},
    }]
"#,
    )?;
    let mut paths = vec![bin];
    paths.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", state)
        .env(
            "PATH",
            std::env::join_paths(paths).map_err(io::Error::other)?,
        )
        .arg("--config")
        .arg(config);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("DIRTY_SOURCE")?;
    terminal.send(b":base HEAD^\r")?;
    terminal.expect_visible(&base[..12])?;
    terminal.send(b":checks\r")?;
    terminal.expect_visible("Your files have more changes.")?;
    terminal.expect_visible("success      Current integration")?;
    terminal.expect_visible("queued       Queued fixture")?;
    terminal.expect_visible("running      Running fixture")?;
    terminal.expect_visible("https://github.com/fixture/repo/actions/runs/99/job/5")?;
    terminal.send(b"\t")?;
    terminal.expect_visible("For another commit")?;
    terminal.expect_visible("failure      Earlier integration")?;
    terminal.expect_visible("Earlier job failed")?;
    terminal.expect_hidden("Current integration")?;

    terminal.send(b":checks fixture\r")?;
    terminal.expect_visible("unavailable  Local external test")?;
    terminal.expect_hidden("Earlier integration")?;
    terminal.send(b"jo")?;
    terminal.expect_visible("Check location changed since the checked commit")?;
    terminal.expect_visible("DIRTY_SOURCE")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn workflow_references_created_headlessly_open_their_source_in_review() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    let artifact = area.path().join("reference.json");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("design.md"), "# APPROVED_DESIGN_CONTEXT\n")?;
    fs::write(root.join("implementation.rs"), "const INITIAL: i32 = 1;\n")?;
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "review baseline"])?;
    let run = |arguments: &[&str]| -> io::Result<serde_json::Value> {
        let output = Command::new(env!("CARGO_BIN_EXE_remeow"))
            .current_dir(area.path())
            .env("XDG_STATE_HOME", &state)
            .arg("--workspace")
            .arg(&root)
            .args(arguments)
            .output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(serde_json::from_slice(&output.stdout)?)
    };
    let capture = run(&["state", "capture", "--json"])?;
    let checkpoint = capture["data"]["snapshot"]["id"].as_i64().unwrap();
    fs::write(
        &artifact,
        serde_json::to_vec(&serde_json::json!({
            "kind": "specification", "id": "SPC-0042", "label": "Design approved in an external workflow",
            "version": "2", "path": [{"encoding": "utf8", "value": "design.md"}],
            "checked_input": {"kind": "checkpoint", "id": checkpoint},
        }))?,
    )?;
    run(&[
        "state",
        "references",
        "put",
        artifact.to_str().unwrap(),
        "--json",
    ])?;
    fs::write(
        root.join("implementation.rs"),
        "const AGENT_CHANGE: i32 = 2;\n",
    )?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", state);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("AGENT_CHANGE")?;
    terminal.send(b":references\r")?;
    terminal.expect_visible("Design approved in an external workflow")?;
    terminal.expect_visible(&format!("Checked checkpoint #{checkpoint}"))?;
    terminal.send(b"\r")?;
    terminal.expect_visible("APPROVED_DESIGN_CONTEXT")?;
    terminal.expect_visible("Whole files")?;
    terminal.send(b"\x0f")?;
    terminal.expect_visible("AGENT_CHANGE")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn thread_artifact_opens_saved_image_and_preserves_conversation_after_restart() -> io::Result<()> {
    use std::io::Write as _;

    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    let target = area.path().join("target.json");
    let opener = area.path().join("opener");
    let opened = area.path().join("opened.png");
    let config = area.path().join("config.star");
    let path = root.join("screenshot.png");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fixture_git(
        &root,
        &["commit", "--allow-empty", "-m", "artifact fixture"],
    )?;
    image::RgbImage::from_pixel(8, 6, image::Rgb([43, 130, 180]))
        .save(&path)
        .map_err(io::Error::other)?;
    let original = fs::read(&path)?;
    fs::write(&opener, "#!/bin/sh\nset -eu\n/bin/cp \"$1\" \"$2\"\n")?;
    fs::set_permissions(&opener, fs::Permissions::from_mode(0o700))?;
    fs::write(
        &config,
        format!(
            r#"
settings = config(command_profiles = [command_profile(
    id = "artifact-open", purpose = "artifact_open", target_kind = "artifact",
    argv = [{:?}, "{{target.value}}", {:?}],
)])
"#,
            opener.to_string_lossy(),
            opened.to_string_lossy()
        ),
    )?;
    fs::write(
        &target,
        serde_json::to_vec(&serde_json::json!({
            "version": 1, "adapter": "fixture", "provider": "tmux", "instance": "unique",
            "label": "ARTIFACT_AGENT", "workspace": root,
            "target": {"id": "artifact-pane", "kind": "pane", "fields": {"pane": "%27"}}
        }))?,
    )?;
    let cli = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
        command
            .current_dir(&root)
            .env("XDG_STATE_HOME", &state)
            .arg("--config")
            .arg(&config);
        command
    };
    let connect = cli()
        .args(["agent", "--json", "connect"])
        .arg(&target)
        .output()?;
    assert!(
        connect.status.success(),
        "{}",
        String::from_utf8_lossy(&connect.stderr)
    );
    let connect: serde_json::Value = serde_json::from_slice(&connect.stdout)?;
    let binding = connect["binding"]["id"].as_i64().unwrap().to_string();

    let mut posting = cli()
        .args(["comments", "--json", "--binding", &binding, "--observed"])
        .arg(&target)
        .args([
            "post",
            "--stdin",
            "--thread",
            "1",
            "--id",
            "completion-1",
            "--attach",
            "screenshot.png",
            "--artifact",
            "missing.html",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    posting
        .stdin
        .take()
        .unwrap()
        .write_all(b"Screenshot from the agent")?;
    let reply = posting.wait_with_output()?;
    assert!(
        reply.status.success(),
        "{}",
        String::from_utf8_lossy(&reply.stderr)
    );
    let source: serde_json::Value = serde_json::from_slice(&reply.stdout)?;
    let id = source["artifacts"][0]["id"].as_i64().unwrap();
    fs::remove_file(&path)?;

    let mut terminal = Pty::spawn(&mut cli(), false)?;
    terminal.expect_visible("ARTIFACT_AGENT")?;
    terminal.send(b":thread general\r")?;
    terminal.expect_visible("Screenshot from the agent")?;
    terminal.expect_visible(&format!("File {id} · PNG · screenshot.png"))?;
    terminal.send(b"\x1bo")?;
    terminal.expect_visible("Files in this thread")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Saved from screenshot.png")?;
    terminal.expect_visible("[Enter Open it]")?;
    terminal.expect_hidden("▀")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Opened in another program.")?;
    assert_eq!(fs::read(opened)?, original);
    terminal.send(b"\x1b")?;
    terminal.expect_visible("Screenshot from the agent")?;
    terminal.send(b"\x1boj\r")?;
    terminal.expect_visible("missing.html")?;
    terminal.expect_visible("[Enter Open it]")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("could not be opened")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("Screenshot from the agent")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()?;

    let mut restarted = Pty::spawn_with_color(&mut cli(), false, Some("truecolor"))?;
    restarted.expect_visible("ARTIFACT_AGENT")?;
    restarted.send(b":thread general\r")?;
    restarted.expect_visible(&format!("File {id} · PNG · screenshot.png"))?;
    restarted.send(b"\x1bo\r")?;
    restarted.expect_visible("Saved from screenshot.png")?;
    restarted.expect_visible("▀")?;
    restarted.send(b"\x03\x03")?;
    restarted.finish(true)?;
    restarted.restored()
}

#[test]
#[ignore = "opt-in release latency and throughput corpus"]
fn release_probe_measures_review_cursor_picker_and_checkpoints() -> io::Result<()> {
    let small = std::env::var_os("REMEOW_RELEASE_PROBE_SMALL").is_some();
    let loaded = std::env::var_os("REMEOW_RELEASE_PROBE_LOADED").is_some();
    let (files, diff_files, diff_lines) = if small {
        (100, 4, 25)
    } else {
        (10_000, 100, 500)
    };
    let last = format!("catalogue-{:05}.txt", files - 1);
    let picker_query = format!(" f{}", last.trim_end_matches(".txt"));
    let case = tempfile::tempdir()?;
    let root = case.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    let sources = root.join("inventory");
    fs::create_dir(&sources)?;
    let distinct = std::env::var_os("REMEOW_RELEASE_PROBE_UNIQUE").is_some();
    let mut baseline_bytes = 0;
    for index in 0..files {
        let contents = if distinct {
            format!("{index:07}\n")
        } else {
            String::from("fixture\n")
        };
        baseline_bytes += contents.len();
        fs::write(sources.join(format!("catalogue-{index:05}.txt")), contents)?;
    }
    if loaded {
        fs::write(root.join("load.c"), "void load(void) {}\n")?;
        baseline_bytes += "void load(void) {}\n".len();
    }
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "Benchmark base"])?;
    let mut corpus_bytes = 0;
    for file in 0..diff_files {
        let contents = (0..diff_lines)
            .map(|line| format!("benchmark_{file:03}_{line:03} source payload\n"))
            .collect::<String>();
        corpus_bytes += contents.len();
        fs::write(root.join(format!("change-{file:03}.txt")), contents)?;
    }

    let override_binary = std::env::var_os("REMEOW_RELEASE_PROBE_BINARY");
    let binary = override_binary
        .as_deref()
        .unwrap_or_else(|| std::ffi::OsStr::new(env!("CARGO_BIN_EXE_remeow")));
    let state = case.path().join("state");
    let config = case.path().join("lsp.star");
    let log = case.path().join("lsp.log");
    let mut command = Command::new(binary);
    command.current_dir(&root).env("XDG_STATE_HOME", &state);
    struct ProbeDaemon<'a> {
        binary: &'a std::ffi::OsStr,
        state: &'a Path,
    }
    impl Drop for ProbeDaemon<'_> {
        fn drop(&mut self) {
            let _ = Command::new(self.binary)
                .env("XDG_STATE_HOME", self.state)
                .args(["daemon", "stop"])
                .output();
        }
    }
    let _daemon = if loaded {
        let server = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lsp_server.py");
        fs::write(
            &config,
            format!(
                "settings = config(language_servers = [language_server(id = \"probe\", argv = [\"python3\", {:?}, {:?}, \"utf-16\"], filetypes = [\"c\"], workspace_opt_in = [{:?}])])",
                server.to_str().unwrap(),
                log.to_str().unwrap(),
                root.to_str().unwrap()
            ),
        )?;
        let output = Command::new(binary)
            .env("XDG_STATE_HOME", &state)
            .args(["daemon", "start"])
            .output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        command
            .arg("--config")
            .arg(&config)
            .args(["--view", "benchmark"]);
        Some(ProbeDaemon {
            binary,
            state: &state,
        })
    } else {
        None
    };
    let startup = Instant::now();
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_screen_for("benchmark_000_000", true, Duration::from_secs(45))?;
    let startup_ms = startup.elapsed().as_secs_f64() * 1000.0;
    let mut concurrent = if loaded {
        let mut reader = Command::new(binary);
        reader
            .current_dir(&root)
            .env("XDG_STATE_HOME", &state)
            .arg("--config")
            .arg(&config)
            .args(["--view", "concurrent"]);
        let mut reader = Pty::spawn(&mut reader, false)?;
        reader.expect_screen_for("benchmark_000_000", true, Duration::from_secs(45))?;
        reader.send(b":open load.c\r")?;
        reader.expect_visible("void load")?;
        reader.expect_visible("Program    ")?;
        reader.send(b"\r")?;
        reader.expect_visible("Language server ready")?;
        reader.send(b" shold")?;
        let deadline = Instant::now() + WAIT;
        while !fs::read_to_string(&log)
            .unwrap_or_default()
            .contains("\"held\"")
        {
            assert!(
                Instant::now() < deadline,
                "concurrent language server request never became active"
            );
            reader.receive(Duration::from_millis(20))?;
        }
        Some(reader)
    } else {
        None
    };
    terminal.send(b"]cj")?;
    terminal.expect_visible("›+         1")?;
    let mut cursor_samples = Vec::new();
    for iteration in 0..30 {
        if let Some(reader) = &mut concurrent {
            if iteration % 3 == 0 {
                fs::write(
                    root.join("load.c"),
                    format!("void load(void) {{ /* {iteration} */ }}\n"),
                )?;
            }
            reader.receive(Duration::ZERO)?;
        }
        for (key, line) in [(b"j", "›+         2"), (b"k", "›+         1")] {
            let start = Instant::now();
            terminal.send(key)?;
            terminal.expect_visible(line)?;
            cursor_samples.push(start.elapsed().as_secs_f64() * 1000.0);
        }
    }

    terminal.send(picker_query.as_bytes())?;
    terminal.expect_visible(&last)?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden(&last)?;
    let mut picker_samples = Vec::new();
    if let Some(reader) = &mut concurrent {
        terminal.expect_visible("changed on disk")?;
        reader.send(b"\x1b")?;
        reader.expect_hidden("Find symbols")?;
        reader.send(b" /NEVER_MATCH_FIRST")?;
        reader.expect_visible("Find text")?;
    }
    for _ in 0..10 {
        if let Some(reader) = &mut concurrent {
            reader.send(b"x")?;
            reader.receive(Duration::ZERO)?;
        }
        let start = Instant::now();
        terminal.send(picker_query.as_bytes())?;
        terminal.expect_visible(&last)?;
        picker_samples.push(start.elapsed().as_secs_f64() * 1000.0);
        terminal.send(b"\x1b")?;
        terminal.expect_hidden(&last)?;
    }
    if let Some(reader) = &mut concurrent {
        reader.send(b"\x1b")?;
        reader.expect_hidden("Find text")?;
        reader.send(b"\x03\x03")?;
        reader.finish(true)?;
        reader.restored()?;
    }
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()?;

    let start = Instant::now();
    let output = Command::new(binary)
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state)
        .env("XDG_CONFIG_HOME", case.path().join("config"))
        .args(["state", "capture", "--json"])
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let checkpoint_ms = start.elapsed().as_secs_f64() * 1000.0;

    let p95 = |samples: &mut [f64]| {
        samples.sort_by(f64::total_cmp);
        samples[(samples.len() * 95).div_ceil(100) - 1]
    };
    println!(
        "{{\"platform\":\"{}-{}\",\"displayed_diff_lines\":{},\"picker_files\":{},\"distinct_blobs\":{},\"loaded\":{},\"file_bytes\":{},\"startup_ms\":{:.2},\"cursor_p95_ms\":{:.2},\"cached_picker_p95_ms\":{:.2},\"checkpoint_ms\":{:.2}}}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        diff_lines * diff_files,
        files + diff_files + usize::from(loaded),
        distinct,
        loaded,
        corpus_bytes + baseline_bytes,
        startup_ms,
        p95(&mut cursor_samples),
        p95(&mut picker_samples),
        checkpoint_ms,
    );
    Ok(())
}

#[test]
fn shared_daemon_keeps_two_readers_and_one_language_server_for_a_worktree() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let other = area.path().join("other");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("one.c"), "one_source();\n")?;
    fs::write(root.join("two.c"), "two_source();\n")?;
    fixture_git(&root, &["add", "--all"])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    fixture_git(
        &root,
        &["worktree", "add", "-b", "other", other.to_str().unwrap()],
    )?;
    let other = other.canonicalize()?;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lsp_server.py");
    let log = area.path().join("shared-lsp.jsonl");
    let config = area.path().join("lsp.star");
    fs::write(
        &config,
        format!(
            "settings = config(language_servers = [language_server(id = \"shared\", argv = [\"python3\", {:?}, {:?}, \"utf-16\"], filetypes = [\"c\"], workspace_opt_in = [{:?}, {:?}], initialization_options = {{\"testNavigation\": True, \"testHoldHighlights\": True}})])",
            fixture.to_str().unwrap(),
            log.to_str().unwrap(),
            root.to_str().unwrap(),
            other.to_str().unwrap(),
        ),
    )?;
    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_remeow"))
            .env("XDG_STATE_HOME", &state)
            .args(args)
            .output()
    };
    struct StopDaemon<'a>(&'a Path);
    impl Drop for StopDaemon<'_> {
        fn drop(&mut self) {
            let _ = Command::new(env!("CARGO_BIN_EXE_remeow"))
                .env("XDG_STATE_HOME", self.0)
                .args(["daemon", "stop"])
                .output();
        }
    }
    let started = cli(&["daemon", "start"])?;
    assert!(
        started.status.success(),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );
    let _stop = StopDaemon(&state);
    let status = |expected: &str| -> io::Result<()> {
        let deadline = Instant::now() + WAIT;
        loop {
            let result = cli(&["daemon", "status"])?;
            let value = String::from_utf8_lossy(&result.stdout);
            if value.contains(expected) {
                return Ok(());
            }
            assert!(
                Instant::now() < deadline,
                "Expected {expected}; daemon status was {value}"
            );
            thread::sleep(Duration::from_millis(30));
        }
    };
    let open = |workspace: &Path, name: &str| -> io::Result<Pty> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
        command.env("XDG_STATE_HOME", &state).args([
            "--workspace",
            workspace.to_str().unwrap(),
            "--view",
            name,
            "--config",
            config.to_str().unwrap(),
        ]);
        Pty::spawn(&mut command, false)
    };
    let mut first = open(&root, "first")?;
    first.expect_workspace_ready("No changed files")?;
    first.send(b":open one.c\r")?;
    first.expect_visible("one_source")?;
    first.expect_visible("Program    ")?;
    first.send(b"\r")?;
    first.expect_visible("Language server ready")?;

    let mut second = open(&root, "second")?;
    second.expect_workspace_ready("No changed files")?;
    second.send(b":open two.c\r")?;
    second.expect_visible("two_source")?;
    second.expect_visible("Language server ready")?;
    status("1 watched workspaces · 1 language servers")?;
    assert_eq!(
        fs::read_to_string(&log)?
            .matches("\"initialize\": true")
            .count(),
        1
    );
    first.expect_visible("one_source")?;
    second.expect_visible("two_source")?;

    // Background requests from either reader must yield to interactive
    // navigation in the other, even when the server does not reply to them.
    let deadline = Instant::now() + WAIT;
    while !fs::read_to_string(&log)?.contains("heldHighlight") {
        assert!(
            Instant::now() < deadline,
            "Shared server did not receive a background highlight"
        );
        first.receive(Duration::from_millis(20))?;
    }
    second.send(b"K")?;
    second.expect_visible("MOCK_HOVER")?;
    second.send(b"\x1b")?;
    second.expect_hidden("MOCK_HOVER")?;

    // Hold a request in the first reader. Its cancellation must release the
    // broker for the second reader without stopping that reader's server.
    first.send(b" shold")?;
    let deadline = Instant::now() + WAIT;
    while !fs::read_to_string(&log)?.contains("\"held\"") {
        assert!(
            Instant::now() < deadline,
            "Shared server did not receive held query"
        );
        first.receive(Duration::from_millis(20))?;
    }
    second.send(b"K")?;
    first.send(b"\x1b")?;
    second.expect_visible("MOCK_HOVER")?;
    second.send(b"\x1b")?;
    first.send(b"cSHARED_REVIEW_DIRECTIVE\r")?;
    first.expect_visible("saved")?;
    second.send(b":comments\r")?;
    second.expect_visible("SHARED_REVIEW_DIRECTIVE")?;
    second.send(b"q")?;

    let mut foreign = open(&other, "isolated")?;
    foreign.expect_workspace_ready("No changed files")?;
    status("2 watched workspaces · 1 language servers")?;
    foreign.send(b":comments\r")?;
    foreign.expect_hidden("SHARED_REVIEW_DIRECTIVE")?;
    foreign.send(b"q:open one.c\r")?;
    foreign.expect_visible("one_source")?;
    foreign.expect_visible("Program    ")?;
    foreign.send(b"\r")?;
    foreign.expect_visible("Language server ready")?;
    status("2 watched workspaces · 2 language servers")?;

    fs::write(root.join("one.c"), "one_changed();\n")?;
    first.expect_visible("changed on disk")?;
    second.expect_visible("changed on disk")?;
    foreign.expect_hidden("changed on disk")?;

    first.send(b"\x03\x03")?;
    first.finish(true)?;
    status("2 watched workspaces · 2 language servers")?;
    second.send(b"K")?;
    second.expect_visible("MOCK_HOVER")?;
    second.send(b"\x1b")?;
    second.expect_hidden("MOCK_HOVER")?;
    second.send(b"\x03\x03")?;
    second.finish(true)?;
    foreign.send(b"K")?;
    foreign.expect_visible("MOCK_HOVER")?;
    foreign.send(b"\x1b")?;
    foreign.expect_hidden("MOCK_HOVER")?;
    foreign.send(b"\x03\x03")?;
    foreign.finish(true)?;
    status("0 watched workspaces · 0 language servers")?;
    assert_eq!(
        fs::read_to_string(&log)?
            .matches("\"shutdown\": true")
            .count(),
        2
    );

    // Independent named view bookmarks survive both clients closing.
    let mut first = open(&root, "first")?;
    first.expect_workspace_ready("one_changed")?;
    first.send(b"\x03\x03")?;
    first.finish(true)?;
    let mut second = open(&root, "second")?;
    second.expect_workspace_ready("two_source")?;
    second.send(b"\x03\x03")?;
    second.finish(true)?;
    Ok(())
}

#[test]
fn compact_context_picker_and_comparison_details_survive_resize() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source.txt"), "previous value\n")?;
    fixture_git(&root, &["add", "source.txt"])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    fs::write(root.join("source.txt"), "CURRENT_FIXTURE\n")?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", state);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("CURRENT_FIXTURE")?;
    for (width, height) in [(40, 12), (45, 16), (60, 20), (80, 24), (120, 30), (180, 50)] {
        terminal.resize(width, height)?;
        terminal.expect_visible("CURRENT_FIXTURE")?;
    }
    terminal.resize(45, 16)?;
    terminal.expect_visible("CURRENT_FIXTURE")?;
    terminal.send(b":comparison\r")?;
    terminal.expect_visible("Last commit → files on disk")?;
    terminal.expect_visible("0 of 1 file · 0 of 1 change")?;
    terminal.expect_hidden("Baseline HEAD")?;
    terminal.send(b"i")?;
    terminal.expect_visible("Baseline HEAD")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("CURRENT_FIXTURE")?;
    terminal.send(b" fsource")?;
    terminal.expect_visible("Find files")?;
    terminal.expect_visible("1 match")?;
    terminal.send(b"\x16")?;
    terminal.expect_visible("Current source at open")?;
    terminal.expect_visible("CURRENT_FIXTURE")?;
    terminal.expect_visible("Esc back")?;
    terminal.resize(120, 30)?;
    terminal.expect_visible("Current source at open")?;
    terminal.resize(19, 7)?;
    terminal.expect_visible("Terminal too small")?;
    terminal.resize(45, 16)?;
    terminal.expect_visible("Current source at open")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("CURRENT_FIXTURE")?;
    terminal.expect_visible("NORMAL  Main")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn multiline_directive_keeps_restarts_and_imports_external_editor_text() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state_home = area.path().join("state");
    let editor = area.path().join("editor.sh");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source.md"), "# COMPOSER_SOURCE\n")?;
    fixture_git(&root, &["add", "--all"])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    fs::write(
        &editor,
        "#!/bin/sh\nset -eu\nprintf 'External body\\nSecond line' > \"$2\"\n",
    )?;
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o700))?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state_home)
        .env_remove("VISUAL")
        .env("EDITOR", &editor);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("No changed files")?;
    terminal.send(b":open source.md\r")?;
    terminal.expect_visible("COMPOSER_SOURCE")?;
    terminal.send(b"cSUFFIX\x1b[H")?;
    terminal.send("é\u{301}🙂 ".as_bytes())?;
    terminal.send(b"\x1b[F\x1b\rSecond line")?;
    terminal.expect_visible("Second line")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("Draft kept")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()?;

    let mut restarted = Pty::spawn(&mut command, false)?;
    // The file that was open before returns by itself, sooner or later.
    restarted.expect_workspace_ready("COMPOSER_SOURCE")?;
    restarted.send(b":open source.md\r")?;
    restarted.expect_visible("COMPOSER_SOURCE")?;
    restarted.send(b"c")?;
    restarted.expect_visible("Second line")?;
    restarted.expect_visible("SUFFIX")?;
    fs::write(&editor, "#!/bin/sh\nexit 0\n")?;
    restarted.send(b"\x05")?;
    restarted.expect_visible("External draft unchanged")?;
    restarted.expect_visible("SUFFIX")?;
    fs::write(&editor, "#!/bin/sh\nexit 7\n")?;
    restarted.send(b"\x05")?;
    restarted.expect_visible("editor exited")?;
    restarted.expect_visible("SUFFIX")?;
    fs::write(
        &editor,
        "#!/bin/sh\nset -eu\nprintf 'External body\\nSecond line' > \"$2\"\n",
    )?;
    restarted.send(b"\x05")?;
    restarted.expect_visible("External body")?;
    restarted.expect_visible("Second line")?;
    restarted.send(b"\x13")?;
    restarted.expect_visible("○")?;
    let workspace = GitBackend.discover(&root)?.expect("fixture workspace");
    let store = Store::open_in(&state_home.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let saved = store.session("default").map_err(io::Error::other)?.unwrap();
    assert_eq!(saved.state.directives.len(), 1);
    assert_eq!(
        saved.state.directives[0].directive.instruction,
        "External body\nSecond line"
    );
    restarted.send(b"\x03\x03")?;
    restarted.finish(true)?;
    restarted.restored()
}

#[test]
fn picker_edits_middle_queries_marks_subsets_and_toggles_search_semantics() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("engine.rs"), "PICKER_ENGINE_CONTENT\n[Needle]\n")?;
    fs::write(root.join("first.txt"), "[Needle]\n")?;
    fs::write(root.join("second.txt"), "[Needle]\n")?;
    fixture_git(&root, &["add", "--all"])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", &state);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("No changed files")?;
    terminal.send(b" fengin.rs")?;
    terminal.expect_visible("Search: engin.rs")?;
    terminal.expect_visible("1 match")?;
    terminal.send(b"\x1b[D\x1b[D\x1b[De")?;
    terminal.expect_visible("Search: engine.rs")?;
    terminal.expect_visible("1 match")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Whole files")?;
    terminal.expect_hidden("Find files")?;
    terminal.expect_visible("PICKER_ENGINE_CONTENT")?;
    terminal.send(b" f\x1b[1;3A")?; // Alt-Up recalls the completed query.
    terminal.expect_visible("Search: engine.rs")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("Find files")?;
    terminal.expect_visible("PICKER_ENGINE_CONTENT")?;
    terminal.send(b" /[")?;
    terminal.expect_visible("Alt-r [ ] Regular expression")?;
    terminal.send(b"\x1br")?;
    terminal.expect_visible("Invalid regex")?;
    terminal.send(b"\x1brneedle")?;
    terminal.expect_visible("No matches")?;
    terminal.send(b"\x1bc")?;
    terminal.expect_visible("3 matches")?;
    terminal.expect_visible("Alt-c [ ] Match case")?;
    terminal.expect_visible("Alt-r [ ] Regular expression")?;
    // Space marks in the results. In the field it is a space.
    terminal.send(b"\t j ")?;
    terminal.expect_visible("2 marked")?;
    terminal.expect_visible("[Space Mark]")?;
    terminal.send(b"l")?;
    terminal.expect_visible("Quickfix")?;
    terminal.send(b"]q")?;
    terminal.expect_visible("[Needle]")?;
    terminal.send(b" f.txt")?;
    terminal.expect_visible("2 matches")?;
    terminal.send(b"\ta")?;
    terminal.expect_visible("2 marked")?;
    terminal.send(b"p")?;
    let workspace = GitBackend
        .discover(&root)?
        .expect("picker fixture workspace");
    let store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(session) = store.session("default").map_err(io::Error::other)?
            && session.state.pins.len() == 2
        {
            let paths = session
                .state
                .pins
                .iter()
                .map(|pin| pin.location.path.display())
                .collect::<std::collections::BTreeSet<_>>();
            assert_eq!(
                paths,
                ["first.txt".to_owned(), "second.txt".to_owned()]
                    .into_iter()
                    .collect()
            );
            break;
        }
        assert!(Instant::now() < deadline, "selected files were not pinned");
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.resize(50, 16)?;
    terminal.send(b" fengine.rs")?;
    terminal.expect_visible("engine.rs")?;
    terminal.send(b"\t")?;
    terminal.expect_visible("[o Preview]")?;
    terminal.send(b"o")?;
    terminal.expect_visible("PICKER_ENGINE_CONTENT")?;
    terminal.expect_visible("[o Results]")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("PICKER_ENGINE_CONTENT")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn jump_history_and_named_marks_restore_exact_source_in_independent_views() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("alpha.txt"), "first line\nsource MARK_TARGET\n")?;
    fs::write(root.join("beta.txt"), "SECOND_SOURCE\n")?;
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "sources"])?;
    let open = |name| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
        command
            .current_dir(&root)
            .env("XDG_STATE_HOME", &state)
            .args(["--view", name]);
        Pty::spawn(&mut command, false)
    };
    let mut first = open("first")?;
    first.expect_workspace_ready("No changed files")?;
    first.send(b":open alpha.txt\r")?;
    first.expect_visible("MARK_TARGET")?;
    first.send(b"jw:mark entry\r")?;
    first.expect_visible("Saved mark entry")?;
    first.send(b":open beta.txt\r")?;
    first.expect_visible("SECOND_SOURCE")?;
    first.send(b":jumps\rentry")?;
    first.expect_visible("[entry] alpha.txt:2:8")?;
    first.expect_visible("1 match")?;
    first.send(b"\r")?;
    first.expect_hidden("Recent places and marks")?;
    first.expect_visible("MARK_TARGET")?;
    first.send(b"\x0f")?;
    first.expect_visible("SECOND_SOURCE")?;
    first.send(b"\x03\x03")?;
    first.finish(true)?;

    let mut second = open("second")?;
    second.expect_workspace_ready("No changed files")?;
    second.send(b":jump_mark entry\r")?;
    second.expect_visible("Unknown mark entry")?;
    second.send(b"\x03\x03")?;
    second.finish(true)?;

    let mut first = open("first")?;
    first.expect_workspace_ready("SECOND_SOURCE")?;
    first.send(b":jump_mark entry\r")?;
    first.expect_visible("MARK_TARGET")?;
    first.send(b"\x0f")?;
    first.expect_visible("SECOND_SOURCE")?;
    fs::write(root.join("alpha.txt"), "replacement\n")?;
    first.send(b":jump_mark entry\r")?;
    first.expect_visible("changed")?;
    first.expect_visible("SECOND_SOURCE")?;
    first.send(b"\x03\x03")?;
    first.finish(true)?;
    first.restored()
}

#[test]
fn jump_marks_reopen_the_exact_historical_comparison_and_side() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source.txt"), "OLD_SOURCE\n")?;
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "old"])?;
    let base = fixture_git(&root, &["rev-parse", "HEAD"])?;
    fs::write(root.join("source.txt"), "HISTORICAL_SOURCE\n")?;
    fixture_git(&root, &["commit", "-am", "historical"])?;
    let target = fixture_git(&root, &["rev-parse", "HEAD"])?;
    fs::write(root.join("source.txt"), "LIVE_SOURCE\n")?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", &state);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("LIVE_SOURCE")?;
    terminal.send(format!(":compare_range {base} {target}\r").as_bytes())?;
    terminal.expect_visible("OLD_SOURCE")?;
    terminal.send(b"/OLD_SOURCE\r")?;
    terminal.expect_hidden("Search in view")?;
    terminal.send(b":mark older\r")?;
    terminal.expect_visible("Saved mark older")?;
    terminal.send(b"/HISTORICAL_SOURCE\r")?;
    terminal.expect_hidden("Search in view")?;
    terminal.send(b":mark newer\r")?;
    terminal.expect_visible("Saved mark newer")?;
    terminal.send(b":compare\r")?;
    terminal.expect_visible("LIVE_SOURCE")?;
    terminal.send(b":jump_mark older\r")?;
    terminal.expect_visible("OLD_SOURCE")?;
    terminal.expect_hidden("LIVE_SOURCE")?;
    terminal.send(b"cOLD_MARK_TARGET\r")?;
    terminal.expect_visible("Comment saved, not sent.")?;
    terminal.send(b":jump_mark newer\r")?;
    terminal.send(b"cNEW_MARK_TARGET\r")?;
    terminal.expect_visible("Comment saved, not sent.")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()?;
    let workspace = GitBackend.discover(&root)?.expect("fixture workspace");
    let store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let saved = store.session("default").map_err(io::Error::other)?.unwrap();
    for (instruction, expected, revision, excerpt) in [
        (
            "OLD_MARK_TARGET",
            remeow::packet::Side::Baseline,
            base,
            "OLD_SOURCE\n",
        ),
        (
            "NEW_MARK_TARGET",
            remeow::packet::Side::Revision,
            target,
            "HISTORICAL_SOURCE\n",
        ),
    ] {
        let entry = saved
            .state
            .directives
            .iter()
            .find(|entry| entry.directive.instruction == instruction)
            .unwrap();
        assert_eq!(entry.directive.location.side, expected);
        assert!(
            entry
                .directive
                .location
                .source_generation
                .starts_with(&revision)
        );
        assert_eq!(entry.directive.location.excerpt.as_deref(), Some(excerpt));
    }
    Ok(())
}

#[test]
fn representative_terminal_widths_keep_help_and_source_reachable() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source.txt"), "OLD_SOURCE\n")?;
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    fs::write(root.join("source.txt"), "NEW_SOURCE\n")?;
    let config = area.path().join("ascii.star");
    fs::write(
        &config,
        "settings = config(theme = theme(ascii_glyphs = True))",
    )?;
    for (columns, color, ascii) in [
        (40, None, true),
        (60, None, false),
        (80, Some("truecolor"), false),
        (120, Some("truecolor"), true),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
        command.current_dir(&root).arg("--no-mouse").env(
            "XDG_STATE_HOME",
            area.path().join(format!("state-{columns}")),
        );
        if ascii {
            command.arg("--config").arg(&config);
        }
        if color.is_none() {
            command.env("NO_COLOR", "1");
        }
        let mut terminal = Pty::spawn_with_color(&mut command, false, color)?;
        let dimensions = (columns, 22);
        terminal.resize(dimensions.0, dimensions.1)?;
        terminal.expect_screen_at_size(&["NEW_SOURCE"], true, WORKSPACE_READY_WAIT, dimensions)?;
        terminal.send(b"?")?;
        terminal.expect_screen_at_size(&["Keys", "actions"], true, WAIT, dimensions)?;
        terminal.send(b"\x1b")?;
        terminal.expect_screen_at_size(&["NEW_SOURCE"], true, WAIT, dimensions)?;
        terminal.send(b"\x03\x03")?;
        terminal.finish(true)?;
        terminal.restored()?;
    }
    assert_eq!(fs::read_to_string(root.join("source.txt"))?, "NEW_SOURCE\n");
    Ok(())
}

#[test]
fn user_manual_first_review_walkthrough() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    let source = root.join("total.rs");
    fs::write(
        &source,
        "fn total(values: &[i32]) -> i32 {\n    values.iter().sum()\n}\n",
    )?;
    fs::write(
        root.join("plan.md"),
        "# Task\nPreserve empty-list behavior.\n",
    )?;
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "Initial fixture"])?;
    let packaged = std::env::var_os("REMEOW_MANUAL_BINARY");
    let binary = packaged
        .as_deref()
        .unwrap_or_else(|| std::ffi::OsStr::new(env!("CARGO_BIN_EXE_remeow")));
    let open = || {
        let mut command = Command::new(binary);
        command
            .current_dir(&root)
            .env("XDG_STATE_HOME", &state)
            .env("FIXTURE_FIRST_START", "1")
            .args(["--view", "manual"]);
        Pty::spawn(&mut command, false)
    };
    let mut first = open()?;
    first.expect_visible("How do you want to work?")?;
    first.send(b"v")?;
    first.expect_hidden("How do you want to work?")?;
    first.expect_workspace_ready("No changed files")?;
    first.send(b" ftotal.rs")?;
    first.expect_visible("1 match")?;
    first.send(b"\r")?;
    first.expect_visible("Whole files")?;
    first.expect_visible("values.iter().sum()")?;
    first.send(b"p")?;
    first.expect_visible("Pinned. It goes with")?;
    first.send(b" fplan.md")?;
    first.expect_visible("1 match")?;
    first.send(b"\r")?;
    first.expect_visible("Preserve empty-list behavior.")?;
    first.send(b"jcPreserve the empty-list contract.\r")?;
    first.expect_visible("Comment saved, not sent.")?;
    first.send(b" x")?;
    first.expect_visible("No changed files")?;
    first.send(b"\x03\x03")?;
    first.finish(true)?;
    first.restored()?;

    fs::write(
        &source,
        "fn total(values: &[i32]) -> i32 {\n    values.iter().copied().sum()\n}\n",
    )?;
    let mut second = open()?;
    second.expect_workspace_ready("copied().sum()")?;
    second.send(b"]c:side_by_side\r")?;
    second.expect_visible("Base")?;
    second.send(b":side_by_side\r")?;
    second.expect_visible("copied().sum()")?;
    second.send(b"a")?;
    second.send(b":checkpoint first-round\r")?;
    second.expect_visible("Captured checkpoint")?;
    second.send(b"\x03\x03")?;
    second.finish(true)?;
    second.restored()?;

    fs::write(
        &source,
        "fn total(values: &[i32]) -> i32 {\n    values.iter().copied().sum::<i32>()\n}\n",
    )?;
    fixture_git(&root, &["add", "total.rs"])?;
    fixture_git(&root, &["commit", "-m", "Second iteration"])?;
    assert!(fixture_git(&root, &["status", "--porcelain"])?.is_empty());
    let mut third = open()?;
    third.expect_workspace_ready("No changed files")?;
    third.send(b":compare\r")?;
    third.expect_visible("sum::<i32>()")?;
    third.expect_visible("first-round")?;
    third.send(b"\x03\x03")?;
    third.finish(true)?;
    third.restored()?;
    let workspace = GitBackend.discover(&root)?.expect("fixture workspace");
    let store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let saved = store.session("default").map_err(io::Error::other)?.unwrap();
    assert_eq!(saved.state.pins.len(), 1);
    assert!(
        saved
            .state
            .directives
            .iter()
            .any(|entry| entry.directive.instruction == "Preserve the empty-list contract.")
    );
    Ok(())
}

#[test]
fn semantic_tokens_color_only_current_source_through_shared_daemon() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source.c"), "first();\n")?;
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    fs::write(root.join("source.c"), "other();\n")?;
    let config = area.path().join("lsp.star");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lsp_server.py");
    fs::write(
        &config,
        format!(
            r##"settings = config(theme = theme(color_mode = "always", color_depth = "truecolor", colors = {{"syntax_parameter": "#123456"}}), language_servers = [language_server(id = "semantic", argv = ["python3", {:?}, {:?}, "utf-16"], filetypes = ["c"], workspace_opt_in = [{:?}], initialization_options = {{"testSemantic": True}})])"##,
            fixture.to_str().unwrap(),
            area.path().join("lsp.log").to_str().unwrap(),
            root.to_str().unwrap()
        ),
    )?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", area.path().join("state"))
        .arg("--config")
        .arg(&config);
    let mut terminal = Pty::spawn_with_color(&mut command, false, Some("truecolor"))?;
    terminal.expect_visible("Program    ")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Language server ready")?;
    terminal.send(b":open source.c\r")?;
    terminal.expect_visible("other();")?;
    terminal.expect(b"38;2;18;52;86", 0)?;
    let mut parser = vt100::Parser::new(PTY_ROWS, PTY_COLUMNS, 0);
    parser.process(&terminal.output);
    assert!((0..PTY_ROWS).any(|row| (0..PTY_COLUMNS).any(|column| {
        parser
            .screen()
            .cell(row, column)
            .is_some_and(|cell| cell.fgcolor() == vt100::Color::Rgb(18, 52, 86))
    })));
    terminal.send(b" x")?;
    terminal.expect_visible("first();")?;
    terminal.expect_visible("other();")?;
    let mut parser = vt100::Parser::new(PTY_ROWS, PTY_COLUMNS, 0);
    parser.process(&terminal.output);
    let screen = parser.screen();
    let contents = screen.contents();
    let base_row = contents
        .lines()
        .position(|line| line.contains("first();"))
        .unwrap() as u16;
    let head_row = contents
        .lines()
        .position(|line| line.contains("other();"))
        .unwrap() as u16;
    let has_token = |row| {
        (0..PTY_COLUMNS).any(|column| {
            screen
                .cell(row, column)
                .is_some_and(|cell| cell.fgcolor() == vt100::Color::Rgb(18, 52, 86))
        })
    };
    assert!(!has_token(base_row));
    assert!(has_token(head_row));
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn local_search_is_editable_and_works_in_explore_and_context() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source.rs"), "alpha BETA alpha\nbeta ALPHA\n")?;
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", area.path().join("state"));
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("No changed files")?;
    terminal.send(b":open source.rs\r")?;
    terminal.expect_visible("alpha BETA alpha")?;
    terminal.send(b"/bta\x1b[D\x1b[D")?;
    terminal.send(b"e")?;
    terminal.expect_visible("1 match")?;
    terminal.send(b"\x1bc")?;
    terminal.expect_visible("2 matches")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("1:7")?;
    terminal.send(b":context_file source.rs\r")?;
    terminal.expect_visible("Context")?;
    terminal.send(b"/ALPHA")?;
    terminal.expect_visible("1 match")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("2:6")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn file_picker_reads_live_catalog_and_refreshes_without_reloading_review() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("old.rs"), "old\n")?;
    fs::write(root.join(".gitignore"), "ignored.rs\n")?;
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", area.path().join("state"));
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("No changed files")?;
    fs::write(root.join("new_first.rs"), "FIRST_SOURCE\n")?;
    fs::write(root.join("ignored.rs"), "IGNORED_SOURCE\n")?;
    terminal.send(b" fnew_")?;
    terminal.expect_visible("new_first.rs")?;
    fs::remove_file(root.join("new_first.rs"))?;
    fs::write(root.join("new_second.rs"), "SECOND_SOURCE\n")?;
    terminal.send(b"\x12")?;
    terminal.expect_visible("new_second.rs")?;
    terminal.expect_hidden("new_first.rs")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("SECOND_SOURCE")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn yarn_hierarchy_explores_calls_with_preview_history_and_quickfix() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source.c"), "first();\nsecond();\n")?;
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    let config = area.path().join("lsp.star");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lsp_server.py");
    fs::write(
        &config,
        format!(
            r#"settings = config(language_servers = [language_server(id = "hierarchy", argv = ["python3", {:?}, {:?}, "utf-16"], filetypes = ["c"], workspace_opt_in = [{:?}])])"#,
            fixture.to_str().unwrap(),
            area.path().join("hierarchy.log").to_str().unwrap(),
            root.to_str().unwrap()
        ),
    )?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", area.path().join("state"))
        .arg("--config")
        .arg(&config);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("No changed files")?;
    terminal.send(b":open source.c\r")?;
    terminal.expect_visible("first();")?;
    terminal.expect_visible("Program    ")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Language server ready")?;
    terminal.send(b":hierarchy_callers\r")?;
    terminal.expect_visible("Call hierarchy")?;
    terminal.expect_visible("caller")?;
    terminal.expect_visible("alternative")?;
    terminal.send(b"j")?;
    terminal.expect_visible("site 1/3")?;
    terminal.send(b"o")?;
    terminal.expect_visible("site 2/3")?;
    terminal.send(b"J")?;
    terminal.expect_visible("Callees")?;
    terminal.expect_visible("callee")?;
    terminal.send(b"\x7f")?;
    terminal.expect_visible("Callers")?;
    terminal.expect_visible("site 2/3")?;
    terminal.send(b"/caller\r")?;
    terminal.expect_visible("/caller/")?;
    terminal.send(b" ")?;
    terminal.expect_visible("1 marked")?;
    terminal.send(b"\x11")?;
    terminal.expect_visible("Quickfix")?;
    terminal.send(b":hierarchy_last\r")?;
    terminal.expect_visible("Call hierarchy")?;
    terminal.send(b"q")?;
    terminal.expect_hidden("Call hierarchy")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn a_chosen_scheme_and_mouse_setting_survive_a_restart() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("one.txt"), "one\n")?;
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    let open = |config: &str| {
        let path = area.path().join("choices.star");
        fs::write(&path, format!("settings = config({config})"))?;
        let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
        command
            .current_dir(&root)
            .env("XDG_STATE_HOME", &state)
            .arg("--config")
            .arg(&path);
        Pty::spawn_with_color(&mut command, false, Some("truecolor"))
    };
    // The background of Nord, and the switch that turns mouse reports on.
    let nord = b"48;2;46;52;64";
    let mouse = b"\x1b[?1000h";

    let mut first = open("")?;
    first.expect_workspace_ready("No changed files")?;
    assert!(position(&first.output, nord).is_none());
    assert!(position(&first.output, mouse).is_some());
    first.send(b":theme nord\r")?;
    first.expect_visible("Color scheme nord. Saved for the next start.")?;
    first.expect(nord, 0)?;
    first.send(b":mouse_toggle\r")?;
    first.expect_visible("Mouse off. Saved for the next start.")?;
    first.send(b"\x03\x03")?;
    first.finish(true)?;
    first.restored()?;

    let mut second = open("")?;
    second.expect_workspace_ready("No changed files")?;
    second.expect(nord, 0)?;
    assert!(position(&second.output, mouse).is_none());
    second.send(b":screen_reader\r")?;
    second.expect_visible("Screen reader mode on. Saved for the next start.")?;
    second.send(b"\x03\x03")?;
    second.finish(true)?;
    second.restored()?;

    let mut third = open(r#"theme = theme(scheme = "dracula"), mouse_capture = True"#)?;
    third.expect_workspace_ready("No changed files")?;
    assert!(position(&third.output, nord).is_none());
    assert!(position(&third.output, mouse).is_some());
    third.send(b":theme nord\r")?;
    third.expect_visible("Color scheme nord until you quit.")?;
    third.expect(nord, 0)?;
    // The screen reader mode was saved as well.
    third.send(b":comparison\r")?;
    third.expect_visible("Comparing")?;
    third.expect_hidden("╭")?;
    third.send(b"\x1b")?;
    third.expect_hidden("Comparing")?;
    third.send(b"\x03\x03")?;
    third.finish(true)?;
    third.restored()
}

#[test]
fn a_scheme_pair_asks_the_terminal_once_and_ignores_a_late_answer() -> io::Result<()> {
    let config = r#"theme = theme(dark = "nord", light = "catppuccin-latte")"#;
    let question = b"\x1b]11;?";
    let open = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
        let area = tempfile::tempdir()?;
        let path = area.path().join("pair.star");
        fs::write(&path, format!("settings = config({config})"))?;
        command.arg("--config").arg(&path);
        let mut terminal = Pty::spawn_with_color(&mut command, false, Some("truecolor"))?;
        terminal.expect(question, 0)?;
        Ok::<_, io::Error>((area, terminal))
    };
    let (_light, mut terminal) = open()?;
    terminal.send(b"\x1b]11;rgb:ffff/ffff/ffff\x1b\\\x1b[?62;c")?;
    terminal.expect(b"48;2;239;241;245", 0)?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()?;

    // Without an answer in time the terminal keeps its colors. The answer that
    // comes later must not run commands.
    let (_late, mut terminal) = open()?;
    terminal.expect(b"\x1b[?1000h", 0)?;
    terminal.send(b"\x1b]11;rgb:0000/0000/0000\x1b\\")?;
    terminal.send(b":theme dark\r")?;
    terminal.expect_visible("Color scheme dark until you quit.")?;
    assert_eq!(
        terminal
            .output
            .windows(question.len())
            .filter(|bytes| bytes == question)
            .count(),
        1
    );
    assert!(position(&terminal.output, b"48;2;46;52;64").is_none());
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn language_server_first_open_remembers_both_choices_and_rechecks_profiles() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("one.c"), "one_source();\n")?;
    fs::write(root.join("two.c"), "two_source();\n")?;
    fs::write(root.join("lib.rs"), "fn rust_source() {}\n")?;
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lsp_server.py");
    let config = area.path().join("lsp.star");
    let c_log = area.path().join("c.log");
    let rust_log = area.path().join("rust.log");
    let write_config = |changed: bool| {
        fs::write(
            &config,
            format!(
                r#"settings = config(language_servers = [
                language_server(id = "c-server", argv = ["python3", {:?}, {:?}, "utf-16"], filetypes = ["c"], workspace_opt_in = [{:?}], initialization_options = {{"changed": {}}}),
                language_server(id = "rust-server", argv = ["python3", {:?}, {:?}, "utf-16"], filetypes = ["rust"], workspace_opt_in = [{:?}])
            ])"#,
                fixture.to_str().unwrap(),
                c_log.to_str().unwrap(),
                root.to_str().unwrap(),
                if changed { "True" } else { "False" },
                fixture.to_str().unwrap(),
                rust_log.to_str().unwrap(),
                root.to_str().unwrap()
            ),
        )
    };
    write_config(false)?;
    let open = |view: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
        command
            .current_dir(&root)
            .env("XDG_STATE_HOME", &state)
            .arg("--config")
            .arg(&config)
            .args(["--view", view]);
        Pty::spawn(&mut command, false)
    };

    let mut first = open("first-choices")?;
    first.expect_workspace_ready("No changed files")?;
    first.send(b":open one.c\r")?;
    first.expect_visible("Server     c-server")?;
    assert!(!c_log.exists());
    first.send(b"n")?;
    first.expect_visible("does not start here")?;
    first.send(b":open lib.rs\r")?;
    first.expect_visible("Server     rust-server")?;
    assert!(!rust_log.exists());
    first.send(b"\r")?;
    first.expect_visible("Language server ready")?;
    first.send(b"\x03\x03")?;
    first.finish(true)?;
    first.restored()?;

    let mut second = open("remembered-choices")?;
    second.expect_workspace_ready("No changed files")?;
    second.send(b":open two.c\r")?;
    second.expect_visible("two_source")?;
    for _ in 0..10 {
        second.receive(Duration::from_millis(50))?;
    }
    second.expect_hidden("Start language server")?;
    assert!(!c_log.exists());
    second.send(b":open lib.rs\r")?;
    second.expect_visible("Language server ready")?;
    second.expect_hidden("Start language server")?;
    second.send(b":open two.c\r")?;
    second.expect_visible("two_source")?;
    second.send(b":lsp_start\r")?;
    second.expect_visible("Server     c-server")?;
    second.send(b"\r")?;
    second.expect_visible("Language server ready · c-server")?;
    assert!(c_log.exists());
    second.send(b":lsp_stop\r")?;
    second.expect_visible("Language servers stopped")?;
    second.send(b"\x03\x03")?;
    second.finish(true)?;
    second.restored()?;

    write_config(true)?;
    let mut third = open("changed-profile")?;
    third.expect_workspace_ready("No changed files")?;
    third.send(b":open one.c\r")?;
    third.expect_visible("Server     c-server")?;
    third.send(b"\x1b")?;
    third.expect_visible("Not started.")?;
    // The question comes back when it is asked for, and not by itself.
    third.send(b":open two.c\r")?;
    third.expect_visible("two_source")?;
    third.send(b":open one.c\r")?;
    third.expect_visible("one_source")?;
    third.expect_hidden("Start language server")?;
    third.send(b":lsp_start\r")?;
    third.expect_visible("Server     c-server")?;
    third.send(b"n")?;
    third.expect_visible("does not start here")?;
    third.send(b"\x03\x03")?;
    third.finish(true)?;
    third.restored()
}

#[test]
fn language_servers_run_again_until_they_are_stopped_and_can_be_restarted() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("lib.rs"), "fn rust_source() {}\n")?;
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lsp_server.py");
    let config = area.path().join("lsp.star");
    let log = area.path().join("rust.log");
    fs::write(
        &config,
        format!(
            r#"settings = config(language_servers = [language_server(id = "rust-server", argv = ["python3", {:?}, {:?}, "utf-16"], filetypes = ["rust"], workspace_opt_in = [{:?}], env_allow = ["REMEOW_TEST_TAB"])])"#,
            fixture.to_str().unwrap(),
            log.to_str().unwrap(),
            root.to_str().unwrap(),
        ),
    )?;
    let open = |tab: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
        command
            .current_dir(&root)
            .env("XDG_STATE_HOME", &state)
            .env("REMEOW_TEST_TAB", tab)
            .arg("--config")
            .arg(&config)
            .args(["--view", tab]);
        Pty::spawn(&mut command, false)
    };
    let starts = || {
        fs::read_to_string(&log)
            .unwrap_or_default()
            .matches("\"initialize\"")
            .count()
    };
    let quit = |mut terminal: Pty| {
        terminal.send(b"\x03\x03")?;
        terminal.finish(true)?;
        terminal.restored()
    };

    let mut first = open("one")?;
    first.expect_workspace_ready("No changed files")?;
    first.send(b":open lib.rs\r")?;
    first.expect_visible("Server     rust-server")?;
    first.send(b"\r")?;
    first.expect_visible("Language server ready")?;
    assert_eq!(starts(), 1);
    quit(first)?;

    // Another terminal has other values. No Rust file is open.
    let mut second = open("two")?;
    second.expect_visible("Language server ready · rust-server")?;
    assert_eq!(starts(), 2);
    second.send(b":lsp_restart\r")?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while starts() < 3 && Instant::now() < deadline {
        second.receive(Duration::from_millis(50))?;
    }
    assert_eq!(starts(), 3);
    second.expect_visible("Language server ready · rust-server")?;
    second.send(b":lsp_stop\r")?;
    second.expect_visible("Language servers stopped")?;
    quit(second)?;

    let mut third = open("three")?;
    third.expect_workspace_ready("No changed files")?;
    third.send(b":open lib.rs\r")?;
    third.expect_visible("rust_source")?;
    for _ in 0..10 {
        third.receive(Duration::from_millis(50))?;
    }
    third.expect_hidden("Start language server")?;
    assert_eq!(starts(), 3);
    // The approval holds, so the key starts it without a question.
    third.send(b" L")?;
    third.expect_visible("Language server ready · rust-server")?;
    assert_eq!(starts(), 4);
    quit(third)
}

#[test]
fn semantic_navigation_document_symbols_and_live_occurrences() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source.c"), "first();\nfirst();\n")?;
    fs::write(
        root.join("lib.rs"),
        "mod outer {\n    fn syntax_only() {}\n}\n",
    )?;
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    fs::write(
        root.join("lib.rs"),
        "mod outer {\n    fn historical_only() {}\n}\n",
    )?;
    fixture_git(&root, &["commit", "-am", "historical symbol"])?;
    fs::write(
        root.join("lib.rs"),
        "mod outer {\n    fn syntax_only() {}\n}\n",
    )?;
    fixture_git(&root, &["commit", "-am", "restore live symbol"])?;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lsp_server.py");
    let config = area.path().join("lsp.star");
    let log = area.path().join("navigation.log");
    fs::write(
        &config,
        format!(
            r#"settings = config(language_servers = [language_server(id = "navigation", argv = ["python3", {:?}, {:?}, "utf-16"], filetypes = ["c"], workspace_opt_in = [{:?}], initialization_options = {{"testNavigation": True}})])"#,
            fixture.to_str().unwrap(),
            log.to_str().unwrap(),
            root.to_str().unwrap()
        ),
    )?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", area.path().join("state"))
        .arg("--config")
        .arg(&config);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("No changed files")?;
    terminal.send(b":open source.c\r")?;
    terminal.expect_visible("Program    ")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Language server ready")?;
    terminal.send(b":lsp_declaration\r")?;
    terminal.expect_visible("Main 2:1")?;
    terminal.send(b"[w")?;
    terminal.expect_visible("Main 1:1")?;
    terminal.send(b"]w")?;
    terminal.expect_visible("Main 2:1")?;
    assert!(fs::read_to_string(&log)?.contains("documentHighlight"));
    terminal.send(b":lsp_type_definition\r")?;
    terminal.expect_visible("Quickfix")?;
    terminal.send(b"q:find_document_symbols\r")?;
    terminal.expect_visible("Symbols in this file")?;
    terminal.expect_visible("Outer::inner")?;
    terminal.send(b"inner")?;
    terminal.expect_visible("1 match")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Main 2:1")?;
    terminal.send(b":open lib.rs\r")?;
    terminal.expect_visible("syntax_only")?;
    terminal.send(b":find_document_symbols\r")?;
    terminal.expect_visible("no language server")?;
    terminal.expect_visible("syntax_only")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("no language server")?;
    terminal.send(b" ssyntax_only")?;
    terminal.expect_visible("Definitions · by name")?;
    terminal.expect_visible("1 match")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("Definitions · by name")?;
    terminal.send(b":compare_commit HEAD^\r")?;
    terminal.expect_visible("historical_only")?;
    terminal.send(b":find_document_symbols\r")?;
    terminal.expect_visible("no language server")?;
    terminal.expect_visible("historical_only")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("no language server")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn search_tracked_open_sources_and_configured_todo_markers() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(
        root.join("source.rs"),
        "// needle main\n// REVISIT tracked\n",
    )?;
    fs::write(
        root.join("context.md"),
        "needle context\nTODO ignored-marker\n",
    )?;
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    fs::write(root.join("untracked.txt"), "needle untracked\n")?;
    let config = area.path().join("search.star");
    fs::write(&config, r#"settings = config(todo_markers = ["REVISIT"])"#)?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", area.path().join("state"))
        .arg("--config")
        .arg(&config);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("untracked.txt")?;
    terminal.send(b":search_tracked\rneedle")?;
    terminal.expect_visible("Files in version control")?;
    terminal.expect_visible("2 matches")?;
    terminal.expect_hidden("untracked.txt:")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("Files in version control")?;
    terminal.send(b":open source.rs\r")?;
    terminal.expect_visible("needle main")?;
    terminal.send(b":context_file context.md\r")?;
    terminal.expect_visible("needle context")?;
    terminal.send(b":search_open\rneedle")?;
    terminal.expect_visible("Find text · Open files")?;
    terminal.expect_visible("2 matches")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("Find text · Open files")?;
    terminal.send(b":search_todos\r")?;
    terminal.expect_visible("To-do notes")?;
    terminal.expect_visible("1 match")?;
    terminal.expect_visible("source.rs")?;
    terminal.expect_hidden("context.md:")?;
    terminal.send(b"tracked")?;
    terminal.expect_visible("1 match")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("To-do notes")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn workspace_config_trust_is_asked_once_and_remembered_for_exact_contents() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source.rs"), "fn main() {}\n")?;
    fs::create_dir(root.join(".remeow"))?;
    let config = root.join(".remeow/config.star");
    let declare = |leader: &str| {
        fs::write(
            &config,
            format!(
                "settings = config(keymap = keymap(leader = '{leader}'), command_profiles = [command_profile(id = 'tool', purpose = 'delivery', argv = ['sample-tool'])])\n"
            ),
        )?;
        fixture_git(&root, &["add", "--all"])?;
        fixture_git(&root, &["commit", "-m", "config"])
    };
    let start = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
        command
            .current_dir(&root)
            .env("XDG_STATE_HOME", area.path().join("state"));
        Pty::spawn(&mut command, false)
    };
    let quit = |mut terminal: Pty| {
        terminal.send(b"\x03\x03")?;
        terminal.finish(true)
    };
    let question = b"[y] trust";

    // Skipping leaves the config unused and asks again next time.
    declare(",")?;
    let mut terminal = start()?;
    terminal.expect(b"profile tool: sample-tool", 0)?;
    terminal.expect(question, 0)?;
    assert!(position(&terminal.output, ENTER_SCREEN).is_none());
    terminal.send(b"\r")?;
    terminal.expect_workspace_ready("No changed files")?;
    terminal.expect_visible("[Space f] Find files")?;
    quit(terminal)?;

    let mut terminal = start()?;
    terminal.expect(question, 0)?;
    terminal.send(b"y\r")?;
    terminal.expect_workspace_ready("No changed files")?;
    terminal.expect_visible("[, f] Find files")?;
    quit(terminal)?;

    let mut terminal = start()?;
    terminal.expect_workspace_ready("No changed files")?;
    terminal.expect_visible("[, f] Find files")?;
    assert!(position(&terminal.output, question).is_none());
    // A reload never applies contents that were not reviewed.
    declare(";")?;
    terminal.send(b":reload\r")?;
    terminal.expect_visible("[Space f] Find files")?;
    quit(terminal)?;

    let mut terminal = start()?;
    terminal.expect(b"Changed since you last trusted it", 0)?;
    terminal.expect(question, 0)?;
    terminal.send(b"n\r")?;
    terminal.expect_workspace_ready("No changed files")?;
    terminal.expect_visible("[Space f] Find files")?;
    quit(terminal)?;

    let mut terminal = start()?;
    terminal.expect_workspace_ready("No changed files")?;
    terminal.expect_visible("[Space f] Find files")?;
    assert!(position(&terminal.output, question).is_none());
    quit(terminal)
}

#[test]
fn action_results_stay_readable_beside_a_connected_agent() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("source.rs"), "fn main() {}\n")?;
    fixture_git(&root, &["add", "--all"])?;
    fixture_git(&root, &["commit", "-m", "source"])?;
    fs::write(root.join("source.rs"), "fn main() { run(); }\n")?;
    let instance = "9c1d7a20-52d4-4c0e-8f6e-1a2b3c4d5e6f";
    let target = area.path().join("target.json");
    fs::write(
        &target,
        serde_json::to_vec(&serde_json::json!({
            "version": 1, "adapter": "sample", "provider": "sample", "instance": instance,
            "label": format!("Sample · {instance}"), "workspace": root,
            "target": {"id": "sample", "kind": "sample", "fields": {"session": instance}}
        }))?,
    )?;
    let connected = Command::new(env!("CARGO_BIN_EXE_remeow"))
        .current_dir(&root)
        .env("XDG_STATE_HOME", &state)
        .env("XDG_CONFIG_HOME", area.path().join("config"))
        .args(["agent", "connect"])
        .arg(&target)
        .output()?;
    assert!(connected.status.success(), "{connected:?}");
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", &state);
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("source.rs")?;
    terminal.expect_visible("? Help")?;
    terminal.expect_visible("[Sample]  [Threads]")?;
    terminal.expect_hidden(instance)?;
    terminal.send(b"]cjjc")?;
    terminal.expect_visible("DRAFT")?;
    terminal.send(b"Rename this\x13")?;
    terminal.expect_visible("Comment saved, not sent.")?;
    terminal.send(b" g")?;
    terminal.expect_visible(instance)?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)
}

#[test]
fn a_first_review_needs_no_vim_keys() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("orders.txt"), "first\nsecond\n")?;
    fixture_git(&root, &["add", "orders.txt"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(root.join("orders.txt"), "first\nCLASSIC_SOURCE\n")?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .args(["--keys", "classic"])
        .env("XDG_STATE_HOME", area.path().join("state"));
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("CLASSIC_SOURCE")?;
    terminal.send(b"j")?;
    terminal.expect_visible("j does nothing here")?;
    // The menu, its next change, and the actions for the line below it.
    terminal.send(b" ")?;
    terminal.expect_visible("Next change")?;
    terminal.send(b"j")?;
    terminal.expect_hidden("Next change")?;
    terminal.send(b"\x1b[B\x1b[B\r")?;
    terminal.expect_visible("Accept change")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("Accept change")?;
    // Shift with an arrow selects, and Ctrl-c copies through the terminal.
    let after = terminal.output.len();
    terminal.send(b"\x1b[1;2C\x03")?;
    terminal.expect(b"\x1b]52;", after)?;
    terminal.send(b" ")?;
    terminal.expect_visible("Quit")?;
    terminal.send(b"q")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn the_first_start_asks_for_keys_once_and_captures_the_mouse() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("a.txt"), "KEY_CHOICE\nsecond\n")?;
    fixture_git(&root, &["add", "a.txt"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(root.join("a.txt"), "KEY_CHOICE\nCHANGED\n")?;
    let state = area.path().join("state");
    let start = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
        command
            .current_dir(&root)
            .env("FIXTURE_FIRST_START", "1")
            .env("XDG_STATE_HOME", &state);
        Pty::spawn(&mut command, false)
    };
    let mut terminal = start()?;
    terminal.expect(b"\x1b[?1000h", 0)?;
    terminal.expect_visible("How do you want to work?")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("How do you want to work?")?;
    terminal.expect_visible("KEY_CHOICE")?;
    terminal.send(b" q")?;
    terminal.finish(true)?;

    let mut terminal = start()?;
    terminal.expect_visible("How do you want to work?")?;
    terminal.send(b"v")?;
    terminal.expect_visible("Vim keys. Space shows the menu")?;
    terminal.expect_visible("KEY_CHOICE")?;
    terminal.send(b" q")?;
    terminal.finish(true)?;

    let mut terminal = start()?;
    terminal.expect_workspace_ready("KEY_CHOICE")?;
    terminal.expect_hidden("How do you want to work?")?;
    terminal.send(b"V")?;
    terminal.expect_visible("VISUAL")?;
    terminal.send(b"\x03\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn a_comment_on_a_file_follows_a_rename_and_blocks_only_the_file() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    let source: String = (0..20).map(|line| format!("line {line}\n")).collect();
    fs::write(root.join("before.txt"), &source)?;
    fixture_git(&root, &["add", "before.txt"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(
        root.join("before.txt"),
        source.replace("line 9\n", "FILE_CHANGE\n"),
    )?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", area.path().join("state"));
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("FILE_CHANGE")?;
    terminal.send(b"ggc")?;
    terminal.expect_visible("before.txt, whole file")?;
    terminal.send(b"FILE_COMMENT\r")?;
    terminal.expect_visible("Comment saved, not sent.")?;
    terminal.send(b"A")?;
    terminal.expect_visible("Resolve the open Fix on this file first")?;
    terminal.send(b"]ca")?;
    terminal.expect_visible("Accepted. Your files are not changed.")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;

    // Git comparison follows a rename when the text is the same.
    fs::write(root.join("before.txt"), &source)?;
    fixture_git(&root, &["mv", "before.txt", "after.txt"])?;
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("after.txt")?;
    terminal.send(b":comments\r")?;
    terminal.expect_visible("after.txt, whole file")?;
    terminal.expect_hidden("Code changed")?;
    terminal.send(b"q")?;
    terminal.expect_hidden("[Tab Filter]")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn undo_takes_back_accept_done_a_pin_and_a_discarded_draft() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("a.txt"), "UNDO_BEFORE\n")?;
    fixture_git(&root, &["add", "a.txt"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(root.join("a.txt"), "UNDO_AFTER\n")?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", area.path().join("state"));
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("UNDO_AFTER")?;
    terminal.send(b"A")?;
    terminal.expect_visible("Accepted. Your files are not changed.")?;
    terminal.expect_visible("[! Undo]")?;
    terminal.expect_visible("1 of 1 file")?;
    terminal.send(b"!")?;
    terminal.expect_visible("No longer accepted")?;
    terminal.expect_visible("0 of 1 file")?;

    // A discarded draft comes back with its text.
    terminal.send(b"]ccUNDO_DRAFT\x1b")?;
    terminal.expect_visible("Draft kept for a.txt:1.")?;
    terminal.send(b"c\x15\x1b")?;
    terminal.expect_visible("Draft discarded")?;
    terminal.send(b"u")?;
    terminal.expect_visible("UNDO_DRAFT")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Comment saved, not sent.")?;

    terminal.send(b":comments\r")?;
    terminal.expect_visible("Open   a.txt:1")?;
    terminal.send(b"jd")?;
    terminal.expect_visible("Done   a.txt:1")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("[Tab Filter]")?;
    terminal.expect_visible("Comment done.")?;
    terminal.send(b"u")?;
    terminal.expect_visible("Comment open again.")?;

    terminal.send(b":open a.txt\r")?;
    terminal.expect_visible("Whole files")?;
    terminal.send(b"p")?;
    terminal.expect_visible("Pinned. It goes with")?;
    terminal.send(b" p")?;
    terminal.expect_visible("› a.txt")?;
    terminal.send(b"x")?;
    terminal.expect_visible("Nothing is pinned yet.")?;
    terminal.send(b"u")?;
    terminal.expect_visible("› a.txt")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("Pinned sections")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn a_comment_draft_waits_on_its_line_and_asks_to_revert() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("a.txt"), "one\ntwo\nthree\n")?;
    fixture_git(&root, &["add", "a.txt"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(root.join("a.txt"), "one\nTWO_NEW\nTHREE_NEW\n")?;
    let state = area.path().join("state");
    let start = || -> io::Result<Pty> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
        command.current_dir(&root).env("XDG_STATE_HOME", &state);
        let mut terminal = Pty::spawn(&mut command, false)?;
        terminal.expect_workspace_ready("TWO_NEW")?;
        Ok(terminal)
    };
    let mut terminal = start()?;
    terminal.send(b"]cx")?;
    terminal.expect_visible("Revert this change.")?;
    terminal.expect_visible("Comment · a.txt:1–3")?;
    terminal.expect_visible("[Enter Save] [Tab Type] [Ctrl-j New line] [Esc Keep draft]")?;
    terminal.send(b" FIRST\nSECOND\t\x1b[C")?;
    terminal.expect_visible("(•) Question")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("Draft kept for a.txt:1–3. [! Continue]")?;
    terminal.expect_visible("~TWO_NEW")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;

    // The line moved and the program started again.
    fs::write(root.join("a.txt"), "zero\none\nTWO_NEW\nTHREE_NEW\n")?;
    let mut terminal = start()?;
    terminal.expect_visible("~TWO_NEW")?;
    terminal.send(b"]cjjjjjc")?;
    terminal.expect_visible("Comment · a.txt:2–4")?;
    terminal.expect_visible("Revert this change. FIRST")?;
    terminal.expect_visible("(•) Question")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("Comment saved, not sent.")?;
    terminal.expect_visible("Send 1")?;
    terminal.expect_hidden("~TWO_NEW")?;
    terminal.send(b"c")?;
    terminal.expect_visible("SECOND")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("[Enter Save]")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn threads_list_comments_drafts_and_replies_and_return_to_the_same_row() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("a.txt"), "one\n")?;
    fixture_git(&root, &["add", "a.txt"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(root.join("a.txt"), "LIST_ONE\nLIST_TWO\nLIST_THREE\n")?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", area.path().join("state"));
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("LIST_ONE")?;
    terminal.send(b"]cjjcSAVED_COMMENT\r")?;
    terminal.expect_visible("Comment saved, not sent.")?;
    terminal.send(b"jcKEPT_COMMENT\x1b")?;
    terminal.expect_visible("Draft kept for a.txt:2.")?;

    terminal.send(b" t")?;
    terminal.expect_visible("[All 3] · Needs you 0 · Open 3 · Done 0")?;
    terminal.expect_visible("› Open   Main thread  No messages yet")?;
    terminal.expect_visible("Draft  a.txt:2      KEPT_COMMENT")?;
    terminal.expect_visible("Open   a.txt:1      Not sent: SAVED_COMMENT")?;
    // A comment that was not sent opens for editing, and Escape comes back.
    terminal.send(b"jj\r")?;
    terminal.expect_visible("Comment · a.txt:1")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("› Open   a.txt:1")?;
    terminal.send(b"k\r")?;
    terminal.expect_visible("Comment · a.txt:2")?;
    terminal.send(b" AGAIN\x1b")?;
    terminal.expect_visible("› Draft  a.txt:2      KEPT_COMMENT AGAIN")?;

    // A kept edit of a saved comment is still there after Done and Open again.
    terminal.send(b"j\r")?;
    terminal.expect_visible("Comment · a.txt:1")?;
    terminal.send(b" EDITED\x1b")?;
    terminal.expect_visible("› Open   a.txt:1")?;
    terminal.send(b"d")?;
    terminal.expect_visible("Done 1")?;
    terminal.send(b"u")?;
    terminal.expect_visible("Done 0")?;
    terminal.send(b"\r")?;
    terminal.expect_visible("SAVED_COMMENT EDITED")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("› Open   a.txt:1")?;
    terminal.send(b"k")?;
    terminal.expect_visible("› Draft  a.txt:2")?;

    // Discarding a draft can be undone.
    terminal.send(b"x")?;
    terminal.expect_visible("Draft discarded. u brings it back.")?;
    terminal.expect_visible("[All 2]")?;
    terminal.send(b"u")?;
    terminal.expect_visible("Comment · a.txt:2")?;
    terminal.send(b"\x1b")?;
    // The message is still there from before. A key right after Escape is Alt.
    terminal.expect_hidden("[Enter Save]")?;
    terminal.expect_visible("Draft kept for a.txt:2.")?;

    // A reply waits in its thread.
    terminal.send(b" t\r")?;
    terminal.expect_visible("Threads › Main thread")?;
    terminal.send(b"cUNSENT_REPLY\x1b")?;
    terminal.expect_visible("Draft kept.")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("Your reply is not sent: UNSENT_REPLY")?;
    terminal.send(b"\rc")?;
    terminal.expect_visible("Your draft is back.")?;
    terminal.expect_visible("UNSENT_REPLY")?;
    terminal.send(b"\x15\x1b")?;
    terminal.expect_visible("Draft discarded.")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("No messages yet")?;
    terminal.send(b"u")?;
    terminal.expect_visible("UNSENT_REPLY")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("Draft kept.")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("Threads › Main thread")?;

    terminal.send(b" tjjd\t\t\t")?;
    terminal.expect_visible("[Done 1]")?;
    terminal.expect_visible("Done   a.txt:1")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("[Tab Filter]")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn sending_a_review_shows_what_is_sent_and_asks_again_after_a_change() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    let state = area.path().join("state");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("a.txt"), "one\n")?;
    fixture_git(&root, &["add", "a.txt"])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(root.join("a.txt"), "SEND_ONE\nSEND_TWO\n")?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command.current_dir(&root).env("XDG_STATE_HOME", &state);

    // Without an agent, sending leads to one.
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_workspace_ready("SEND_ONE")?;
    terminal.send(b"]cjjcFIRST_COMMENT\r")?;
    terminal.expect_visible("Comment saved, not sent.")?;
    terminal.send(b"S")?;
    terminal.expect_visible("No agent is connected. Your comment is saved.")?;
    terminal.expect_visible("› Start an agent here…")?;
    terminal.send(b"j")?;
    terminal.expect_visible("› Use a running agent…")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("Use a running agent…")?;
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;

    let workspace = GitBackend.discover(&root)?.expect("send worktree");
    let mut store = Store::open_in(&state.join("remeow"), &workspace, Retention::default())
        .map_err(io::Error::other)?;
    let target = serde_json::json!({"version":1,"adapter":"native","provider":"native","instance":"send-session","label":"SEND_AGENT","workspace":root,"target":{"id":"send-session","kind":"native","fields":{"session":"send-session"}}});
    let observation = remeow::agent::Observation::read(serde_json::to_vec(&target)?.as_slice())
        .map_err(io::Error::other)?;
    let binding = store
        .connect_agent("default", &observation)
        .map_err(io::Error::other)?;

    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("SEND_AGENT")?;
    terminal.send(b"S")?;
    terminal.expect_visible("To        SEND_AGENT in repo")?;
    terminal.expect_visible("[x] 1 comment")?;
    terminal.expect_visible("Fix      a.txt:1  FIRST_COMMENT")?;
    terminal.expect_visible("[Enter Send now]")?;

    // Tab goes to the rows and Space leaves one out.
    terminal.send(b"\t\t")?;
    terminal.expect_visible("› [x] 1 comment")?;
    terminal.send(b" ")?;
    terminal.expect_visible("› [ ] comments, left out")?;
    terminal.send(b" ")?;
    terminal.expect_visible("› [x] 1 comment")?;

    // The exact text is one step away.
    terminal.send(b"\x1bx")?;
    terminal.expect_visible("This is what SEND_AGENT receives")?;
    terminal.expect_visible("Review ID handoff-")?;
    terminal.send(b"\x1b")?;
    terminal.expect_visible("Message (optional):")?;

    // A change from somewhere else is marked, and Enter does not send it yet.
    let mut session = store.session("default").map_err(io::Error::other)?.unwrap();
    session.state.directives[0].directive.instruction = "CHANGED_COMMENT".into();
    store.save_state(&session).map_err(io::Error::other)?;
    terminal.send(b"\r")?;
    terminal.expect_visible("This changed while the form was open. Check it.")?;
    terminal.expect_visible("changed · Fix      a.txt:1  CHANGED_COMMENT")?;
    assert!(
        store
            .queued_handoffs("default")
            .map_err(io::Error::other)?
            .is_empty()
    );
    terminal.send(b"\r")?;
    terminal.expect_hidden("This changed while the form was open. Check it.")?;
    terminal.send(b"\r")?;
    terminal.expect_hidden("Message (optional):")?;
    let deadline = Instant::now() + WAIT;
    while store
        .queued_handoffs("default")
        .map_err(io::Error::other)?
        .len()
        != 1
    {
        assert!(Instant::now() < deadline, "the review was not sent");
        terminal.receive(Duration::from_millis(20))?;
    }
    // The second round: what became of the comment that was sent.
    terminal.send(b" t")?;
    terminal.expect_visible("No change yet: CHANGED_COMMENT")?;
    let thread = store
        .conversations("default")
        .map_err(io::Error::other)?
        .into_iter()
        .find(|entry| entry.thread.directive_id.is_some())
        .expect("the thread of the comment")
        .thread
        .id;
    store
        .post_agent_message(
            "default",
            binding.id,
            &observation,
            thread,
            &remeow::store::MessageDraft {
                body: "AGENT_ANSWER".into(),
                reply_to: None,
                delivery_id: None,
            },
        )
        .map_err(io::Error::other)?;
    terminal.expect_visible("Answered: CHANGED_COMMENT")?;
    terminal.expect_visible("SEND_AGENT: AGENT_ANSWER")?;
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("Answered: CHANGED_COMMENT")?;
    fs::write(root.join("a.txt"), "REWRITTEN\nSEND_TWO\n")?;
    terminal.send(b":refresh\r")?;
    terminal.expect_visible("REWRITTEN")?;
    terminal.send(b" t")?;
    terminal.expect_visible("Code changed, answered: CHANGED_COMMENT")?;
    // The comment is still open, so it goes with the next review as well.
    terminal.send(b"\x1b")?;
    terminal.expect_hidden("Code changed, answered: CHANGED_COMMENT")?;
    terminal.send(b"S")?;
    terminal.expect_visible("[x] 1 comment")?;
    terminal.expect_visible("[Enter Send now]")?;
    terminal.send(b"\r")?;
    terminal.expect_hidden("Message (optional):")?;
    let deadline = Instant::now() + WAIT;
    while store
        .queued_handoffs("default")
        .map_err(io::Error::other)?
        .len()
        != 2
    {
        assert!(Instant::now() < deadline, "the second review was not sent");
        terminal.receive(Duration::from_millis(20))?;
    }
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}

#[test]
fn code_navigation_works_by_name_without_a_language_server() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let root = area.path().canonicalize()?.join("repo");
    fs::create_dir(&root)?;
    fixture_git(&root, &["init", "--initial-branch=main"])?;
    fs::write(root.join("helper.rs"), "// comment\npub fn wanted() {}\n")?;
    fs::write(root.join("main.rs"), "fn main() {}\n")?;
    fixture_git(&root, &["add", "."])?;
    fixture_git(&root, &["commit", "-m", "fixture"])?;
    fs::write(
        root.join("main.rs"),
        "fn main() {}\nfn next() { wanted(); }\n",
    )?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
    command
        .current_dir(&root)
        .env("XDG_STATE_HOME", area.path().join("state"));
    let mut terminal = Pty::spawn(&mut command, false)?;
    terminal.expect_visible("fn next() { wanted(); }")?;
    // Down to the added line and right to the name.
    terminal.send(b"]cG0fwgd")?;
    terminal.expect_visible("pub fn wanted() {}")?;
    terminal.expect_visible("helper.rs")?;
    terminal.send(b"0fwgr")?;
    terminal.expect_visible("Uses · by name, no language server")?;
    terminal.expect_visible("main.rs:2")?;
    terminal.expect_visible("helper.rs:2")?;
    terminal.send(b"\x1b")?;
    thread::sleep(Duration::from_millis(60));
    terminal.send(b"\x03\x03")?;
    terminal.finish(true)?;
    terminal.restored()
}
