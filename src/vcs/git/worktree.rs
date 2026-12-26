// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{io, path::Path};

use crate::vcs::{Content, FileVersion, Unavailable};

#[cfg(unix)]
mod platform {
    use std::{
        fs::File,
        io::Read,
        os::{
            fd::OwnedFd,
            unix::{
                ffi::OsStrExt,
                fs::{MetadataExt, PermissionsExt},
            },
        },
        path::{Component, PathBuf},
        sync::Arc,
        time::{SystemTime, UNIX_EPOCH},
    };

    use rustix::{
        fs::{AtFlags, FileType, Mode, OFlags, open, openat, readlinkat, statat},
        io::Errno,
    };

    use super::*;
    use crate::vcs::git::{MAX_FILE_BYTES, file_bytes, plumbing::IndexStat};
    use crate::vcs::{
        FileMode,
        snapshot::{OpaqueKind, SnapshotFile},
    };

    pub(crate) struct WorkingTree(OwnedFd);

    impl WorkingTree {
        pub(crate) fn open(root: &Path) -> io::Result<Self> {
            Ok(Self(open(root, directory_flags(), Mode::empty())?))
        }

        pub(crate) fn entries(
            &self,
            path: &Path,
            limit: usize,
        ) -> io::Result<Vec<(std::ffi::OsString, bool)>> {
            use rustix::fs::Dir;
            use std::os::unix::ffi::OsStrExt;

            let directory = if path.as_os_str().is_empty() {
                self.0.try_clone()?
            } else {
                let (parent, name) = self.parent(path)?;
                openat(&parent, name, directory_flags(), Mode::empty())?
            };
            let mut output = Vec::new();
            for entry in Dir::read_from(&directory)? {
                let entry = entry?;
                let bytes = entry.file_name().to_bytes();
                if matches!(bytes, b"." | b"..") {
                    continue;
                }
                if output.len() == limit {
                    return Err(io::Error::new(
                        io::ErrorKind::FileTooLarge,
                        "checkpoint exceeds its inventory path budget",
                    ));
                }
                let name = std::ffi::OsStr::from_bytes(bytes);
                let kind = if entry.file_type() == FileType::Unknown {
                    FileType::from_raw_mode(
                        statat(&directory, name, AtFlags::SYMLINK_NOFOLLOW)?.st_mode,
                    )
                } else {
                    entry.file_type()
                };
                output.push((name.to_owned(), kind == FileType::Directory));
            }
            output.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            Ok(output)
        }

        pub(crate) fn read(
            &self,
            path: &Path,
            index_mode: Option<FileMode>,
            sparse: bool,
            trust_executable_bit: bool,
        ) -> Option<FileVersion> {
            match self.read_entry(path, index_mode, trust_executable_bit, MAX_FILE_BYTES) {
                Ok(version) => Some(version),
                Err(Errno::NOENT) if sparse => Some(unavailable(Unavailable::Sparse)),
                Err(Errno::NOENT) if index_mode == Some(FileMode::Gitlink) => {
                    Some(unavailable(Unavailable::Unsupported))
                }
                Err(Errno::NOENT) => None,
                Err(Errno::LOOP | Errno::NOTDIR) => Some(unavailable(Unavailable::Obstructed)),
                Err(Errno::AGAIN) => Some(unavailable(Unavailable::ChangedDuringScan)),
                Err(_) => Some(unavailable(Unavailable::Unreadable)),
            }
        }

        fn parent<'a>(&self, path: &'a Path) -> Result<(OwnedFd, &'a std::ffi::OsStr), Errno> {
            let mut parent = self.0.try_clone().map_err(|error| {
                error
                    .raw_os_error()
                    .map(Errno::from_raw_os_error)
                    .unwrap_or(Errno::IO)
            })?;
            let mut parts = path.components().peekable();
            let name = loop {
                let Some(Component::Normal(name)) = parts.next() else {
                    return Err(Errno::INVAL);
                };
                if parts.peek().is_none() {
                    break name;
                }
                parent = openat(&parent, name, directory_flags(), Mode::empty())?;
            };
            Ok((parent, name))
        }

