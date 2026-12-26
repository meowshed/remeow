// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! The changed files of the last review, to show something at the next start. It
//! is a hint and never evidence, so a damaged or missing one does no harm.

use std::{
    fs::File,
    io::{BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

use super::location;
use crate::vcs::{ChangeKind, Workspace};

pub(crate) type Listing = Vec<(PathBuf, ChangeKind)>;

/// More files than this are of no use on a screen.
const FILES: usize = 20_000;
const BYTES: u64 = 8 * 1024 * 1024;

pub(crate) fn last_listing(workspace: &Workspace) -> Option<Listing> {
    let home = location::default_home().ok()?;
    read(&folder(&home, workspace)?)
}

pub(crate) fn save_listing(workspace: &Workspace, files: &[(PathBuf, ChangeKind)]) -> Result<()> {
    let home = location::default_home()?;
    // A repository that was only looked at leaves no trace.
    folder(&home, workspace).map_or(Ok(()), |folder| write(&folder, files))
}

fn folder(home: &Path, workspace: &Workspace) -> Option<PathBuf> {
    let folder = home.join(location::workspace_key(workspace));
    let known = folder.join("state.sqlite3").symlink_metadata().is_ok();
    known.then_some(folder)
}

fn read(folder: &Path) -> Option<Listing> {
    let file = File::open(folder.join("changes.json")).ok()?;
    serde_json::from_reader(BufReader::new(file.take(BYTES))).ok()
}

fn write(folder: &Path, files: &[(PathBuf, ChangeKind)]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    let mut output = BufWriter::new(file.as_file_mut());
    serde_json::to_writer(&mut output, &files[..files.len().min(FILES)])
        .context("save the list of changed files")?;
    output.flush()?;
    drop(output);
    file.persist(folder.join("changes.json"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_or_missing_list_is_no_list() {
        let folder = tempfile::tempdir().unwrap();
        assert!(read(folder.path()).is_none());
        let files = vec![
            (PathBuf::from("src/new.rs"), ChangeKind::Added),
            (PathBuf::from("старый файл.rs"), ChangeKind::Deleted),
        ];
        write(folder.path(), &files).unwrap();
        assert_eq!(read(folder.path()).unwrap(), files);
        write(folder.path(), &[]).unwrap();
        assert_eq!(read(folder.path()).unwrap(), []);
        std::fs::write(folder.path().join("changes.json"), "[[\"src/n").unwrap();
        assert!(read(folder.path()).is_none());
    }
}
