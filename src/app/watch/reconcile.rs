// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Metadata reconciliation for macOS when the native event service is delayed.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

use notify::RecursiveMode;

use super::{PATH_LIMIT, Signal, WatchPaths};
use crate::vcs::{Workspace, git::MetadataEvent};

const INTERVAL: Duration = Duration::from_secs(1);
const MIN_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Clone, Debug, Eq, PartialEq)]
struct Stamp {
    device: u64,
    inode: u64,
    length: u64,
    mode: u32,
    directory: bool,
    modified: (i64, i64),
    changed: (i64, i64),
}

fn stamp(path: &Path) -> io::Result<Option<Stamp>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    Ok(Some(Stamp {
        device: metadata.dev(),
        inode: metadata.ino(),
        length: metadata.len(),
        mode: metadata.mode(),
        directory: metadata.is_dir(),
        modified: (metadata.mtime(), metadata.mtime_nsec()),
        changed: (metadata.ctime(), metadata.ctime_nsec()),
    }))
}

#[derive(Eq, PartialEq)]
struct WatchedDirectory {
    path: PathBuf,
    mode: RecursiveMode,
    identity: Option<(u64, u64)>,
}

struct Snapshot {
    worktrees: Option<WatchedDirectory>,
    topology: Vec<WatchedDirectory>,
    files: BTreeMap<PathBuf, Option<[i128; 8]>>,
    metadata: BTreeMap<PathBuf, Option<Stamp>>,
    records: BTreeMap<PathBuf, Option<Stamp>>,
}

impl Snapshot {
    fn read(workspace: &Workspace, paths: &WatchPaths) -> io::Result<Self> {
        let mut topology: Vec<_> = paths
            .inventory()?
            .into_iter()
            .map(|(path, mode)| {
                let identity = stamp(&path)?.map(|stamp| (stamp.device, stamp.inode));
                Ok(WatchedDirectory {
                    path,
                    mode,
                    identity,
                })
            })
            .collect::<io::Result<_>>()?;
        let worktrees = topology
            .iter()
            .position(|directory| {
                let metadata = paths.metadata.as_ref();
                metadata.is_some_and(|metadata| metadata.lists_worktrees(&directory.path))
            })
            .map(|index| topology.remove(index));
        let files = workspace.source_fingerprints()?;
        let mut metadata = BTreeMap::new();
        let mut records = BTreeMap::new();
        // A linked worktree's .git marker is a file, and Jujutsu's marker is
        // a directory. Retain the identity of either across replacement.
        for marker in [".git", ".jj"] {
            let path = workspace.root.join(marker);
            if let Some(stamp) = stamp(&path)? {
                if stamp.directory {
                    topology.push(WatchedDirectory {
                        path,
                        mode: RecursiveMode::NonRecursive,
                        identity: Some((stamp.device, stamp.inode)),
                    });
                } else {
                    metadata.insert(path, Some(stamp));
                }
            }
        }
        if let Some(paths) = &paths.metadata {
            for (root, recursive) in paths.directories() {
                let walker = ignore::WalkBuilder::new(root)
                    .standard_filters(false)
                    .follow_links(false)
                    .max_depth((!recursive).then_some(1))
                    .build();
                for entry in walker {
                    let entry = entry.map_err(io::Error::other)?;
                    let path = entry.into_path();
                    let kept = match paths.classify(&path, false) {
                        Some(MetadataEvent::Changed) => &mut metadata,
                        Some(MetadataEvent::Record) => &mut records,
                        _ => continue,
                    };
                    kept.insert(path.clone(), stamp(&path)?);
                }
            }
        }
        Ok(Self {
            worktrees,
            topology,
            files,
            metadata,
            records,
        })
    }

    fn difference(&self, current: &Self) -> Signal {
        if self.topology != current.topology {
            return Signal::Unknown { restart: true };
        }
        if self.metadata != current.metadata {
            return Signal::Unknown { restart: false };
        }
        let mut changed = BTreeSet::new();
        for path in self.files.keys().chain(current.files.keys()) {
            if self.files.get(path) != current.files.get(path) {
                changed.insert(path.clone());
                if changed.len() > PATH_LIMIT {
                    return Signal::Unknown { restart: false };
                }
            }
        }
        if changed.is_empty() {
            Signal::Ignore
        } else {
            Signal::Paths(changed.into_iter().collect())
        }
    }
}

