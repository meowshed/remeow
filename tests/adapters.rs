// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use serde_json::{Value, json};
use tempfile::TempDir;

const PREPARE: &str = r#"
load("format.star", "format_packet")
api_version = 1

def prepare(packet, context):
    targets = [target for target in context["targets"] if target["id"] == "picked"]
    if not targets:
        fail("picked target missing")
    return {"steps": [{
        "kind": "run_profile",
        "label": "Send selected packet",
        "target": targets[0]["id"],
        "profile": "mock",
        "args": {"tag": 7},
        "stdin": format_packet(packet),
        "timeout_ms": 5000,
    }]}
"#;

struct Fixture {
    temp: TempDir,
    executable: PathBuf,
    config: PathBuf,
    module: PathBuf,
    targets: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let executable = temp.path().join("mock");
        let config = temp.path().join("config.star");
        let module = temp.path().join("prepare.star");
        let targets = temp.path().join("targets.json");
        let fixture = Self {
            temp,
            executable,
            config,
            module,
            targets,
        };
        fixture.profile("{target.address}");
        fixture.program("printf '%s\\n' \"$@\"; /bin/cat");
        fixture.addresses("chosen recipient");
        fs::write(&fixture.module, PREPARE).unwrap();
        fs::write(
            fixture.temp.path().join("format.star"),
            "def format_packet(packet):\n    return packet['content']['instruction']\n",
        )
        .unwrap();
        fixture
    }

    fn program(&self, script: &str) {
        fs::write(&self.executable, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&self.executable, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn profile(&self, field: &str) {
        let executable = self.executable.to_str().unwrap();
        fs::write(
            &self.config,
            format!(
                r#"
settings = config(
    command_profiles = [command_profile(
        id = "mock",
        purpose = "delivery",
        target_kind = "mock",
        parameters = {{"tag": "u16"}},
        argv = [{executable:?}, {field:?}, "{{arg.tag}}"],
        env_allow = ["REMEOW_ADAPTER_TEST_VALUE"],
    )],
    adapters = [adapter(id = "route", module = "prepare.star", profiles = ["mock"])],
)
"#
            ),
        )
        .unwrap();
    }

    fn addresses(&self, address: &str) {
        self.write_targets(json!([
            {"id":"ignored","kind":"mock","fields":{"address":"other"}},
            {"id":"picked","kind":"mock","fields":{"address":address}},
        ]));
    }

    fn write_targets(&self, value: Value) {
        fs::write(&self.targets, value.to_string()).unwrap();
    }

    fn command(&self, action: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
        command
            .current_dir(self.temp.path())
            .env("REMEOW_ADAPTER_TEST_VALUE", "hidden environment value")
            .args([
                "--config",
                self.config.to_str().unwrap(),
                "adapter",
                action,
                "route",
                "--packet",
            ])
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/packets/task.json"))
            .arg("--targets")
            .arg(&self.targets);
        command
    }

    fn preview(&self) -> Value {
        parse(self.command("preview").output().unwrap())
    }

    fn execute(&self, preview: &Value) -> Output {
        self.command("execute")
            .arg("--approve")
            .arg(preview["approval"].as_str().unwrap())
            .output()
            .unwrap()
    }
}

fn parse(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn error(output: Output, expected: &str) {
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(expected), "{stderr}");
}

#[test]
fn routes_formats_and_delivers_only_the_approved_plan() {
    let fixture = Fixture::new();
    let preview = fixture.preview();
    assert_eq!(preview, fixture.preview());
    assert_eq!(preview["steps"][0]["recipient"]["id"], "picked");
    assert_eq!(
        preview["steps"][0]["operation"]["args"],
        json!(["chosen recipient", "7"])
    );
    assert_eq!(
        preview["steps"][0]["payload_bytes"],
        preview["steps"][0]["payload"].as_str().unwrap().len()
    );
    assert!(!preview.to_string().contains("hidden environment value"));

    let execution = parse(fixture.execute(&preview));
    assert_eq!(
        execution["receipts"][0]["outcome"]["kind"],
        "process_exited"
    );
    let received = format!(
        "chosen recipient\n7\n{}",
        preview["steps"][0]["payload"].as_str().unwrap()
    );
    assert_eq!(execution["receipts"][0]["outcome"]["stdout"], received);
}

#[test]
fn changed_recipients_imports_profiles_environment_and_executables_invalidate_approval() {
    let fixture = Fixture::new();
    let preview = fixture.preview();
    fixture.addresses("changed");
    error(fixture.execute(&preview), "plan changed");
    fixture.addresses("chosen recipient");
    let helper = fixture.temp.path().join("format.star");
    let original = fs::read_to_string(&helper).unwrap();
    fs::write(&helper, format!("# changes the imported bytes\n{original}")).unwrap();
    error(fixture.execute(&preview), "plan changed");
    fs::write(&helper, original).unwrap();

    let mut command = fixture.command("execute");
    command
        .env("REMEOW_ADAPTER_TEST_VALUE", "different")
        .arg("--approve")
        .arg(preview["approval"].as_str().unwrap());
    error(command.output().unwrap(), "plan changed");
    let config = fs::read_to_string(&fixture.config).unwrap();
    fs::write(
        &fixture.config,
        config.replace(r#""{arg.tag}""#, r#""fixed", "{arg.tag}""#),
    )
    .unwrap();
    error(fixture.execute(&preview), "plan changed");
    fs::write(&fixture.config, config).unwrap();
    fixture.program("printf changed; /bin/cat");
    error(fixture.execute(&preview), "plan changed");
}

#[test]
fn rejects_missing_targets_bad_parameters_import_escapes_and_large_payloads() {
    let fixture = Fixture::new();
    fixture.write_targets(json!([]));
    error(
        fixture.command("preview").output().unwrap(),
        "picked target missing",
    );
    fixture.addresses("--replace-recipient");
    error(
        fixture.command("preview").output().unwrap(),
        "cannot introduce an option",
    );
    fixture.addresses("chosen recipient");
    fs::write(
        &fixture.module,
        PREPARE.replace("\"tag\": 7", "\"tag\": 70000"),
    )
    .unwrap();
    error(
        fixture.command("preview").output().unwrap(),
        "profile parameter",
    );
    fs::write(
        &fixture.module,
        PREPARE.replace("format.star", "../format.star"),
    )
    .unwrap();
    error(
        fixture.command("preview").output().unwrap(),
        "no parent components",
    );
    fs::write(
        &fixture.module,
        PREPARE.replace("format_packet(packet)", "\"x\" * 200000"),
    )
    .unwrap();
    error(
        fixture.command("preview").output().unwrap(),
        "payload exceeds",
    );
}

#[test]
fn bounds_transports_and_reports_the_step_on_failure() {
    let fixture = Fixture::new();
    fs::write(&fixture.module, PREPARE.replace("5000", "50")).unwrap();
    fixture.program("exec /bin/sleep 3");
    let output = fixture.execute(&fixture.preview());
    assert!(!output.status.success());
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["failure"]["step"], 1);
    assert!(
        result["failure"]["message"]
            .as_str()
            .unwrap()
            .contains("timed out")
    );
    assert_eq!(result["receipts"], json!([]));

    fs::write(&fixture.module, PREPARE).unwrap();
    fixture.program("exec /usr/bin/yes output");
    let output = fixture.execute(&fixture.preview());
    assert!(!output.status.success());
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        result["failure"]["message"]
            .as_str()
            .unwrap()
            .contains("output exceeds")
    );
}