        /// Whether a regular file is still the one that Git compared with the index.
        /// Any doubt is a no, and the caller reads the file.
        pub(crate) fn matches(
            &self,
            path: &Path,
            mode: FileMode,
            index: &IndexStat,
            blob: u64,
            index_written: SystemTime,
            trust_executable_bit: bool,
        ) -> bool {
            let Ok((parent, name)) = self.parent(path) else {
                return false;
            };
            let Ok(file) = statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW) else {
                return false;
            };
            let live = stamp(&file);
            let [
                _,
                inode,
                _,
                size,
                modified,
                modified_nanos,
                changed,
                changed_nanos,
            ] = live;
            let low = |value: i128| value as u32;
            let written = index_written
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.as_nanos() as i128);
            let executable = i128::from(file.st_mode) & 0o100 != 0;
            FileType::from_raw_mode(file.st_mode) == FileType::RegularFile
                && matches!(mode, FileMode::Regular | FileMode::Executable)
                && (!trust_executable_bit || executable == (mode == FileMode::Executable))
                // A size that differs from the blob means that Git converted it.
                && size == i128::from(blob)
                && index.size == low(size)
                && index.inode == low(inode)
                && index.modified == (low(modified), low(modified_nanos))
                && index.changed == (low(changed), low(changed_nanos))
                && [(modified, modified_nanos), (changed, changed_nanos)]
                    .into_iter()
                    .all(|(seconds, nanos)| seconds * 1_000_000_000 + nanos < written)
        }

        pub(crate) fn stamp(&self, path: &Path) -> Option<FileStamp> {
            let (parent, name) = self.parent(path).ok()?;
            let file = statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW).ok()?;
            Some(FileStamp(stamp(&file)))
        }

        #[cfg(any(target_os = "macos", all(test, unix)))]
        pub(crate) fn fingerprint(&self, path: &Path) -> io::Result<Option<Stamp>> {
            let (parent, name) = match self.parent(path) {
                Ok(pair) => pair,
                Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP) => return Ok(None),
                Err(error) => return Err(error.into()),
            };
            match statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(metadata) => Ok(Some(stamp(&metadata))),
                Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP) => Ok(None),
                Err(error) => Err(error.into()),
            }
        }

        pub(crate) fn snapshot_entry(
            &self,
            path: &Path,
            may_be_opaque: Option<(OpaqueKind, Option<String>)>,
            sparse: bool,
            limit: u64,
        ) -> io::Result<(SnapshotFile, Option<Stamp>)> {
            let (parent, name) = match self.parent(path) {
                Ok(pair) => pair,
                Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP) if !sparse => {
                    return Ok((SnapshotFile::Absent, None));
                }
                Err(error) => return Err(error.into()),
            };
            let metadata = match statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(metadata) => metadata,
                Err(Errno::NOENT) if !sparse => return Ok((SnapshotFile::Absent, None)),
                Err(error) => return Err(error.into()),
            };
            let before = stamp(&metadata);
            let entry = match FileType::from_raw_mode(metadata.st_mode) {
                FileType::Directory => match may_be_opaque {
                    Some((kind, revision)) => SnapshotFile::Opaque { kind, revision },
                    None => SnapshotFile::Absent,
                },
                FileType::RegularFile | FileType::Symlink => {
                    let version = self.read_entry(path, None, true, limit).map_err(|error| {
                        if matches!(
                            error,
                            Errno::NOENT | Errno::NOTDIR | Errno::LOOP | Errno::AGAIN
                        ) {
                            io::Error::from(io::ErrorKind::WouldBlock)
                        } else {
                            error.into()
                        }
                    })?;
                    match version.content {
                        Content::Text(bytes) | Content::Binary(bytes) => SnapshotFile::Regular {
                            permissions: (i128::from(metadata.st_mode) & 0o7777)
                                .try_into()
                                .expect("masked permissions"),
                            bytes,
                        },
                        Content::Symlink(target) => SnapshotFile::Symlink { target },
                        Content::Oversized { bytes } => {
                            return Err(io::Error::new(
                                io::ErrorKind::FileTooLarge,
                                format!("file is {bytes} bytes and exceeds capture budget"),
                            ));
                        }
                        _ => return Err(io::ErrorKind::WouldBlock.into()),
                    }
                }
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "unsupported filesystem entry",
                    ));
                }
            };
            // Reopen the parent chain to detect replacement of an ancestor.
            let (parent, name) = self.parent(path).map_err(|_| io::ErrorKind::WouldBlock)?;
            let after = statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW)
                .map_err(|_| io::ErrorKind::WouldBlock)?;
            if before != stamp(&after) {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            Ok((entry, Some(before)))
        }

        pub(crate) fn identity(&self) -> io::Result<(i128, i128)> {
            let metadata = rustix::fs::fstat(&self.0)?;
            Ok((i128::from(metadata.st_dev), i128::from(metadata.st_ino)))
        }

        fn read_entry(
            &self,
            path: &Path,
            index_mode: Option<FileMode>,
            trust_executable_bit: bool,
            limit: u64,
        ) -> Result<FileVersion, Errno> {
            let (parent, name) = self.parent(path)?;
            let metadata = statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
            match FileType::from_raw_mode(metadata.st_mode) {
                FileType::Symlink => {
                    let target = readlinkat(&parent, name, Vec::new())?;
                    let after = statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
                    if metadata.st_dev != after.st_dev || metadata.st_ino != after.st_ino {
                        return Err(Errno::AGAIN);
                    }
                    Ok(FileVersion {
                        mode: Some(FileMode::Symlink),
                        content: Content::Symlink(PathBuf::from(std::ffi::OsStr::from_bytes(
                            target.as_bytes(),
                        ))),
                    })
                }
                FileType::RegularFile => {
                    let fd = openat(
                        &parent,
                        name,
                        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
                        Mode::empty(),
                    )?;
                    let file = File::from(fd);
                    let before = file.metadata().map_err(|_| Errno::IO)?;
                    if !before.is_file()
                        || i128::from(before.dev()) != i128::from(metadata.st_dev)
                        || i128::from(before.ino()) != i128::from(metadata.st_ino)
                    {
                        return Err(Errno::AGAIN);
                    }
                    let mode = if trust_executable_bit {
                        if before.permissions().mode() & 0o100 != 0 {
                            FileMode::Executable
                        } else {
                            FileMode::Regular
                        }
                    } else {
                        index_mode
                            .filter(|mode| matches!(mode, FileMode::Regular | FileMode::Executable))
                            .unwrap_or(FileMode::Regular)
                    };
                    let content = if before.len() > limit {
                        Content::Oversized {
                            bytes: before.len(),
                        }
                    } else {
                        let mut data = Vec::new();
                        let mut reader = file.take(limit.saturating_add(1));
                        reader.read_to_end(&mut data).map_err(|_| Errno::IO)?;
                        let after = reader.get_ref().metadata().map_err(|_| Errno::IO)?;
                        if before.len() != data.len() as u64
                            || before.len() != after.len()
                            || before.modified().ok() != after.modified().ok()
                            || before.ctime() != after.ctime()
                            || before.ctime_nsec() != after.ctime_nsec()
                        {
                            return Err(Errno::AGAIN);
                        }
                        file_bytes(Arc::from(data))
                    };
                    Ok(FileVersion {
                        mode: Some(mode),
                        content,
                    })
                }
                FileType::Directory if index_mode == Some(FileMode::Gitlink) => Ok(FileVersion {
                    mode: Some(FileMode::Gitlink),
                    content: Content::Gitlink { object_id: None },
                }),
                _ => Ok(unavailable(Unavailable::Unsupported)),
            }
        }
    }

    pub(crate) type Stamp = [i128; 8];

    fn stamp(metadata: &rustix::fs::Stat) -> Stamp {
        [
            i128::from(metadata.st_dev),
            i128::from(metadata.st_ino),
            i128::from(metadata.st_mode),
            i128::from(metadata.st_size),
            i128::from(metadata.st_mtime),
            i128::from(metadata.st_mtime_nsec),
            i128::from(metadata.st_ctime),
            i128::from(metadata.st_ctime_nsec),
        ]
    }

    fn directory_flags() -> OFlags {
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::DIRECTORY
    }
}

