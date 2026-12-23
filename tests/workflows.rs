// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use serde_json::{Value, json};

struct Workflow {
    area: tempfile::TempDir,
    root: PathBuf,
    target: PathBuf,
}

impl Workflow {
    fn new() -> Self {
        let area = tempfile::tempdir().unwrap();
        let root = area.path().canonicalize().unwrap().join("repo");
        fs::create_dir(&root).unwrap();
        git(&root, &["init", "--initial-branch=main"]);
        fs::write(root.join("design.md"), "# Approved design\n").unwrap();
        git(&root, &["add", "design.md"]);
        git(&root, &["commit", "-m", "baseline"]);
        let target = area.path().join("target.json");
        fs::write(
            &target,
            serde_json::to_vec(&json!({
                "version": 1, "adapter": "fixture", "provider": "tmux",
                "instance": "workflow-fixture", "label": "Interactive fixture", "workspace": root,
                "target": {"id": "pane-fixture", "kind": "pane", "fields": {"pane": "%12"}},
            }))
            .unwrap(),
        )
        .unwrap();
        Self { area, root, target }
    }

    fn call(&self, arguments: &[&str], input: Option<&[u8]>) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
        command
            .current_dir(self.area.path())
            .env("XDG_CONFIG_HOME", self.area.path().join("config"))
            .env("XDG_STATE_HOME", self.area.path().join("state"))
            .arg("--workspace")
            .arg(&self.root)
            .args(arguments)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        if let Some(input) = input {
            child.stdin.take().unwrap().write_all(input).unwrap();
        }
        child.wait_with_output().unwrap()
    }

    fn json(&self, arguments: &[&str], input: Option<&[u8]>) -> Value {
        let output = self.call(arguments, input);
        assert!(
            output.status.success(),
            "{arguments:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["version"], 1, "{arguments:?}");
        result
    }
}

