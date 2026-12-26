// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

#[path = "fixtures/rex_native.rs"]
mod rex_native;

use serde_json::{Value, json};
use std::{
    fs,
    io::Write as _,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    other: PathBuf,
    home: PathBuf,
    config: PathBuf,
    helper: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("repo");
        let other = base.join("other");
        let home = base.join("claude-home");
        for path in [&root, &other, &home] {
            fs::create_dir(path).unwrap();
        }
        for path in [&root, &other] {
            assert!(
                Command::new("git")
                    .current_dir(path)
                    .env("GIT_CONFIG_NOSYSTEM", "1")
                    .env("GIT_CONFIG_GLOBAL", "/dev/null")
                    .args(["init", "-q"])
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let fake = base.join("claude-fixture");
        fs::write(&fake, include_str!("fixtures/claude.py")).unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
        let helper = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/agents/remeow-claude");
        let config = base.join("config.star");
        let source = include_str!("../examples/adapters/claude-config.star");
        let (prefix, rest) = source.split_once("terminal = [").unwrap();
        let (_, suffix) = rest.split_once("\n]\n").unwrap();
        fs::write(
            &config,
            format!("{prefix}terminal = [\"/usr/bin/env\"]\n{suffix}").replace(
                "\"remeow-claude\"",
                &format!("{:?}", helper.to_str().unwrap()),
            ),
        )
        .unwrap();
        fs::write(
            base.join("claude.star"),
            include_str!("../examples/adapters/claude.star"),
        )
        .unwrap();
        rex_native::install(&base);
        Self {
            _temp: temp,
            root,
            other,
            home,
            config,
            helper,
        }
    }

    fn command(&self, binary: &Path, workspace: &Path, args: &[&str]) -> Command {
        let base = self.root.parent().unwrap();
        let mut command = Command::new(binary);
        command
            .current_dir(workspace)
            .env("CLAUDE_CONFIG_DIR", &self.home)
            .env("XDG_CONFIG_HOME", base.join("config"))
            .env("XDG_STATE_HOME", base.join("state"))
            .env("REMEOW_CLAUDE_BINARY", base.join("claude-fixture"))
            .env("REMEOW_BINARY", env!("CARGO_BIN_EXE_remeow"))
            .env_remove("REX_BLOCK")
            .env_remove("REMEOW_CLAUDE_WORKSPACE")
            .env_remove("REMEOW_CLAUDE_SESSION")
            .args(args);
        rex_native::configure(&mut command, base);
        command
    }

    fn run(command: &mut Command, input: Option<&Value>, success: bool) -> Value {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(input) = input {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input.to_string().as_bytes())
                .unwrap();
        }
        let output = child.wait_with_output().unwrap();
        assert_eq!(
            output.status.success(),
            success,
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        if success && !output.stdout.is_empty() {
            serde_json::from_slice(&output.stdout).unwrap()
        } else {
            Value::Null
        }
    }

    fn cli(&self, args: &[&str], input: Option<&Value>) -> Value {
        let mut command = self.command(Path::new(env!("CARGO_BIN_EXE_remeow")), &self.root, &[]);
        command.arg("--config").arg(&self.config).args(args);
        Self::run(&mut command, input, true)
    }

    fn native(
        &self,
        workspace: &Path,
        args: &[&str],
        input: Option<&Value>,
        success: bool,
    ) -> Value {
        let mut command = self.command(&self.helper, workspace, &[]);
        command.arg("--workspace").arg(workspace).args(args);
        Self::run(&mut command, input, success)
    }

    fn lifecycle(&self, args: &[&str]) -> Value {
        let preview = self.cli(args, None);
        let mut approved = args.to_vec();
        approved.extend(["--approve", preview["approval"].as_str().unwrap()]);
        self.cli(&approved, None)["observations"].clone()
    }
}

#[test]
fn claude_discovers_native_interactive_sessions_launches_and_round_trips_feedback() {
    let fixture = Fixture::new();
    let existing = "12345678-1234-4234-8234-123456789abc";
    let foreign = "12345678-1234-4234-8234-123456789abd";
    let background = "12345678-1234-4234-8234-123456789abe";
    fs::write(
        fixture.home.join("fixture-active.json"),
        json!([
            {"kind":"interactive","cwd":fixture.root,"sessionId":existing},
            {"kind":"interactive","cwd":fixture.other,"sessionId":foreign},
            {"kind":"background","cwd":fixture.root,"sessionId":background}
        ])
        .to_string(),
    )
    .unwrap();
    let found = fixture.lifecycle(&["adapter", "discover", "claude"]);
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["instance"], existing);
    fixture.native(&fixture.root, &["observe", foreign], None, false);
    let launched = fixture.lifecycle(&["adapter", "launch", "claude", "--model", "sonnet"]);
    let target = &launched[0];
    let id = target["instance"].as_str().unwrap();
    assert_ne!(id, existing);
    assert_eq!(
        fs::read_to_string(fixture.home.join("model")).unwrap(),
        "sonnet"
    );
    fixture.native(&fixture.root, &["focus", id], None, true);
    assert_eq!(rex_native::focused(fixture.root.parent().unwrap()).len(), 1);
    let binding = fixture.cli(&["agent", "connect", "-", "--json"], Some(target));
    assert_eq!(binding["binding"]["observation"], *target);
    let plan = fixture.cli(
        &["handoff", "preview", "--json", "--goal", "Claude fixture"],
        None,
    );
    let sent = fixture.cli(
        &[
            "handoff",
            "send",
            "--json",
            "--goal",
            "Claude fixture",
            "--approve",
            plan["approval"].as_str().unwrap(),
        ],
        None,
    );
    let packet = sent["receipt"]["packet_id"].as_str().unwrap();
    let transcript = fixture
        .home
        .join("projects/workspace")
        .join(format!("{id}.jsonl"));
    let hook = |name: &str, session: &str, workspace: &Path| {
        let mut command = fixture.command(&fixture.helper, workspace, &["hook"]);
        command
            .env("REMEOW_CLAUDE_SESSION", id)
            .env("REMEOW_CLAUDE_WORKSPACE", &fixture.root);
        Fixture::run(
            &mut command,
            Some(
                &json!({"session_id":session,"cwd":workspace,"transcript_path":transcript,"hook_event_name":name}),
            ),
            true,
        )
    };
    assert!(hook("UserPromptSubmit", foreign, &fixture.root).is_null());
    assert!(hook("UserPromptSubmit", id, &fixture.other).is_null());
    let hint = hook("UserPromptSubmit", id, &fixture.root);
    assert!(
        hint["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .contains(id)
    );
    assert!(hook("PermissionRequest", id, &fixture.root).is_null());
    assert_eq!(
        fixture.cli(&["agent", "status", "--json"], None)["activity"],
        "needs_attention"
    );
    let receive = |args: &[&str], input: Option<&Value>| {
        let mut full = vec!["receive", id];
        full.extend_from_slice(args);
        fixture.native(&fixture.root, &full, input, true)
    };
    let pending = receive(&["list"], None);
    assert_eq!(pending["queue"][0]["packet_id"], packet);
    assert_eq!(pending["queue"][0]["acknowledged"], false);
    receive(&["claim", packet], None);
    let reply = json!({"id":"claude-fixture-reply","target":{"kind":"general"},"body":"Verified","delivery_id":packet});
    let first = receive(&["comments", "post", "--input", "-"], Some(&reply));
    let repeated = receive(&["comments", "post", "--input", "-"], Some(&reply));
    assert_eq!(first["message_id"], repeated["message_id"]);
    assert_eq!(repeated["replayed"], true);
    let page = receive(&["comments", "list"], None);
    receive(
        &[
            "comments",
            "checkpoint",
            "--cursor",
            page["next_cursor"].as_str().unwrap(),
        ],
        None,
    );
    assert_eq!(receive(&["comments", "list"], None)["events"], json!([]));
    receive(&["ack", packet], None);
    rex_native::update(fixture.root.parent().unwrap(), |data| {
        data["pid"] = Value::Null;
        data["started"] = json!("fixture-restarted-process");
    });
    fixture.native(&fixture.root, &["open", id, "--model", "haiku"], None, true);
    fixture.native(&fixture.root, &["focus", id], None, true);
    assert_eq!(rex_native::focused(fixture.root.parent().unwrap()).len(), 2);
    assert_eq!(
        fs::read_to_string(fixture.home.join("model")).unwrap(),
        "haiku"
    );
    fs::remove_file(transcript).unwrap();
    fixture.native(&fixture.root, &["observe", id], None, false);
}

#[test]
fn claude_background_hook_wakes_the_exact_live_session() {
    let fixture = Fixture::new();
    let target = fixture.lifecycle(&["adapter", "launch", "claude"])[0].clone();
    let id = target["instance"].as_str().unwrap();
    fixture.cli(&["agent", "connect", "-", "--json"], Some(&target));
    let draft = fixture.cli(
        &["handoff", "preview", "--goal", "Wake Claude", "--json"],
        None,
    );
    let receipt = fixture.cli(
        &[
            "handoff",
            "send",
            "--goal",
            "Wake Claude",
            "--json",
            "--approve",
            draft["approval"].as_str().unwrap(),
        ],
        None,
    );
    let delivery = receipt["receipt"]["packet_id"].as_str().unwrap();
    // Without a live process there is nobody to notify.
    fixture.native(&fixture.root, &["wake", id, delivery], None, false);
    let check = || {
        fixture
            .command(&fixture.helper, &fixture.root, &["wake", id, "check"])
            .output()
            .unwrap()
    };
    let absent = check();
    let reason = String::from_utf8_lossy(&absent.stderr).into_owned();
    assert!(!absent.status.success());
    assert!(
        reason.contains("Close it and run: remeow-claude --workspace"),
        "{reason}"
    );
    assert!(reason.contains(&format!("open {id}")), "{reason}");

    let transcript = fixture
        .home
        .join("projects/workspace")
        .join(format!("{id}.jsonl"));
    let event = |session: &str, name: &str| {
        json!({"session_id": session, "cwd": fixture.root, "transcript_path": transcript,
               "hook_event_name": name})
    };
    let waiter = |session: &str| {
        let mut child = fixture
            .command(&fixture.helper, &fixture.root, &["wait"])
            .env("REMEOW_CLAUDE_SESSION", id)
            .env("REMEOW_CLAUDE_WORKSPACE", &fixture.root)
            .env("REMEOW_CLAUDE_PID", std::process::id().to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(event(session, "Stop").to_string().as_bytes())
            .unwrap();
        child
    };
    let foreign = waiter("10000000-0000-4000-8000-000000000000")
        .wait_with_output()
        .unwrap();
    assert_eq!(foreign.status.code(), Some(0));

    for _ in 0..2 {
        let waiting = waiter(id);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !fixture
            .command(&fixture.helper, &fixture.root, &["wake", id, delivery])
            .output()
            .unwrap()
            .status
            .success()
        {
            assert!(std::time::Instant::now() < deadline, "waiter did not start");
        }
        assert!(check().status.success());
        let woken = waiting.wait_with_output().unwrap();
        assert_eq!(woken.status.code(), Some(2));
        let message = String::from_utf8(woken.stderr).unwrap();
        assert!(message.contains(delivery) && message.contains(&format!("receive {id}")));
    }
}
