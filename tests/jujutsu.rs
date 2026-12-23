// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use remeow::vcs::{
    BackendChoice, Capabilities, ChangeKind, VcsBackend, WorkspaceLocation,
    discover_workspace_with, jujutsu::JujutsuBackend,
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

struct Fixture {
    area: tempfile::TempDir,
    root: PathBuf,
}

impl Fixture {
    fn new(colocated: bool) -> Option<Self> {
        if !Command::new("jj")
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success())
        {
            eprintln!("Jujutsu compatibility fixture requires jj on PATH");
            return None;
        }
        let area = tempfile::tempdir().unwrap();
        let root = area.path().canonicalize().unwrap().join("repo");
        fs::create_dir(&root).unwrap();
        let fixture = Self { area, root };
        fixture.jj(
            false,
            &[
                "git",
                "init",
                if colocated {
                    "--colocate"
                } else {
                    "--no-colocate"
                },
            ],
        );
        Some(fixture)
    }

    fn jj(&self, read_only: bool, args: &[&str]) -> String {
        let mut command = Command::new("jj");
        command.current_dir(&self.root).args([
            "--no-pager",
            "--color=never",
            "--config=user.name=Fixture",
            "--config=user.email=fixture@example.com",
        ]);
        if read_only {
            command.args(["--ignore-working-copy", "--at-operation=@"]);
        }
        run(command.args(args).output().unwrap())
    }

    fn operation(&self) -> String {
        self.jj(true, &["op", "log", "-n", "1", "--no-graph", "-T", "id"])
    }

    fn refs(&self) -> String {
        let store = self.jj(true, &["git", "root"]);
        run(Command::new("git")
            .current_dir(&self.root)
            .arg(format!("--git-dir={}", store.trim()))
            .args(["for-each-ref", "--format=%(refname) %(objectname)"])
            .output()
            .unwrap())
    }

    fn remeow(&self, args: &[&str]) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_remeow"))
            .current_dir(&self.root)
            .env("XDG_CONFIG_HOME", self.area.path().join("config"))
            .env("XDG_STATE_HOME", self.area.path().join("state"))
            .env_remove("REMEOW_VCS")
            .args(args)
            .output()
            .unwrap();
        serde_json::from_str(&run(output)).unwrap()
    }
}

