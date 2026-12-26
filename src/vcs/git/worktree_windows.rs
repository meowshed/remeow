// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    ffi::{OsStr, OsString},
    fs,
    io::{self, Read},
    os::windows::fs::OpenOptionsExt as _,
    path::{Component, Path},
    sync::Arc,
};

use cap_fs_ext::{DirExt, FollowSymlinks, MetadataExt as _, OpenOptionsFollowExt};
use cap_std::fs::{Dir, Metadata, MetadataExt as _, OpenOptions, OpenOptionsExt as _};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
};

use super::{
    MAX_FILE_BYTES, file_bytes,
    plumbing::IndexStat,
    worktree::{FileStamp, unavailable},
};
use crate::vcs::{
    Content, FileMode, FileVersion, Unavailable,
    snapshot::{OpaqueKind, SnapshotFile},
};

pub(crate) struct WorkingTree(Dir);
pub(crate) type Stamp = [u64; 6];

impl WorkingTree {
    pub(crate) fn open(root: &Path) -> io::Result<Self> {
        let opened = fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(root)?;
        let dir = Dir::from_std_file(opened);
        ensure_directory(&dir.dir_metadata()?)?;
        Ok(Self(dir))
    }

    pub(crate) fn entries(&self, path: &Path, limit: usize) -> io::Result<Vec<(OsString, bool)>> {
        let entries = if path.as_os_str().is_empty() {
            self.0.entries()?
        } else {
            let (parent, name) = self.parent(path)?;
            open_directory(&parent, name)?.entries()?
        };
        let mut output = Vec::new();
        for entry in entries {
            if output.len() == limit {
                return Err(io::Error::new(
                    io::ErrorKind::FileTooLarge,
                    "checkpoint exceeds its inventory path budget",
                ));
            }
            let entry = entry?;
            let metadata = entry.metadata()?;
            output.push((
                entry.file_name(),
                metadata.is_dir() && !is_reparse(&metadata),
            ));
        }
        output.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        Ok(output)
    }

    /// This check needs the file details that Git keeps on Unix.
    pub(crate) fn matches(
        &self,
        _path: &Path,
        _mode: FileMode,
        _index: &IndexStat,
        _blob: u64,
        _index_written: std::time::SystemTime,
        _trust_executable_bit: bool,
    ) -> bool {
        false
    }

    /// Without a cheap way to know a file again it is always read.
    pub(crate) fn stamp(&self, _path: &Path) -> Option<FileStamp> {
        None
    }

    pub(crate) fn read(
        &self,
        path: &Path,
        index_mode: Option<FileMode>,
        sparse: bool,
        _trust_executable_bit: bool,
    ) -> Option<FileVersion> {
        let (entry, _) = match self.scan_entry(path, MAX_FILE_BYTES) {
            Ok(entry) => entry,
            Err(error) => {
                return match error.kind() {
                    io::ErrorKind::NotFound if sparse => Some(unavailable(Unavailable::Sparse)),
                    io::ErrorKind::NotFound if index_mode != Some(FileMode::Gitlink) => None,
                    io::ErrorKind::NotADirectory => Some(unavailable(Unavailable::Obstructed)),
                    io::ErrorKind::WouldBlock => Some(unavailable(Unavailable::ChangedDuringScan)),
                    io::ErrorKind::NotFound | io::ErrorKind::Unsupported => {
                        Some(unavailable(Unavailable::Unsupported))
                    }
                    _ => Some(unavailable(Unavailable::Unreadable)),
                };
            }
        };
        Some(match entry {
            Scanned::Directory if index_mode == Some(FileMode::Gitlink) => FileVersion {
                mode: Some(FileMode::Gitlink),
                content: Content::Gitlink { object_id: None },
            },
            Scanned::Directory => unavailable(Unavailable::Unsupported),
            Scanned::File { content, .. } => FileVersion {
                mode: Some(
                    index_mode
                        .filter(|mode| *mode == FileMode::Executable)
                        .unwrap_or(FileMode::Regular),
                ),
                content,
            },
            Scanned::Link(target) => FileVersion {
                mode: Some(FileMode::Symlink),
                content: Content::Symlink(target),
            },
        })
    }