fn git(workspace: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(workspace)
        .args([
            "-c",
            "user.name=Workflow Fixture",
            "-c",
            "user.email=workflow@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn external_workflows_use_the_same_checkpoint_handoff_and_cursor_contract() {
    for case in ["specification", "issue", "ad hoc"] {
        let fixture = Workflow::new();
        let target = fixture.target.to_str().unwrap();
        let session = "workflow";
        let capture = fixture.json(
            &[
                "state",
                "--session",
                session,
                "capture",
                "--name",
                "Approved input",
                "--json",
            ],
            None,
        );
        let id = capture["data"]["snapshot"]["id"].as_i64().unwrap();
        let snapshot = id.to_string();
        let state = fixture.json(&["state", "status", "--session", session, "--json"], None);
        assert_eq!(state["session_id"], session);
        assert_eq!(state["workspace"], capture["workspace"]);
        assert_eq!(state["data"]["snapshots"][0]["id"], id);
        let connect = fixture.json(
            &["agent", "--session", session, "--json", "connect", target],
            None,
        );
        let binding = connect["binding"]["id"].as_i64().unwrap().to_string();

        let reference = match case {
            "specification" => Some(json!({
                "kind": "specification", "id": "SPC-0042", "label": "Approved design",
                "version": "2", "path": [{"encoding": "utf8", "value": "design.md"}],
            })),
            "issue" => Some(json!({
                "kind": "task", "id": "org/project#18", "label": "Repair date calculation",
                "url": "https://example.com/org/project/issues/18",
                "note": "The original error must propagate to the caller.",
            })),
            _ => None,
        };
        let mut count = 0;
        if let Some(reference) = reference {
            let input = serde_json::to_vec(&reference).unwrap();
            let arguments = [
                "state",
                "--session",
                session,
                "references",
                "put",
                "-",
                "--json",
            ];
            let first = fixture.json(&arguments, Some(&input));
            let again = fixture.json(&arguments, Some(&input));
            assert_eq!(first, again);
            assert_eq!(first["data"], json!([reference]));
            count += 1;
        }
        if case == "specification" {
            let check = json!({
                "kind": "check", "id": "check-17", "label": "Approved validation",
                "url": "https://example.com/checks/17",
                "checked_input": {"kind": "checkpoint", "id": id}, "outcome": "passed",
            });
            fixture.json(
                &[
                    "state",
                    "--session",
                    session,
                    "references",
                    "put",
                    "-",
                    "--json",
                ],
                Some(&serde_json::to_vec(&check).unwrap()),
            );
            count += 1;
        }
        let no_checkpoint = fixture.call(
            &["state", "--session", session, "diff", "999", "--json"],
            None,
        );
        assert_eq!(no_checkpoint.status.code(), Some(1));

        fs::write(fixture.root.join("design.md"), "# Agent revision\n").unwrap();
        git(&fixture.root, &["commit", "-am", "revision made by agent"]);
        let delta = fixture.json(
            &["state", "diff", &snapshot, "--session", session, "--json"],
            None,
        );
        assert_eq!(delta["data"]["snapshot_id"], id);
        assert_eq!(delta["data"]["changes"][0]["kind"], "modified");
        assert_eq!(delta["data"]["changes"][0]["path"][0]["value"], "design.md");

        let preview = fixture.json(
            &[
                "handoff",
                "--session",
                session,
                "--json",
                "preview",
                "--task",
                "--goal",
                "Apply the approved intent",
            ],
            None,
        );
        let approval = preview["approval"].as_str().unwrap();
        assert_eq!(
            preview["packet"]["schema_version"],
            if count == 0 { 1 } else { 3 }
        );
        assert_eq!(
            preview["packet"]["content"]["references"]
                .as_array()
                .map_or(0, Vec::len),
            count
        );
        let send = [
            "handoff",
            "--session",
            session,
            "--json",
            "send",
            "--task",
            "--goal",
            "Apply the approved intent",
            "--approve",
            approval,
        ];
        let delivery = fixture.json(&send, None);
        assert_eq!(delivery, fixture.json(&send, None));
        let packet_id = delivery["receipt"]["packet_id"].as_str().unwrap();
        let receive = [
            "handoff",
            "--session",
            session,
            "--json",
            "claim",
            packet_id,
            "--observed",
            target,
            "--binding",
            &binding,
            "--consumer",
            "workflow-fixture",
        ];
        let claim = fixture.json(&receive, None);
        assert_eq!(claim["replayed"], false);
        assert_eq!(fixture.json(&receive, None)["replayed"], true);
        if case == "specification" {
            assert_eq!(
                claim["packet"]["content"]["references"][1]["checked_input"]["id"],
                id
            );
            assert_ne!(claim["receipt"]["snapshot_id"], id);
        }
        fixture.json(
            &[
                "handoff",
                "--session",
                session,
                "--json",
                "ack",
                packet_id,
                "--observed",
                target,
                "--binding",
                &binding,
                "--consumer",
                "workflow-fixture",
            ],
            None,
        );

        let comments = [
            "comments",
            "--session",
            session,
            "--json",
            "--observed",
            target,
            "--binding",
            &binding,
        ];
        let post = [
            comments.as_slice(),
            &[
                "post",
                "--stdin",
                "--thread",
                "1",
                "--id",
                "completion-1",
                "--delivery-id",
                packet_id,
            ],
        ]
        .concat();
        let reply = fixture.json(&post, Some(b"Implementation checked"));
        assert_eq!(
            fixture.json(&post, Some(b"Implementation checked"))["message_id"],
            reply["message_id"]
        );
        let list = [
            comments.as_slice(),
            &["list", "--consumer", "workflow-fixture"],
        ]
        .concat();
        let page = fixture.json(&list, None);
        let checkpoint = [
            comments.as_slice(),
            &[
                "checkpoint",
                "--consumer",
                "workflow-fixture",
                "--cursor",
                page["next_cursor"].as_str().unwrap(),
            ],
        ]
        .concat();
        fixture.json(&checkpoint, None);
        assert!(
            fixture.json(&list, None)["events"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
}

#[test]
fn thread_artifacts_share_message_identity_and_survive_replay() {
    let fixture = Workflow::new();
    let target = fixture.target.to_str().unwrap();
    let connected = fixture.json(&["agent", "--json", "connect", target], None);
    let binding = connected["binding"]["id"].as_i64().unwrap().to_string();
    let capture = fixture.json(&["state", "capture", "--json"], None);
    let preview = fixture.json(
        &[
            "handoff",
            "--json",
            "preview",
            "--goal",
            "Inspect visual results",
        ],
        None,
    );
    let queued = fixture.json(
        &[
            "handoff",
            "--json",
            "send",
            "--goal",
            "Inspect visual results",
            "--approve",
            preview["approval"].as_str().unwrap(),
        ],
        None,
    );
    let snapshot = queued["receipt"]["snapshot_id"].as_i64().unwrap();
    let delivery = queued["receipt"]["packet_id"].as_str().unwrap();
    let png = fixture.root.join("shot.png");
    image::RgbImage::from_pixel(8, 6, image::Rgb([43, 130, 180]))
        .save(&png)
        .unwrap();
    fs::write(fixture.root.join("report.html"), "<h1>Local report</h1>").unwrap();
    let send = [
        "comments",
        "--json",
        "--binding",
        &binding,
        "--observed",
        target,
        "post",
        "--stdin",
        "--thread",
        "1",
        "--id",
        "report-1",
        "--attach",
        "shot.png",
        "--artifact",
        "report.html",
        "--artifact",
        "http://localhost:4210/preview",
        "--delivery-id",
        delivery,
    ];
    let posted = fixture.json(&send, Some(b"Visual and test evidence"));
    assert_eq!(posted["artifacts"].as_array().unwrap().len(), 3);
    assert_eq!(posted["artifacts"][0]["media"], "png");
    assert_eq!(posted["artifacts"][0]["checkpoint"], snapshot);
    assert_eq!(
        posted["artifacts"][0]["iteration"],
        queued["receipt"]["iteration"]
    );
    assert_eq!(posted["artifacts"][0]["workspace"], capture["workspace"]);
    assert_eq!(posted["artifacts"][1]["media"], "report");
    assert_eq!(posted["artifacts"][2]["source"]["kind"], "link");
    assert!(posted["artifacts"][0].get("data").is_none());

    fs::remove_file(png).unwrap();
    let replay = fixture.json(&send, Some(b"Visual and test evidence"));
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["artifacts"], posted["artifacts"]);

    let oversize = fixture.root.join("large.txt");
    fs::File::create(oversize)
        .unwrap()
        .set_len(4 * 1024 * 1024 + 1)
        .unwrap();
    let prefix = [
        "comments",
        "--json",
        "--binding",
        &binding,
        "--observed",
        target,
    ];
    for (flag, source) in [
        ("--attach", "large.txt"),
        ("--attach", "../outside.txt"),
        ("--artifact", "file:///outside.txt"),
    ] {
        let arguments = [
            prefix.as_slice(),
            &[
                "post", "--stdin", "--thread", "1", "--id", "rejected", flag, source,
            ],
        ]
        .concat();
        assert_eq!(
            fixture
                .call(&arguments, Some(b"This message must not be published"))
                .status
                .code(),
            Some(1)
        );
    }
    let show = [prefix.as_slice(), &["show", "--thread", "1"]].concat();
    let page = fixture.json(&show, None);
    let events = page["events"].as_array().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["message"]["id"], posted["message_id"]);
    assert_eq!(events[0]["artifacts"], posted["artifacts"]);
}
