// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use std::{
    fs,
    io::Write as _,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Stdio},
};

use serde_json::{Value, json};

#[test]
fn copilot_receiver_verifies_saved_workspace_and_replays_the_same_thread_reply() {
    let area = tempfile::tempdir().unwrap();
    let base = area.path().canonicalize().unwrap();
    let root = base.join("repo");
    let other = base.join("other");
    let copilot_home = base.join("copilot");
    let sessions = copilot_home.join("session-state");
    for directory in [&root, &other, &copilot_home, &sessions] {
        fs::create_dir(directory).unwrap();
    }
    let initialize = |directory: &Path| {
        let output = Command::new("git")
            .current_dir(directory)
            .args(["init", "-q"])
            .output()
            .unwrap();
        assert!(output.status.success());
    };
    initialize(&root);
    initialize(&other);
    let helper = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/agents/remeow-copilot");
    let fake = base.join("copilot-fixture");
    fs::write(
        &fake,
        r#"#!/usr/bin/env python3
import os, sys
from pathlib import Path
if sys.argv[1:] == ["--no-auto-update", "--version"]:
    print("GitHub Copilot CLI 1.0.129.")
else:
    assert not any(arg.startswith("--allow") or arg in ("--yolo","--autopilot") for arg in sys.argv)
    assert "--plugin-dir" in sys.argv
    session = sys.argv[sys.argv.index("--session-id") + 1]
    folder = Path(os.environ["COPILOT_HOME"]) / "session-state" / session
    folder.mkdir(exist_ok=True)
    (folder / "workspace.yaml").write_text(f"id: {session}\ncwd: {os.getcwd()}\n")
"#,
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    let remeow = env!("CARGO_BIN_EXE_remeow");
    let current = std::cell::RefCell::new(String::new());
    let execute = |directory: &Path, binary: &Path, args: &[&str], input: Option<&str>, success| {
        let mut child = Command::new(binary)
            .current_dir(directory)
            .env("XDG_CONFIG_HOME", base.join("config"))
            .env("XDG_STATE_HOME", base.join("state"))
            .env("COPILOT_HOME", &copilot_home)
            .env("REMEOW_COPILOT_BINARY", &fake)
            .env("REMEOW_BINARY", remeow)
            .env("REMEOW_COPILOT_SESSION", current.borrow().as_str())
            .args(args)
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
                .write_all(input.as_bytes())
                .unwrap();
        }
        let output = child.wait_with_output().unwrap();
        assert_eq!(
            output.status.success(),
            success,
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        if success {
            serde_json::from_slice::<Value>(&output.stdout).unwrap()
        } else {
            Value::Null
        }
    };
    let cli = |args: &[&str]| execute(&root, Path::new(remeow), args, None, true);
    let workspace = root.to_str().unwrap();
    let invoke = |args: &[&str], input: Option<&str>| {
        let mut full = vec!["--workspace", workspace];
        full.extend_from_slice(args);
        execute(&root, &helper, &full, input, true)
    };
    let target = invoke(
        &["launch", "--model", "default", "--", "/usr/bin/env"],
        None,
    );
    let id = target["instance"].as_str().unwrap();
    assert_eq!(target["provider"], "copilot");
    assert_eq!(invoke(&["discover"], None), json!([target]));
    let observed = base.join("target.json");
    fs::write(&observed, serde_json::to_vec(&target).unwrap()).unwrap();
    cli(&["agent", "--json", "connect", observed.to_str().unwrap()]);
    let draft = cli(&["handoff", "--json", "preview", "--goal", "Copilot review"]);
    let receipt = cli(&[
        "handoff",
        "--json",
        "send",
        "--goal",
        "Copilot review",
        "--approve",
        draft["approval"].as_str().unwrap(),
    ]);
    let delivery = receipt["receipt"]["packet_id"].as_str().unwrap();
    execute(
        &other,
        &helper,
        &["--workspace", other.to_str().unwrap(), "observe", id],
        None,
        false,
    );
    fs::rename(
        sessions.join(id),
        sessions.join("01234567-abcd-4567-89ab-0123456789ab"),
    )
    .unwrap();
    let renamed = sessions.join("01234567-abcd-4567-89ab-0123456789ab");
    current.replace("01234567-abcd-4567-89ab-0123456789ab".into());
    execute(
        &root,
        &helper,
        &["--workspace", workspace, "receive", "claim", delivery],
        None,
        false,
    );
    fs::rename(&renamed, sessions.join(id)).unwrap();
    current.replace(id.into());
    let receive = |args: &[&str], input: Option<&str>| {
        let mut full = vec!["receive"];
        full.extend_from_slice(args);
        invoke(&full, input)
    };
    receive(&["claim", delivery], None);
    let message = json!({"id":"copilot-fixture-reply","target":{"kind":"general"},"body":"Verified","delivery_id":delivery}).to_string();
    let posted = receive(&["comments", "post", "--input", "-"], Some(&message));
    let replayed = receive(&["comments", "post", "--input", "-"], Some(&message));
    assert_eq!(posted["message_id"], replayed["message_id"]);
    assert_eq!(replayed["replayed"], true);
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
    receive(&["ack", delivery], None);
    fs::remove_file(sessions.join(id).join("workspace.yaml")).unwrap();
    execute(
        &root,
        &helper,
        &["--workspace", workspace, "observe", id],
        None,
        false,
    );
}