pub(super) struct Reconciler {
    // Dropping the native callback and this sender wakes the worker when the
    // last watch owner disconnects. Hints coalesce into a single pending scan.
    pub(super) hint: mpsc::SyncSender<()>,
}

impl Reconciler {
    pub(super) fn start(
        workspace: Workspace,
        paths: WatchPaths,
        receive: Arc<impl Fn(Signal) + Send + Sync + 'static>,
    ) -> io::Result<Self> {
        let started = Instant::now();
        let mut previous = Some(Snapshot::read(&workspace, &paths)?);
        let initial_minimum = MIN_INTERVAL.max(started.elapsed().saturating_mul(8));
        let (hint, pending) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("remeow-watch-reconcile".into())
            .spawn(move || {
                let mut minimum = initial_minimum;
                let mut delay = INTERVAL.max(minimum);
                loop {
                    let earliest = Instant::now() + minimum;
                    if pending.recv_timeout(delay) == Err(mpsc::RecvTimeoutError::Disconnected) {
                        break;
                    }
                    // A burst of FSEvents hints may request an earlier scan,
                    // but must not keep a large checkout continuously scanning.
                    loop {
                        let remaining = earliest.saturating_duration_since(Instant::now());
                        if remaining.is_zero() {
                            break;
                        }
                        match pending.recv_timeout(remaining) {
                            Ok(()) => {}
                            Err(mpsc::RecvTimeoutError::Timeout) => break,
                            Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        }
                    }
                    let started = Instant::now();
                    let current = Snapshot::read(&workspace, &paths).ok();
                    minimum = MIN_INTERVAL.max(started.elapsed().saturating_mul(8));
                    delay = INTERVAL.max(minimum);
                    // A scan holds no watcher handle. Check that the owner
                    // still has a sender before emitting a completed scan.
                    if pending.try_recv() == Err(mpsc::TryRecvError::Disconnected) {
                        break;
                    }
                    let signal = match (&previous, &current) {
                        (Some(previous), Some(current)) => previous.difference(current),
                        (None, None) => Signal::Ignore,
                        (Some(_), None) => Signal::Unknown { restart: true },
                        (None, Some(_)) => Signal::Unknown { restart: false },
                    };
                    let (records, lists) = match (&previous, &current) {
                        (Some(previous), Some(current)) => (
                            previous.records != current.records,
                            previous.worktrees != current.worktrees,
                        ),
                        _ => (false, false),
                    };
                    previous = current;
                    if records {
                        receive(Signal::Records);
                    }
                    if lists {
                        receive(Signal::Lists { restart: true });
                    }
                    if !matches!(signal, Signal::Ignore) {
                        receive(signal);
                    }
                }
            })?;
        Ok(Self { hint })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcs::{BackendChoice, discover_workspace_with};

    #[test]
    fn reconciles_unreported_writes_and_ignores_unchanged_hints() {
        let area = tempfile::tempdir().unwrap();
        let root = area.path().join("worktree");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("source.txt"), "first").unwrap();
        fs::write(root.join(".gitignore"), "build/\n").unwrap();
        fs::create_dir(root.join("build")).unwrap();
        fs::write(root.join("build/ignored.txt"), "first").unwrap();
        let workspace = discover_workspace_with(&root, Some(&root), BackendChoice::Auto).unwrap();
        let paths = WatchPaths::for_workspace(&workspace).unwrap();
        let before = Snapshot::read(&workspace, &paths).unwrap();
        fs::write(root.join("build/ignored.txt"), "second").unwrap();
        assert!(matches!(
            before.difference(&Snapshot::read(&workspace, &paths).unwrap()),
            Signal::Ignore
        ));
        let (tx, rx) = mpsc::channel();
        let reconciliation = Reconciler::start(
            workspace,
            paths,
            Arc::new(move |signal| {
                let _ = tx.send(signal);
            }),
        )
        .unwrap();
        // A delayed native hint without a disk change must not dirty a view.
        reconciliation.hint.try_send(()).unwrap();
        assert!(matches!(
            rx.recv_timeout(Duration::from_millis(300)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        // No native hint is delivered for this same-length edit.
        fs::write(root.join("source.txt"), "later").unwrap();
        assert!(
            matches!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), Signal::Paths(paths) if paths == [PathBuf::from("source.txt")])
        );
        drop(reconciliation);
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(3)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
    }
}
