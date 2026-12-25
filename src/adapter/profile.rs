// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{OperationPreview, Target};
use crate::config::{CommandProfile, Entry, Parameter};

pub(super) struct Profile {
    id: String,
    pub executable: PathBuf,
    executable_identity: String,
    pub args: Vec<String>,
    pub environment: BTreeMap<String, Option<OsString>>,
    pub cwd: PathBuf,
    pub timeout_ms: u32,
    declaration: Value,
}

impl Profile {
    pub(super) fn executable_identity(&self) -> &str {
        &self.executable_identity
    }

    pub(super) fn resolve(
        id: &str,
        entry: &Entry<CommandProfile>,
        target: &Target,
        arguments: BTreeMap<String, Value>,
        timeout_ms: u32,
        workspace: &Path,
        cancel: &CancellationToken,
    ) -> Result<Self> {
        entry.origin.verify()?;
        let profile = &entry.value;
        ensure!(
            profile.target_kind.as_deref() == Some(target.kind.as_str()),
            "profile {id:?} does not authorize target kind {:?}",
            target.kind
        );
        ensure!(
            (1..=30_000).contains(&timeout_ms),
            "profile timeout must be between 1 and 30000 ms"
        );
        let executable = resolve_executable(&profile.argv[0])?;
        ensure!(
            arguments.len() == profile.parameters.len(),
            "profile received the wrong parameter set"
        );
        let mut values = BTreeMap::new();
        for (name, parameter) in &profile.parameters {
            let value = arguments
                .get(name)
                .with_context(|| format!("missing profile parameter {name:?}"))?;
            values.insert(
                name.as_str(),
                argument(*parameter, value)
                    .with_context(|| format!("profile parameter {name:?}"))?,
            );
        }
        let mut used = BTreeSet::new();
        let mut has_address = false;
        let mut args = Vec::new();
        for item in &profile.argv[1..] {
            let value = if let Some(key) = placeholder(item, "target.") {
                has_address = true;
                let value = target
                    .fields
                    .get(key)
                    .with_context(|| format!("missing target field {key:?}"))?;
                checked_argument(value)?.to_owned()
            } else if let Some(key) = placeholder(item, "arg.") {
                used.insert(key);
                values
                    .get(key)
                    .with_context(|| format!("undeclared argv parameter {key:?}"))?
                    .clone()
            } else {
                ensure!(
                    !item.contains("{target.") && !item.contains("{arg."),
                    "argv placeholders must occupy a full argument"
                );
                item.clone()
            };
            ensure!(value.len() <= 4096, "profile argument exceeds 4096 bytes");
            args.push(value);
        }
        ensure!(
            used.len() == values.len(),
            "profile declares unused dynamic parameters"
        );
        ensure!(
            has_address
                || target.kind == "clipboard"
                || profile.purpose == crate::config::Purpose::VcsRead,
            "profile argv must use a concrete target field"
        );
        let environment = profile
            .env_allow
            .iter()
            .map(|name| (name.clone(), env::var_os(name)))
            .chain(
                profile
                    .env_set
                    .iter()
                    .map(|(name, value)| (name.clone(), Some(value.into()))),
            )
            .collect();
        let declaration = json!({"profile": profile, "origin": entry.origin.source.as_ref().map(|path| path.as_os_str())});
        Ok(Self {
            id: id.into(),
            executable_identity: if profile.purpose == crate::config::Purpose::VcsRead {
                vcs_fingerprint(&executable, cancel)?
            } else {
                fingerprint(&executable, cancel)?
            },
            executable,
            args,
            environment,
            cwd: workspace.to_owned(),
            timeout_ms,
            declaration,
        })
    }

    pub(super) fn identity(&self) -> Value {
        json!({
            "executable": self.executable.as_os_str(),
            "executable_identity": self.executable_identity,
            "environment": self.environment,
            "cwd": self.cwd.as_os_str(),
            "declaration": self.declaration,
        })
    }

    pub(super) fn preview(&self) -> OperationPreview {
        OperationPreview::RunProfile {
            profile: self.id.clone(),
            executable: crate::vcs::display_path(&self.executable),
            args: self.args.clone(),
            environment_names: self.environment.keys().cloned().collect(),
            timeout_ms: self.timeout_ms,
        }
    }

