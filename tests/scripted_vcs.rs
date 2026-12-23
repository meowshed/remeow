// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use remeow::{
    config::{Options, Sources},
    vcs::{BackendChoice, ChangeKind, Content},
};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

struct Fixture {
    area: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
    executable: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let area = tempfile::tempdir().unwrap();
        let base = area.path().canonicalize().unwrap();
        let root = base.join("review");
        let config = base.join("fixture-config.star");
        let executable = base.join("fixture-vcs");
        fs::create_dir_all(root.join(".fixture")).unwrap();
        fs::write(root.join(".fixture/metadata"), "opaque metadata").unwrap();
        fs::write(root.join("tracked.txt"), "working tree\n").unwrap();
        fs::write(root.join("new.txt"), "untracked\n").unwrap();
        fs::write(root.join("ignored.txt"), "ignored\n").unwrap();
        fs::write(
            &config,
            include_str!("../examples/vcs/fixture-config.star").replace(
                "\"fixture-vcs\", \"{arg.operation}\"",
                &format!("\"{}\", \"{{arg.operation}}\"", executable.display()),
            ),
        )
        .unwrap();
        fs::write(
            base.join("fixture.star"),
            include_str!("../examples/vcs/fixture.star"),
        )
        .unwrap();
        fs::write(&executable, r#"#!/bin/sh
set -eu
test -d .fixture
case "$1" in
  probe) echo '{"provider":"fixture"}' ;;
  resolve|head) echo '{"revision":"recorded_a","label":"fixture base"}' ;;
  inventory)
    if test -f .fixture/bad-path; then
      echo '{"entries":[{"path":"../outside","status":"untracked"}]}'
    else
      echo '{"entries":[{"path":"tracked.txt","status":"modified","base_mode":"regular"},{"path":"new.txt","status":"untracked"},{"path":"ignored.txt","status":"ignored"}]}'
    fi
    ;;
  file_info)
    if test "$3" = tracked.txt; then echo '{"mode":"regular"}'; else echo '{"mode":null}'; fi
    ;;
  file)
    test "$2" = recorded_a
    test "$3" = tracked.txt
    echo committed
    ;;
  *) exit 2 ;;
esac
"#).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        Self {
            area,
            root,
            config,
            executable,
        }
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
        let result = self.cli(args);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_slice(&result.stdout).unwrap()
    }

    fn approve(&self) {
        let preview = self.json(&["vcs", "doctor", "fixture"]);
        assert_eq!(preview["status"], "approval_required");
        let approved = self.json(&[
            "vcs",
            "doctor",
            "fixture",
            "--approve",
            preview["approval"].as_str().unwrap(),
        ]);
        assert_eq!(approved["status"], "ready");
        assert_eq!(approved["probe"]["provider"], "fixture");
    }
}

#[test]
fn configured_vcs_round_trips_source_and_rejects_unapproved_or_unsafe_reads() {
    let fixture = Fixture::new();
    let before = fixture.cli(&["--vcs", "fixture", "state", "capture", "--json"]);
    assert!(!before.status.success());
    let diagnostic = String::from_utf8_lossy(&before.stderr);
    assert!(diagnostic.contains("needs approval"), "{diagnostic}");
    fixture.approve();
    let capture = fixture.json(&["state", "capture", "--json"]);
    assert_eq!(capture["workspace"]["backend"], "fixture");
    let id = capture["data"]["snapshot"]["id"].as_i64().unwrap();
    let scope = fixture.json(&["state", "scope", &id.to_string(), "--json"]);
    assert_eq!(scope["workspace"]["backend"], "fixture");
    fs::write(fixture.root.join("tracked.txt"), "updated\n").unwrap();
    let delta = fixture.json(&["state", "diff", &id.to_string(), "--json"]);
    assert_eq!(
        delta["data"]["changes"][0]["path"][0]["value"],
        "tracked.txt"
    );

    let eval = |credential: &str| {
        let token = CancellationToken::new();
        let options = Options {
            backend: BackendChoice::Script("fixture".into()),
            user_config: Some(fixture.config.clone()),
            ..Options::default()
        };
        let (workspace, _) = Sources::session_workspace(options, &fixture.root, &token).unwrap();
        // Pass the state location in a subprocess so process-global environment
        // changes cannot affect another test in this executable.
        let result = Command::new(std::env::current_exe().unwrap())
            .env("XDG_STATE_HOME", fixture.area.path().join("state"))
            .env("REMEOW_SCRIPT_TEST_ROOT", &fixture.root)
            .env("REMEOW_SCRIPT_TEST_CONFIG", &fixture.config)
            .env("REMEOW_SCRIPT_TEST_MODE", credential)
            .args(["--exact", "scripted_vcs_backend_subprocess", "--ignored"])
            .output()
            .unwrap();
        assert_eq!(workspace.id.backend.0, "fixture");
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stdout)
        );
    };
    eval("valid");
    fs::write(fixture.root.join(".fixture/bad-path"), "").unwrap();
    eval("invalid");
    let mut executable = fs::read_to_string(&fixture.executable).unwrap();
    executable.push_str("\n# new executable identity\n");
    fs::write(&fixture.executable, executable).unwrap();
    assert_eq!(
        fixture.json(&["vcs", "doctor", "fixture"])["status"],
        "approval_required"
    );
}

#[test]
#[ignore = "subprocess fixture for the configured backend approval scope"]
fn scripted_vcs_backend_subprocess() {
    let cwd = PathBuf::from(std::env::var_os("REMEOW_SCRIPT_TEST_ROOT").unwrap());
    let config = PathBuf::from(std::env::var_os("REMEOW_SCRIPT_TEST_CONFIG").unwrap());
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
    let backend = workspace.backend();
    let base = backend.resolve_base(&workspace, "HEAD").unwrap();
    if std::env::var("REMEOW_SCRIPT_TEST_MODE").unwrap() == "invalid" {
        assert!(backend.compare(&workspace, &base, &token).is_err());
        return;
    }
    let comparison = backend.compare(&workspace, &base, &token).unwrap();
    assert_eq!(comparison.ignored, [Path::new("ignored.txt")]);
    assert!(
        comparison
            .changes
            .iter()
            .any(|change| { change.kind == ChangeKind::Added && change.provenance.untracked })
    );
    let file = backend
        .read_revision_file(
            &workspace,
            base.revision.as_ref().unwrap(),
            Path::new("tracked.txt"),
        )
        .unwrap()
        .unwrap();
    assert!(matches!(file.content, Content::Text(bytes) if bytes.as_ref() == b"committed\n"));
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(backend.compare(&workspace, &base, &cancelled).is_err());
}
