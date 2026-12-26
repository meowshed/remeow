// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

#[path = "fixtures/rex_native.rs"]
mod rex_native;

use std::{
    fs,
    io::Write as _,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Stdio},
};

use serde_json::{Value, json};

#[test]
fn agy_receiver_checks_native_root_conversation_and_replays_thread_replies() {
    let area = tempfile::tempdir().unwrap();
    let base = area.path().canonicalize().unwrap();
    let root = base.join("repo");
    let other = base.join("other");
    let home = base.join("home");
    let sessions = home.join(".gemini/antigravity-cli/brain");
    for directory in [&root, &other, &home] {
        fs::create_dir(directory).unwrap();
    }
    let initialize = |directory: &Path| {
        let output = Command::new("git")
            .current_dir(directory)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args(["init", "-q"])
            .output()
            .unwrap();
        assert!(output.status.success());
    };
    initialize(&root);
    initialize(&other);
    let helper = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/agents/remeow-agy");
    let fake = base.join("agy-fixture");
    fs::write(
        &fake,
        r#"#!/usr/bin/env python3
import json, os, subprocess, sys
from pathlib import Path
identity = "01234567-abcd-4567-89ab-0123456789ab"
if sys.argv[1:] == ["--version"]:
    print("1.5.25")
else:
    assert not any(arg in ("--dangerously-skip-permissions", "-p", "--remote-agent") for arg in sys.argv)
    if "--conversation" in sys.argv:
        assert sys.argv[sys.argv.index("--conversation") + 1] == identity
        assert os.environ["REMEOW_AGY_EXPECTED"] == identity
    transcript = Path.home() / ".gemini" / "antigravity-cli" / "brain" / identity / ".system_generated" / "logs" / "transcript_full.jsonl"
    transcript.parent.mkdir(parents=True, exist_ok=True)
    transcript.write_text("{}\n")
    event = {"conversationId":identity,"rootConversationId":identity,"cwd":os.getcwd(),
             "workspacePaths":[os.getcwd()],"hookEventName":"SessionStart","transcriptPath":str(transcript)}
    subprocess.run([os.environ["TEST_AGY_HELPER"], "hook"],input=json.dumps(event),text=True,check=True)
"#,
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    let remeow = env!("CARGO_BIN_EXE_remeow");
    rex_native::install(&base);
    let execute = |directory: &Path, binary: &Path, args: &[&str], input: Option<&str>, success| {
        let mut command = Command::new(binary);
        rex_native::configure(&mut command, &base);
        let mut child = command
            .current_dir(directory)
            .env("XDG_CONFIG_HOME", base.join("config"))
            .env("XDG_STATE_HOME", base.join("state"))
            .env("HOME", &home)
            .env("REMEOW_AGY_BINARY", &fake)
            .env("REMEOW_BINARY", remeow)
            .env("TEST_AGY_HELPER", &helper)
            .env_remove("REMEOW_AGY_WORKSPACE")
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
        if success && !output.stdout.is_empty() {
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
    let observation = &target;
    let id = observation["instance"].as_str().unwrap();
    assert_eq!(observation["provider"], "agy");
    assert_eq!(invoke(&["discover"], None), json!([target]));
    let observed = base.join("target.json");
    fs::write(&observed, serde_json::to_vec(&observation).unwrap()).unwrap();
    cli(&["agent", "--json", "connect", observed.to_str().unwrap()]);
    let transcript = observation["target"]["fields"]["transcript"]
        .as_str()
        .unwrap();
    invoke(&["focus", id, "--transcript", transcript], None);
    assert_eq!(rex_native::focused(&base).len(), 1);
    rex_native::update(&base, |data| data["stale"] = json!(true));
    execute(
        &root,
        &helper,
        &[
            "--workspace",
            workspace,
            "focus",
            id,
            "--transcript",
            transcript,
        ],
        None,
        false,
    );
    assert_eq!(rex_native::focused(&base).len(), 1);
    let draft = cli(&[
        "handoff",
        "--json",
        "preview",
        "--goal",
        "Antigravity review",
    ]);
    let receipt = cli(&[
        "handoff",
        "--json",
        "send",
        "--goal",
        "Antigravity review",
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
    execute(
        &root,
        &helper,
        &[
            "--workspace",
            workspace,
            "receive",
            "10000000-0000-4000-8000-000000000000",
            "claim",
            delivery,
        ],
        None,
        false,
    );
    rex_native::update(&base, |data| {
        data["stale"] = json!(false);
        data["pid"] = Value::Null;
        data["started"] = json!("fixture-restarted-process");
    });
    let resume = invoke(&["open", id], None);
    invoke(&["focus", id, "--transcript", transcript], None);
    assert_eq!(rex_native::focused(&base).len(), 2);
    assert_eq!(invoke(&["observe", id], None), *observation);
    assert!(
        resume["injectSteps"][0]["systemMessage"]["systemMessage"]
            .as_str()
            .unwrap()
            .contains(id)
    );
    let receive = |args: &[&str], input: Option<&str>| {
        let mut full = vec!["receive", id];
        full.extend_from_slice(args);
        invoke(&full, input)
    };
    let stop = |pid: Option<u32>| {
        let mut command = Command::new(&helper);
        rex_native::configure(&mut command, &base);
        command
            .current_dir(&root)
            .env("XDG_STATE_HOME", base.join("state"))
            .env("HOME", &home)
            .env("REMEOW_AGY_WORKSPACE", &root)
            .env_remove("REMEOW_AGY_PID")
            .arg("hook")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if let Some(pid) = pid {
            command.env("REMEOW_AGY_PID", pid.to_string());
        }
        let mut child = command.spawn().unwrap();
        let event = json!({"conversationId": id, "rootConversationId": id, "cwd": root,
                           "workspacePaths": [root], "hookEventName": "Stop",
                           "transcriptPath": transcript});
        child
            .stdin
            .take()
            .unwrap()
            .write_all(event.to_string().as_bytes())
            .unwrap();
        serde_json::from_slice::<Value>(&child.wait_with_output().unwrap().stdout).unwrap()
    };
    assert_eq!(stop(Some(std::process::id())), json!({}));
    // The check needs nobody to take a signal, because it leaves none.
    execute(
        &root,
        &helper,
        &["--workspace", workspace, "wake", id, "check"],
        None,
        true,
    );
    // An unattended wake is reported as such, and the next Stop hook still picks it up.
    execute(
        &root,
        &helper,
        &["--workspace", workspace, "wake", id, delivery],
        None,
        false,
    );
    let resumed = stop(None);
    assert_eq!(resumed["decision"], "continue");
    assert!(resumed["reason"].as_str().unwrap().contains(delivery));
    assert_eq!(stop(None), json!({}));
    receive(&["claim", delivery], None);
    let message = json!({"id":"agy-fixture-reply","target":{"kind":"general"},"body":"Verified","delivery_id":delivery}).to_string();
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
    fs::remove_file(
        sessions
            .join(id)
            .join(".system_generated/logs/transcript_full.jsonl"),
    )
    .unwrap();
    execute(
        &root,
        &helper,
        &["--workspace", workspace, "observe", id],
        None,
        false,
    );
}
