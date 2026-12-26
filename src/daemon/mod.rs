// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! User-local shared services. Each connection owns its subscription,
//! while the service owns expensive workspace resources.

pub(crate) mod language;
mod wire;

use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    net::{Ipv4Addr, SocketAddrV4, TcpStream as BlockingStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, OnceLock, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{Mutex, Semaphore},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;

use crate::{
    app::watch,
    store,
    vcs::{BackendChoice, Workspace, WorkspaceId, discover_workspace_with},
};

const VERSION: u32 = 2;
// Multiple TUI readers and their watchers can share each of the 64 servers.
const MAX_SUBSCRIPTIONS: usize = 256;
const MAX_CONNECTIONS: usize = MAX_SUBSCRIPTIONS + 32;
const HANDSHAKE: Duration = Duration::from_secs(3);
const IDLE: Duration = Duration::from_secs(5);
/// Open connections and language servers have time to close.
const STOP: Duration = Duration::from_secs(10);
static ENABLED: OnceLock<()> = OnceLock::new();

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Endpoint {
    version: u32,
    port: u16,
    token: String,
    pid: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
struct WorkspaceKey {
    backend: String,
    root: Vec<u8>,
    identity: Vec<u8>,
}

impl WorkspaceKey {
    fn new(workspace: &Workspace) -> Result<Self> {
        ensure!(
            workspace.script.is_none(),
            "Scripted workspaces use the local service"
        );
        Ok(Self {
            backend: workspace.id.backend.0.clone(),
            root: store::encode_path(workspace.root.as_os_str()),
            identity: store::encode_path(workspace.id.identity.as_os_str()),
        })
    }

    fn discover(&self) -> Result<Workspace> {
        let root = PathBuf::from(store::decode_path(self.root.clone())?);
        let identity = PathBuf::from(store::decode_path(self.identity.clone())?);
        let workspace = match self.backend.as_str() {
            "directory" => discover_workspace_with(&root, Some(&root), BackendChoice::Auto)?,
            "git" => discover_workspace_with(&root, None, BackendChoice::Git)?,
            "jj" => discover_workspace_with(&root, None, BackendChoice::Jj)?,
            _ => anyhow::bail!("Unsupported shared workspace backend"),
        };
        ensure!(
            workspace.root == root
                && workspace.id
                    == WorkspaceId {
                        backend: crate::vcs::BackendId(self.backend.clone()),
                        identity,
                    },
            "Workspace identity changed"
        );
        Ok(workspace)
    }
}

#[derive(Serialize, Deserialize)]
enum Request {
    Status,
    Persist,
    Stop,
    Watch(WorkspaceKey),
    Language(Box<language::Launch>),
}

#[derive(Serialize, Deserialize)]
struct Hello {
    version: u32,
    token: String,
    request: Request,
}

#[derive(Serialize, Deserialize)]
enum Response {
    Ready,
    Status {
        pid: u32,
        subscriptions: usize,
        workspaces: usize,
        language_servers: usize,
    },
    Error(String),
}

struct Shared {
    watches: Mutex<HashMap<WorkspaceKey, Weak<watch::Feed>>>,
    language: language::Pool,
    subscriptions: Arc<Semaphore>,
    stop: CancellationToken,
    persistent: AtomicBool,
}

impl Shared {
    fn new(idle: bool) -> Arc<Self> {
        Arc::new(Self {
            watches: Mutex::new(HashMap::new()),
            language: language::Pool::default(),
            subscriptions: Arc::new(Semaphore::new(MAX_SUBSCRIPTIONS)),
            stop: CancellationToken::new(),
            persistent: AtomicBool::new(!idle),
        })
    }

    async fn watch(&self, key: WorkspaceKey) -> Result<Arc<watch::Feed>> {
        let mut watches = self.watches.lock().await;
        watches.retain(|_, feed| feed.strong_count() > 0);
        if let Some(feed) = watches.get(&key).and_then(Weak::upgrade)
            && feed.reusable()
        {
            return Ok(feed);
        }
        let workspace = key.clone();
        let feed =
            tokio::task::spawn_blocking(move || watch::Feed::new(&workspace.discover()?)).await??;
        watches.insert(key, Arc::downgrade(&feed));
        Ok(feed)
    }

    async fn status(&self) -> Response {
        Response::Status {
            pid: std::process::id(),
            subscriptions: MAX_SUBSCRIPTIONS - self.subscriptions.available_permits(),
            workspaces: self
                .watches
                .lock()
                .await
                .values()
                .filter(|feed| feed.strong_count() > 0)
                .count(),
            language_servers: self.language.count().await,
        }
    }
}

fn directory() -> Result<PathBuf> {
    store::daemon_directory()
}

fn endpoint(directory: &Path) -> Result<Endpoint> {
    let path = directory.join("endpoint.json");
    let file = File::open(&path)?;
    store::verify_private_file(&file)?;
    ensure!(file.metadata()?.len() <= 4096, "Invalid daemon endpoint");
    let endpoint: Endpoint = serde_json::from_reader(file)?;
    ensure!(
        endpoint.version == VERSION,
        "Incompatible daemon protocol version"
    );
    Ok(endpoint)
}

fn connect(directory: &Path, request: Request) -> Result<(BlockingStream, Response)> {
    let endpoint = endpoint(directory)?;
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, endpoint.port);
    let mut stream = BlockingStream::connect_timeout(&address.into(), HANDSHAKE)?;
    stream.set_read_timeout(Some(HANDSHAKE))?;
    stream.set_write_timeout(Some(HANDSHAKE))?;
    wire::write_blocking(
        &mut stream,
        &Hello {
            version: VERSION,
            token: endpoint.token,
            request,
        },
    )?;
    let response: Response = wire::read_blocking(&mut stream)?;
    if let Response::Error(message) = response {
        anyhow::bail!("{message}");
    }
    stream.set_read_timeout(None)?;
    Ok((stream, response))
}

fn spawn(directory: &Path, idle: bool) -> Result<()> {
    if connect(directory, Request::Status).is_ok() {
        return Ok(());
    }
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(["daemon", "serve"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if idle {
        command.arg("--idle");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0000_0008 | 0x0000_0200);
    }
    let mut child = command.spawn().context("Start ReMeow daemon")?;
    let deadline = Instant::now() + HANDSHAKE;
    loop {
        if connect(directory, Request::Status).is_ok() {
            // Reap the detached child on platforms where an exited child remains
            // associated with this process.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(());
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Daemon did not become ready");
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

pub(crate) fn enable() {
    ENABLED.get_or_init(|| ());
}

fn available() -> Result<PathBuf> {
    ensure!(
        ENABLED.get().is_some(),
        "Shared services are disabled in this process"
    );
    let directory = directory()?;
    spawn(&directory, true)?;
    Ok(directory)
}

/// User-facing lifecycle commands use the same local authenticated contract.
pub fn start() -> Result<()> {
    let directory = directory()?;
    spawn(&directory, false)?;
    let (_, response) = connect(&directory, Request::Persist)?;
    ensure!(
        matches!(response, Response::Ready),
        "Unexpected daemon response"
    );
    status()
}

pub fn status() -> Result<()> {
    let (_, response) = connect(&directory()?, Request::Status)?;
    let Response::Status {
        pid,
        subscriptions,
        workspaces,
        language_servers,
    } = response
    else {
        anyhow::bail!("Unexpected daemon response");
    };
    println!(
        "ReMeow daemon {pid} · {subscriptions} subscriptions · {workspaces} watched workspaces · {language_servers} language servers"
    );
    Ok(())
}

pub fn stop() -> Result<()> {
    let directory = directory()?;
    let token = endpoint(&directory)?.token;
    let (_, response) = connect(&directory, Request::Stop)?;
    ensure!(
        matches!(response, Response::Ready),
        "Unexpected daemon response"
    );
    // The answer comes before the end. A command after this one must not find
    // the old daemon, and a new daemon needs its lock.
    let deadline = Instant::now() + STOP;
    let lock = private_file(&directory.join("daemon.lock"), false)?;
    while endpoint(&directory).is_ok_and(|now| now.token == token) || lock.try_lock().is_err() {
        // Another process may have started the next daemon already.
        if endpoint(&directory).is_ok_and(|now| now.token != token) {
            break;
        }
        ensure!(Instant::now() < deadline, "The daemon is still stopping");
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

pub async fn serve(idle: bool) -> Result<()> {
    let directory = directory()?;
    let lock = private_file(&directory.join("daemon.lock"), false)?;
    if lock.try_lock().is_err() {
        return Ok(());
    }
    let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).await?;
    let mut secret = [0; 32];
    getrandom::fill(&mut secret).map_err(|error| anyhow::anyhow!("{error}"))?;
    let endpoint = Endpoint {
        version: VERSION,
        port: listener.local_addr()?.port(),
        token: blake3::Hash::from_bytes(secret).to_hex().to_string(),
        pid: std::process::id(),
    };
    let temporary = directory.join(format!("endpoint-{}.tmp", endpoint.pid));
    serde_json::to_writer(private_file(&temporary, true)?, &endpoint)?;
    let published = directory.join("endpoint.json");
    if published.exists() {
        fs::remove_file(&published)?;
    }
    fs::rename(&temporary, &published)?;
    let shared = Shared::new(idle);
    let mut connections = JoinSet::new();
    let stopping = async {
        if let Ok(signal) = crate::stop_signal()
            && signal.await.is_ok()
        {
            return;
        }
        // Detached Windows processes may have no console control handler.
        std::future::pending::<()>().await;
    };
    tokio::pin!(stopping);
    let mut last_busy = Instant::now();
    loop {
        tokio::select! {
            _ = shared.stop.cancelled() => break,
            _ = &mut stopping => break,
            result = listener.accept(), if connections.len() < MAX_CONNECTIONS => {
                let (stream, _) = result?;
                let shared = shared.clone();
                let token = endpoint.token.clone();
                connections.spawn(async move { let _ = connection(stream, shared, token).await; });
            }
            _ = connections.join_next(), if !connections.is_empty() => {}
            _ = tokio::time::sleep(Duration::from_millis(250)) => {
                if !published.exists() { break; }
                if shared.subscriptions.available_permits() != MAX_SUBSCRIPTIONS { last_busy = Instant::now(); }
                else if !shared.persistent.load(Ordering::Acquire) && last_busy.elapsed() >= IDLE { break; }
            }
        }
    }
    shared.stop.cancel();
    // Connections close their subscriptions before the last service is stopped.
    let _ = tokio::time::timeout(HANDSHAKE, async {
        while connections.join_next().await.is_some() {}
    })
    .await;
    connections.shutdown().await;
    shared.language.shutdown().await;
    match fs::remove_file(&published) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

fn private_file(path: &Path, new: bool) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(!new).create_new(new);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    store::verify_private_file(&file)?;
    Ok(file)
}

async fn connection(mut stream: TcpStream, shared: Arc<Shared>, token: String) -> Result<()> {
    let hello: Hello = tokio::time::timeout(HANDSHAKE, wire::read(&mut stream)).await??;
    ensure!(
        hello.version == VERSION && hello.token == token,
        "Invalid daemon handshake"
    );
    match hello.request {
        Request::Status => wire::write(&mut stream, &shared.status().await).await?,
        Request::Persist => {
            shared.persistent.store(true, Ordering::Release);
            wire::write(&mut stream, &Response::Ready).await?;
        }
        Request::Stop => {
            wire::write(&mut stream, &Response::Ready).await?;
            shared.stop.cancel();
        }
        request => {
            let _permit = match shared.subscriptions.clone().try_acquire_owned() {
                Ok(permit) => permit,
                Err(_) => {
                    wire::write(
                        &mut stream,
                        &Response::Error("Too many daemon subscriptions".into()),
                    )
                    .await?;
                    return Ok(());
                }
            };
            match request {
                Request::Watch(key) => {
                    let feed = match shared.watch(key).await {
                        Ok(feed) => feed,
                        Err(error) => {
                            wire::write(&mut stream, &Response::Error(error.to_string())).await?;
                            return Ok(());
                        }
                    };
                    let mut events = feed.subscribe();
                    wire::write(&mut stream, &Response::Ready).await?;
                    // A native invalidation can precede this connection's subscription.
                    // The new client must still know it needs to reattach on refresh.
                    if !feed.reusable() {
                        wire::write(&mut stream, &watch::Signal::Unknown { restart: true }).await?;
                    }
                    let (mut reader, mut writer) = stream.split();
                    let mut sentinel = [0; 1];
                    loop {
                        use tokio::io::AsyncReadExt;
                        let event = tokio::select! {
                            _ = shared.stop.cancelled() => break,
                            _ = reader.read(&mut sentinel) => break,
                            event = events.recv() => match event {
                                Ok(event) => event,
                                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => watch::Signal::Unknown { restart: true },
                                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                            }
                        };
                        wire::write(&mut writer, &event).await?;
                    }
                }
                Request::Language(launch) => {
                    shared
                        .language
                        .attach(stream, *launch, &shared.stop)
                        .await?
                }
                _ => unreachable!(),
            }
        }
    }
    Ok(())
}

/// Reader thread uses the same local Pending accumulator as a direct watcher.
/// Closing the socket releases the daemon subscription.
pub(crate) struct WatchConnection {
    stream: BlockingStream,
}

impl Drop for WatchConnection {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

pub(crate) fn watch(
    workspace: &Workspace,
    receive: impl Fn(watch::Signal) + Send + 'static,
) -> Result<WatchConnection> {
    let key = WorkspaceKey::new(workspace)?;
    let (mut stream, response) = connect(&available()?, Request::Watch(key))?;
    ensure!(
        matches!(response, Response::Ready),
        "Unexpected watch response"
    );
    let connection = WatchConnection {
        stream: stream.try_clone()?,
    };
    std::thread::spawn(move || {
        while let Ok(event) = wire::read_blocking(&mut stream) {
            receive(event);
        }
        receive(watch::Signal::Unknown { restart: true });
    });
    Ok(connection)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn shared_watch_replaces_invalidated_topology_for_new_subscribers() {
        let area = tempfile::tempdir().unwrap();
        let root = area.path().join("worktree");
        fs::create_dir(&root).unwrap();
        let workspace = discover_workspace_with(&root, Some(&root), BackendChoice::Auto).unwrap();
        let key = WorkspaceKey::new(&workspace).unwrap();
        let shared = Shared::new(true);
        let original = shared.watch(key.clone()).await.unwrap();
        let mut events = original.subscribe();
        let new_tree = workspace.root.join("new-tree");
        fs::create_dir(&new_tree).unwrap();
        tokio::time::timeout(HANDSHAKE, async {
            while original.reusable() {
                events.recv().await.unwrap();
            }
        })
        .await
        .expect("new top-level directory invalidates the watch inventory");

        // The original feed is still held by another reviewer. A refresh must
        // install a new native watch rather than reuse that obsolete inventory.
        let replacement = shared.watch(key.clone()).await.unwrap();
        assert!(!Arc::ptr_eq(&original, &replacement));
        let mut events = replacement.subscribe();
        let nested = Path::new("new-tree/nested.txt");
        fs::write(workspace.root.join(nested), "changed").unwrap();
        tokio::time::timeout(HANDSHAKE, async {
            loop {
                if let watch::Signal::Paths(paths) = events.recv().await.unwrap()
                    && paths.iter().any(|path| path == nested)
                {
                    break;
                }
            }
        })
        .await
        .expect("replacement watches the new subtree");
    }

    #[test]
    fn shared_workspace_key_requires_exact_identity() {
        let root = tempfile::tempdir().unwrap();
        let workspace =
            discover_workspace_with(root.path(), Some(root.path()), BackendChoice::Auto).unwrap();
        let key = WorkspaceKey::new(&workspace).unwrap();
        assert_eq!(key.discover().unwrap(), workspace);
        let mut wrong = key.clone();
        wrong.identity = store::encode_path(root.path().join("another").as_os_str());
        assert!(wrong.discover().is_err());
        let mut unsupported = key;
        unsupported.backend = "custom".into();
        assert!(unsupported.discover().is_err());
    }
}
