// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use std::{
    fs,
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::PathBuf,
    process::{Command, Output},
};

use serde_json::{Value, json};

struct Fixture {
    area: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    config: PathBuf,
    bin: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let area = tempfile::tempdir().unwrap();
        let base = area.path().canonicalize().unwrap();
        let home = base.join("agent's home");
        let config = base.join("config");
        let bin = base.join("bin");
        let root = base.join("checkout");
        for directory in [&home, &bin, &root] {
            fs::create_dir(directory).unwrap();
        }
        let status = Command::new("git")
            .current_dir(&root)
            .args(["init", "--initial-branch=main"])
            .output()
            .unwrap();
        assert!(status.status.success());
        Self {
            area,
            root,
            home,
            config,
            bin,
        }
    }

    fn provider(&self, name: &str, version: &str) {
        let path = self.bin.join(name);
        fs::write(
            &path,
            format!("#!/bin/sh\ntest \"$1\" = --version || exit 3\necho '{version}'\n"),
        )
        .unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn invoke(&self, args: &[&str]) -> Output {
        self.invoke_format(args, true)
    }

    fn invoke_format(&self, args: &[&str], structured: bool) -> Output {
        let mut path = self.bin.as_os_str().as_bytes().to_vec();
        path.extend_from_slice(b":/usr/bin:/bin");
        Command::new(env!("CARGO_BIN_EXE_remeow"))
            .current_dir(&self.root)
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", &self.config)
            .env("XDG_STATE_HOME", self.area.path().join("state"))
            .env_remove("CODEX_HOME")
            .env("PATH", std::ffi::OsStr::from_bytes(&path))
            .arg("agents")
            .args(structured.then_some("--json"))
            .args(args)
            .output()
            .unwrap()
    }

    fn run(&self, args: &[&str], success: bool) -> Value {
        let output = self.invoke(args);
        assert_eq!(
            output.status.success(),
            success,
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["version"], 1);
        result
    }
}

#[test]
fn opencode_setup_previews_recovers_upgrades_and_preserves_a_user_edit() {
    let fixture = Fixture::new();
    let root = fixture.config.join("opencode");
    let install = ["install", "opencode", "--scope", "user"];
    let missing = fixture.run(&["doctor", "opencode"], false);
    assert_eq!(missing["probes"][0]["status"], "missing");
    assert!(!root.exists());
    fixture.provider("opencode", "opencode v2.4.0");
    assert_eq!(
        fixture.run(&["doctor", "opencode"], false)["probes"][0]["status"],
        "unsupported"
    );
    fixture.provider("opencode", "opencode v2.5.1");

    let dry = fixture.run(
        &["install", "opencode", "--scope", "user", "--dry-run"],
        true,
    );
    assert_eq!(dry["result"], "preview");
    assert!(!root.exists());

    fs::create_dir_all(&root).unwrap();
    let config = root.join("opencode.jsonc");
    fs::write(&config, "// user config\n{}\n").unwrap();
    fixture.run(&install, true);
    let at = root.join("plugins/remeow/index.js");
    assert!(
        fs::read_to_string(&at)
            .unwrap()
            .contains("http://127.0.0.1:4096")
    );
    let same = fixture.run(&install, true);
    assert!(
        same["steps"]
            .as_array()
            .unwrap()
            .iter()
            .all(|step| step["action"] == "unchanged")
    );

    let manifest = root.join(".remeow-installation.json");
    let mut pending: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    let after = std::mem::take(&mut pending["files"]);
    pending["files"] = json!({});
    pending["pending"] = json!({"operation":"install","after":after});
    fs::write(&manifest, serde_json::to_vec(&pending).unwrap()).unwrap();
    fs::remove_file(root.join("plugins/remeow/pickup.js")).unwrap();
    assert_eq!(fixture.run(&["doctor", "opencode"], false)["pending"], true);
    fixture.run(&install, true);
    assert_eq!(
        fixture.run(&["doctor", "opencode"], true)["result"],
        "ready"
    );

    fixture.run(
        &[
            "install",
            "opencode",
            "--scope",
            "user",
            "--server",
            "http://127.0.0.1:4097",
        ],
        true,
    );
    assert!(
        fs::read_to_string(&at)
            .unwrap()
            .contains("http://127.0.0.1:4097")
    );
    fs::write(&at, "// custom plugin changes\n").unwrap();
    let report = fixture.run(&["uninstall", "opencode", "--scope", "user"], false);
    assert_eq!(report["result"], "conflict");
    assert_eq!(
        fs::read_to_string(&at).unwrap(),
        "// custom plugin changes\n"
    );
    assert_eq!(fs::read_to_string(&config).unwrap(), "// user config\n{}\n");
    assert!(!root.join("remeow/remeow-opencode").exists());
    assert!(!root.join("plugins/remeow/pickup.js").exists());
}

