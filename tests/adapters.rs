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
