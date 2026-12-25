// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
};
use tokio_util::sync::CancellationToken;

use super::{OperationPreview, Outcome, Target, profile::Profile};

const MAX_OUTPUT: usize = 64 * 1024;

pub(super) enum Effect {
    Run(Profile),
    Publish(PublishFile),
}

impl Effect {
    pub(super) fn identity(&self) -> Value {
        match self {
            Self::Run(profile) => profile.identity(),
            Self::Publish(file) => file.identity(),
        }
    }

    pub(super) async fn run(self, payload: String, cancel: &CancellationToken) -> Result<Outcome> {
        ensure!(!cancel.is_cancelled(), "delivery cancelled");
        let token = cancel.clone();
        match self {
            Self::Run(profile) => {
                let profile = tokio::task::spawn_blocking(move || {
                    profile.check_executable(&token)?;
                    Ok::<_, anyhow::Error>(profile)
                })
                .await??;
                run_profile(profile, payload, cancel).await
            }
            Self::Publish(file) => {
                tokio::task::spawn_blocking(move || file.publish(&payload, &token)).await?
            }
        }
    }
}

pub(super) struct PublishFile {
    path: PathBuf,
    parent_identity: Value,
}

impl PublishFile {
    pub(super) fn resolve(target: &Target) -> Result<Self> {
        ensure!(target.kind == "file", "publish_file requires a file target");
        let path = Path::new(
            target
                .fields
                .get("path")
                .context("file target requires a path field")?,
        );
        ensure!(path.is_absolute(), "file target must name an absolute path");
        let parent = path
            .parent()
            .context("file target has no parent")?
            .canonicalize()?;
        let path = parent.join(
            path.file_name()
                .context("file target requires a filename")?,
        );
        ensure_missing(&path)?;
        let parent_identity = directory_identity(&parent)?;
        Ok(Self {
            path,
            parent_identity,
        })
    }

    pub(super) fn preview(&self) -> OperationPreview {
        OperationPreview::PublishFile {
            path: crate::vcs::display_path(&self.path),
        }
    }

    fn identity(&self) -> Value {
        json!({"file": self.path.as_os_str(), "parent_identity": self.parent_identity})
    }

    fn publish(&self, payload: &str, cancel: &CancellationToken) -> Result<Outcome> {
        let parent = self.path.parent().context("file target has no parent")?;
        ensure!(
            directory_identity(parent)? == self.parent_identity,
            "file target directory changed after approval"
        );
        ensure_missing(&self.path)?;
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        temporary.write_all(payload.as_bytes())?;
        temporary.as_file().sync_all()?;
        ensure!(!cancel.is_cancelled(), "delivery cancelled");
        ensure!(
            directory_identity(parent)? == self.parent_identity,
            "file target directory changed during delivery"
        );
        temporary
            .persist_noclobber(&self.path)
            .context("publish approved payload")?;
        Ok(Outcome::FilePublished {
            path: crate::vcs::display_path(&self.path),
        })
    }
}

fn directory_identity(path: &Path) -> Result<Value> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_dir() && path.canonicalize()? == path,
        "expected the canonical target directory"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(json!([metadata.dev(), metadata.ino()]))
    }
    #[cfg(not(unix))]
    Ok(json!(metadata.created().ok()))
}

fn ensure_missing(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => anyhow::bail!("file target already exists"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

async fn run_profile(
    profile: Profile,
    payload: String,
    cancel: &CancellationToken,
) -> Result<Outcome> {
    ensure!(!cancel.is_cancelled(), "delivery cancelled");
    let limit = Duration::from_millis(u64::from(profile.timeout_ms));
    run_bounded(
        Command::from(profile.command()),
        payload,
        limit,
        MAX_OUTPUT,
        cancel,
    )
    .await
}

pub(super) async fn run_bounded(
    command: Command,
    payload: String,
    limit: Duration,
    output_limit: usize,
    cancel: &CancellationToken,
) -> Result<Outcome> {
    let (stdout, stderr) =
        run_bounded_bytes(command, payload, limit, output_limit, false, cancel).await?;
    Ok(Outcome::ProcessExited {
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    })
}

pub(super) async fn run_bounded_bytes(
    mut command: Command,
    payload: String,
    limit: Duration,
    output_limit: usize,
    allow_no_match: bool,
    cancel: &CancellationToken,
) -> Result<(Vec<u8>, Vec<u8>)> {
    ensure!(!cancel.is_cancelled(), "command cancelled");
    command
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().context("start approved command profile")?;
    let mut input = child.stdin.take().expect("profile stdin is piped");
    let stdout = child.stdout.take().expect("profile stdout is piped");
    let stderr = child.stderr.take().expect("profile stderr is piped");
    let exchange = async {
        let write = async move {
            input.write_all(payload.as_bytes()).await?;
            input.shutdown().await?;
            Ok::<_, anyhow::Error>(())
        };
        let wait = async { Ok::<_, anyhow::Error>(child.wait().await?) };
        let (_, stdout, stderr, status) = tokio::try_join!(
            write,
            read_output(stdout, output_limit),
            read_output(stderr, output_limit),
            wait
        )?;
        ensure!(
            status.success() || (allow_no_match && status.code() == Some(1)),
            "profile exited with {status}: {}",
            String::from_utf8_lossy(&stderr).trim_end()
        );
        Ok((stdout, stderr))
    };
    let result = tokio::select! {
        biased;
        () = cancel.cancelled() => Err(anyhow::anyhow!("delivery cancelled; transport outcome is unknown")),
        result = tokio::time::timeout(limit, exchange) => result
            .unwrap_or_else(|_| Err(anyhow::anyhow!("delivery timed out; transport outcome is unknown"))),
    };
    if result.is_err() && child.try_wait()?.is_none() {
        child
            .kill()
            .await
            .context("stop and reap command profile")?;
    }
    result
}

async fn read_output(reader: impl AsyncRead + Unpin, limit: usize) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut output)
        .await?;
    ensure!(
        output.len() <= limit,
        "profile output exceeds {} KiB; transport outcome is unknown",
        limit / 1024
    );
    Ok(output)
}
