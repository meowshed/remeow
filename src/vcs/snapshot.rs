// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Backend-neutral representation of retained working-copy contents.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use super::Revision;

#[derive(Clone, Debug)]
pub struct CaptureRequest<'a> {
    /// Historical paths to include during initial capture. Iteration comparisons
    /// can use retained paths after the historical revision has disappeared.
    pub baseline: Option<&'a Revision>,
    pub retained_paths: &'a BTreeSet<PathBuf>,
    pub limits: CaptureLimits,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct CaptureLimits {
    pub file_bytes: u64,
    pub total_bytes: u64,
    pub paths: usize,
}

impl Default for CaptureLimits {
    fn default() -> Self {
        Self {
            file_bytes: 8 * 1024 * 1024,
            total_bytes: 96 * 1024 * 1024,
            paths: 50_000,
        }
    }
}

pub type Manifest = BTreeMap<PathBuf, SnapshotFile>;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum SnapshotFile {
    Absent,
    Regular {
        permissions: u32,
        bytes: Arc<[u8]>,
    },
    Symlink {
        target: PathBuf,
    },
    Opaque {
        kind: OpaqueKind,
        revision: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum OpaqueKind {
    Gitlink,
    NestedRepository,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnapshotChange {
    Added,
    Deleted,
    Modified,
}

impl SnapshotFile {
    pub fn retained_bytes(&self) -> u64 {
        match self {
            Self::Regular { bytes, .. } => bytes.len() as u64,
            Self::Symlink { target } => target.as_os_str().len() as u64,
            _ => 0,
        }
    }
}

/// Compare independent manifests. Explicit absent markers and missing paths
/// have the same working-copy meaning.
pub fn delta<'a>(before: &'a Manifest, after: &'a Manifest) -> BTreeMap<&'a Path, SnapshotChange> {
    let paths = before.keys().chain(after.keys()).collect::<BTreeSet<_>>();
    paths
        .into_iter()
        .filter_map(|path| {
            let before = before.get(path).unwrap_or(&SnapshotFile::Absent);
            let after = after.get(path).unwrap_or(&SnapshotFile::Absent);
            let change = match (before, after) {
                (left, right) if left == right => return None,
                (SnapshotFile::Absent, _) => SnapshotChange::Added,
                (_, SnapshotFile::Absent) => SnapshotChange::Deleted,
                _ => SnapshotChange::Modified,
            };
            Some((path.as_path(), change))
        })
        .collect()
}
