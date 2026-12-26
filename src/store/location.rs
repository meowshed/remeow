// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

#[cfg(not(test))]
use std::env;
use std::{
    ffi::{OsStr, OsString},
    fs::{self, OpenOptions},
    io,
    path::{Component, Path, PathBuf},
};

use anyhow::{Context, Result, ensure};

use crate::vcs::Workspace;

/// A unit test has its own state and never touches that of the contributor.
#[cfg(test)]
pub(super) fn default_home() -> Result<PathBuf> {
    thread_local! {
        static STATE: tempfile::TempDir = tempfile::tempdir().unwrap();
    }
    Ok(STATE.with(|state| state.path().join("remeow")))
}

#[cfg(not(test))]
pub(super) fn default_home() -> Result<PathBuf> {
    let home = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            #[cfg(windows)]
            return env::var_os("LOCALAPPDATA").map(PathBuf::from);
            #[cfg(not(windows))]
            env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
        })
        .context("cannot determine a local application-state directory")?;
    Ok(home.join("remeow"))
}

pub(crate) fn backend_approval_path(
    root: &Path,
    marker: &Path,
    id: &str,
    create: bool,
) -> Result<PathBuf> {
    let directory = resolve_missing(&default_home()?.join("vcs-approvals"))?;
    outside_workspace(&directory, root, &root.join(marker))?;
    if create {
        create_private(&directory, false)?;
    }
    if directory.try_exists()? {
        let metadata = fs::symlink_metadata(&directory)?;
        ensure!(metadata.is_dir(), "VCS approval store must be a directory");
        #[cfg(unix)]
        check_private(&metadata)?;
    }
    let mut key = blake3::Hasher::new();
    key.update(id.as_bytes());
    key.update(&[0]);
    key.update(&encode(root.as_os_str()));
    Ok(directory.join(key.finalize().to_hex().as_str()))
}

pub(crate) fn choice_path(name: &str, create: bool) -> Result<PathBuf> {
    let directory = resolve_missing(&default_home()?)?;
    if create {
        create_private(&directory, false)?;
    }
    Ok(directory.join(name))
}

pub(crate) fn workspace_trust_path(
    root: &Path,
    project: &Path,
    key: &str,
    create: bool,
) -> Result<PathBuf> {
    let directory = resolve_missing(&default_home()?.join("workspace-trust"))?;
    outside_workspace(&directory, root, project)?;
    if create {
        create_private(&directory, false)?;
    }
    if directory.try_exists()? {
        let metadata = fs::symlink_metadata(&directory)?;
        ensure!(
            metadata.is_dir(),
            "workspace trust store must be a directory"
        );
        #[cfg(unix)]
        check_private(&metadata)?;
    }
    Ok(directory.join(format!("{key}.json")))
}

pub(super) fn database(data: &Path, workspace: &Workspace) -> Result<PathBuf> {
    ensure!(
        data.is_absolute() && !data.components().any(|part| part == Component::ParentDir),
        "state directory must be absolute without parent components"
    );
    let root = workspace.root.canonicalize()?;
    ensure!(
        root == workspace.root,
        "workspace root is no longer canonical"
    );
    let resolved = resolve_missing(data)?;
    outside_workspace(&resolved, &root, &workspace.id.identity)?;
    create_private(&resolved, false)?;
    let directory = resolved.join(workspace_key(workspace));
    create_private(&directory, true)?;
    outside_workspace(&directory.canonicalize()?, &root, &workspace.id.identity)?;

    let path = directory.join("state.sqlite3");
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    match options.open(&path) {
        Ok(file) => drop(file),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error).context("create the worktree database"),
    }
    let metadata = fs::symlink_metadata(&path)?;
    ensure!(metadata.is_file(), "state database must be a regular file");
    #[cfg(unix)]
    check_private(&metadata)?;
    Ok(path)
}

pub(super) fn workspace_key(workspace: &Workspace) -> String {
    let mut hash = blake3::Hasher::new();
    hash.update(workspace.id.backend.0.as_bytes());
    hash.update(&[0]);
    hash.update(&encode(workspace.id.identity.as_os_str()));
    hash.finalize().to_hex().to_string()
}