    pub(crate) fn snapshot_entry(
        &self,
        path: &Path,
        may_be_opaque: Option<(OpaqueKind, Option<String>)>,
        sparse: bool,
        limit: u64,
    ) -> io::Result<(SnapshotFile, Option<Stamp>)> {
        let (entry, signature) = match self.scan_entry(path, limit) {
            Ok(entry) => entry,
            Err(error)
                if !sparse
                    && matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) =>
            {
                return Ok((SnapshotFile::Absent, None));
            }
            Err(error) => return Err(error),
        };
        let snapshot = match entry {
            Scanned::Directory => match may_be_opaque {
                Some((kind, revision)) => SnapshotFile::Opaque { kind, revision },
                None => SnapshotFile::Absent,
            },
            Scanned::File {
                content: Content::Text(bytes) | Content::Binary(bytes),
                permissions,
            } => SnapshotFile::Regular { permissions, bytes },
            Scanned::File {
                content: Content::Oversized { bytes },
                ..
            } => {
                return Err(io::Error::new(
                    io::ErrorKind::FileTooLarge,
                    format!("file is {bytes} bytes and exceeds capture budget"),
                ));
            }
            Scanned::File { .. } => return Err(io::ErrorKind::Unsupported.into()),
            Scanned::Link(target) => SnapshotFile::Symlink { target },
        };
        Ok((snapshot, Some(signature)))
    }

    pub(crate) fn identity(&self) -> io::Result<(u64, u64)> {
        let metadata = self.0.dir_metadata()?;
        Ok((metadata.dev(), metadata.ino()))
    }

    fn parent<'a>(&self, path: &'a Path) -> io::Result<(Dir, &'a OsStr)> {
        let mut parent = self.0.try_clone()?;
        let mut parts = path.components().peekable();
        while let Some(Component::Normal(name)) = parts.next() {
            // A colon can select an alternate data stream or drive-relative path.
            if name.as_encoded_bytes().contains(&b':') {
                break;
            }
            if parts.peek().is_none() {
                return Ok((parent, name));
            }
            parent = open_directory(&parent, name)?;
        }
        Err(io::ErrorKind::InvalidInput.into())
    }

    fn scan_entry(&self, path: &Path, limit: u64) -> io::Result<(Scanned, Stamp)> {
        let (parent, name) = self.parent(path)?;
        let metadata = parent.symlink_metadata(name)?;
        let before = stamp(&metadata);
        let entry = if metadata.is_symlink() {
            Scanned::Link(parent.read_link_contents(name).map_err(changed_entry)?)
        } else if is_reparse(&metadata) {
            return Err(io::ErrorKind::Unsupported.into());
        } else if metadata.is_dir() {
            Scanned::Directory
        } else if metadata.is_file() {
            let mut options = OpenOptions::new();
            options.read(true).follow(FollowSymlinks::No);
            options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
            let mut file = parent.open_with(name, &options).map_err(changed_entry)?;
            let actual = file.metadata()?;
            if !actual.is_file() || is_reparse(&actual) || stamp(&actual) != before {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            let content = if metadata.len() > limit {
                Content::Oversized {
                    bytes: metadata.len(),
                }
            } else {
                let mut bytes = Vec::new();
                (&mut file)
                    .take(limit.saturating_add(1))
                    .read_to_end(&mut bytes)?;
                if bytes.len() as u64 != metadata.len() || stamp(&file.metadata()?) != before {
                    return Err(io::ErrorKind::WouldBlock.into());
                }
                file_bytes(Arc::from(bytes))
            };
            let permissions = if metadata.permissions().readonly() {
                0o444
            } else {
                0o666
            };
            Scanned::File {
                content,
                permissions,
            }
        } else {
            return Err(io::ErrorKind::Unsupported.into());
        };
        // Verify the visible path from the root handle after reading the opened entry.
        let (parent, name) = self.parent(path).map_err(changed_entry)?;
        if stamp(&parent.symlink_metadata(name).map_err(changed_entry)?) != before {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok((entry, before))
    }
}

enum Scanned {
    Directory,
    File { content: Content, permissions: u32 },
    Link(std::path::PathBuf),
}

fn open_directory(parent: &Dir, name: &OsStr) -> io::Result<Dir> {
    ensure_directory(&parent.symlink_metadata(name)?)?;
    let dir = parent.open_dir_nofollow(name).map_err(changed_entry)?;
    ensure_directory(&dir.dir_metadata()?)?;
    Ok(dir)
}

fn ensure_directory(metadata: &Metadata) -> io::Result<()> {
    if metadata.is_dir() && !is_reparse(metadata) {
        return Ok(());
    }
    Err(io::ErrorKind::NotADirectory.into())
}

fn is_reparse(metadata: &Metadata) -> bool {
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

fn stamp(metadata: &Metadata) -> Stamp {
    [
        metadata.dev(),
        metadata.ino(),
        metadata.len(),
        metadata.creation_time(),
        metadata.last_write_time(),
        metadata.file_attributes().into(),
    ]
}

fn changed_entry(error: io::Error) -> io::Error {
    if matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    ) {
        return io::ErrorKind::WouldBlock.into();
    }
    error
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn reads_nested_files_and_preserves_a_known_git_mode() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("nested")).unwrap();
        fs::write(root.path().join("nested/source"), "first\n").unwrap();
        let tree = WorkingTree::open(root.path()).unwrap();
        let entry = Path::new("nested/source");
        let file = tree
            .read(entry, Some(FileMode::Executable), false, false)
            .unwrap();
        assert_eq!(file.mode, Some(FileMode::Executable));
        assert_eq!(file.content, file_bytes(Arc::from(&b"first\n"[..])));
        let (_, before) = tree.snapshot_entry(entry, None, false, 32).unwrap();
        fs::write(root.path().join(entry), "different content\n").unwrap();
        let (snapshot, after) = tree.snapshot_entry(entry, None, false, 32).unwrap();
        assert_ne!(before, after);
        assert!(
            matches!(snapshot, SnapshotFile::Regular { bytes, .. } if &*bytes == b"different content\n")
        );
        assert_eq!(
            tree.snapshot_entry(entry, None, false, 1)
                .unwrap_err()
                .kind(),
            io::ErrorKind::FileTooLarge
        );
    }

    #[test]
    fn does_not_follow_a_junction_outside_the_worktree() {
        let root = tempfile::tempdir().unwrap();
        let external = tempfile::tempdir().unwrap();
        fs::write(external.path().join("outside.txt"), "outside\n").unwrap();
        let result = Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/j"])
            .arg(root.path().join("junction"))
            .arg(external.path())
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let tree = WorkingTree::open(root.path()).unwrap();
        assert_eq!(
            tree.entries(Path::new(""), 2).unwrap(),
            [("junction".into(), false)]
        );
        let location = Path::new("junction/outside.txt");
        let unstable = tree.read(location, None, false, false).unwrap();
        assert_eq!(
            unstable.content,
            Content::Unavailable(Unavailable::Obstructed)
        );
        let (file, _) = tree.snapshot_entry(location, None, false, 16).unwrap();
        assert_eq!(file, SnapshotFile::Absent);
    }
}
