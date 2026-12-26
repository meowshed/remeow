// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use std::{
    fs,
    io::Write,
    os::unix::fs::{PermissionsExt, symlink},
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
        let sample = include_str!("../examples/adapters/opencode-config.star");
        let (prefix, rest) = sample.split_once("terminal = [").unwrap();
        let (_, suffix) = rest.split_once("\n]\n").unwrap();
        fs::write(
            &config,
            format!(
                "{prefix}terminal = [{:?}]\n{suffix}",
                terminal.to_str().unwrap()
            )
            .replace(
                "\"remeow-opencode\"",
                &format!("{:?}", helper().to_str().unwrap()),
            )
            .replace("[\"default\"]", "[\"default\", \"fixture/reviewer#fast\"]"),
        )
        .unwrap();
        fs::write(
            root.join("opencode.star"),
            include_str!("../examples/adapters/opencode.star"),
        )
        .unwrap();
        let provider = root.join("opencode");
        fs::write(&provider, include_str!("fixtures/opencode.py")).unwrap();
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
            .env("REMEOW_OPENCODE_BINARY", self.root.join("opencode"))
            .env("REMEOW_BINARY", env!("CARGO_BIN_EXE_remeow"))
            .env_remove("REMEOW_OPENCODE_PASSWORD_FILE")
            .env("OPENCODE_PASSWORD", "fixture-only");
        command
    }

    fn cli(&self, worktree: &Path, args: &[&str]) -> Command {
        let mut command = self.command(env!("CARGO_BIN_EXE_remeow"), worktree);
        command.arg("--config").arg(&self.config).args(args);
        command
    }

    fn receiver(&self, worktree: &Path, args: &[&str]) -> Command {
        let mut command = self.command(helper(), worktree);
        command
            .args(["--server", "http://127.0.0.1:4096", "--workspace"])
            .arg(worktree)
            .args(args);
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
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/agents/remeow-opencode")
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
    serde_json::from_slice(&checked(child.wait_with_output().unwrap()).stdout).unwrap()
}