fn outside_workspace(path: &Path, root: &Path, identity: &Path) -> Result<()> {
    ensure!(
        !path.starts_with(root) && !path.starts_with(identity),
        "state directory must be outside the workspace and its backend metadata"
    );
    Ok(())
}

fn resolve_missing(path: &Path) -> io::Result<PathBuf> {
    match path.canonicalize() {
        Ok(path) => Ok(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            match fs::symlink_metadata(path) {
                Ok(_) => return path.canonicalize(),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
                return Err(error);
            };
            Ok(resolve_missing(parent)?.join(name))
        }
        Err(error) => Err(error),
    }
}

fn create_private(path: &Path, leaf_only: bool) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(!leaf_only);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    match builder.create(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error).context("create the private state directory"),
    }
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_dir(),
        "state directory must be a real directory"
    );
    #[cfg(unix)]
    check_private(&metadata)?;
    Ok(())
}

#[cfg(unix)]
fn check_private(metadata: &fs::Metadata) -> Result<()> {
    use std::os::unix::fs::MetadataExt as _;
    ensure!(
        metadata.uid() == rustix::process::getuid().as_raw() && metadata.mode() & 0o077 == 0,
        "state location must be owned by the current user without group or public access"
    );
    Ok(())
}

pub(crate) fn encode(value: &OsStr) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        value.as_bytes().to_vec()
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt as _;
        value.encode_wide().flat_map(u16::to_be_bytes).collect()
    }
    #[cfg(not(any(unix, windows)))]
    value.to_string_lossy().as_bytes().to_vec()
}

pub(crate) fn decode(value: Vec<u8>) -> Result<OsString> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt as _;
        Ok(OsString::from_vec(value))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt as _;
        let (pairs, remainder) = value.as_chunks::<2>();
        ensure!(remainder.is_empty(), "invalid stored UTF-16 path");
        let units: Vec<_> = pairs.iter().copied().map(u16::from_be_bytes).collect();
        Ok(OsString::from_wide(&units))
    }
    #[cfg(not(any(unix, windows)))]
    Ok(OsString::from(String::from_utf8(value)?))
}

pub(super) fn worktree_lock(database: &Path, workspace: &Workspace) -> Result<PathBuf> {
    let home = database
        .parent()
        .and_then(Path::parent)
        .context("state database has no application-data directory")?;
    let key = blake3::hash(&encode(workspace.root.as_os_str()));
    Ok(home.join(format!("worktree-{}.lock", key.to_hex())))
}

pub(super) struct WorktreeLock(fs::File);

impl Drop for WorktreeLock {
    fn drop(&mut self) {
        // A child created concurrently can still hold the descriptor until
        // exec. Release the lock here without waiting for its last close.
        let _ = self.0.unlock();
    }
}

pub(super) fn lock_file(path: &Path) -> Result<WorktreeLock> {
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags, open};
        let file = fs::File::from(open(
            path,
            OFlags::RDWR | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::RUSR | Mode::WUSR,
        )?);
        check_private(&file.metadata()?)?;
        file
    };
    #[cfg(not(unix))]
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    ensure!(
        file.metadata()?.is_file(),
        "worktree lock must be a regular file"
    );
    file.try_lock()
        .context("worktree is locked by another Remeow operation")?;
    Ok(WorktreeLock(file))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn dropping_the_guard_unlocks_even_when_a_descriptor_is_inherited() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("lock");
        let guard = lock_file(&path).unwrap();
        // A fork can retain an open file description until close-on-exec.
        let inherited = guard.0.try_clone().unwrap();
        assert!(lock_file(&path).is_err());
        drop(guard);
        assert!(lock_file(&path).is_ok());
        drop(inherited);
    }
}

pub(crate) fn daemon_directory() -> Result<PathBuf> {
    let path = resolve_missing(&default_home()?.join("daemon"))?;
    create_private(&path, false)?;
    Ok(path)
}

pub(crate) fn verify_private_file(file: &fs::File) -> Result<()> {
    let metadata = file.metadata()?;
    ensure!(metadata.is_file(), "Daemon state must be a regular file");
    #[cfg(unix)]
    check_private(&metadata)?;
    Ok(())
}