#[cfg(windows)]
use super::worktree_windows as platform;

#[cfg(not(any(unix, windows)))]
mod platform {
    use super::*;
    use crate::vcs::{FileMode, git::plumbing::IndexStat};

    pub(crate) struct WorkingTree;

    impl WorkingTree {
        pub(crate) fn open(_root: &Path) -> io::Result<Self> {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "raw Git worktree access requires Unix",
            ))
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
            _path: &Path,
            _index_mode: Option<FileMode>,
            _sparse: bool,
            _trust_executable_bit: bool,
        ) -> Option<FileVersion> {
            Some(unavailable(Unavailable::Unsupported))
        }
    }
}

#[cfg(any(unix, windows))]
pub(super) use platform::Stamp;
pub(in crate::vcs) use platform::WorkingTree;

/// Everything about a file that changes when somebody writes it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) struct FileStamp([i128; 8]);

impl FileStamp {
    /// The later one of both times, in nanoseconds.
    pub(super) fn newest(&self) -> i128 {
        let [.., modified, modified_nanos, changed, changed_nanos] = self.0;
        (modified * 1_000_000_000 + modified_nanos).max(changed * 1_000_000_000 + changed_nanos)
    }
}

pub(super) fn unavailable(reason: Unavailable) -> FileVersion {
    FileVersion {
        mode: None,
        content: Content::Unavailable(reason),
    }
}