    pub(super) fn command(&self) -> std::process::Command {
        let mut command = std::process::Command::new(&self.executable);
        command
            .args(&self.args)
            .current_dir(&self.cwd)
            .env_clear()
            .envs(
                self.environment
                    .iter()
                    .filter_map(|(name, value)| Some((name, value.as_ref()?))),
            );
        command
    }

    pub(super) fn check_executable(&self, cancel: &CancellationToken) -> Result<()> {
        ensure!(
            fingerprint(&self.executable, cancel)? == self.executable_identity,
            "delivery executable changed after approval"
        );
        Ok(())
    }
}

fn placeholder<'a>(item: &'a str, prefix: &str) -> Option<&'a str> {
    item.strip_prefix('{')?
        .strip_prefix(prefix)?
        .strip_suffix('}')
}

fn argument(parameter: Parameter, value: &Value) -> Result<String> {
    match parameter {
        Parameter::Token => {
            let text = checked_argument(value.as_str().context("expected a token")?)?;
            ensure!(
                !text.chars().any(char::is_whitespace),
                "token cannot contain whitespace"
            );
            Ok(text.into())
        }
        Parameter::Text => Ok(checked_argument(value.as_str().context("expected text")?)?.into()),
        Parameter::U16 => Ok(u16::try_from(
            value
                .as_u64()
                .context("expected an unsigned 16-bit integer")?,
        )?
        .to_string()),
    }
}

fn checked_argument(value: &str) -> Result<&str> {
    ensure!(
        !value.is_empty() && !value.starts_with('-') && !value.chars().any(char::is_control),
        "argument must be nonempty and cannot introduce an option or control character"
    );
    Ok(value)
}

pub(super) fn named_command(name: &str) -> Result<tokio::process::Command> {
    let path = resolve_executable(name)?;
    let mut command = tokio::process::Command::new(path);
    #[cfg(unix)]
    command.arg0(name);
    Ok(command)
}

pub(crate) fn resolve_executable(name: &str) -> Result<PathBuf> {
    let command = Path::new(name);
    if command.is_absolute() {
        let path = command
            .canonicalize()
            .context("resolve profile executable")?;
        ensure!(
            is_executable(&path),
            "profile executable is not an executable regular file"
        );
        return Ok(path);
    }
    ensure!(
        command.file_name() == Some(OsStr::new(name)),
        "profile executable must be absolute or a command name"
    );
    let path =
        env::var_os("PATH").context("PATH is unavailable for resolving the profile executable")?;
    env::split_paths(&path)
        .filter(|path| path.is_absolute())
        .filter_map(|path| path.join(command).canonicalize().ok())
        .find(|path| is_executable(path))
        .with_context(|| format!("profile executable {name:?} was not found on PATH"))
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    true
}

fn open_executable(path: &Path) -> std::io::Result<File> {
    #[cfg(unix)]
    {
        use rustix::fs::{Mode, OFlags, open};
        Ok(File::from(open(
            path,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
            Mode::empty(),
        )?))
    }
    #[cfg(not(unix))]
    File::open(path)
}

pub(crate) fn fingerprint(path: &Path, cancel: &CancellationToken) -> Result<String> {
    const LIMIT: u64 = 256 * 1024 * 1024;
    let mut file = open_executable(path)?;
    let before = file.metadata()?;
    ensure!(
        before.is_file() && before.len() <= LIMIT,
        "invalid or oversized profile executable"
    );
    let mut hash = blake3::Hasher::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut size = 0;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        hash.update(&before.permissions().mode().to_le_bytes());
    }
    loop {
        ensure!(!cancel.is_cancelled(), "delivery cancelled");
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        size += count as u64;
        ensure!(size <= LIMIT, "profile executable exceeds its byte budget");
        hash.update(&buffer[..count]);
    }
    let after = fs::metadata(path)?;
    ensure!(
        before.len() == size && size == after.len() && before.modified()? == after.modified()?,
        "profile executable changed while it was inspected"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            (
                before.dev(),
                before.ino(),
                before.mode(),
                before.ctime(),
                before.ctime_nsec()
            ) == (
                after.dev(),
                after.ino(),
                after.mode(),
                after.ctime(),
                after.ctime_nsec()
            ),
            "profile executable changed while it was inspected"
        );
    }
    Ok(hash.finalize().to_hex().to_string())
}