#[test]
fn publishes_new_files_and_keeps_untrusted_workspace_scripts_inactive() {
    let fixture = Fixture::new();
    let path = fixture.temp.path().join("result.json");
    fixture.write_targets(json!([{"id":"export","kind":"file","fields":{"path":path}}]));
    let overlay = fixture.temp.path().join(".remeow");
    fs::create_dir(&overlay).unwrap();
    fs::write(
        overlay.join("config.star"),
        "settings = config(adapters=[adapter(id=\"route\", module=\"file.star\")])\n",
    )
    .unwrap();
    fs::write(
        overlay.join("file.star"),
        include_str!("../examples/adapters/file.star"),
    )
    .unwrap();
    error(
        fixture.command("preview").output().unwrap(),
        "picked target missing",
    );
    let preview = parse(
        fixture
            .command("preview")
            .arg("--trust-workspace-config")
            .output()
            .unwrap(),
    );
    assert!(!path.exists());
    let approved = preview["approval"].as_str().unwrap();
    let output = fixture
        .command("execute")
        .args(["--trust-workspace-config", "--approve", approved])
        .output()
        .unwrap();
    let result = parse(output);
    assert_eq!(result["receipts"][0]["outcome"]["kind"], "file_published");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        preview["steps"][0]["payload"].as_str().unwrap()
    );
    let output = fixture
        .command("execute")
        .args(["--trust-workspace-config", "--approve", approved])
        .output()
        .unwrap();
    error(output, "already exists");
}

