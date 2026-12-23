// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::BTreeMap,
    io::{Cursor, Write},
    path::Path,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use image::{ImageReader, Limits};
use tempfile::TempPath;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use super::{Effect, Target, effects::run_bounded, profile::Profile};
use crate::{
    config::{Purpose, Settings},
    store::{Artifact, ArtifactMedia, Store, artifacts::Payload},
    vcs::Workspace,
};

pub(crate) struct View {
    pub artifact: Artifact,
    pub preview: Option<Preview>,
    pub notice: Option<String>,
}

pub(crate) struct Preview {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub(crate) fn inspect(workspace: &Workspace, id: i64, image_preview: bool) -> Result<View> {
    let store = Store::existing(workspace)?.context("no saved artifacts in this worktree")?;
    let artifact = store.artifact(id)?;
    let (preview, notice) =
        if image_preview && matches!(artifact.media(), ArtifactMedia::Png | ArtifactMedia::Jpeg) {
            match store.artifact_payload(&artifact) {
                Ok(Payload::File(bytes)) => match thumbnail(&bytes) {
                    Ok(preview) => (Some(preview), None),
                    Err(error) => (None, Some(format!("Image preview unavailable · {error}"))),
                },
                Ok(Payload::Link(_)) => (None, None),
                Err(error) => (None, Some(error.to_string())),
            }
        } else {
            (None, None)
        };
    Ok(View {
        artifact,
        preview,
        notice,
    })
}

fn thumbnail(bytes: &[u8]) -> Result<Preview> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    ensure!(
        matches!(
            reader.format(),
            Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)
        ),
        "only PNG and JPEG can be previewed"
    );
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode()?.thumbnail(72, 32).to_rgb8();
    Ok(Preview {
        width: image.width(),
        height: image.height(),
        pixels: image.into_raw(),
    })
}

pub(crate) async fn open(
    workspace: Workspace,
    id: i64,
    settings: Settings,
    cancel: CancellationToken,
) -> Result<Option<TempPath>> {
    let root = workspace.root.clone();
    let token = cancel.clone();
    let (destination, lease, profile) = tokio::task::spawn_blocking(move || {
        let store = Store::existing(&workspace)?.context("no saved artifacts in this worktree")?;
        let artifact = store.artifact(id)?;
        let (destination, lease, kind) = match store.artifact_payload(&artifact)? {
            Payload::Link(uri) => (uri, None, "url"),
            Payload::File(bytes) => {
                let mut file = tempfile::Builder::new()
                    .prefix("remeow-artifact-")
                    .suffix(artifact.media().suffix())
                    .tempfile()?;
                file.write_all(&bytes)?;
                let path = file
                    .path()
                    .to_str()
                    .context("artifact export path is not UTF-8")?
                    .to_owned();
                (path, Some(file.into_temp_path()), "file")
            }
        };
        let profile = settings
            .command_profiles
            .get("artifact-open")
            .map(|entry| {
                ensure!(
                    entry.value.purpose == Purpose::ArtifactOpen,
                    "artifact-open does not authorize artifact opening"
                );
                let target = Target {
                    id: id.to_string(),
                    kind: "artifact".into(),
                    fields: BTreeMap::from([
                        ("value".into(), destination.clone()),
                        ("kind".into(), kind.into()),
                        ("media".into(), artifact.media().label().into()),
                    ]),
                };
                Profile::resolve(
                    "artifact-open",
                    entry,
                    &target,
                    BTreeMap::new(),
                    8_000,
                    &workspace.root,
                    &token,
                )
            })
            .transpose()?;
        Ok::<_, anyhow::Error>((destination, lease, profile))
    })
    .await??;
    if let Some(profile) = profile {
        Effect::Run(profile).run(String::new(), &cancel).await?;
    } else {
        launch_default(&destination, &root, &cancel).await?;
    }
    Ok(lease)
}

async fn launch_default(destination: &str, root: &Path, cancel: &CancellationToken) -> Result<()> {
    let launcher = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "linux") {
        "xdg-open"
    } else {
        anyhow::bail!("configure an artifact-open profile for this platform");
    };
    let mut command = Command::new(super::profile::resolve_executable(launcher)?);
    command.current_dir(root).arg(destination);
    run_bounded(command, String::new(), Duration::from_secs(8), 4096, cancel).await?;
    Ok(())
}
