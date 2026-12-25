// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

pub const BLOCK: &str = "block:12345678-1234-4234-8234-123456789abc";
const SESSION: &str = "session:12345678-1234-4234-8234-123456789abc";
const WINDOW: &str = "window:12345678-1234-4234-8234-123456789abc";

pub fn install(base: &Path) {
    let bin = base.join("bin");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(base.join("state")).unwrap();
    for name in ["rex", "ps"] {
        let path = bin.join(name);
        fs::write(&path, include_str!("rex_native.py")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    fs::write(base.join("state/rex-native.json"), json!({
        "server":"unix:///fixture/rex.sock", "instance":"12345678-1234-4234-8234-123456789abc",
        "block":BLOCK, "window":WINDOW, "session":SESSION, "pid":null, "started":"fixture-original-start"
    }).to_string()).unwrap();
}

pub fn configure(command: &mut Command, base: &Path) {
    command.env_remove("REX_BLOCK");
    if base.join("state/rex-native.json").exists() {
        let mut paths = vec![base.join("bin")];
        paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
        command
            .env("PATH", std::env::join_paths(paths).unwrap())
            .env("REX_BLOCK", BLOCK);
    }
}

pub fn update(base: &Path, change: impl FnOnce(&mut Value)) {
    let path = base.join("state/rex-native.json");
    let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    change(&mut value);
    fs::write(path, value.to_string()).unwrap();
}

pub fn focused(base: &Path) -> Vec<Value> {
    fs::read_to_string(base.join("state/focus.log"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}