#[cfg(all(test, unix))]
mod alias_tests {
    use super::*;

    #[test]
    fn remembered_trust_is_checked_when_a_loaded_profile_is_resolved() {
        use std::os::unix::fs::PermissionsExt as _;

        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let script = root.join(".remeow/tool.sh");
        fs::create_dir(root.join(".remeow")).unwrap();
        fs::write(&script, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let entry = Entry {
            value: serde_json::from_value(json!({
                "argv": [script, "{target.path}"], "purpose": "delivery", "target_kind": "workspace"
            }))
            .unwrap(),
            origin: crate::config::Origin {
                layer: "worktree",
                source: Some(root.join(".remeow/config.star")),
                location: None,
                guard: Some(crate::config::trust::Guard::current(&root)),
            },
        };
        let target = Target {
            id: "sample".into(),
            kind: "workspace".into(),
            fields: BTreeMap::from([("path".into(), root.to_str().unwrap().into())]),
        };
        let resolve = || {
            Profile::resolve(
                "tool",
                &entry,
                &target,
                BTreeMap::new(),
                1000,
                &root,
                &CancellationToken::new(),
            )
        };
        assert!(resolve().is_ok());
        fs::write(&script, "#!/bin/sh\nexit 1\n").unwrap();
        let error = resolve().err().unwrap().to_string();
        assert!(error.contains("changed after it was trusted"), "{error}");
    }

    #[tokio::test]
    async fn launches_the_resolved_executable_with_the_requested_invocation_name() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("multicall.rs");
        let binary = directory.path().join("multicall");
        let shim = directory.path().join("gh");
        fs::write(
            &source,
            r#"
fn main() {
    let argv0 = std::env::args_os().next().unwrap();
    let name = std::path::Path::new(&argv0).file_name().unwrap();
    println!("{}", name.to_string_lossy());
}
"#,
        )
        .unwrap();
        let rustc = env::var_os("RUSTC").unwrap_or_else(|| OsString::from("rustc"));
        let compilation = std::process::Command::new(rustc)
            .arg(&source)
            .arg("-o")
            .arg(&binary)
            .output()
            .unwrap();
        assert!(
            compilation.status.success(),
            "{}",
            String::from_utf8_lossy(&compilation.stderr)
        );
        std::os::unix::fs::symlink(&binary, &shim).unwrap();

        let invocation = shim.to_str().unwrap();
        assert_eq!(
            resolve_executable(invocation).unwrap(),
            binary.canonicalize().unwrap()
        );
        let output = named_command(invocation).unwrap().output().await.unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"gh\n");
    }
}

pub(super) fn vcs_fingerprint(path: &Path, cancel: &CancellationToken) -> Result<String> {
    #[cfg(not(unix))]
    return fingerprint(path, cancel);

    #[cfg(unix)]
    {
        use std::{
            os::unix::fs::MetadataExt,
            sync::{Mutex, OnceLock},
        };

        type Stamp = (u64, u64, u64, u32, i64, i64, i64, i64);
        type Verified = BTreeMap<PathBuf, (Stamp, String)>;
        static VERIFIED: OnceLock<Mutex<Verified>> = OnceLock::new();
        let stamp = || -> Result<Stamp> {
            let metadata = fs::symlink_metadata(path)?;
            ensure!(metadata.is_file(), "expected a regular VCS executable");
            Ok((
                metadata.dev(),
                metadata.ino(),
                metadata.len(),
                metadata.mode(),
                metadata.mtime(),
                metadata.mtime_nsec(),
                metadata.ctime(),
                metadata.ctime_nsec(),
            ))
        };
        ensure!(!cancel.is_cancelled(), "VCS read cancelled");
        let before = stamp()?;
        let verified = VERIFIED.get_or_init(Mutex::default);
        if let Some((_, digest)) = verified
            .lock()
            .expect("VCS executable cache")
            .get(path)
            .filter(|(cached, _)| *cached == before)
        {
            return Ok(digest.clone());
        }
        let digest = fingerprint(path, cancel)?;
        ensure!(
            stamp()? == before,
            "VCS executable changed while it was inspected"
        );
        let mut verified = verified.lock().expect("VCS executable cache");
        if verified.len() >= 64 {
            verified.clear();
        }
        verified.insert(path.to_owned(), (before, digest.clone()));
        Ok(digest)
    }
}
