// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use ratatui::{Terminal, backend::TestBackend, style::Color};
use remeow::{
    app::App,
    config::{Options, Sources, ThemeRole},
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
    assert_eq!(defaults["keymap"]["context_hints"], true);
    assert_eq!(defaults["theme"]["nerd_fonts"], false);
    assert_eq!(defaults["theme"]["border_style"], "rounded");
    assert_eq!(defaults["reading"]["wrap"], false);
    assert_eq!(defaults["reading"]["scrolloff"], 2);
    assert_eq!(
        defaults["provenance"]["theme.colors.accent"]["layer"],
        "built-in"
    );
    fs::write(
        &config_file,
        r##"
settings = config(
    theme = theme(colors = {"accent": ["#AABBCC", "blue"]}, nerd_fonts = True, border_style = "double"),
    keymap = keymap(leader = ";", context_hints = False, bindings = {"<Leader> h": "help"}),
    mouse_capture = True,
    reading = {"wrap": True, "scrolloff": 6},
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
    theme = theme(colors = {"accent": "magenta", "bar_text": "yellow"}, nerd_fonts = False, border_style = "ascii"),
    keymap = keymap(leader = ","),
    reading = {"relative_numbers": True, "wrap": False},
    language_servers = [language_server(id = "sample", enabled = False)],
)
"#,
    )
    .unwrap();
    let output = cli(&user, &workspace, &["config", "show"]);
    let regular = json(&output);
    assert_eq!(regular["keymap"]["bindings"]["; h"], "help");
    assert_eq!(regular["keymap"]["context_hints"], false);
    assert_eq!(
        regular["provenance"]["keymap.context_hints"]["layer"],
        "user"
    );
    assert_eq!(
        regular["theme"]["colors"]["border_active"]["foreground"]["color"],
        "#AABBCC"
    );
    assert_eq!(regular["theme"]["nerd_fonts"], true);
    assert_eq!(regular["theme"]["border_style"], "double");
    assert_eq!(regular["reading"]["wrap"], true);
    assert_eq!(regular["reading"]["scrolloff"], 6);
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
    assert_eq!(
        trusted["theme"]["colors"]["border_active"]["foreground"]["color"],
        "Magenta"
    );
    assert_eq!(trusted["theme"]["nerd_fonts"], false);
    assert_eq!(trusted["theme"]["border_style"], "ascii");
    assert_eq!(trusted["reading"]["wrap"], false);
    assert_eq!(trusted["reading"]["relative_numbers"], true);
    assert_eq!(trusted["reading"]["scrolloff"], 6);
    assert_eq!(trusted["provenance"]["reading.wrap"]["layer"], "worktree");
    assert_eq!(
        trusted["provenance"]["theme.border_style"]["layer"],
        "worktree"
    );
    assert!(trusted["language_servers"].get("sample").is_none());
    assert_eq!(
        trusted["provenance"]["theme.colors.accent"]["layer"],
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
        "palette = theme(colors = {\"accent\": \"red\"})",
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
            .color(ThemeRole::BorderActive)
            .color,
        Color::Red
    );
    assert_eq!(
        sources
            .load(&second.canonicalize().unwrap(), &token)
            .unwrap()
            .theme
            .color(ThemeRole::BorderActive)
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

#[test]
fn relative_language_server_opt_in_resolves_only_in_the_trusted_worktree() {
    let area = TempDir::new().unwrap();
    let first = area.path().join("first");
    let second = area.path().join("second");
    let home = area.path().join("config");
    let user = home.join("remeow/config.star");
    fs::create_dir_all(user.parent().unwrap()).unwrap();
    fs::write(&user, "settings = config()").unwrap();
    let profile = r#"settings = config(language_servers = [language_server(
        id = "rust", argv = ["rust-analyzer"], filetypes = ["rust"],
        workspace_opt_in = ["."],
    )])"#;
    for root in [&first, &second] {
        fs::create_dir_all(root.join(".remeow")).unwrap();
        fs::write(root.join(".remeow/config.star"), profile).unwrap();
    }
    let first = first.canonicalize().unwrap();
    let second = second.canonicalize().unwrap();
    let sources = Sources::new(
        Options {
            user_config: Some(user.clone()),
            trust_workspace_config: true,
            ..Options::default()
        },
        &first,
    )
    .unwrap();
    let cancel = CancellationToken::new();
    let settings = sources.load(&first, &cancel).unwrap();
    let server = &settings.language_servers["rust"];
    assert_eq!(server.origin.layer, "worktree");
    assert_eq!(server.value.workspace_opt_in, vec![first.clone()]);
    assert!(server.value.workspace_enabled(&first));
    assert!(!server.value.workspace_enabled(&second));
    assert!(
        sources
            .load(&second, &cancel)
            .unwrap()
            .language_servers
            .is_empty()
    );

    let second_sources = Sources::new(
        Options {
            user_config: Some(user.clone()),
            trust_workspace_config: true,
            ..Options::default()
        },
        &second,
    )
    .unwrap();
    let settings = second_sources.load(&second, &cancel).unwrap();
    assert_eq!(
        settings.language_servers["rust"].value.workspace_opt_in,
        vec![second]
    );

    fs::write(&user, profile).unwrap();
    let invalid_user = cli(&home, &first, &["config", "check"]);
    assert!(!invalid_user.status.success());
    assert!(
        String::from_utf8_lossy(&invalid_user.stderr)
            .contains("requires a trusted worktree config")
    );
    fs::write(&user, "settings = config()").unwrap();

    let path = cli(&home, &first, &["config", "project-path"]);
    assert!(path.status.success(), "{path:?}");
    let project = std::path::PathBuf::from(String::from_utf8(path.stdout).unwrap().trim());
    fs::create_dir_all(project.parent().unwrap()).unwrap();
    fs::write(&project, profile).unwrap();
    let invalid_project = cli(
        &home,
        &first,
        &["--trust-workspace-config", "config", "check"],
    );
    assert!(!invalid_project.status.success());
    assert!(
        String::from_utf8_lossy(&invalid_project.stderr)
            .contains("requires a trusted worktree config")
    );
    fs::remove_file(project).unwrap();

    fs::write(
        first.join(".remeow/config.star"),
        profile.replace(r#"["."]"#, r#"["nested"]"#),
    )
    .unwrap();
    let invalid_worktree = cli(
        &home,
        &first,
        &["--trust-workspace-config", "config", "check"],
    );
    assert!(!invalid_worktree.status.success());
    assert!(
        String::from_utf8_lossy(&invalid_worktree.stderr)
            .contains("workspace opt-ins must be absolute")
    );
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
    fs::write(&outside, "palette = theme(colors = {\"accent\": \"red\"})").unwrap();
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
            "settings = config(theme = theme(colors = {\"unknown_role\": \"blue\"}))",
            "unknown_role",
        ),
        (
            "settings = config(theme = theme(colors = {\"accent\": \"fictional\"}))",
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
            "settings = config(keymap = keymap(bindings = {\"c x\": \"help\"}))",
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
        "settings = config(theme = theme(colors = {\"accent\": [\"#AABBCC\", \"magenta\"]}))",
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
    assert_eq!(terminal.backend().buffer()[(0, 1)].fg, Color::Magenta);
    app.configure(settings, true);
    terminal.draw(|frame| ui::draw(frame, &app)).unwrap();
    assert_eq!(
        terminal.backend().buffer()[(0, 1)].fg,
        Color::Rgb(170, 187, 204)
    );
}

