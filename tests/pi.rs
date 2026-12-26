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
fn pi_receiver_verifies_native_session_and_replays_the_same_thread_reply() {
    let area = tempfile::tempdir().unwrap();
    let base = area.path().canonicalize().unwrap();
    let root = base.join("repo");
    let other = base.join("other");
    let agent = base.join("agent");
    let sessions = base.join("sessions");
    for directory in [&root, &other, &agent, &sessions] {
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
    let helper = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/agents/remeow-pi");
    let fake = base.join("pi-fixture");
    fs::write(&fake, r#"#!/usr/bin/env python3
import json, os, subprocess, sys
from pathlib import Path
if sys.argv[1:] == ["--version"]:
    print("1.8.0")
else:
    def selected(flag): return sys.argv[sys.argv.index(flag) + 1]
    session = selected("--session-id")
    file = Path(selected("--session-dir")) / (session + ".jsonl")
    file.write_text(json.dumps({"type":"session","version":3,"id":session,"cwd":os.getcwd()}) + "\n")
    subprocess.run([os.environ["REMEOW_PI_HELPER"], "--workspace", os.getcwd(),
                    "--agent-dir", selected("--agent-dir"), "--session-dir", selected("--session-dir"),
                    "register", session, str(file), "Fixture"], check=True)
"#).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    let remeow = env!("CARGO_BIN_EXE_remeow");
    let execute = |directory: &Path, binary: &Path, args: &[&str], input: Option<&str>, success| {
        let mut child = Command::new(binary)
            .current_dir(directory)
            .env("XDG_CONFIG_HOME", base.join("config"))
            .env("XDG_STATE_HOME", base.join("state"))
            .env("PI_CODING_AGENT_DIR", &agent)
            .env("PI_CODING_AGENT_SESSION_DIR", &sessions)
            .env("REMEOW_PI_BINARY", &fake)
            .env("REMEOW_BINARY", remeow)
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
    assert_eq!(target["provider"], "pi");
    assert_eq!(invoke(&["discover"], None), json!([target]));
    let observed = base.join("target.json");
    fs::write(&observed, serde_json::to_vec(&target).unwrap()).unwrap();
    cli(&["agent", "--json", "connect", observed.to_str().unwrap()]);
    let draft = cli(&["handoff", "--json", "preview", "--goal", "Pi review"]);
    let receipt = cli(&[
        "handoff",
        "--json",
        "send",
        "--goal",
        "Pi review",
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
    let receive = |args: &[&str], input: Option<&str>| {
        let mut full = vec!["receive", id];
        full.extend_from_slice(args);
        invoke(&full, input)
    };
    let wake = ["--workspace", workspace, "wake", id, delivery];
    let check = ["--workspace", workspace, "wake", id, "check"];
    execute(&root, &helper, &wake, None, false);
    execute(&root, &helper, &check, None, false);
    let pid = std::process::id().to_string();
    let spool = invoke(&["listen", id, &pid], None)["spool"]
        .as_str()
        .unwrap()
        .to_owned();
    let succeeds = |args: [&str; 5]| {
        Command::new(&helper)
            .current_dir(&root)
            .env("XDG_STATE_HOME", base.join("state"))
            .env("PI_CODING_AGENT_DIR", &agent)
            .env("PI_CODING_AGENT_SESSION_DIR", &sessions)
            .env("REMEOW_BINARY", remeow)
            .args(args)
            .status()
            .unwrap()
            .success()
    };
    assert!(succeeds(check));
    assert_eq!(fs::read_dir(&spool).unwrap().count(), 1);
    assert!(succeeds(wake));
    assert!(Path::new(&spool).join(delivery).is_file());
    receive(&["claim", delivery], None);
    let message = json!({"id":"pi-fixture-reply","target":{"kind":"general"},"body":"Verified","delivery_id":delivery}).to_string();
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
    fs::remove_file(sessions.join(format!("{id}.jsonl"))).unwrap();
    execute(
        &root,
        &helper,
        &["--workspace", workspace, "observe", id],
        None,
        false,
    );
}
