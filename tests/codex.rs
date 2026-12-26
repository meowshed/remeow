// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

#[path = "fixtures/rex_native.rs"]
mod rex_native;

use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use serde_json::{Value, json};

struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    primary: PathBuf,
    other: PathBuf,
    config: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let primary = root.join("primary");
        let other = root.join("other");
        fs::create_dir(&primary).unwrap();
        let git = |args: &[&str]| {
            checked(
                Command::new("git")
                    .current_dir(&primary)
                    .env("GIT_CONFIG_NOSYSTEM", "1")
                    .env("GIT_CONFIG_GLOBAL", "/dev/null")
                    .args(["-c", "core.hooksPath=/dev/null"])
                    .args(args)
                    .output()
                    .unwrap(),
            );
        };
        git(&["init", "--initial-branch=main"]);
        fs::write(primary.join("source"), "before\n").unwrap();
        git(&["add", "source"]);
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Fixture",
        ]);
        git(&["worktree", "add", "-b", "other", other.to_str().unwrap()]);
        let config = root.join("config.star");
        let terminal = root.join("terminal");
        fs::write(&terminal, "#!/bin/sh\nexec \"$@\"\n").unwrap();
        fs::set_permissions(&terminal, fs::Permissions::from_mode(0o700)).unwrap();
        fs::create_dir(root.join("codex-home")).unwrap();
        let sample = include_str!("../examples/adapters/codex-config.star");
        let (prefix, rest) = sample.split_once("terminal = [").unwrap();
        let (_, suffix) = rest.split_once("\n]\n").unwrap();
        let config_source = format!(
            "{prefix}terminal = [{:?}]\n{suffix}",
            terminal.to_str().unwrap()
        )
        .replace(
            "\"remeow-codex\"",
            &format!("{:?}", helper().to_str().unwrap()),
        )
        .replace("[\"default\"]", "[\"default\", \"fixture-model\"]");
        fs::write(&config, config_source).unwrap();
        fs::write(
            root.join("codex.star"),
            include_str!("../examples/adapters/codex.star"),
        )
        .unwrap();
        let provider = root.join("codex-fixture");
        fs::write(&provider, include_str!("fixtures/codex.py")).unwrap();
        fs::set_permissions(provider, fs::Permissions::from_mode(0o700)).unwrap();
        Self {
            _temp: temp,
            root,
            primary,
            other,
            config,
        }
    }

    fn command(&self, executable: impl AsRef<Path>, worktree: &Path) -> Command {
        let mut command = Command::new(executable.as_ref());
        command
            .current_dir(worktree)
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("XDG_STATE_HOME", self.root.join("state"))
            .env("REMEOW_CODEX_BINARY", self.root.join("codex-fixture"))
            .env("REMEOW_BINARY", env!("CARGO_BIN_EXE_remeow"))
            .env("CODEX_HOME", self.root.join("codex-home"));
        rex_native::configure(&mut command, &self.root);
        command
    }

    fn cli(&self, worktree: &Path, args: &[&str]) -> Command {
        let mut command = self.command(env!("CARGO_BIN_EXE_remeow"), worktree);
        command.arg("--config").arg(&self.config).args(args);
        command
    }

    fn receiver(&self, worktree: &Path, args: &[&str]) -> Command {
        let mut command = self.command(helper(), worktree);
        command.arg("--workspace").arg(worktree).args(args);
        command
    }

    fn lifecycle(&self, worktree: &Path, args: &[&str]) -> Value {
        let mut full = vec!["adapter"];
        full.extend(args);
        let preview = response(&mut self.cli(worktree, &full));
        full.extend(["--approve", preview["approval"].as_str().unwrap()]);
        response(&mut self.cli(worktree, &full))["observations"].clone()
    }

    fn queue(&self, worktree: &Path, goal: &str) -> String {
        let plan =
            response(&mut self.cli(worktree, &["handoff", "preview", "--goal", goal, "--json"]));
        response(&mut self.cli(
            worktree,
            &[
                "handoff",
                "send",
                "--goal",
                goal,
                "--json",
                "--approve",
                plan["approval"].as_str().unwrap(),
            ],
        ))["receipt"]["packet_id"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

fn helper() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/agents/remeow-codex")
}

fn checked(output: Output) -> Output {
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn response(command: &mut Command) -> Value {
    serde_json::from_slice(&checked(command.output().unwrap()).stdout).unwrap()
}

fn respond_with(command: &mut Command, body: &Value) -> Value {
    serde_json::from_slice(&output_with(command, body).stdout).unwrap()
}

fn output_with(command: &mut Command, body: &Value) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(body.to_string().as_bytes())
        .unwrap();
    checked(child.wait_with_output().unwrap())
}

#[test]
fn codex_opens_and_binds_an_exact_interactive_thread() {
    let fixture = Fixture::new();
    let primary = &fixture.primary;
    let other = &fixture.other;
    let first = fixture.lifecycle(primary, &["launch", "codex", "--model", "fixture-model"]);
    assert_eq!(
        fs::read_to_string(fixture.root.join("model")).unwrap(),
        "fixture-model"
    );
    let id = first[0]["instance"].as_str().unwrap();
    let interactive: Value =
        serde_json::from_slice(&fs::read(fixture.root.join("interactive")).unwrap()).unwrap();
    assert_eq!(
        interactive,
        json!(["resume", "--model", "fixture-model", "--", id])
    );
    assert_eq!(fixture.lifecycle(primary, &["discover", "codex"]), first);

    let second = fixture.lifecycle(other, &["launch", "codex"]);
    let other_id = second[0]["instance"].as_str().unwrap();
    assert_ne!(id, other_id);
    for (worktree, observed) in [(primary, &first[0]), (other, &second[0])] {
        let binding = respond_with(
            &mut fixture.cli(worktree, &["agent", "connect", "-", "--json"]),
            observed,
        );
        assert_eq!(binding["binding"]["observation"], *observed);
    }

    let receive = |args: &[&str]| {
        let mut command = fixture.receiver(primary, &["receive", id]);
        command.args(args);
        command
    };
    let queued_elsewhere = fixture.queue(other, "Keep other worktree isolated");
    for turn in [1, 2] {
        let packet = fixture.queue(primary, &format!("Review round {turn}"));
        let queue = response(&mut receive(&["list"]));
        assert_eq!(queue["queue"][0]["packet_id"], packet);
        assert_eq!(
            response(&mut receive(&["claim", &packet]))["replayed"],
            false
        );
        assert_eq!(
            response(&mut receive(&["claim", &packet]))["replayed"],
            true
        );
        let post = json!({
            "id": format!("fixture-reply-{turn}"),
            "target": {"kind":"general"},
            "delivery_id": packet,
            "body": format!("Checked round {turn}"),
        });
        let receipt = respond_with(&mut receive(&["comments", "post", "--input", "-"]), &post);
        let repeated = respond_with(&mut receive(&["comments", "post", "--input", "-"]), &post);
        assert_eq!(receipt["message_id"], repeated["message_id"]);
        assert_eq!(repeated["replayed"], true);
        let page = response(&mut receive(&["comments", "list"]));
        assert_eq!(page["events"].as_array().unwrap().len(), 1);
        assert_eq!(page["events"][0]["message"]["id"], receipt["message_id"]);
        response(&mut receive(&[
            "comments",
            "checkpoint",
            "--cursor",
            page["next_cursor"].as_str().unwrap(),
        ]));
        assert_eq!(
            response(&mut receive(&["comments", "list"]))["events"],
            json!([])
        );
        response(&mut receive(&["ack", &packet]));
        response(&mut receive(&["ack", &packet]));
        assert_eq!(response(&mut receive(&["list"]))["queue"], json!([]));
        assert!(
            !fixture
                .receiver(other, &["receive", other_id, "claim", &packet])
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    let queue = response(&mut fixture.receiver(other, &["receive", other_id, "list"]));
    assert_eq!(queue["queue"][0]["packet_id"], queued_elsewhere);
    assert!(
        !fixture
            .receiver(primary, &["receive", other_id, "list"])
            .output()
            .unwrap()
            .status
            .success()
    );

    let pending = fixture.queue(primary, "Review waits for the user");
    let hook = |event: &Value| {
        let mut command = fixture.command(helper(), primary);
        command
            .arg("hook")
            .env("REMEOW_CODEX_THREAD", id)
            .env("REMEOW_CODEX_WORKSPACE", primary);
        output_with(&mut command, event)
    };
    let permission =
        json!({"session_id": id, "cwd": primary, "hook_event_name": "PermissionRequest"});
    assert!(hook(&permission).stdout.is_empty());
    assert_eq!(
        response(&mut fixture.cli(primary, &["agent", "status", "--json"]))["activity"],
        "needs_attention"
    );
    assert_eq!(
        response(&mut receive(&["list"]))["queue"][0]["packet_id"],
        pending
    );
    let unchanged = json!({"session_id": other_id, "cwd": other, "hook_event_name": "Stop"});
    assert!(hook(&unchanged).stdout.is_empty());
    assert_eq!(
        response(&mut fixture.cli(primary, &["agent", "status", "--json"]))["activity"],
        "needs_attention"
    );
    let pickup = json!({"session_id": id, "cwd": primary, "hook_event_name": "UserPromptSubmit",
                        "prompt": "remeow review"});
    let hint: Value = serde_json::from_slice(&hook(&pickup).stdout).unwrap();
    assert!(
        hint["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .contains(id)
    );
    for state in ["unavailable", "malformed"] {
        fs::write(fixture.root.join("fault"), state).unwrap();
        assert!(
            !receive(&["list"]).output().unwrap().status.success(),
            "{state}"
        );
    }
}

#[test]
fn codex_focus_rechecks_the_exact_rex_process_after_a_window_move() {
    let fixture = Fixture::new();
    rex_native::install(&fixture.root);
    let observations = fixture.lifecycle(&fixture.primary, &["launch", "codex"]);
    let observed = &observations[0];
    let id = observed["instance"].as_str().unwrap();
    respond_with(
        &mut fixture.cli(&fixture.primary, &["agent", "connect", "-", "--json"]),
        observed,
    );
    let delivery = fixture.queue(&fixture.primary, "Focus fixture");
    checked(
        fixture
            .receiver(&fixture.primary, &["focus", id])
            .output()
            .unwrap(),
    );
    assert_eq!(rex_native::focused(&fixture.root).len(), 1);
    rex_native::update(&fixture.root, |data| {
        data["session"] = json!("session:12345678-1234-4234-8234-123456789abd");
        data["window"] = json!("window:12345678-1234-4234-8234-123456789abd");
    });
    checked(
        fixture
            .receiver(&fixture.primary, &["focus", id])
            .output()
            .unwrap(),
    );
    let focus = rex_native::focused(&fixture.root);
    assert_eq!(focus.len(), 2);
    assert_eq!(focus[1][3], "session:12345678-1234-4234-8234-123456789abd");
    assert_eq!(focus[1][6], rex_native::BLOCK);
    rex_native::update(&fixture.root, |data| {
        data["instance"] = json!("12345678-1234-4234-8234-123456789abe")
    });
    assert!(
        !fixture
            .receiver(&fixture.primary, &["focus", id])
            .output()
            .unwrap()
            .status
            .success()
    );
    rex_native::update(&fixture.root, |data| {
        data["instance"] = json!("12345678-1234-4234-8234-123456789abc");
        data["stale"] = json!(true);
    });
    assert!(
        !fixture
            .receiver(&fixture.primary, &["focus", id])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(rex_native::focused(&fixture.root).len(), 2);
    let queue = response(&mut fixture.receiver(&fixture.primary, &["receive", id, "list"]));
    assert_eq!(queue["queue"][0]["packet_id"], delivery);
    assert_eq!(queue["queue"][0]["acknowledged"], false);
}

#[test]
fn codex_wake_queues_an_exact_pickup_in_the_bound_thread() {
    let fixture = Fixture::new();
    let primary = &fixture.primary;
    let observed = fixture.lifecycle(primary, &["launch", "codex"]);
    let id = observed[0]["instance"].as_str().unwrap();
    respond_with(
        &mut fixture.cli(primary, &["agent", "connect", "-", "--json"]),
        &observed[0],
    );
    let packet = fixture.queue(primary, "Wake the idle agent");
    let log = fixture.root.join("wake-log");
    let wake = |thread: &str, delivery: &str| {
        fixture
            .receiver(primary, &["wake", thread, delivery])
            .output()
            .unwrap()
    };

    assert!(!wake(id, "not-a-delivery").status.success());
    checked(wake(id, "check"));
    assert!(!log.exists());
    let other = fixture.lifecycle(&fixture.other, &["launch", "codex"]);
    assert!(
        !wake(other[0]["instance"].as_str().unwrap(), &packet)
            .status
            .success()
    );
    assert!(!log.exists());

    checked(wake(id, &packet));
    let entry: Value = serde_json::from_str(fs::read_to_string(&log).unwrap().trim()).unwrap();
    assert_eq!(entry["thread"], id);
    let message = entry["message"].as_str().unwrap();
    assert!(message.contains(&packet) && message.contains("claim HANDOFF_ID"));
    let queue = response(&mut fixture.receiver(primary, &["receive", id, "list"]));
    assert_eq!(queue["queue"][0]["packet_id"], packet);
    assert_eq!(queue["queue"][0]["acknowledged"], false);

    fs::write(fixture.root.join("fault"), "queue").unwrap();
    assert!(!wake(id, &packet).status.success());
}
