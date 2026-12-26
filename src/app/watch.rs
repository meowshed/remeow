// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use notify::{
    Config, Event, EventKind, PathOp, RecommendedWatcher, RecursiveMode, WatchPathConfig, Watcher,
    event::{CreateKind, ModifyKind, RemoveKind},
};
use tokio::sync::Notify;

use crate::vcs::{
    Workspace,
    git::{GitBackend, MetadataEvent, MetadataPaths},
};

const PATH_LIMIT: usize = 256;

#[cfg(any(target_os = "macos", all(test, unix)))]
mod reconcile;
mod records;

struct WatchHandle {
    _native: RecommendedWatcher,
    #[cfg(target_os = "macos")]
    _reconciliation: Option<reconcile::Reconciler>,
    _records: Option<records::Records>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Status {
    Clean,
    Changed(usize),
    /// The files are the same, but Git has another commit or index.
    Records,
    Unknown,
    Manual,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Observation {
    pub status: Status,
    pub observed_at: Option<u64>,
    pub last_path: Option<PathBuf>,
}

#[derive(Default)]
struct Pending {
    sequence: u64,
    observed_at: Option<u64>,
    last_path: Option<PathBuf>,
    paths: BTreeSet<PathBuf>,
    records: bool,
    lists: bool,
    unknown: bool,
    restart: bool,
    manual: bool,
}

impl Pending {
    fn apply(&mut self, signal: Signal) -> bool {
        let before = self.status();
        match signal {
            Signal::Ignore => return false,
            Signal::Paths(paths) if !self.unknown => {
                self.last_path = paths.last().cloned();
                for path in paths {
                    if self.paths.len() == PATH_LIMIT && !self.paths.contains(&path) {
                        self.unknown = true;
                        self.paths.clear();
                        break;
                    }
                    self.paths.insert(path);
                }
            }
            Signal::Unknown { restart } => {
                self.unknown = true;
                self.paths.clear();
                self.last_path = None;
                self.restart |= restart;
            }
            Signal::Paths(_) => {}
            Signal::Records => self.records = true,
            Signal::Lists { restart } => {
                self.lists = true;
                self.restart |= restart;
            }
        }
        self.observed_at = Some(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        );
        self.sequence += 1;
        self.status() != before
    }

    fn status(&self) -> Status {
        if self.unknown {
            Status::Unknown
        } else if self.manual {
            Status::Manual
        } else if !self.paths.is_empty() {
            Status::Changed(self.paths.len())
        } else if self.records {
            Status::Records
        } else {
            Status::Clean
        }
    }

    fn scanned(&mut self, sequence: u64) {
        if self.sequence == sequence && !self.restart {
            self.paths.clear();
            self.last_path = None;
            self.observed_at = None;
            self.records = false;
            self.lists = false;
            self.unknown = false;
        }
    }
}

#[derive(Default)]
struct Signals {
    pending: Mutex<Pending>,
    wake: Notify,
}

impl Signals {
    fn receive(&self, signal: Signal) {
        if self.pending.lock().unwrap().apply(signal) {
            self.wake.notify_one();
        }
    }
}

pub(crate) struct Monitor {
    _watcher: Option<Mutex<WatchHandle>>,
    _remote: Option<crate::daemon::WatchConnection>,
    signals: Arc<Signals>,
}

/// A monitor that starts together with the program, while the settings are read.
/// Nothing can be compared before it watches, so this saves its whole start.
pub(crate) struct Early(std::thread::JoinHandle<Option<(crate::vcs::WorkspaceId, Monitor)>>);

impl Early {
    pub(crate) fn start(directory: PathBuf) -> Self {
        Self(std::thread::spawn(move || {
            let choice = crate::vcs::BackendChoice::Auto;
            let workspace = crate::vcs::discover_repository(&directory, choice).ok()??;
            let monitor = Monitor::start(&workspace);
            Some((workspace.id, monitor))
        }))
    }

    /// The settings may have chosen another workspace.
    pub(crate) fn take(self, workspace: &Workspace) -> Option<Monitor> {
        let (id, monitor) = self.0.join().ok()??;
        (id == workspace.id && monitor.reusable()).then_some(monitor)
    }
}

impl Monitor {
    pub(crate) fn start(workspace: &Workspace) -> Self {
        let signals = Arc::new(Signals::default());
        let target = signals.clone();
        let remote = crate::daemon::watch(workspace, move |signal| target.receive(signal)).ok();
        let watcher = if remote.is_none() {
            let target = signals.clone();
            WatchPaths::for_workspace(workspace)
                .and_then(|paths| paths.start(workspace, move |signal| target.receive(signal)))
                .ok()
        } else {
            None
        };
        if watcher.is_none() && remote.is_none() {
            *signals.pending.lock().unwrap() = Pending {
                manual: true,
                ..Pending::default()
            };
        }
        Self {
            _watcher: watcher.map(Mutex::new),
            _remote: remote,
            signals,
        }
    }

    pub(crate) fn status(&self) -> Status {
        self.signals.pending.lock().unwrap().status()
    }

    pub(crate) fn service_label(&self) -> &'static str {
        if self.restart_required() {
            "watcher disconnected; refresh to reconnect"
        } else if self._remote.is_some() {
            "shared daemon watcher"
        } else if self._watcher.is_some() {
            "local watcher"
        } else {
            "manual refresh"
        }
    }

    pub(crate) fn observation(&self) -> Observation {
        let pending = self.signals.pending.lock().unwrap();
        Observation {
            status: pending.status(),
            observed_at: pending.observed_at,
            last_path: pending.last_path.clone(),
        }
    }

    pub(crate) fn restart_required(&self) -> bool {
        self.signals.pending.lock().unwrap().restart
    }

    /// Branches or worktrees came or went. Nothing else needs a new comparison.
    pub(crate) fn lists_changed(&self) -> bool {
        let pending = self.signals.pending.lock().unwrap();
        pending.lists && pending.status() == Status::Clean
    }

    pub(crate) fn might_affect(&self, path: &Path) -> bool {
        let pending = self.signals.pending.lock().unwrap();
        pending.unknown
            || pending
                .paths
                .iter()
                .any(|changed| path.starts_with(changed))
    }

    pub(crate) fn reusable(&self) -> bool {
        let pending = self.signals.pending.lock().unwrap();
        !pending.manual && !pending.restart
    }

    pub(crate) fn sequence(&self) -> u64 {
        self.signals.pending.lock().unwrap().sequence
    }

    pub(crate) fn scanned(&self, sequence: u64) {
        self.signals.pending.lock().unwrap().scanned(sequence);
    }

    pub(crate) async fn changed(&self) {
        self.signals.wake.notified().await;
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) enum Signal {
    Ignore,
    Paths(#[serde(with = "native_paths")] Vec<PathBuf>),
    Unknown {
        restart: bool,
    },
    /// Another commit, branch or index.
    Records,
    /// Other branches or worktrees, or records with the same content.
    Lists {
        restart: bool,
    },
}

#[derive(Clone)]
struct WatchPaths {
    root: PathBuf,
    metadata: Option<MetadataPaths>,
    marker: Option<PathBuf>,
}

impl WatchPaths {
    fn for_workspace(workspace: &Workspace) -> io::Result<Self> {
        let metadata = if workspace.is_git() {
            Some(GitBackend.metadata_paths(workspace)?)
        } else {
            None
        };
        Ok(Self {
            root: workspace.root.clone(),
            metadata,
            marker: workspace
                .script
                .as_ref()
                .map(|script| script.marker().to_owned()),
        })
    }

    fn inventory(&self) -> io::Result<Vec<(PathBuf, RecursiveMode)>> {
        let mut paths = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            if !matches!(entry.file_name().to_str(), Some(".git" | ".jj"))
                && self
                    .marker
                    .as_ref()
                    .is_none_or(|marker| marker.as_os_str() != entry.file_name())
                && entry.file_type()?.is_dir()
            {
                if paths.len() >= PATH_LIMIT {
                    return Err(io::Error::other("too many top-level watch directories"));
                }
                paths.push((entry.path(), RecursiveMode::Recursive));
            }
        }
        paths.extend(
            self.metadata
                .iter()
                .flat_map(|metadata| metadata.directories())
                .map(|(path, recursive)| {
                    let mode = if recursive {
                        RecursiveMode::Recursive
                    } else {
                        RecursiveMode::NonRecursive
                    };
                    (path, mode)
                }),
        );
        if let Some(parent) = self.root.parent() {
            paths.push((parent.to_owned(), RecursiveMode::NonRecursive));
        }
        paths.push((self.root.clone(), RecursiveMode::NonRecursive));
        paths.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        paths.dedup_by(|a, b| a.0 == b.0);
        Ok(paths)
    }

    fn start(
        self,
        workspace: &Workspace,
        receive: impl Fn(Signal) + Send + Sync + 'static,
    ) -> io::Result<WatchHandle> {
        let paths = self.inventory()?;
        let classifier = self.clone();
        let receive = Arc::new(receive);
        let callback = receive.clone();
        let records = if self.metadata.is_some() {
            records::Records::start(workspace.clone(), receive.clone()).ok()
        } else {
            None
        };
        let record_hint = records.as_ref().map(|worker| worker.hint.clone());
        let callback = move |signal| match (&signal, &record_hint) {
            (Signal::Records, Some(hint)) => {
                let _ = hint.try_send(());
            }
            _ => callback(signal),
        };
        #[cfg(target_os = "macos")]
        let reconciliation = if workspace.script.is_none() {
            reconcile::Reconciler::start(
                workspace.clone(),
                self.clone(),
                Arc::new(callback.clone()),
            )
            .ok()
        } else {
            None
        };
        #[cfg(target_os = "macos")]
        let hint = reconciliation.as_ref().map(|worker| worker.hint.clone());
        let mut watcher = RecommendedWatcher::new(
            move |event: notify::Result<Event>| {
                #[cfg(target_os = "macos")]
                let lost = event.as_ref().map_or(true, Event::need_rescan);
                let signal = match event {
                    Ok(event) => classifier.classify(event),
                    Err(_) => Signal::Unknown { restart: true },
                };
                #[cfg(target_os = "macos")]
                if let Some(hint) = &hint {
                    if !matches!(signal, Signal::Ignore) {
                        let _ = hint.try_send(());
                    }
                    // Darwin can deliver events predating the watch's initial
                    // scan. Only emit normal hints once metadata differs.
                    // Explicit event loss still invalidates the subscription.
                    if !lost {
                        return;
                    }
                }
                callback(signal);
            },
            Config::default().with_follow_symlinks(false),
        )
        .map_err(io::Error::other)?;
        // FSEvents restarts its native stream for every individual watch call.
        // Install the complete path inventory in one operation before scanning.
        watcher
            .update_paths(
                paths
                    .iter()
                    .map(|(path, mode)| PathOp::Watch(path.clone(), WatchPathConfig::new(*mode)))
                    .collect(),
            )
            .map_err(io::Error::other)?;
        // The parent and root are armed now. If the inventory changed while
        // preparing the registration, the next refresh must rebuild it.
        if self.inventory()? != paths {
            receive(Signal::Unknown { restart: true });
        }
        Ok(WatchHandle {
            _native: watcher,
            #[cfg(target_os = "macos")]
            _reconciliation: reconciliation,
            _records: records,
        })
    }

    fn classify(&self, event: Event) -> Signal {
        if event.need_rescan() {
            return Signal::Unknown { restart: true };
        }
        if matches!(event.kind, EventKind::Access(_)) {
            return Signal::Ignore;
        }
        if event.paths.is_empty() {
            return Signal::Unknown { restart: false };
        }
        let structural = matches!(
            event.kind,
            EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
        );
        let folder = matches!(
            event.kind,
            EventKind::Create(CreateKind::Folder) | EventKind::Remove(RemoveKind::Folder)
        );
        let mut paths = Vec::new();
        let mut record = false;
        for path in event.paths {
            if path == self.root {
                if structural {
                    return Signal::Unknown { restart: true };
                }
                continue;
            }
            match self
                .metadata
                .as_ref()
                .and_then(|metadata| metadata.classify(&path, structural))
            {
                Some(MetadataEvent::Ignore) => continue,
                Some(MetadataEvent::Record) => {
                    record = true;
                    continue;
                }
                Some(MetadataEvent::Worktrees) => return Signal::Lists { restart: true },
                Some(MetadataEvent::Changed) => return Signal::Unknown { restart: false },
                Some(MetadataEvent::Reattach) => return Signal::Unknown { restart: true },
                None => {}
            }
            let Ok(relative) = path.strip_prefix(&self.root) else {
                continue;
            };
            if matches!(relative.to_str(), Some(".git" | ".jj")) {
                return Signal::Unknown { restart: true };
            }
            if self
                .marker
                .as_ref()
                .is_some_and(|marker| relative.starts_with(marker))
            {
                return Signal::Unknown {
                    restart: relative.components().count() == 1,
                };
            }
            if folder || (structural && fs::symlink_metadata(&path).is_ok_and(|info| info.is_dir()))
            {
                return Signal::Unknown {
                    restart: relative.components().count() == 1,
                };
            }
            paths.push(relative.to_owned());
        }
        if !paths.is_empty() {
            Signal::Paths(paths)
        } else if record {
            Signal::Records
        } else {
            Signal::Ignore
        }
    }
}

pub(crate) struct Feed {
    _watcher: Mutex<WatchHandle>,
    events: tokio::sync::broadcast::Sender<Signal>,
    restart: Arc<AtomicBool>,
}

impl Feed {
    pub(crate) fn new(workspace: &Workspace) -> anyhow::Result<Arc<Self>> {
        let (events, _) = tokio::sync::broadcast::channel(256);
        let sender = events.clone();
        let restart = Arc::new(AtomicBool::new(false));
        let invalidated = Arc::clone(&restart);
        let watcher = WatchPaths::for_workspace(workspace)?.start(workspace, move |signal| {
            if matches!(
                signal,
                Signal::Unknown { restart: true } | Signal::Lists { restart: true }
            ) {
                invalidated.store(true, Ordering::Release);
            }
            if !matches!(signal, Signal::Ignore) {
                let _ = sender.send(signal);
            }
        })?;
        Ok(Arc::new(Self {
            _watcher: Mutex::new(watcher),
            events,
            restart,
        }))
    }

    pub(crate) fn reusable(&self) -> bool {
        !self.restart.load(Ordering::Acquire)
    }

    pub(crate) fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Signal> {
        self.events.subscribe()
    }
}

mod native_paths {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::path::PathBuf;

    pub(super) fn serialize<S: Serializer>(
        paths: &[PathBuf],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        paths
            .iter()
            .map(|path| crate::store::encode_path(path.as_os_str()))
            .collect::<Vec<_>>()
            .serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<PathBuf>, D::Error> {
        Vec::<Vec<u8>>::deserialize(deserializer)?
            .into_iter()
            .map(|path| {
                crate::store::decode_path(path)
                    .map(PathBuf::from)
                    .map_err(serde::de::Error::custom)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{Flag, RenameMode};

    fn paths(root: &Path) -> WatchPaths {
        WatchPaths {
            root: root.join("first"),
            metadata: Some(MetadataPaths::new(
                root.join("git/worktrees/first"),
                root.join("git"),
            )),
            marker: None,
        }
    }

    #[test]
    fn counts_distinct_paths_and_keeps_writes_arriving_during_a_scan() {
        let paths = paths(Path::new("/fixture"));
        let mut pending = Pending::default();
        let write = || {
            paths.classify(
                Event::new(EventKind::Modify(ModifyKind::Any))
                    .add_path(paths.root.join("draft.rs")),
            )
        };
        assert!(pending.apply(write()));
        assert_eq!(pending.status(), Status::Changed(1));
        let scan = pending.sequence;
        assert!(!pending.apply(write()));
        pending.scanned(scan);
        assert_eq!(pending.status(), Status::Changed(1));
        pending.scanned(pending.sequence);
        assert_eq!(pending.status(), Status::Clean);

        assert!(
            pending.apply(
                paths.classify(
                    Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Both)))
                        .add_path(paths.root.join("draft.tmp"))
                        .add_path(paths.root.join("draft.rs")),
                )
            )
        );
        assert!(!pending.apply(paths.classify(
            Event::new(EventKind::Remove(RemoveKind::File)).add_path(paths.root.join("draft.rs"))
        )));
        assert_eq!(pending.status(), Status::Changed(2));
    }

    #[test]
    fn isolates_worktrees_and_treats_metadata_and_lost_events_as_invalidation() {
        let paths = paths(Path::new("/fixture"));
        let mut pending = Pending::default();
        for unrelated in [
            paths.root.with_file_name("other").join("main.rs"),
            PathBuf::from("/fixture/git/objects/pack/foo"),
            PathBuf::from("/fixture/git/worktrees/first/index.lock"),
        ] {
            assert!(!pending.apply(
                paths.classify(Event::new(EventKind::Modify(ModifyKind::Any)).add_path(unrelated))
            ));
        }
        assert!(
            pending.apply(
                paths.classify(
                    Event::new(EventKind::Modify(ModifyKind::Any))
                        .add_path("/fixture/git/worktrees/first/index".into())
                )
            )
        );
        assert_eq!(pending.status(), Status::Records);
        pending.scanned(pending.sequence);
        assert_eq!(pending.status(), Status::Clean);
        assert!(!pending.apply(Signal::Lists { restart: false }));
        assert_eq!(pending.status(), Status::Clean);
        assert!(pending.apply(paths.classify(Event::new(EventKind::Other).set_flag(Flag::Rescan))));
        assert!(pending.restart);
        pending.scanned(pending.sequence);
        assert_eq!(pending.status(), Status::Unknown);
    }

    #[test]
    fn bounds_dirty_paths_and_recovers_with_manual_refresh() {
        let mut pending = Pending::default();
        pending.apply(Signal::Paths(
            (0..=PATH_LIMIT).map(|id| id.to_string().into()).collect(),
        ));
        assert_eq!(pending.status(), Status::Unknown);
        assert!(pending.paths.is_empty());
        pending.scanned(pending.sequence);
        assert_eq!(pending.status(), Status::Clean);
        let signals = Arc::new(Signals::default());
        let manual = Monitor {
            _watcher: None,
            _remote: None,
            signals,
        };
        manual.signals.pending.lock().unwrap().manual = true;
        assert!(!manual.reusable());
        manual.scanned(manual.sequence());
        assert_eq!(manual.status(), Status::Manual);
    }
}