fn run(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn jujutsu_reviews_disk_changes_and_named_workspaces_without_snapshotting() {
    let Some(fixture) = Fixture::new(false) else {
        return;
    };
    fs::write(fixture.root.join(".gitignore"), "private.log\n").unwrap();
    fs::write(fixture.root.join("before.txt"), "A tracked file\n").unwrap();
    fixture.jj(false, &["new", "-m", "Working copy fixture"]);
    let linked = fixture.root.with_file_name("linked checkout");
    fixture.jj(
        false,
        &[
            "workspace",
            "add",
            "--name",
            "linked",
            linked.to_str().unwrap(),
        ],
    );
    let backend = JujutsuBackend;
    let workspace = backend.discover(&fixture.root).unwrap().unwrap();
    let locations = backend.workspaces(&workspace).unwrap();
    assert!(
        locations
            .iter()
            .any(|entry| matches!(entry, WorkspaceLocation {
        root, branch: Some(branch), available: true, ..
    } if root == &linked && branch == "linked"))
    );
    assert_eq!(backend.capabilities(), Capabilities::Compare);
    let operation = fixture.operation();
    let refs = fixture.refs();
    let start = backend.head_revision(&workspace).unwrap();
    let baseline = backend.resolve_base(&workspace, "HEAD").unwrap();
    assert_ne!(baseline.revision, start);
    assert!(backend.resolve_base(&workspace, "all()").is_err());

    fs::rename(
        fixture.root.join("before.txt"),
        fixture.root.join("after.txt"),
    )
    .unwrap();
    fs::write(fixture.root.join("new.txt"), "Unsnapshotted file\n").unwrap();
    fs::write(fixture.root.join("private.log"), "Ignored output\n").unwrap();
    let view = backend
        .compare(&workspace, &baseline, &CancellationToken::new())
        .unwrap();
    assert_eq!(view.head, start);
    assert_eq!(view.changes.len(), 2);
    assert!(view.changes.iter().any(|change| {
        change.kind == ChangeKind::Renamed
            && change.path == Path::new("after.txt")
            && change.renamed_from.as_deref() == Some(Path::new("before.txt"))
    }));
    assert!(
        view.changes
            .iter()
            .any(|change| change.path == Path::new("new.txt") && change.provenance.untracked)
    );
    let bytes = backend
        .read_revision_file(
            &workspace,
            baseline.revision.as_ref().unwrap(),
            Path::new("before.txt"),
        )
        .unwrap()
        .unwrap();
    assert!(
        matches!(bytes.content, remeow::vcs::Content::Text(text) if text.as_ref() == b"A tracked file\n")
    );

    let baseline_capture = fixture.remeow(&["state", "capture", "--json"]);
    let snapshot = baseline_capture["data"]["snapshot"]["id"].as_i64().unwrap();
    let scope = fixture.remeow(&["state", "scope", &snapshot.to_string(), "--json"]);
    assert_eq!(scope["workspace"]["backend"], "jj");
    let target = fixture.area.path().join("target.json");
    fs::write(&target, serde_json::to_vec(&json!({
        "version": 1, "adapter": "fixture", "provider": "tmux",
        "instance": "jj-interactive", "label": "Jujutsu fixture",
        "workspace": fixture.root, "target": {"id": "pane", "kind": "pane", "fields": {"pane": "%12"}},
    })).unwrap()).unwrap();
    fixture.remeow(&["agent", "--json", "connect", target.to_str().unwrap()]);
    let preview = fixture.remeow(&[
        "handoff",
        "--json",
        "preview",
        "--goal",
        "Review tracked changes",
    ]);
    let receipt = fixture.remeow(&[
        "handoff",
        "--json",
        "send",
        "--goal",
        "Review tracked changes",
        "--approve",
        preview["approval"].as_str().unwrap(),
    ]);
    assert_eq!(receipt["result"], "queued");
    assert_eq!(fixture.operation(), operation);
    assert_eq!(fixture.refs(), refs);

    fs::write(fixture.root.join("new.txt"), "Updated by the agent\n").unwrap();
    fixture.jj(false, &["new", "-m", "Next working copy"]);
    let updated = fixture.remeow(&["state", "diff", "--json"]);
    assert_eq!(
        updated["data"]["snapshot_id"],
        receipt["receipt"]["snapshot_id"]
    );
    assert_eq!(updated["data"]["changes"][0]["path"][0]["value"], "new.txt");
}

#[test]
fn jujutsu_colocation_and_multiple_parents_require_explicit_revision_choice() {
    let Some(fixture) = Fixture::new(true) else {
        return;
    };
    let default = discover_workspace_with(&fixture.root, None, BackendChoice::Auto).unwrap();
    let git = discover_workspace_with(&fixture.root, None, BackendChoice::Git).unwrap();
    assert_ne!(default.id, git.id);
    assert_eq!(default.id.backend.0, "jj");
    assert_eq!(git.id.backend.0, "git");
    let explicit = fixture.remeow(&["--vcs", "git", "state", "status", "--json"]);
    assert_eq!(explicit["workspace"]["backend"], "git");

    fixture.jj(false, &["new", "root()", "-m", "left"]);
    fs::write(fixture.root.join("left"), "left\n").unwrap();
    let left = fixture.jj(false, &["log", "--no-graph", "-r", "@", "-T", "commit_id"]);
    fixture.jj(false, &["new", "root()", "-m", "right"]);
    fs::write(fixture.root.join("right"), "right\n").unwrap();
    let right = fixture.jj(false, &["log", "--no-graph", "-r", "@", "-T", "commit_id"]);
    fixture.jj(false, &["new", left.trim(), right.trim()]);
    let operation = fixture.operation();
    let backend = JujutsuBackend;
    let error = backend.resolve_base(&default, "HEAD").unwrap_err();
    assert!(error.to_string().contains("2 parents"));
    let chosen = backend.resolve_base(&default, left.trim()).unwrap();
    assert_eq!(chosen.revision.as_ref().unwrap().id, left.trim());
    assert!(
        backend
            .compare(&default, &chosen, &CancellationToken::new())
            .is_ok()
    );
    assert_eq!(fixture.operation(), operation);
}
