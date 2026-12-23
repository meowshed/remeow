// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use remeow::{
    config::{Options, Sources},
    vcs::{ChangeKind, Content},
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

struct Fixture {
    area: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
    sl: PathBuf,
}

impl Fixture {
    fn new() -> Option<Self> {
        let find = || {
            std::env::split_paths(&std::env::var_os("PATH")?)
                .map(|directory| directory.join("sl"))
                .find(|path| path.is_file())
        };
        let sl = std::env::var_os("REMEOW_TEST_SAPLING")
            .map(PathBuf::from)
            .or_else(find)?;
        let sl = sl.canonicalize().unwrap();
        assert!(
            run(Command::new(&sl)
                .args(["version", "--quiet"])
                .output()
                .unwrap())
            .contains("Sapling ")
        );
        let area = tempfile::tempdir().unwrap();
        let base = area.path().canonicalize().unwrap();
        let root = base.join("review");
        let config = base.join("sapling-config.star");
        fs::create_dir(&root).unwrap();
        fs::write(
            &config,
            include_str!("../examples/vcs/sapling-config.star").replace(
                "\"sl\", \"--noninteractive\"",
                &format!(
                    "{}, \"--noninteractive\"",
                    serde_json::to_string(&sl).unwrap()
                ),
            ),
        )
        .unwrap();
        fs::write(
            base.join("sapling.star"),
            include_str!("../examples/vcs/sapling.star"),
        )
        .unwrap();
        let fixture = Self {
            area,
            root,
            config,
            sl,
        };
        fixture.sl(&["init", "."]);
        Some(fixture)
    }

    fn sl(&self, args: &[&str]) -> String {
        run(Command::new(&self.sl)
            .current_dir(&self.root)
            .env("HGPLAIN", "1")
            .env("SL_CONFIG_PATH", "/dev/null")
            .env("HGRCPATH", "/dev/null")
            .args([
                "--config",
                "blackbox.enable=false",
                "--config",
                "extensions.blackbox=!",
                "--config",
                "ui.username=Fixture <fixture@example.com>",
            ])
            .args(args)
            .output()
            .unwrap())
    }