#[test]
fn opencode_uses_a_private_credential_reference_for_terminal_launch() {
    let fixture = Fixture::new();
    let password = fixture.root.join("password");
    fs::write(&password, "fixture-only\n").unwrap();
    fs::set_permissions(&password, fs::Permissions::from_mode(0o600)).unwrap();
    let invoke = |path: &Path| {
        let terminal = fixture.root.join("terminal");
        fixture
            .receiver(
                &fixture.primary,
                &["launch", "--", terminal.to_str().unwrap()],
            )
            .env_remove("OPENCODE_PASSWORD")
            .env("REMEOW_OPENCODE_PASSWORD_FILE", path)
            .output()
            .unwrap()
    };
    let output = checked(invoke(&password));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("fixture-only"));
    let open = fixture.root.join("opened-primary");
    assert!(open.is_file());

    fs::set_permissions(&password, fs::Permissions::from_mode(0o644)).unwrap();
    let output = invoke(&password);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("private user-owned file"));

    fs::set_permissions(&password, fs::Permissions::from_mode(0o600)).unwrap();
    let link = fixture.root.join("password-link");
    symlink(&password, &link).unwrap();
    let output = invoke(&link);
    assert!(!output.status.success());
    assert!(!String::from_utf8_lossy(&output.stderr).contains("fixture-only"));

    let preset = include_str!("../examples/adapters/opencode-config.star");
    assert!(preset.contains(r#""--env", "REMEOW_OPENCODE_PASSWORD_FILE""#));
    assert!(!preset.contains(r#""--env", "OPENCODE_PASSWORD""#));
}

#[test]
fn opencode_binds_exact_sessions_and_resumes_a_durable_review() {
    let fixture = Fixture::new();
    let primary = &fixture.primary;
    let other = &fixture.other;
    let first = fixture.lifecycle(
        primary,
        &["launch", "opencode", "--model", "fixture/reviewer#fast"],
    );
    let selected: Value =
        serde_json::from_slice(&fs::read(fixture.root.join("selected")).unwrap()).unwrap();
    assert_eq!(
        selected,
        json!({"providerID":"fixture","id":"reviewer","variant":"fast"})
    );
    let opened: Value =
        serde_json::from_slice(&fs::read(fixture.root.join("opened-primary")).unwrap()).unwrap();
    assert_eq!(
        opened,
        json!([
            "--server",
            "http://127.0.0.1:4096",
            "--session",
            "ses_primary"
        ])
    );
    let failed = fixture
        .receiver(primary, &["launch", "--", "/no-such-terminal"])
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert!(
        String::from_utf8_lossy(&failed.stderr)
            .contains("reopen saved OpenCode session ses_primary")
    );
    assert_eq!(fixture.lifecycle(primary, &["discover", "opencode"]), first);
    let second = fixture.lifecycle(other, &["launch", "opencode"]);
    assert_eq!(second[0]["instance"], "ses_other");
    for (worktree, observed) in [(primary, &first[0]), (other, &second[0])] {
        let result = respond_with(
            &mut fixture.cli(worktree, &["agent", "connect", "-", "--json"]),
            observed,
        );
        assert_eq!(result["binding"]["observation"], *observed);
    }

    let receive = |args: &[&str]| {
        let mut command = fixture.receiver(primary, &["receive", "ses_primary"]);
        command.args(args);
        command
    };
    let other_id = fixture.queue(other, "Keep other worktree isolated");
    for turn in [1, 2] {
        let id = fixture.queue(primary, &format!("Review round {turn}"));
        let queue = response(&mut receive(&["list"]));
        assert_eq!(queue["queue"][0]["packet_id"], id);
        let claim = response(&mut receive(&["claim", &id]));
        assert_eq!(claim["replayed"], false);
        assert_eq!(response(&mut receive(&["claim", &id]))["replayed"], true);
        let post = json!({
            "id": format!("fixture-reply-{turn}"),
            "target": {"kind":"general"},
            "delivery_id": id,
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
        response(&mut receive(&["ack", &id]));
        response(&mut receive(&["ack", &id]));
        assert_eq!(response(&mut receive(&["list"]))["queue"], json!([]));
        let foreign = fixture
            .receiver(other, &["receive", "ses_other", "claim", &id])
            .output()
            .unwrap();
        assert!(!foreign.status.success());
    }
    let queue = response(&mut fixture.receiver(other, &["receive", "ses_other", "list"]));
    assert_eq!(queue["queue"][0]["packet_id"], other_id);
    assert!(
        !fixture
            .receiver(primary, &["receive", "ses_other", "list"])
            .output()
            .unwrap()
            .status
            .success()
    );

    let fault = fixture.root.join("fault");
    for state in ["offline", "server", "unavailable", "malformed"] {
        fs::write(&fault, state).unwrap();
        assert!(
            !receive(&["list"]).output().unwrap().status.success(),
            "{state}"
        );
    }
    for (signal, activity) in [
        ("working", "working"),
        ("permission", "needs_attention"),
        ("idle", "idle"),
    ] {
        fs::write(&fault, signal).unwrap();
        assert_eq!(response(&mut receive(&["activity"]))["activity"], activity);
    }
}

#[test]
fn opencode_wake_retries_readiness_without_repeating_an_uncertain_submission() {
    let fixture = Fixture::new();
    let config = fs::read_to_string(&fixture.config).unwrap();
    fs::write(
        &fixture.config,
        config.replace("notify = False", "notify = True"),
    )
    .unwrap();
    let observe = |root: &Path| fixture.lifecycle(root, &["discover", "opencode"])[0].clone();
    let primary = observe(&fixture.primary);
    let other = observe(&fixture.other);
    let binding = respond_with(
        &mut fixture.cli(&fixture.primary, &["agent", "connect", "-", "--json"]),
        &primary,
    )["binding"]["id"]
        .to_string();
    let delivery = fixture.queue(&fixture.primary, "Retry after the session is idle");
    let wake = |observed: &Value| {
        fixture
            .cli(
                &fixture.primary,
                &[
                    "adapter",
                    "wake",
                    &delivery,
                    "--binding",
                    &binding,
                    "--observed",
                    observed["target"]["fields"]["observation_file"]
                        .as_str()
                        .unwrap(),
                ],
            )
            .output()
            .unwrap()
    };
    let fault = fixture.root.join("fault");
    let calls = fixture.root.join("wake-log");
    assert!(!wake(&other).status.success());
    fs::write(&fault, "working").unwrap();
    assert!(!wake(&primary).status.success());
    let check = || {
        fixture
            .receiver(&fixture.primary, &["wake", "ses_primary", "check"])
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(!check());
    fs::remove_file(&fault).unwrap();
    assert!(check());
    assert!(!calls.exists());

    fs::write(&fault, "uncertain").unwrap();
    assert!(!wake(&primary).status.success());
    fs::remove_file(fault).unwrap();
    let repeated = wake(&primary);
    assert!(!repeated.status.success());
    assert!(String::from_utf8_lossy(&repeated.stderr).contains("notification already attempted"));
    assert_eq!(
        fs::read_to_string(calls).unwrap(),
        format!("ReMeow delivery {delivery}\n")
    );
    let queue =
        response(&mut fixture.receiver(&fixture.primary, &["receive", "ses_primary", "list"]));
    assert_eq!(queue["queue"][0]["packet_id"], delivery);
    assert_eq!(queue["queue"][0]["acknowledged"], false);
}
