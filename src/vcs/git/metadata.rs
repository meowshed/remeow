// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    fs,
    path::{Path, PathBuf},
};

const SUBDIRECTORIES: [&str; 3] = ["refs", "info", "worktrees"];

pub(crate) enum MetadataEvent {
    Ignore,
    Changed,
    /// The commit, the index or a list of branches or worktrees.
    Record,
    /// The folder with all linked worktrees came or went.
    Worktrees,
    Reattach,
}

const WORKTREES: &str = "worktrees";

#[derive(Clone)]
pub(crate) struct MetadataPaths {
    git: PathBuf,
    common: PathBuf,
}

impl MetadataPaths {
    pub(crate) fn new(git: PathBuf, common: PathBuf) -> Self {
        Self { git, common }
    }

    pub(crate) fn directories(&self) -> impl Iterator<Item = (PathBuf, bool)> + '_ {
        [&self.git, &self.common].into_iter().flat_map(|directory| {
            std::iter::once((directory.clone(), false)).chain(
                SUBDIRECTORIES.into_iter().filter_map(|name| {
                    let path = directory.join(name);
                    fs::symlink_metadata(&path)
                        .is_ok_and(|info| info.is_dir())
                        .then_some((path, name == "refs"))
                }),
            )
        })
    }

    /// Only the reconciliation asks for this.
    #[cfg(any(target_os = "macos", all(test, unix)))]
    pub(crate) fn lists_worktrees(&self, path: &Path) -> bool {
        path == self.common.join(WORKTREES)
    }

    pub(crate) fn classify(&self, path: &Path, structural: bool) -> Option<MetadataEvent> {
        let relative = [&self.git, &self.common]
            .into_iter()
            .find_map(|dir| path.strip_prefix(dir).ok())?;
        let topology = relative.as_os_str().is_empty()
            || SUBDIRECTORIES
                .into_iter()
                .any(|name| relative == Path::new(name));
        if structural && relative == Path::new(WORKTREES) {
            return Some(MetadataEvent::Worktrees);
        }
        if structural && topology {
            return Some(MetadataEvent::Reattach);
        }
        let current = [
            "config",
            "config.worktree",
            "commondir",
            "info/exclude",
            "info/sparse-checkout",
        ]
        .into_iter()
        .any(|entry| relative == Path::new(entry));
        let record = ["HEAD", "index", "packed-refs"]
            .into_iter()
            .any(|entry| relative == Path::new(entry));
        let reference = (relative.starts_with("refs") || relative.starts_with("worktrees"))
            && !relative.as_os_str().as_encoded_bytes().ends_with(b".lock");
        Some(if current {
            MetadataEvent::Changed
        } else if record || (reference && !topology) {
            MetadataEvent::Record
        } else {
            MetadataEvent::Ignore
        })
    }
}
