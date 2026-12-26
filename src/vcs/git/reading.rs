// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Read the files of a comparison, and only those that may have changed.

use std::{
    collections::{BTreeSet, HashMap},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tokio_util::sync::CancellationToken;

use super::{
    MAX_COMPARISON_BYTES, differs,
    plumbing::{Index, ObjectEntry, Objects, Tree},
    read_version, version_bytes,
    worktree::{FileStamp, WorkingTree},
};
use crate::vcs::{Change, ChangeKind, Content, FileVersion, Provenance};

/// More readers than this mostly wait for the disk and for each other.
const READERS: usize = 4;
/// Fewer files than this are not worth another process.
const FILES_PER_READER: usize = 32;
/// A file system may only keep whole seconds or two. A file that was written this
/// recently can change again without a new time.
const SETTLED: Duration = Duration::from_secs(2);

/// What an earlier comparison read. The contents are shared with it.
#[derive(Default)]
pub(crate) struct Seen {
    pub(super) files: HashMap<PathBuf, Known>,
    pub(super) trust_executable_bit: bool,
}

pub(super) struct Known {
    /// None when the file may change without a trace.
    stamp: Option<FileStamp>,
    base: Option<ObjectEntry>,
    index: Option<ObjectEntry>,
    /// None when all three are the same, so nobody needs them.
    contents: Option<Contents>,
}

#[derive(Clone)]
struct Contents {
    base: Option<FileVersion>,
    index: Option<FileVersion>,
    working: Option<FileVersion>,
}

pub(super) struct Reading<'a> {
    pub root: &'a Path,
    pub base: &'a Tree,
    pub head: &'a Tree,
    pub index: &'a Index,
    pub untracked: &'a BTreeSet<PathBuf>,
    pub working: &'a WorkingTree,
    pub trust_executable_bit: bool,
    pub seen: Option<&'a Seen>,
    pub started: SystemTime,
}

type Read = (Option<Change>, Known);

impl Reading<'_> {
    /// The changes in the order of the paths, and what is known for the next time.
    pub(super) fn run(
        &self,
        paths: &[&PathBuf],
        cancel: &CancellationToken,
    ) -> io::Result<(Vec<Change>, HashMap<PathBuf, Known>)> {
        let next = AtomicUsize::new(0);
        let bytes = AtomicUsize::new(0);
        let work = || -> io::Result<Vec<(usize, Read)>> {
            let mut objects = None;
            let mut done = Vec::new();
            loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(path) = paths.get(at) else {
                    return Ok(done);
                };
                let read = if cancel.is_cancelled() {
                    Err(io::ErrorKind::Interrupted.into())
                } else {
                    self.read(path, &mut objects, &bytes)
                };
                match read {
                    Ok(read) => done.push((at, read)),
                    Err(error) => {
                        // The others have nothing left to do either.
                        next.store(paths.len(), Ordering::Relaxed);
                        return Err(error);
                    }
                }
            }
        };
        let readers = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(READERS)
            .min(paths.len().div_ceil(FILES_PER_READER));
        let mut read = std::thread::scope(|scope| {
            let others: Vec<_> = (1..readers).map(|_| scope.spawn(work)).collect();
            let mut read = work();
            for other in others {
                let more = super::joined(other);
                read = read.and_then(|mut all| {
                    all.extend(more?);
                    Ok(all)
                });
            }
            read
        })?;
        read.sort_unstable_by_key(|(at, _)| *at);
        let mut changes = Vec::new();
        let mut files = HashMap::with_capacity(read.len());
        for (at, (change, known)) in read {
            changes.extend(change);
            files.insert(paths[at].clone(), known);
        }
        Ok((changes, files))
    }

    fn read(
        &self,
        path: &PathBuf,
        objects: &mut Option<Objects>,
        bytes: &AtomicUsize,
    ) -> io::Result<Read> {
        let index_entry = self.index.get(path);
        let index = index_entry.and_then(|entry| entry.object.as_ref());
        let base = self.base.get(path);
        let head = self.head.get(path);
        let conflicted = index_entry.is_some_and(|entry| entry.conflicted);
        let untracked = self.untracked.contains(path);
        // Taken before the contents. A later write gives the file another one.
        let stamp = self.working.stamp(path);
        let known = self.seen.and_then(|seen| seen.files.get(path));
        let same_entries =
            known.is_some_and(|known| known.base.as_ref() == base && known.index.as_ref() == index);
        let same_file = same_entries
            && !conflicted
            && known.is_some_and(|known| known.stamp.is_some() && known.stamp == stamp);
        let stamp = stamp.filter(|stamp| settled(stamp, self.started));
        let remember = |stamp, contents| Known {
            stamp,
            base: base.cloned(),
            index: index.cloned(),
            contents,
        };
        if same_file && head == index && known.is_some_and(|known| known.contents.is_none()) {
            return Ok((None, remember(stamp, None)));
        }
        let known = known.and_then(|known| known.contents.as_ref());
        let contents = if let Some(known) = known.filter(|_| same_file) {
            known.clone()
        } else {
            let working = self.working.read(
                path,
                index.or(base).map(|entry| entry.mode),
                index_entry.is_some_and(|entry| entry.sparse),
                self.trust_executable_bit,
            );
            if let Some(known) = known.filter(|_| same_entries) {
                Contents {
                    working,
                    ..known.clone()
                }
            } else {
                let objects = match objects {
                    Some(objects) => objects,
                    None => objects.insert(Objects::open(self.root)?),
                };
                let previous = read_version(objects, base)?;
                let staged = if index == base {
                    previous.clone()
                } else {
                    read_version(objects, index)?
                };
                Contents {
                    base: previous,
                    index: staged,
                    working,
                }
            }
        };
        let sides = [&contents.base, &contents.index, &contents.working];
        let base_diff = differs(contents.base.as_ref(), contents.working.as_ref());
        let unstaged = differs(contents.index.as_ref(), contents.working.as_ref());
        let provenance = Provenance {
            staged: !conflicted && head != index,
            unstaged: !conflicted && !untracked && unstaged == Some(true),
            untracked,
            incomplete: base_diff.is_none()
                || unstaged.is_none()
                || sides.into_iter().flatten().any(|side| {
                    matches!(
                        side.content,
                        Content::Oversized { .. } | Content::Unavailable(_)
                    )
                }),
        };
        let kind = if conflicted {
            ChangeKind::Conflict
        } else {
            match (
                base_diff,
                contents.base.is_some(),
                contents.working.is_some(),
            ) {
                (None, _, _) => ChangeKind::Unavailable,
                (Some(true), false, _) => ChangeKind::Added,
                (Some(true), true, false) => ChangeKind::Deleted,
                (Some(true), true, true) => ChangeKind::Modified,
                (Some(false), _, _) if provenance.staged || provenance.unstaged => {
                    ChangeKind::IndexOnly
                }
                (Some(false), _, _) => return Ok((None, remember(stamp, None))),
            }
        };
        let size = sides.into_iter().flatten().map(version_bytes).sum();
        if bytes.fetch_add(size, Ordering::Relaxed) + size > MAX_COMPARISON_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                "Git comparison exceeds its content budget",
            ));
        }
        // What could not be read is tried again.
        let stamp = stamp.filter(|_| {
            !contents
                .working
                .as_ref()
                .is_none_or(|side| matches!(side.content, Content::Unavailable(_)))
        });
        let change = Change {
            path: path.clone(),
            renamed_from: None,
            kind,
            base: contents.base.clone(),
            index: contents.index.clone(),
            working: contents.working.clone(),
            provenance,
        };
        Ok((Some(change), remember(stamp, Some(contents))))
    }
}