#[test]
fn an_interrupted_setup_can_go_on_with_other_files_or_be_removed() {
    let base = ["opencode", "--scope", "user"];
    let with = |first: &str, rest: &[&'static str]| {
        let mut all = vec![first.to_owned()];
        all.extend(base.iter().chain(rest).map(|part| (*part).to_owned()));
        all
    };
    for removes in [false, true] {
        let fixture = Fixture::new();
        fixture.provider("opencode", "opencode v2.5.1");
        let run = |arguments: Vec<String>, success| {
            fixture.run(
                &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
                success,
            )
        };
        run(with("install", &[]), true);
        // The first installation stopped after some files.
        let root = fixture.config.join("opencode");
        let manifest = root.join(".remeow-installation.json");
        let mut saved: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
        let after = std::mem::take(&mut saved["files"]);
        saved["files"] = json!({});
        saved["pending"] = json!({"operation":"install","after":after});
        fs::write(&manifest, serde_json::to_vec(&saved).unwrap()).unwrap();
        fs::remove_file(root.join("plugins/remeow/pickup.js")).unwrap();
        let launcher = root.join("plugins/remeow/index.js");
        if removes {
            // A file that somebody else changed since then is not ours to remove.
            fs::write(&launcher, "// mine\n").unwrap();
            assert_eq!(run(with("uninstall", &[]), false)["result"], "conflict");
            assert_eq!(fs::read_to_string(&launcher).unwrap(), "// mine\n");
            assert!(!root.join("remeow/remeow-opencode").exists());
        } else {
            // Another version has other files. The setting stands for them.
            run(
                with("install", &["--server", "http://127.0.0.1:4097"]),
                true,
            );
            let text = fs::read_to_string(&launcher).unwrap();
            assert!(text.contains("http://127.0.0.1:4097"), "{text}");
            run(with("uninstall", &[]), true);
            assert!(!launcher.exists());
        }
    }
}

#[test]
fn codex_setup_owns_only_its_declared_scope_and_reports_existing_hooks() {
    let fixture = Fixture::new();
    fixture.provider("codex", "codex-cli 0.174.0");
    let user = fixture.home.join(".codex");
    let project = fixture.root.join(".codex");
    fs::create_dir_all(&user).unwrap();
    let user_hooks = user.join("hooks.json");
    fs::write(&user_hooks, "{\"hooks\": \"existing user file\"}").unwrap();
    let conflict = fixture.run(&["install", "codex", "--scope", "user"], false);
    assert_eq!(conflict["result"], "conflict");
    assert_eq!(
        fs::read_to_string(&user_hooks).unwrap(),
        "{\"hooks\": \"existing user file\"}"
    );
    assert!(!user.join("remeow").exists());

    fixture.run(&["install", "codex", "--scope", "project"], true);
    let target: Value =
        serde_json::from_slice(&fs::read(project.join("hooks.json")).unwrap()).unwrap();
    let command = target["hooks"]["SessionStart"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert!(command.contains("/.codex/remeow/remeow-codex"));
    assert!(command.ends_with("' hook"));
    assert_eq!(
        fixture.run(&["doctor", "codex", "--scope", "project"], true)["result"],
        "ready"
    );
    fixture.run(&["uninstall", "codex", "--scope", "project"], true);
    assert!(!project.join("hooks.json").exists());
    assert_eq!(
        fs::read_to_string(user_hooks).unwrap(),
        "{\"hooks\": \"existing user file\"}"
    );
}

#[test]
fn agent_setup_text_and_json_describe_ownership_and_failed_installation() {
    let fixture = Fixture::new();
    let text = |args: &[&str], success| {
        let result = fixture.invoke_format(args, false);
        assert_eq!(result.status.success(), success, "{result:?}");
        String::from_utf8(result.stdout).unwrap()
    };
    let list = text(&["list"], true);
    assert!(list.contains("codex · available"));
    assert!(list.contains("opencode · available"));
    let missing = text(&["doctor", "codex"], false);
    assert!(missing.contains("missing"));
    fixture.provider("codex", "codex-cli 0.174.0");
    let install = ["install", "codex", "--scope", "project"];
    assert!(text(&install, true).contains("hooks.json"));
    assert!(
        fixture
            .root
            .join(".codex/remeow/remeow_terminal.py")
            .is_file()
    );
    assert!(text(&["list", "--scope", "project"], true).contains("codex · installed"));
    let doctor = text(&["doctor", "codex", "--scope", "project"], true);
    assert!(doctor.contains("ready"));
    let manifest = fixture.root.join(".codex/.remeow-installation.json");
    let mut pending: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    let after = std::mem::take(&mut pending["files"]);
    pending["files"] = json!({});
    pending["pending"] = json!({"operation":"install","after":after});
    fs::write(&manifest, serde_json::to_vec(&pending).unwrap()).unwrap();
    assert!(text(&["list", "--scope", "project"], true).contains("codex · interrupted"));
    assert!(text(&install, true).contains("hooks.json"));
    let preview = text(
        &["uninstall", "codex", "--scope", "project", "--dry-run"],
        true,
    );
    assert!(preview.contains("preview"));
    assert!(fixture.root.join(".codex/hooks.json").exists());
    text(&["uninstall", "codex", "--scope", "project"], true);
    assert!(!fixture.root.join(".codex/hooks.json").exists());
    assert!(
        !fixture
            .root
            .join(".codex/remeow/remeow_terminal.py")
            .exists()
    );

    let invalid = fixture.run(
        &[
            "install", "opencode", "--scope", "user", "--server", "invalid",
        ],
        false,
    );
    assert_eq!(invalid["result"], "error");
    assert!(!fixture.config.join("opencode").exists());
}