    fn cli(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_remeow"))
            .current_dir(&self.root)
            .env("XDG_CONFIG_HOME", self.area.path().join("config"))
            .env("XDG_STATE_HOME", self.area.path().join("state"))
            .env_remove("REMEOW_VCS")
            .arg("--config")
            .arg(&self.config)
            .args(args)
            .output()
            .unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&run(self.cli(args))).unwrap()
    }

    fn history_metadata(&self) -> BTreeMap<PathBuf, String> {
        let control = self.root.join(".sl");
        ignore::WalkBuilder::new(self.root.join(".sl"))
            .standard_filters(false)
            .build()
            .map(Result::unwrap)
            .filter(|entry| entry.file_type().is_some_and(|kind| kind.is_file()))
            .filter_map(|entry| {
                let path = entry.path().strip_prefix(&control).unwrap();
                let name = path.file_name()?.to_str()?;
                let cache = matches!(
                    name,
                    "dirstate" | "meta" | "rlock" | "lock.data" | "wlock.data" | ".dir_lock"
                ) || name.starts_with("index2-")
                    || name.ends_with(".lock")
                    || path.starts_with("treestate");
                (!cache).then(|| {
                    (
                        path.to_owned(),
                        blake3::hash(&fs::read(entry.path()).unwrap())
                            .to_hex()
                            .to_string(),
                    )
                })
            })
            .collect()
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
fn sapling_provider_runs_an_exact_read_only_review_and_checkpoint_round_trip() {
    let Some(fixture) = Fixture::new() else {
        eprintln!("Sapling compatibility fixture requires a real sl executable");
        return;
    };
    for (name, body) in [
        (".gitignore", "*.log\n"),
        ("tracked.txt", "BASE_SAPLING\n"),
        ("before.txt", "moved\n"),
        ("missing.txt", "missing\n"),
        ("removed.txt", "removed\n"),
    ] {
        fs::write(fixture.root.join(name), body).unwrap();
    }
    fixture.sl(&["add", "."]);
    fixture.sl(&["commit", "-m", "fixture baseline"]);
    fixture.sl(&["mv", "before.txt", "after.txt"]);
    fixture.sl(&["copy", "tracked.txt", "copy.txt"]);
    fixture.sl(&["remove", "removed.txt"]);
    fs::remove_file(fixture.root.join("missing.txt")).unwrap();
    fs::write(fixture.root.join("tracked.txt"), "LIVE_SAPLING\n").unwrap();
    fs::write(fixture.root.join("new.txt"), "Untracked file\n").unwrap();
    fs::write(fixture.root.join("ignored.log"), "Excluded\n").unwrap();
    let status_before = fixture.sl(&["status", "-A", "--copies", "-Tjson"]);
    let before = fixture.history_metadata();

    let preview = fixture.json(&["vcs", "doctor", "sapling"]);
    assert_eq!(preview["status"], "approval_required");
    let ready = fixture.json(&[
        "vcs",
        "doctor",
        "sapling",
        "--approve",
        preview["approval"].as_str().unwrap(),
    ]);
    assert_eq!(ready["status"], "ready");
    assert!(
        ready["probe"]["version"]
            .as_str()
            .unwrap()
            .starts_with("Sapling ")
    );
    let state_dir = fixture.area.path().join("state");
    let result = Command::new(std::env::current_exe().unwrap())
        .env("XDG_STATE_HOME", &state_dir)
        .env("REMEOW_SAPLING_ROOT", &fixture.root)
        .env("REMEOW_SAPLING_CONFIG", &fixture.config)
        .args(["--exact", "sapling_provider_subprocess", "--ignored"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );

    let target = fixture.area.path().join("target.json");
    fs::write(
        &target,
        serde_json::to_vec(&json!({
            "version": 1, "provider": "tmux", "adapter": "fixture",
            "instance": "sapling", "label": "Sapling review agent", "workspace": fixture.root,
            "target": {"id": "pane", "kind": "pane", "fields": {"pane": "%26"}}
        }))
        .unwrap(),
    )
    .unwrap();
    fixture.json(&["agent", "--json", "connect", target.to_str().unwrap()]);
    let draft = fixture.json(&["handoff", "--json", "preview", "--goal", "Review Sapling"]);
    let receipt = fixture.json(&[
        "handoff",
        "--json",
        "send",
        "--goal",
        "Review Sapling",
        "--approve",
        draft["approval"].as_str().unwrap(),
    ]);
    assert_eq!(receipt["result"], "queued");
    assert_eq!(fixture.history_metadata(), before);
    assert_eq!(
        fixture.sl(&["status", "-A", "--copies", "-Tjson"]),
        status_before
    );

    fs::write(fixture.root.join("tracked.txt"), "AFTER_SAPLING\n").unwrap();
    fixture.sl(&["commit", "-m", "Agent revision"]);
    let delta = fixture.json(&["state", "diff", "--json"]);
    assert_eq!(delta["workspace"]["backend"], "sapling");
    assert_eq!(
        delta["data"]["changes"][0]["path"][0]["value"],
        "tracked.txt"
    );
    let sparse = fixture.root.join(".sl/sparse");
    fs::write(&sparse, "[include]\ntracked.txt\n").unwrap();
    let blocked = fixture.cli(&["vcs", "doctor", "sapling"]);
    assert!(!blocked.status.success());
    assert!(String::from_utf8_lossy(&blocked.stderr).contains(".sl/sparse"));
}

#[test]
fn sapling_clean_merge_requires_an_explicit_parent() {
    let Some(fixture) = Fixture::new() else {
        eprintln!("Sapling compatibility fixture requires a real sl executable");
        return;
    };
    let commit = |name| {
        fs::write(fixture.root.join(name), format!("{name}\n")).unwrap();
        fixture.sl(&["add", name]);
        fixture.sl(&["commit", "-m", name]);
        fixture.sl(&["log", "-r", ".", "-T", "{node}"])
    };
    let base = commit("base");
    let left = commit("left");
    fixture.sl(&["goto", &base]);
    let right = commit("right");
    fixture.sl(&["merge", &left]);
    let preview = fixture.json(&["vcs", "doctor", "sapling"]);
    assert_eq!(
        fixture.json(&[
            "vcs",
            "doctor",
            "sapling",
            "--approve",
            preview["approval"].as_str().unwrap(),
        ])["status"],
        "ready"
    );
    let result = Command::new(std::env::current_exe().unwrap())
        .env("XDG_STATE_HOME", fixture.area.path().join("state"))
        .env("REMEOW_SAPLING_ROOT", &fixture.root)
        .env("REMEOW_SAPLING_CONFIG", &fixture.config)
        .env("REMEOW_SAPLING_PARENT", &right)
        .args(["--exact", "sapling_provider_subprocess", "--ignored"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
}

#[test]
#[ignore = "subprocess fixture for the approved Sapling read profile"]
fn sapling_provider_subprocess() {
    let cwd = PathBuf::from(std::env::var_os("REMEOW_SAPLING_ROOT").unwrap());
    let config = PathBuf::from(std::env::var_os("REMEOW_SAPLING_CONFIG").unwrap());
    let token = CancellationToken::new();
    let (workspace, _) = Sources::session_workspace(
        Options {
            user_config: Some(config),
            ..Options::default()
        },
        &cwd,
        &token,
    )
    .unwrap();
    assert_eq!(workspace.id.backend.0, "sapling");
    let backend = workspace.backend();
    if let Ok(parent) = std::env::var("REMEOW_SAPLING_PARENT") {
        let error = backend.resolve_base(&workspace, "HEAD").unwrap_err();
        assert!(error.to_string().contains("multiple parents"), "{error}");
        let explicit = backend.resolve_base(&workspace, &parent).unwrap();
        let comparison = backend.compare(&workspace, &explicit, &token).unwrap();
        assert_eq!(comparison.changes.len(), 1);
        assert_eq!(comparison.changes[0].path, Path::new("left"));
        assert_eq!(comparison.changes[0].kind, ChangeKind::Added);
        return;
    }
    let base = backend.resolve_base(&workspace, "HEAD").unwrap();
    let id = base.revision.as_ref().unwrap();
    assert_eq!(id.id.len(), 40);
    assert_eq!(
        backend
            .resolve_base(&workspace, &id.id)
            .unwrap()
            .revision
            .as_ref(),
        Some(id)
    );
    let comparison = backend.compare(&workspace, &base, &token).unwrap();
    assert_eq!(comparison.ignored, [Path::new("ignored.log")]);
    for (path, kind, source) in [
        ("removed.txt", ChangeKind::Deleted, None),
        ("missing.txt", ChangeKind::Deleted, None),
        ("tracked.txt", ChangeKind::Modified, None),
        (
            "copy.txt",
            ChangeKind::Copied,
            Some(Path::new("tracked.txt")),
        ),
        (
            "after.txt",
            ChangeKind::Renamed,
            Some(Path::new("before.txt")),
        ),
        ("new.txt", ChangeKind::Added, None),
    ] {
        let change = comparison
            .changes
            .iter()
            .find(|change| change.path == Path::new(path))
            .expect(path);
        assert_eq!(change.kind, kind, "{path}");
        assert_eq!(change.renamed_from.as_deref(), source);
    }
    let old = backend
        .read_revision_file(&workspace, id, Path::new("tracked.txt"))
        .unwrap()
        .unwrap();
    assert!(matches!(old.content, Content::Text(bytes) if bytes.as_ref() == b"BASE_SAPLING\n"));
    assert!(
        backend
            .read_revision_file(&workspace, id, Path::new("new.txt"))
            .unwrap()
            .is_none()
    );
}
