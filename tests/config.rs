use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use ratatui::{Terminal, backend::TestBackend, style::Color};
use remeow::{
    app::App,
    config::{Options, Sources},
    ui,
};
use serde_json::Value;
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

fn cli(home: &Path, worktree: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_remeow"))
        .env("XDG_CONFIG_HOME", home)
        .current_dir(worktree)
        .args(args)
        .output()
        .unwrap()
}

fn json(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_defaults_worktree_trust_precedence_and_redaction() {
    let temp = TempDir::new().unwrap();
    let user = temp.path().join("home");
    let workspace = temp.path().join("work");
    let config_file = user.join("remeow/config.star");
    fs::create_dir_all(config_file.parent().unwrap()).unwrap();
    fs::create_dir_all(workspace.join(".remeow")).unwrap();
    let defaults = json(&cli(&user, &workspace, &["config", "show"]));
    assert_eq!(defaults["keymap"]["leader"], "Space");
    assert_eq!(
        defaults["provenance"]["theme.active_border"]["layer"],
        "built-in"
    );
    fs::write(
        &config_file,
        r##"
settings = config(
    theme = theme(active_border = ["#AABBCC", "blue"]),
    keymap = keymap(leader = ";", bindings = {"<Leader> h": "help"}),
    mouse_capture = True,
    language_servers = [language_server(
        id = "sample", argv = ["sh", "-c", "touch never-run"],
        filetypes = ["rust"], settings = {"token": "private-token"},
    )],
    command_profiles = [
        command_profile(id = "sink", purpose = "delivery", argv = ["cat", "private-arg"]),
        command_profile(id = "vcs", purpose = "vcs_read", argv = ["tool"]),
    ],
    adapters = [adapter(id = "out", module = "send.star", profiles = ["sink"])],
    backends = [backend(id = "other", module = "other.star", profiles = ["vcs"])],
)
"##,
    )
    .unwrap();
    fs::write(
        workspace.join(".remeow/config.star"),
        r#"
settings = config(
    theme = theme(active_border = "magenta", status = "yellow"),
    keymap = keymap(leader = ","),
    language_servers = [language_server(id = "sample", enabled = False)],
)
"#,
    )
    .unwrap();
    let output = cli(&user, &workspace, &["config", "show"]);
    let regular = json(&output);
    assert_eq!(regular["keymap"]["bindings"]["; h"], "help");
    assert_eq!(regular["theme"]["active_border"]["color"], "#AABBCC");
    assert_eq!(regular["language_servers"]["sample"]["layer"], "user");
    assert_eq!(regular["backends"]["other"]["layer"], "user");
    let printed = String::from_utf8(output.stdout).unwrap();
    assert!(!printed.contains("private-token") && !printed.contains("private-arg"));
    assert!(!printed.contains("never-run") && !workspace.join("never-run").exists());
    let trusted = json(&cli(
        &user,
        &workspace,
        &[
            "config",
            "show",
            "--trust-workspace-config",
            "--no-mouse",
            "--leader",
            "@",
        ],
    ));
    assert_eq!(trusted["keymap"]["leader"], "@");
    assert_eq!(trusted["keymap"]["bindings"]["@ h"], "help");
    assert_eq!(trusted["mouse"]["capture"], false);
    assert_eq!(trusted["theme"]["active_border"]["color"], "Magenta");
    assert!(trusted["language_servers"].get("sample").is_none());
    assert_eq!(
        trusted["provenance"]["theme.active_border"]["layer"],
        "worktree"
    );
    assert_eq!(trusted["provenance"]["keymap.leader"]["layer"], "cli");
}

#[test]
fn imports_stay_in_scope_and_trust_does_not_transfer_to_another_worktree() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("one");
    let second = temp.path().join("two");
    fs::create_dir_all(root.join(".remeow")).unwrap();
    fs::create_dir_all(second.join(".remeow")).unwrap();
    let user = temp.path().join("user.star");
    fs::write(&user, "settings = config()").unwrap();
    fs::write(
        root.join(".remeow/theme.star"),
        "palette = theme(active_border = \"red\")",
    )
    .unwrap();
    fs::write(
        root.join(".remeow/config.star"),
        "load(\"theme.star\", \"palette\")\nsettings = config(theme = palette)",
    )
    .unwrap();
    fs::write(
        second.join(".remeow/config.star"),
        "fail(\"this worktree is untrusted\")",
    )
    .unwrap();
    let sources = Sources::new(
        Options {
            user_config: Some(user),
            trust_workspace_config: true,
            ..Options::default()
        },
        &root,
    )
    .unwrap();
    let token = CancellationToken::new();
    assert_eq!(
        sources
            .load(&root.canonicalize().unwrap(), &token)
            .unwrap()
            .theme
            .active_border
            .color,
        Color::Red
    );
    assert_eq!(
        sources
            .load(&second.canonicalize().unwrap(), &token)
            .unwrap()
            .theme
            .active_border
            .color,
        Color::Cyan
    );
    fs::write(
        root.join(".remeow/config.star"),
        "load(\"../outside.star\", \"palette\")\nsettings = config(theme = palette)",
    )
    .unwrap();
    let error = sources
        .load(&root.canonicalize().unwrap(), &token)
        .unwrap_err();
    assert!(format!("{error:#}").contains("no parent components"));
}

