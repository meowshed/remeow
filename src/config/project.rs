// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use tokio_util::sync::CancellationToken;

use super::{Layer, load};
use crate::vcs::{VcsBackend, git::GitBackend};

pub(super) struct External {
    config_dir: PathBuf,
    worktree: PathBuf,
    project: PathBuf,
    key: String,
}

impl External {
    pub(super) fn new(config_dir: &Path, worktree: &Path, plain: bool) -> Result<Self> {
        let root = worktree.canonicalize()?;
        let detected = if plain {
            Ok(None)
        } else {
            GitBackend.discover(&root)
        };
        let (kind, worktree, project) = match detected {
            Ok(Some(workspace)) => {
                let common = GitBackend.common_dir(&workspace)?;
                ("git", workspace.root, common)
            }
            Ok(None) => ("directory", root.clone(), root),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                ("directory", root.clone(), root)
            }
            Err(error) => return Err(error).context("discover external project identity"),
        };
        let mut digest = blake3::Hasher::new();
        digest.update(kind.as_bytes());
        digest.update(b"\0");
        digest.update(project.as_os_str().as_encoded_bytes());
        let hash = digest.finalize().to_hex();
        let key = format!("{kind}-{hash}");
        Ok(Self {
            config_dir: config_dir.into(),
            worktree,
            project,
            key,
        })
    }

    pub(super) fn trust(self) -> super::trust::Store {
        super::trust::Store::new(self.worktree, self.project, self.key)
    }

    pub(super) fn path(&self) -> PathBuf {
        self.config_dir
            .join("projects")
            .join(&self.key)
            .join("config.star")
    }

    pub(super) fn load(self, cancel: &CancellationToken) -> Result<Option<(PathBuf, Layer)>> {
        let path = self.path();
        let result = (|| {
            let directory = path.parent().context("project config needs a directory")?;
            let resolved = match directory.canonicalize() {
                Ok(resolved) => resolved,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(error.into()),
            };
            let expected = self
                .config_dir
                .canonicalize()?
                .join("projects")
                .join(self.key);
            ensure!(
                resolved == expected
                    && !resolved.starts_with(&self.worktree)
                    && !resolved.starts_with(&self.project),
                "project overlay directory must be under the user config directory outside the worktree and Git data"
            );
            let entry = Path::new("config.star");
            Ok(
                load::evaluate(&resolved, entry, cancel)?
                    .map(|layer| (resolved.join(entry), layer)),
            )
        })();
        result.with_context(|| {
            format!(
                "external project config {}",
                crate::vcs::display_path(&path)
            )
        })
    }
}