#[test]
fn theme_presets_and_explicit_monochrome_preserve_focus_and_ascii_options() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("theme.star");
    fs::write(&path, r##"settings = config(theme = theme(preset = "light", color_mode = "never", ascii_glyphs = True, colors = {"accent": "#101010"}))"##).unwrap();
    let sources = Sources::new(
        Options {
            user_config: Some(path.clone()),
            ..Options::default()
        },
        temp.path(),
    )
    .unwrap();
    let settings = sources
        .load(temp.path(), &CancellationToken::new())
        .unwrap();
    assert_eq!(settings.theme.preset, remeow::config::ThemePreset::Light);
    assert!(settings.theme.ascii_glyphs);
    assert!(!settings.theme.colors_enabled(false, false));
    let mut app = App::new("workspace", 80, 20);
    app.configure(settings, true);
    let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
    terminal.draw(|frame| ui::draw(frame, &app)).unwrap();
    assert!(
        terminal
            .backend()
            .buffer()
            .content
            .iter()
            .all(|cell| cell.fg == Color::Reset && cell.bg == Color::Reset)
    );
    assert!(
        terminal.backend().buffer()[(0, 0)]
            .modifier
            .contains(ratatui::style::Modifier::BOLD)
    );
    for (depth, expected) in [
        ("ansi16", Color::LightRed),
        ("ansi256", Color::Indexed(196)),
        ("truecolor", Color::Rgb(255, 0, 0)),
    ] {
        fs::write(&path, format!(r##"settings = config(theme = theme(color_mode = "always", color_depth = "{depth}", colors = {{"accent": ["#FF0000", "196"]}}))"##)).unwrap();
        let source = Sources::new(
            Options {
                user_config: Some(path.clone()),
                ..Options::default()
            },
            temp.path(),
        )
        .unwrap();
        app.configure(
            source.load(temp.path(), &CancellationToken::new()).unwrap(),
            true,
        );
        terminal.draw(|frame| ui::draw(frame, &app)).unwrap();
        assert_eq!(terminal.backend().buffer()[(0, 1)].fg, expected);
    }
    let mut theme = remeow::config::Theme::default();
    assert!(!theme.colors_enabled(true, false));
    assert!(!theme.colors_enabled(false, true));
    theme.color_mode = remeow::config::ColorMode::Always;
    assert!(theme.colors_enabled(true, true));
}

#[test]
fn border_presets_and_custom_glyphs_apply_only_to_dialogs() {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

    let temp = TempDir::new().unwrap();
    let path = temp.path().join("theme.star");
    let custom = r#"{"top_left": "[", "top_right": "]", "bottom_left": "(", "bottom_right": ")", "horizontal_top": "-", "horizontal_bottom": "_", "vertical_left": "|", "vertical_right": "!"}"#;
    let mut workbench = std::collections::BTreeMap::new();
    for (expression, corner, edge) in [
        (r#""rounded""#, "╭", "│"),
        (r#""single""#, "┌", "│"),
        (r#""double""#, "╔", "║"),
        (r#""bold""#, "┏", "┃"),
        (r#""ascii""#, "+", "|"),
        (r#""hidden""#, " ", " "),
        (custom, "[", "|"),
    ] {
        fs::write(
            &path,
            format!("settings = config(theme = theme(border_style = {expression}))"),
        )
        .unwrap();
        let settings = Sources::new(
            Options {
                user_config: Some(path.clone()),
                ..Options::default()
            },
            temp.path(),
        )
        .unwrap()
        .load(temp.path(), &CancellationToken::new())
        .unwrap();
        for (width, height) in [(100, 25), (30, 10)] {
            let mut app = App::new("workspace", width, height);
            app.configure(settings.clone(), false);
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| ui::draw(frame, &app)).unwrap();
            let buffer = terminal.backend().buffer();
            assert_eq!(buffer[(0, 1)].symbol(), "w");
            assert_eq!(buffer[(0, 1)].fg, Color::Cyan);
            let expected = workbench
                .entry((width, height))
                .or_insert_with(|| buffer.clone());
            assert_eq!(
                buffer, expected,
                "popup preset must not change the workspace"
            );
            app.handle(Event::Key(KeyEvent::new(
                KeyCode::Char('?'),
                KeyModifiers::NONE,
            )));
            terminal.draw(|frame| ui::draw(frame, &app)).unwrap();
            let buffer = terminal.backend().buffer();
            let (x, y) = if width == 100 { (7, 1) } else { (0, 0) };
            assert_eq!(buffer[(x, y)].symbol(), corner, "{expression}");
            assert_eq!(buffer[(x, y + 1)].symbol(), edge, "{expression}");
        }
    }
    for invalid in ["\"wide\"", "\"界\"", "\"\\n\"", "\"\""] {
        let expression = custom.replace("\"[\"", invalid);
        fs::write(
            &path,
            format!("settings = config(theme = theme(border_style = {expression}))"),
        )
        .unwrap();
        let result = Sources::new(
            Options {
                user_config: Some(path.clone()),
                ..Options::default()
            },
            temp.path(),
        )
        .unwrap()
        .load(temp.path(), &CancellationToken::new());
        assert!(format!("{:#}", result.unwrap_err()).contains("single terminal-cell grapheme"));
    }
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

#[test]
fn external_overrides_share_a_git_project_and_isolate_namesakes_and_plain_directories() {
    let area = TempDir::new().unwrap();
    let home = area.path().join("config");
    let global = home.join("remeow/config.star");
    let first = area.path().join("one/review");
    let second = area.path().join("two/review");
    let plain = area.path().join("plain/review");
    let linked = area.path().join("linked");
    let git = |root: &Path, args: &[&str]| {
        let mut command = Command::new("git");
        for (name, _) in std::env::vars_os() {
            if name.as_encoded_bytes().starts_with(b"GIT_") {
                command.env_remove(name);
            }
        }
        let output = command
            .current_dir(root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args([
                "-c",
                "user.name=ReMeow Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "core.fsmonitor=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    fs::create_dir_all(global.parent().unwrap()).unwrap();
    fs::write(
        &global,
        "settings = config(theme = theme(colors = {\"text\": \"blue\"}))\n",
    )
    .unwrap();
    for root in [&first, &second] {
        fs::create_dir_all(root.join(".remeow")).unwrap();
        git(root, &["init", "--initial-branch=main"]);
    }
    fs::write(
        first.join(".remeow/config.star"),
        r#"
settings = config(
    theme = theme(colors = {"text": "green", "bar_text": "yellow"}, nerd_fonts = True),
    keymap = keymap(leader = ";"),
    command_profiles = [command_profile(id = "repo", purpose = "delivery", argv = ["cat"])],
)
"#,
    )
    .unwrap();
    git(&first, &["add", "--all"]);
    git(&first, &["commit", "-m", "fixture"]);
    git(
        &first,
        &["worktree", "add", "-b", "linked", linked.to_str().unwrap()],
    );
    fs::create_dir_all(&plain).unwrap();
    let path = |dir: &Path| {
        let output = cli(&home, dir, &["config", "project-path"]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        std::path::PathBuf::from(String::from_utf8(output.stdout).unwrap().trim())
    };
    let first_config = path(&first);
    assert_eq!(path(&linked), first_config);
    assert_eq!(path(&first.join(".remeow")), first_config);
    let second_config = path(&second);
    let plain_config = path(&plain);
    assert_ne!(first_config, second_config);
    assert_ne!(first_config, plain_config);
    assert_ne!(second_config, plain_config);

    for (overlay, leader, color) in [
        (&first_config, ",", "magenta"),
        (&second_config, ";", "red"),
        (&plain_config, "@", "cyan"),
    ] {
        fs::create_dir_all(overlay.parent().unwrap()).unwrap();
        fs::write(
            overlay.parent().unwrap().join("palette.star"),
            format!("palette = theme(colors = {{\"text\": \"{color}\"}}, nerd_fonts = False)\n"),
        )
        .unwrap();
        fs::write(overlay, format!(r#"
load("palette.star", "palette")
settings = config(
    theme = palette,
    keymap = keymap(leader = "{leader}"),
    command_profiles = [command_profile(id = "private", purpose = "delivery", argv = ["cat", "private-transport-secret"])],
)
"#)).unwrap();
    }
    let linked_config = json(&cli(&home, &linked, &["config", "show"]));
    assert_eq!(
        linked_config["theme"]["colors"]["text"]["foreground"]["color"],
        "Magenta"
    );
    assert_eq!(linked_config["keymap"]["leader"], ",");
    assert!(linked_config["command_profiles"].get("repo").is_none());
    assert_eq!(
        linked_config["command_profiles"]["private"]["layer"],
        "project"
    );
    let effective = cli(
        &home,
        &first,
        &[
            "--trust-workspace-config",
            "--leader",
            "@",
            "config",
            "show",
        ],
    );
    let settings = json(&effective);
    assert_eq!(
        settings["theme"]["colors"]["text"]["foreground"]["color"],
        "Magenta"
    );
    assert_eq!(
        settings["theme"]["colors"]["bar_text"]["foreground"]["color"],
        "Yellow"
    );
    assert_eq!(settings["theme"]["nerd_fonts"], false);
    assert_eq!(
        settings["provenance"]["theme.nerd_fonts"]["layer"],
        "project"
    );
    assert_eq!(settings["keymap"]["leader"], "@");
    assert_eq!(
        settings["provenance"]["theme.colors.text"]["layer"],
        "project"
    );
    assert_eq!(
        settings["provenance"]["theme.colors.bar_text"]["layer"],
        "worktree"
    );
    assert_eq!(settings["provenance"]["keymap.leader"]["layer"], "cli");
    assert!(
        settings["provenance"]["theme.colors.text"]["source"]
            .as_str()
            .unwrap()
            .ends_with(first_config.file_name().unwrap().to_str().unwrap())
    );
    assert!(
        !String::from_utf8(effective.stdout)
            .unwrap()
            .contains("private-transport-secret")
    );
    assert_eq!(
        json(&cli(&home, &second, &["config", "show"]))["theme"]["colors"]["text"]["foreground"]["color"],
        "Red"
    );
    assert_eq!(
        json(&cli(&home, &plain, &["config", "show"]))["theme"]["colors"]["text"]["foreground"]["color"],
        "Cyan"
    );

    fs::write(&plain_config, "settings = config(unknown_setting = True)\n").unwrap();
    let invalid = cli(&home, &plain, &["config", "check"]);
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("external project config"));
    assert_eq!(path(&plain), plain_config);
    assert!(cli(&home, &first, &["config", "check"]).status.success());
}

#[test]
fn named_themes_are_embedded_and_custom_variants_can_be_selected() {
    let temp = TempDir::new().unwrap();
    let user = temp.path().join("theme.star");
    let options = Options {
        user_config: Some(user.clone()),
        ..Options::default()
    };
    fs::write(&user, "settings = config(theme = theme(scheme = 'catppuccin-mocha', nerd_fonts = True, border_style = 'double'))").unwrap();
    let source = Sources::new(options.clone(), temp.path()).unwrap();
    let settings = source.load(temp.path(), &CancellationToken::new()).unwrap();
    assert_eq!(settings.themes.len(), 29);
    assert_eq!(settings.theme.scheme.as_deref(), Some("catppuccin-mocha"));
    assert_eq!(
        settings.theme.color(ThemeRole::Background).color,
        Color::Rgb(30, 30, 46)
    );
    assert!(settings.theme.nerd_fonts);
    assert_eq!(
        settings.theme.color(ThemeRole::SyntaxMacro),
        settings.theme.color(ThemeRole::SyntaxKeyword)
    );
    assert_eq!(settings.redacted()["theme"]["border_style"], "double");
    fs::write(&user, r##"settings = config(themes = [theme_variant(id = "custom", family = "Local", name = "Custom", dark = False, palette = {"background": "#ffffff", "syntax_function": "blue"})], theme = theme(scheme = "custom"))"##).unwrap();
    let settings = source.load(temp.path(), &CancellationToken::new()).unwrap();
    assert_eq!(settings.themes.len(), 30);
    assert_eq!(
        settings.theme.color(ThemeRole::SyntaxFunction).color,
        Color::Blue
    );
    assert_eq!(settings.theme.scheme.as_deref(), Some("custom"));
    let workspace = temp.path().canonicalize().unwrap();
    let overlay = workspace.join(".remeow/config.star");
    fs::create_dir(overlay.parent().unwrap()).unwrap();
    fs::write(&overlay, r#"settings = config(themes = [theme_variant(id = "custom", family = "Project", name = "Custom", dark = True, palette = {"syntax_function": "red"})])"#).unwrap();
    let trusted = Sources::new(
        Options {
            trust_workspace_config: true,
            ..options
        },
        &workspace,
    )
    .unwrap();
    let settings = trusted.load(&workspace, &CancellationToken::new()).unwrap();
    assert_eq!(
        settings.theme.color(ThemeRole::SyntaxFunction).color,
        Color::Red
    );
    fs::write(
        &overlay,
        r#"settings = config(themes = [theme_variant(id = "custom", enabled = False)])"#,
    )
    .unwrap();
    assert!(trusted.load(&workspace, &CancellationToken::new()).is_err());
    fs::write(
        &user,
        "settings = config(theme = theme(scheme = 'missing'))",
    )
    .unwrap();
    assert!(source.load(temp.path(), &CancellationToken::new()).is_err());
}

#[test]
fn profile_executables_resolve_beside_their_config_without_escaping() {
    let temp = TempDir::new().unwrap();
    let home = temp.path().join("home");
    let workspace = temp.path().canonicalize().unwrap().join("work");
    let overlay = workspace.join(".remeow/config.star");
    fs::create_dir_all(overlay.parent().unwrap().join("bin")).unwrap();
    let script = workspace.join(".remeow/bin/tool.sh");
    fs::write(&script, "#!/bin/sh\n").unwrap();
    fs::write(workspace.join("outside.sh"), "#!/bin/sh\n").unwrap();
    let declare = |name: &str| {
        fs::write(
            &overlay,
            format!(
                "settings = config(command_profiles = [command_profile(id = 'tool', purpose = 'delivery', argv = ['{name}', './kept'])])"
            ),
        )
        .unwrap();
    };
    declare("./bin/tool.sh");
    let source = Sources::new(
        Options {
            user_config: None,
            trust_workspace_config: true,
            ..Options::default()
        },
        &workspace,
    )
    .unwrap();
    let settings = source.load(&workspace, &CancellationToken::new()).unwrap();
    let argv = &settings.command_profiles["tool"].value.argv;
    assert_eq!(Path::new(&argv[0]), script.canonicalize().unwrap());
    assert_eq!(argv[1], "./kept");

    for (name, message) in [
        ("./../outside.sh", "escapes its config directory"),
        ("./missing.sh", "beside its config"),
    ] {
        declare(name);
        let output = cli(
            &home,
            &workspace,
            &["--trust-workspace-config", "config", "check"],
        );
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn repository_config_is_portable_and_wakes_every_configured_agent() {
    let home = TempDir::new().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let shown = json(&cli(
        home.path(),
        root,
        &["--trust-workspace-config", "config", "show"],
    ));
    for agent in ["codex", "claude", "agy", "pi"] {
        assert_eq!(shown["adapters"][agent]["layer"], "worktree");
        assert_eq!(
            shown["command_profiles"][format!("{agent}-wake")]["layer"],
            "worktree"
        );
    }
    for entry in fs::read_dir(root.join(".remeow")).unwrap() {
        let path = entry.unwrap().path();
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            !text.contains("/Users/") && !text.contains("/home/"),
            "{} contains a personal path",
            path.display()
        );
    }
}

#[test]
fn remembered_trust_is_shared_by_worktrees_and_bound_to_every_file() {
    let temp = TempDir::new().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let (home, state) = (base.join("home"), base.join("state"));
    let (root, linked) = (base.join("repo"), base.join("linked"));
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(["-c", "user.name=F", "-c", "user.email=f@example.invalid"])
            .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
            .args(args)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    fs::create_dir_all(root.join(".remeow")).unwrap();
    git(&["init", "--initial-branch=main"]);
    fs::write(root.join(".remeow/tool.sh"), "#!/bin/sh\n").unwrap();
    fs::write(
        root.join(".remeow/config.star"),
        "settings = config(mouse_capture = False, command_profiles = [command_profile(id = 'tool', purpose = 'delivery', argv = ['./tool.sh', '\\x1b[2J'])])\n",
    )
    .unwrap();
    git(&["add", "--all"]);
    git(&["commit", "-m", "config"]);
    git(&["worktree", "add", "-b", "other", linked.to_str().unwrap()]);
    let run = |directory: &Path, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_remeow"))
            .env("XDG_CONFIG_HOME", &home)
            .env("XDG_STATE_HOME", &state)
            .current_dir(directory)
            .args(args)
            .output()
            .unwrap()
    };
    let loaded = |directory: &Path| {
        let output = run(directory, &["config", "show"]);
        let value = json(&output);
        let applied = value["mouse"]["capture"] == false;
        let noticed = String::from_utf8_lossy(&output.stderr).contains("remeow config trust");
        assert_ne!(applied, noticed);
        applied
    };
    assert!(!loaded(&root));
    assert!(!state.join("remeow/workspace-trust").exists());

    let trusted = run(&root, &["config", "trust"]);
    assert!(trusted.status.success(), "{trusted:?}");
    let text = String::from_utf8(trusted.stdout).unwrap();
    assert!(text.contains("profile tool: ./tool.sh"));
    assert!(!text.contains('\x1b'));
    assert!(loaded(&root) && loaded(&linked));

    // A bundled script counts even though the config itself is unchanged.
    fs::write(linked.join(".remeow/tool.sh"), "#!/bin/sh\nexit 1\n").unwrap();
    assert!(loaded(&root) && !loaded(&linked));
    let text = String::from_utf8(run(&linked, &["config", "trust"]).stdout).unwrap();
    assert!(text.contains("Changed since") && text.contains("  tool.sh\n"));
    assert!(!text.contains("  config.star\n"));
    assert!(
        loaded(&root) && loaded(&linked),
        "both versions stay trusted"
    );

    fs::write(root.join(".remeow/added.star"), "value = 1\n").unwrap();
    assert!(!loaded(&root));
    fs::remove_file(root.join(".remeow/added.star")).unwrap();
    assert!(loaded(&root));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/bin/sh", root.join(".remeow/link")).unwrap();
        assert!(!loaded(&root));
        assert!(!run(&root, &["config", "trust"]).status.success());
        fs::remove_file(root.join(".remeow/link")).unwrap();
    }
    assert!(run(&linked, &["config", "untrust"]).status.success());
    assert!(!loaded(&root) && !loaded(&linked));
}

#[test]
#[cfg(unix)]
fn a_changed_script_withdraws_a_remembered_agent_config() {
    use std::os::unix::fs::PermissionsExt as _;

    let temp = TempDir::new().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("repo");
    fs::create_dir_all(root.join(".remeow")).unwrap();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root)
            .status()
            .unwrap()
            .success()
    );
    let script = root.join(".remeow/launch.sh");
    fs::write(&script, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    // The module is read only when an operation is prepared.
    fs::write(
        root.join(".remeow/agent.star"),
        "api_version = 1\ndef launch(request, context):\n    return {'profile': 'start', 'timeout_ms': 1000}\n",
    )
    .unwrap();
    fs::write(
        root.join(".remeow/config.star"),
        "settings = config(command_profiles = [command_profile(id = 'start', purpose = 'launch', target_kind = 'workspace', argv = ['./launch.sh', '{target.path}'])], adapters = [adapter(id = 'sample', module = 'agent.star', agents = {'sample': {'provider': 'sample', 'models': ['default']}}, lifecycle = {'launch': 'launch', 'profiles': ['start']})])\n",
    )
    .unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_remeow"))
            .env("XDG_CONFIG_HOME", base.join("home"))
            .env("XDG_STATE_HOME", base.join("state"))
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap()
    };
    let launch = ["adapter", "launch", "sample"];
    assert!(!run(&launch).status.success());
    assert!(run(&["config", "trust"]).status.success());
    let preview = run(&launch);
    assert!(preview.status.success(), "{preview:?}");
    fs::write(&script, "#!/bin/sh\nexit 1\n").unwrap();
    assert!(!run(&launch).status.success());
}

#[test]
fn a_remembered_key_set_yields_to_the_configuration_and_the_command_line() {
    use remeow::config::KeySet;
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("config.star");
    let load = |options: Options| {
        Sources::new(options, temp.path())
            .unwrap()
            .load(temp.path(), &CancellationToken::new())
            .unwrap()
    };
    fs::write(&path, "settings = config()\n").unwrap();
    let options = Options {
        user_config: Some(path.clone()),
        remembered: remeow::config::Remembered {
            keys: Some(KeySet::Vim),
            ..Default::default()
        },
        ..Options::default()
    };
    let settings = load(options.clone());
    assert_eq!(settings.keymap.keys, KeySet::Vim);
    assert_eq!(settings.provenance["keymap.keys"].layer, "remembered");
    fs::write(
        &path,
        "settings = config(keymap = keymap(keys = \"classic\"))\n",
    )
    .unwrap();
    assert_eq!(load(options.clone()).keymap.keys, KeySet::Classic);
    let options = Options {
        keys: Some(KeySet::Vim),
        ..options
    };
    assert_eq!(load(options).keymap.keys, KeySet::Vim);
}

#[test]
fn bindings_can_apply_to_one_key_set() {
    use remeow::config::KeySet;
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("config.star");
    fs::write(
        &path,
        r#"
settings = config(keymap = keymap(
    bindings = {"F6": "refresh", "F8": "refresh"},
    vim = {"F6": "help", "s": None},
    classic = {"g": "refresh", "Shift-F6": "close"},
))
"#,
    )
    .unwrap();
    let load = |keys| {
        Sources::new(
            Options {
                user_config: Some(path.clone()),
                keys: Some(keys),
                ..Options::default()
            },
            temp.path(),
        )
        .unwrap()
        .load(temp.path(), &CancellationToken::new())
        .unwrap()
        .redacted()
    };
    let vim = load(KeySet::Vim)["keymap"]["bindings"].clone();
    assert_eq!(vim["F6"], "help");
    assert_eq!(vim["F8"], "refresh");
    assert!(vim.get("s").is_none() && vim.get("g").is_none());
    let classic = load(KeySet::Classic)["keymap"]["bindings"].clone();
    assert_eq!(classic["F6"], "refresh");
    assert_eq!(classic["g"], "refresh");
    assert_eq!(classic["Shift-F6"], "close");
}