#[cfg(unix)]
#[test]
fn trusted_workspace_cannot_load_a_module_through_a_symlink() {
    let temp = TempDir::new().unwrap();
    let workspace = temp.path().join("work");
    let home = temp.path().join("home");
    fs::create_dir_all(workspace.join(".remeow")).unwrap();
    fs::create_dir_all(&home).unwrap();
    let outside = temp.path().join("outside.star");
    fs::write(&outside, "palette = theme(active_border = \"red\")").unwrap();
    std::os::unix::fs::symlink(&outside, workspace.join(".remeow/escape.star")).unwrap();
    fs::write(
        workspace.join(".remeow/config.star"),
        "load(\"escape.star\", \"palette\")\nsettings = config(theme = palette)",
    )
    .unwrap();
    assert!(
        cli(&home, &workspace, &["config", "check"])
            .status
            .success()
    );
    let result = cli(
        &home,
        &workspace,
        &["config", "check", "--trust-workspace-config"],
    );
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("escape.star"));
}

#[test]
fn source_diagnostics_cover_schema_roles_keys_and_id_collisions() {
    let temp = TempDir::new().unwrap();
    let config = temp.path().join("config.star");
    for (script, needle) in [
        (
            "settings = config(version = 99)",
            "unsupported config schema version",
        ),
        (
            "settings = config(theme = theme(unknown_role = \"blue\"))",
            "unknown_role",
        ),
        (
            "settings = config(theme = theme(active_border = \"fictional\"))",
            "unknown terminal color",
        ),
        (
            "settings = config(keymap = keymap(bindings = {\"F99\": \"help\"}))",
            "unsupported terminal key",
        ),
        (
            "settings = config(keymap = keymap(bindings = {\"<Leader> x\": \"help\", \"Space x\": \"close\"}))",
            "duplicate or ambiguous",
        ),
        (
            "settings = config(keymap = keymap(bindings = {\"q x\": \"help\"}))",
            "duplicate or ambiguous",
        ),
        (
            "settings = config(language_servers = [language_server(id=\"one\", enabled=False), language_server(id=\"one\", enabled=False)])",
            "duplicate declaration",
        ),
    ] {
        fs::write(&config, script).unwrap();
        let output = cli(
            temp.path(),
            temp.path(),
            &["--config", config.to_str().unwrap(), "config", "check"],
        );
        assert!(!output.status.success(), "{script}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains(needle) && error.contains("config.star:1"),
            "{error}"
        );
    }
}

#[test]
fn theme_uses_ansi_fallback_and_truecolor_when_requested() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("theme.star");
    fs::write(
        &path,
        "settings = config(theme = theme(active_border = [\"#AABBCC\", \"magenta\"]))",
    )
    .unwrap();
    let sources = Sources::new(
        Options {
            user_config: Some(path),
            ..Options::default()
        },
        temp.path(),
    )
    .unwrap();
    let settings = sources
        .load(temp.path(), &CancellationToken::new())
        .unwrap();
    let mut app = App::new("workspace", 80, 20);
    let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
    app.configure(settings.clone(), false);
    terminal.draw(|frame| ui::draw(frame, &app)).unwrap();
    assert_eq!(terminal.backend().buffer()[(0, 0)].fg, Color::Magenta);
    app.configure(settings, true);
    terminal.draw(|frame| ui::draw(frame, &app)).unwrap();
    assert_eq!(
        terminal.backend().buffer()[(0, 0)].fg,
        Color::Rgb(170, 187, 204)
    );
}

#[test]
fn example_registers_settings_without_loading_the_adapter_module() {
    let temp = TempDir::new().unwrap();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/config.star");
    let output = cli(
        temp.path(),
        temp.path(),
        &["--config", example.to_str().unwrap(), "config", "show"],
    );
    let settings = json(&output);
    assert_eq!(
        settings["language_servers"]["rust-analyzer"]["layer"],
        "user"
    );
    assert_eq!(settings["adapters"]["review"]["layer"], "user");
}
