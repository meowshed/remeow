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
    };

    use rustix::{
        fs::{AtFlags, FileType, Mode, OFlags, open, openat, readlinkat, statat},
        io::Errno,
    };

    use super::*;
    use crate::vcs::FileMode;
    use crate::vcs::git::{MAX_FILE_BYTES, file_bytes};

    pub(crate) struct WorkingTree(OwnedFd);

    impl WorkingTree {
        pub(crate) fn open(root: &Path) -> io::Result<Self> {
            Ok(Self(open(root, directory_flags(), Mode::empty())?))
        }

        pub(crate) fn read(
            &self,
            path: &Path,
            index_mode: Option<FileMode>,
            sparse: bool,
            trust_executable_bit: bool,
        ) -> Option<FileVersion> {
            match self.read_entry(path, index_mode, trust_executable_bit) {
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

        fn read_entry(
            &self,
            path: &Path,
            index_mode: Option<FileMode>,
            trust_executable_bit: bool,
        ) -> Result<FileVersion, Errno> {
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
                    let content = if before.len() > MAX_FILE_BYTES {
                        Content::Oversized {
                            bytes: before.len(),
                        }
                    } else {
                        let mut data = Vec::new();
                        let mut reader = file.take(MAX_FILE_BYTES + 1);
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

    fn directory_flags() -> OFlags {
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::DIRECTORY
    }
}

#[cfg(not(unix))]
mod platform {
    use super::*;
    use crate::vcs::FileMode;

    pub(crate) struct WorkingTree;

    impl WorkingTree {
        pub(crate) fn open(_root: &Path) -> io::Result<Self> {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "raw Git worktree access requires Unix",
            ))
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

pub(super) use platform::WorkingTree;

pub(super) fn unavailable(reason: Unavailable) -> FileVersion {
    FileVersion {
        mode: None,
        content: Content::Unavailable(reason),
    }
}