fn settled(stamp: &FileStamp, started: SystemTime) -> bool {
    let limit = started
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .saturating_sub(SETTLED)
        .as_nanos() as i128;
    stamp.newest() < limit
}

#[cfg(all(test, unix))]
mod tests {
    use std::{
        fs::{self, File},
        process::Command,
    };

    use super::*;
    use crate::vcs::{VcsBackend, git::GitBackend};

    #[test]
    fn only_files_that_may_have_changed_are_read_again() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let git = |args: &[&str]| {
            let mut command = Command::new("git");
            command.current_dir(&root).args([
                "-c",
                "user.name=Reading Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ]);
            assert!(command.args(args).output().unwrap().status.success());
        };
        git(&["init", "--initial-branch=main"]);
        let write = |name: &str, text: &str| fs::write(root.join(name), text).unwrap();
        for name in ["kept", "edited", "removed", "staged", "back"] {
            write(name, "base\n");
        }
        // Enough for more than one reader.
        for index in 0..70 {
            write(&format!("many-{index:02}"), "base\n");
        }
        git(&["add", "."]);
        git(&["commit", "-m", "base"]);
        for name in ["kept", "edited", "removed", "staged", "back"] {
            write(name, "first\n");
        }
        for index in 0..70 {
            write(&format!("many-{index:02}"), &format!("{index}\n"));
        }
        let workspace = GitBackend.discover(&root).unwrap().unwrap();
        let base = GitBackend.resolve_base(&workspace, "HEAD").unwrap();
        let cancel = CancellationToken::new();
        let compare = |seen: Option<&Seen>| {
            GitBackend
                .compare_after(&workspace, &base, seen, None, &cancel)
                .unwrap()
        };
        let known = |seen: &Seen, name: &str| seen.files[Path::new(name)].stamp.is_some();
        // A file that was just written gives no promise.
        assert!(!known(&compare(None).1, "kept"));
        std::thread::sleep(SETTLED + Duration::from_millis(100));
        let (first, seen) = compare(None);
        assert_eq!(first.changes.len(), 75);
        assert!(first.changes.is_sorted_by_key(|change| &change.path));
        assert!(known(&seen, "kept"));

        write("edited", "other\n");
        fs::remove_file(root.join("removed")).unwrap();
        git(&["add", "staged"]);
        write("back", "base\n");
        write("new", "new\n");
        let (second, seen) = compare(Some(&seen));
        // It is what a comparison without any knowledge says.
        assert_eq!(second, compare(None).0);
        let working = |comparison: &crate::vcs::Comparison, name: &str| {
            let change = comparison
                .changes
                .iter()
                .find(|change| change.path == Path::new(name))
                .unwrap();
            match &change.working.as_ref().unwrap().content {
                Content::Text(bytes) => bytes.clone(),
                other => panic!("{other:?}"),
            }
        };
        // The same memory means that nobody read the file.
        for name in ["kept", "many-69"] {
            assert!(std::sync::Arc::ptr_eq(
                &working(&first, name),
                &working(&second, name)
            ));
        }
        assert!(known(&seen, "kept") && !known(&seen, "edited"));
        // The old time does not hide a write, because the other time is new.
        let time = fs::metadata(root.join("kept")).unwrap().modified().unwrap();
        write("kept", "later\n");
        File::options()
            .write(true)
            .open(root.join("kept"))
            .unwrap()
            .set_modified(time)
            .unwrap();
        assert_eq!(&*working(&compare(Some(&seen)).0, "kept"), b"later\n");
    }
}