#[test]
fn stops_after_a_failed_step_and_preserves_receipts_in_order() {
    let fixture = Fixture::new();
    let first = fixture.temp.path().join("first");
    let last = fixture.temp.path().join("last");
    fixture.write_targets(json!([
        {"id":"first","kind":"file","fields":{"path":first}},
        {"id":"picked","kind":"mock","fields":{"address":"test"}},
        {"id":"last","kind":"file","fields":{"path":last}},
    ]));
    fs::write(&fixture.module, r#"
api_version = 1
def prepare(packet, context):
    return {"steps": [
        {"kind": "publish_file", "target": "first", "label": "First", "payload": "published"},
        {"kind": "run_profile", "target": "picked", "label": "Second", "profile": "mock", "args": {"tag": 7}, "stdin": "payload"},
        {"kind": "publish_file", "target": "last", "label": "Last", "payload": "skipped"},
    ]}
"#).unwrap();
    fixture.program("/bin/cat >/dev/null; exit 5");
    let result = fixture.execute(&fixture.preview());
    assert!(!result.status.success());
    let json: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(json["receipts"][0]["step"], 1);
    assert_eq!(json["failure"]["step"], 2);
    assert_eq!(fs::read_to_string(first).unwrap(), "published");
    assert!(!last.exists());
}

#[test]
fn rex_example_rejects_host_aliases_and_partial_target_ids() {
    let fixture = Fixture::new();
    fs::write(
        &fixture.module,
        include_str!("../examples/adapters/rex.star"),
    )
    .unwrap();
    fixture.write_targets(json!([{"id":"rex","kind":"rex","fields":{
        "server":"local", "session":"current", "block":"focused",
    }}]));
    error(
        fixture.command("preview").output().unwrap(),
        "explicit local Rex Unix address",
    );
    fixture.write_targets(json!([{"id":"rex","kind":"rex","fields":{
        "server":"unix:///tmp/rex.sock", "session":"current", "block":"focused",
    }}]));
    error(
        fixture.command("preview").output().unwrap(),
        "full Rex session and block IDs",
    );
}

#[test]
fn lifecycle_previews_discovery_and_launch_and_validates_the_returned_instance() {
    let temp = TempDir::new().unwrap();
    let area = temp.path().canonicalize().unwrap();
    let root = area.join("worktree");
    fs::create_dir(&root).unwrap();
    assert!(
        Command::new("git")
            .current_dir(&root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["init", "--initial-branch=main"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let config = area.join("config.star");
    let script = area.join("fixture.sh");
    let output = area.join("output.json");
    let discovery = area.join("discovery.json");
    let log = area.join("processed");
    let wake_log = area.join("wake-log");
    let wake = area.join("wake.sh");
    let other_output = area.join("other.json");
    let data = area.join("state");
    fs::write(
        &wake,
        "#!/bin/sh
set -eu
printf '%s %s %s\n' \"$1\" \"$2\" \"$3\" >> \"$4\"
",
    )
    .unwrap();
    fs::set_permissions(&wake, fs::Permissions::from_mode(0o700)).unwrap();
    let observed = json!({
        "version":1,"adapter":"external","provider":"pi","instance":"fixture-instance",
        "label":"Fixture agent","workspace":root,
        "target":{"id":"fixture-agent","kind":"terminal","fields":{"name":"fixture-host"}}
    });
    let mut other = observed.clone();
    other["adapter"] = json!("manual");
    other["provider"] = json!("claude");
    fs::write(&other_output, other.to_string()).unwrap();
    fs::write(&output, observed.to_string()).unwrap();
    fs::write(&discovery, json!([observed]).to_string()).unwrap();
    fs::write(
        &script,
        "#!/bin/sh\nset -eu\nprintf '%s\\n' \"$3\" >> \"$4\"\nexec /bin/cat \"$2\"\n",
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(
        area.join("agents.star"),
        r#"
api_version = 1

def prepare(packet, context):
    return {"steps": [{
        "kind": "publish_file",
        "label": "Write reviewer packet",
        "target": context["targets"][0]["id"],
        "payload": packet["content"]["instruction"],
    }]}

def locate(request, context):
    return {"profile": "find"}

def launch(request, context):
    profile = "start" if request["adapter"] == "external" else "other-start"
    return {"profile": profile, "args": {"model": request["model"] or "default"}}
"#,
    )
    .unwrap();
    fs::write(&config, format!(r#"
settings = config(
    agent_defaults = {{"adapter": "external", "agent": "console", "model": "pi/quick"}},
    command_profiles = [
        command_profile(id = "find", purpose = "discover", target_kind = "workspace",
            argv = [{script:?}, "{{target.path}}", {discovery:?}, "discover", {log:?}]),
        command_profile(id = "start", purpose = "launch", target_kind = "workspace",
            parameters = {{"model": "token"}},
            argv = [{script:?}, "{{target.path}}", {output:?}, "{{arg.model}}", {log:?}]),
        command_profile(id = "other-start", purpose = "launch", target_kind = "workspace",
            parameters = {{"model": "token"}},
            argv = [{script:?}, "{{target.path}}", {other_output:?}, "{{arg.model}}", {log:?}]),
        command_profile(id = "chat-wake", purpose = "wake", target_kind = "terminal",
            parameters = {{"delivery": "token"}},
            argv = [{wake:?}, "chat", "{{target.name}}", "{{arg.delivery}}", {wake_log:?}]),
        command_profile(id = "review-wake", purpose = "wake", target_kind = "terminal",
            parameters = {{"delivery": "token"}},
            argv = [{wake:?}, "review", "{{target.name}}", "{{arg.delivery}}", {wake_log:?}]),
    ],
    adapters = [
        adapter(id = "external", module = "agents.star", agents = {{"console": {{
            "provider": "pi", "models": ["pi/quick", "pi/slow"],
        }}}}, lifecycle = {{"discover": "locate", "launch": "launch", "profiles": ["find", "start"], "chat_wake_profile": "chat-wake", "review_wake_profile": "review-wake"}}),
        adapter(id = "manual", module = "agents.star", agents = {{"console": {{"provider": "claude"}}}},
            lifecycle = {{"launch": "launch", "profiles": ["other-start"]}}),
    ],
)
"#, script = script.to_str().unwrap(), output = output.to_str().unwrap(),
        discovery = discovery.to_str().unwrap(), log = log.to_str().unwrap())).unwrap();
    let invoke = |group: &str, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_remeow"))
            .current_dir(&root)
            .env("XDG_CONFIG_HOME", area.join("home"))
            .env("XDG_STATE_HOME", &data)
            .args(["--config"])
            .arg(&config)
            .arg(group)
            .args(args)
            .output()
            .unwrap()
    };
    let cli = |args: &[&str]| invoke("adapter", args);
    let catalogue = parse(cli(&["list"]));
    assert_eq!(catalogue["adapters"][0]["discover"], true);
    assert_eq!(catalogue["adapters"][1]["discover"], false);
    assert_eq!(catalogue["defaults"]["model"], "pi/quick");
    let missing = cli(&["discover", "manual"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("explicit target"));
    let preview = parse(cli(&["launch"]));
    assert_eq!(preview["agent"], "console");
    assert_eq!(preview["model"], "pi/quick");
    assert!(!log.exists());
    let wrong_model = cli(&["launch", "--model", "unknown"]);
    assert!(!wrong_model.status.success());
    let changed = cli(&[
        "launch",
        "--model",
        "pi/slow",
        "--approve",
        preview["approval"].as_str().unwrap(),
    ]);
    assert!(!changed.status.success());
    assert!(!log.exists());
    let receipt = parse(cli(&[
        "launch",
        "--approve",
        preview["approval"].as_str().unwrap(),
    ]));
    assert_eq!(receipt["observations"], json!([observed]));
    let discover = parse(cli(&["discover", "external"]));
    let receipt = parse(cli(&[
        "discover",
        "external",
        "--approve",
        discover["approval"].as_str().unwrap(),
    ]));
    assert_eq!(receipt["observations"], json!([observed]));
    assert_eq!(fs::read_to_string(&log).unwrap(), "pi/quick\ndiscover\n");

    let manual = parse(cli(&["launch", "manual"]));
    assert!(manual["model"].is_null());
    let receipt = parse(cli(&[
        "launch",
        "manual",
        "--approve",
        manual["approval"].as_str().unwrap(),
    ]));
    assert_eq!(receipt["observations"], json!([other]));
    assert!(
        !cli(&["launch", "manual", "--model", "custom"])
            .status
            .success()
    );

    use remeow::{
        agent::Observation,
        store::{DEFAULT_SESSION, GENERAL_THREAD, MessageDraft, Retention, Store},
        vcs::{VcsBackend, git::GitBackend},
    };
    let workspace = GitBackend.discover(&root).unwrap().unwrap();
    let baseline = GitBackend.resolve_base(&workspace, "HEAD").unwrap();
    let mut store = Store::open_in(&data.join("remeow"), &workspace, Retention::default()).unwrap();
    store.open_session(DEFAULT_SESSION, &baseline).unwrap();
    let parsed = Observation::read(observed.to_string().as_bytes()).unwrap();
    let bound = store.connect_agent(DEFAULT_SESSION, &parsed).unwrap();
    let chat = store
        .send_message(
            DEFAULT_SESSION,
            &bound,
            GENERAL_THREAD,
            &MessageDraft {
                body: "Fixture chat".into(),
                reply_to: None,
                delivery_id: None,
            },
        )
        .unwrap();
    let review_plan = parse(invoke(
        "handoff",
        &["--json", "preview", "--goal", "Fixture review"],
    ));
    let review = parse(invoke(
        "handoff",
        &[
            "--json",
            "send",
            "--goal",
            "Fixture review",
            "--approve",
            review_plan["approval"].as_str().unwrap(),
        ],
    ));
    let packet = review["receipt"]["packet_id"].as_str().unwrap();
    let id = bound.id.to_string();
    for delivery in [chat.delivery_id.as_str(), packet] {
        let response = parse(cli(&[
            "wake",
            delivery,
            "--binding",
            &id,
            "--observed",
            output.to_str().unwrap(),
        ]));
        assert_eq!(response["status"], "wake_requested");
        assert_eq!(response["delivery_id"], delivery);
    }
    assert_eq!(
        fs::read_to_string(&wake_log).unwrap(),
        format!(
            "chat fixture-host {}\nreview fixture-host {}\n",
            chat.delivery_id, packet
        )
    );
    assert!(
        !store
            .retry_message(DEFAULT_SESSION, chat.message_id)
            .unwrap()
            .acknowledged
    );
    assert!(
        !store
            .queued_handoff(DEFAULT_SESSION, packet)
            .unwrap()
            .unwrap()
            .acknowledged
    );
    assert!(
        !cli(&[
            "wake",
            &chat.delivery_id,
            "--binding",
            &id,
            "--observed",
            other_output.to_str().unwrap()
        ])
        .status
        .success()
    );

    let mut invalid = observed;
    invalid["provider"] = json!("unknown");
    fs::write(&output, invalid.to_string()).unwrap();
    let mismatch = cli(&["launch", "--approve", preview["approval"].as_str().unwrap()]);
    assert!(!mismatch.status.success());
    assert!(String::from_utf8_lossy(&mismatch.stderr).contains("undeclared provider"));
}
