// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! A broker per exact approved launch plan. Queries are serialized on the
//! server connection, with client-specific cancellation and reply IDs.

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    io,
    path::PathBuf,
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use tokio::{
    net::TcpStream,
    sync::{Mutex, mpsc, oneshot},
};
use tokio_util::sync::CancellationToken;

use super::{Request, Response, WorkspaceKey, wire};
use crate::{
    config::{Entry, LanguageServer, Origin},
    lsp, store,
};

#[derive(Serialize, Deserialize)]
pub(super) struct Launch {
    workspace: WorkspaceKey,
    profile: String,
    root: Vec<u8>,
    declaration: LanguageServer,
    executable: Vec<u8>,
    fingerprint: String,
    environment: BTreeMap<String, Option<Vec<u8>>>,
    fresh: bool,
}

impl Launch {
    fn new(plan: &lsp::Plan) -> Result<Self> {
        Ok(Self {
            workspace: WorkspaceKey::new(&plan.workspace)?,
            profile: plan.key.id.clone(),
            root: store::encode_path(plan.key.root.as_os_str()),
            declaration: plan.declaration.value.clone(),
            executable: store::encode_path(plan.executable.as_os_str()),
            fingerprint: plan.executable_identity.clone(),
            environment: plan
                .environment
                .iter()
                .map(|(name, value)| {
                    (
                        name.clone(),
                        value.as_ref().map(|value| store::encode_path(value)),
                    )
                })
                .collect(),
            fresh: plan.fresh,
        })
    }

    fn plan(self) -> Result<lsp::Plan> {
        let workspace = self.workspace.discover()?;
        let root = PathBuf::from(store::decode_path(self.root)?);
        self.declaration.validate()?;
        ensure!(
            root.starts_with(&workspace.root)
                && root.canonicalize()? == root
                && self.declaration.workspace_enabled(&workspace.root),
            "Language server workspace approval changed"
        );
        ensure!(
            self.environment.len() == self.declaration.env_allow.len()
                && self
                    .declaration
                    .env_allow
                    .iter()
                    .all(|name| self.environment.contains_key(name)),
            "Language server environment does not match approval"
        );
        Ok(lsp::Plan {
            workspace,
            key: lsp::Key {
                id: self.profile,
                root,
            },
            declaration: Entry {
                value: self.declaration,
                origin: Origin {
                    layer: "local",
                    source: None,
                    location: None,
                    guard: None,
                },
            },
            executable: PathBuf::from(store::decode_path(self.executable)?),
            executable_identity: self.fingerprint,
            environment: self
                .environment
                .into_iter()
                .map(|(name, value)| Ok((name, value.map(store::decode_path).transpose()?)))
                .collect::<Result<_>>()?,
            fresh: self.fresh,
        })
    }
}

#[derive(Serialize, Deserialize)]
struct Document {
    path: Vec<u8>,
    text: String,
    identity: [u8; 32],
    language: String,
    #[serde(default)]
    semantic_tokens: bool,
}

impl From<lsp::Document> for Document {
    fn from(document: lsp::Document) -> Self {
        Self {
            path: store::encode_path(document.source.path.as_os_str()),
            text: document.source.text.to_string(),
            identity: *document.source.identity.as_bytes(),
            language: document.language,
            semantic_tokens: document.semantic_tokens,
        }
    }
}

impl Document {
    fn into_native(self) -> Result<lsp::Document> {
        ensure!(
            blake3::hash(self.text.as_bytes()).as_bytes() == &self.identity,
            "Source identity mismatch"
        );
        Ok(lsp::Document {
            source: lsp::Source::with_identity(
                PathBuf::from(store::decode_path(self.path)?),
                Arc::from(self.text),
                blake3::Hash::from_bytes(self.identity),
            ),
            language: self.language,
            semantic_tokens: self.semantic_tokens,
        })
    }
}

#[derive(Serialize, Deserialize)]
enum Intent {
    Query {
        id: u64,
        action: lsp::Action,
        document: Document,
        line: usize,
        byte: usize,
        text: String,
        #[serde(default)]
        hierarchy_item: Option<Box<lsp::hierarchy::Item>>,
    },
    Sync(Document),
    Cancel,
    Close,
}

impl From<lsp::Intent> for Intent {
    fn from(intent: lsp::Intent) -> Self {
        match intent {
            lsp::Intent::Query(query) => Self::Query {
                id: query.id,
                action: query.action,
                document: query.document.into(),
                line: query.line,
                byte: query.byte,
                text: query.text,
                hierarchy_item: query.hierarchy_item,
            },
            lsp::Intent::Sync(document) => Self::Sync(document.into()),
            lsp::Intent::Cancel => Self::Cancel,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Location {
    path: Vec<u8>,
    range: lsp_types::Range,
    byte: usize,
    label: String,
    identity: Option<[u8; 32]>,
}

#[derive(Serialize, Deserialize)]
enum Answer {
    Locations { items: Vec<Location>, partial: bool },
    Hover(String),
    Hierarchy(lsp::hierarchy::ResultSet),
    Highlights(Vec<lsp::Occurrence>),
}

impl From<lsp::Answer> for Answer {
    fn from(answer: lsp::Answer) -> Self {
        match answer {
            lsp::Answer::Hover(text) => Self::Hover(text),
            lsp::Answer::Highlights(items) => Self::Highlights(items),
            lsp::Answer::Hierarchy(items) => Self::Hierarchy(items),
            lsp::Answer::Locations(locations) => Self::Locations {
                partial: locations.partial,
                items: locations
                    .items
                    .into_iter()
                    .map(|item| Location {
                        path: store::encode_path(item.path.as_os_str()),
                        range: item.range,
                        byte: item.byte,
                        label: item.label,
                        identity: item.identity.map(|hash| *hash.as_bytes()),
                    })
                    .collect(),
            },
        }
    }
}

impl Answer {
    fn into_native(self) -> Result<lsp::Answer> {
        Ok(match self {
            Self::Hover(text) => lsp::Answer::Hover(text),
            Self::Highlights(items) => lsp::Answer::Highlights(items),
            Self::Hierarchy(items) => lsp::Answer::Hierarchy(items),
            Self::Locations { items, partial } => lsp::Answer::Locations(lsp::Locations {
                partial,
                items: items
                    .into_iter()
                    .map(|item| {
                        Ok(lsp::Location {
                            path: PathBuf::from(store::decode_path(item.path)?),
                            range: item.range,
                            byte: item.byte,
                            label: item.label,
                            identity: item.identity.map(blake3::Hash::from_bytes),
                        })
                    })
                    .collect::<Result<_>>()?,
            }),
        })
    }
}

#[derive(Serialize, Deserialize)]
enum Event {
    Ready,
    Error(String),
    Reply {
        query: u64,
        result: std::result::Result<Answer, String>,
    },
    SemanticTokens {
        path: Vec<u8>,
        identity: [u8; 32],
        items: Vec<lsp::semantic::Token>,
    },
    Diagnostics {
        path: Vec<u8>,
        identity: [u8; 32],
        items: Vec<lsp::Diagnostic>,
    },
    Closed,
}

impl Event {
    fn into_native(self, client: u64) -> Result<Option<lsp::Event>> {
        Ok(Some(match self {
            Self::Ready => lsp::Event::Ready(client),
            Self::Error(error) => lsp::Event::Error(client, error),
            Self::Reply { query, result } => lsp::Event::Reply {
                client,
                query,
                result: match result {
                    Ok(answer) => answer.into_native().map_err(io::Error::other),
                    Err(error) => Err(io::Error::other(error)),
                },
            },
            Self::SemanticTokens {
                path,
                identity,
                items,
            } => lsp::Event::SemanticTokens {
                client,
                path: PathBuf::from(store::decode_path(path)?),
                identity: blake3::Hash::from_bytes(identity),
                items,
            },
            Self::Diagnostics {
                path,
                identity,
                items,
            } => lsp::Event::Diagnostics {
                client,
                path: PathBuf::from(store::decode_path(path)?),
                identity: blake3::Hash::from_bytes(identity),
                items,
            },
            Self::Closed => return Ok(None),
        }))
    }
}

#[derive(Default)]
pub(super) struct Pool {
    brokers: Mutex<HashMap<String, Weak<Broker>>>,
    clients: AtomicU64,
    workers: Mutex<tokio::task::JoinSet<()>>,
}

impl Pool {
    pub(super) async fn count(&self) -> usize {
        self.brokers
            .lock()
            .await
            .values()
            .filter(|broker| {
                broker
                    .upgrade()
                    .is_some_and(|broker| !broker.closed.load(Ordering::Acquire))
            })
            .count()
    }

    pub(super) async fn shutdown(&self) {
        for broker in self.brokers.lock().await.values().filter_map(Weak::upgrade) {
            broker.cancel.cancel();
        }
        let mut workers = self.workers.lock().await;
        while workers.join_next().await.is_some() {}
    }

    async fn broker(&self, mut launch: Launch) -> Result<Arc<Broker>> {
        let fresh = std::mem::take(&mut launch.fresh);
        let key = blake3::hash(&serde_json::to_vec(&launch)?)
            .to_hex()
            .to_string();
        let mut brokers = self.brokers.lock().await;
        brokers.retain(|_, broker| {
            broker
                .upgrade()
                .is_some_and(|broker| !broker.closed.load(Ordering::Acquire))
        });
        if let Some(broker) = brokers.get(&key).and_then(Weak::upgrade) {
            if !fresh {
                return Ok(broker);
            }
            // Every reviewer of this server loses it. The new one starts clean.
            broker.cancel.cancel();
            brokers.remove(&key);
        }
        ensure!(
            brokers.len() < lsp::MAX_SERVERS,
            "Shared language-server limit reached"
        );
        let plan = tokio::task::spawn_blocking(move || launch.plan()).await??;
        let (broker, worker) = Broker::start(plan);
        let mut workers = self.workers.lock().await;
        while workers.try_join_next().is_some() {}
        workers.spawn(async move {
            let _ = worker.await;
        });
        brokers.insert(key, Arc::downgrade(&broker));
        Ok(broker)
    }

    pub(super) async fn attach(
        &self,
        mut stream: TcpStream,
        launch: Launch,
        stop: &CancellationToken,
    ) -> Result<()> {
        let broker = match self.broker(launch).await {
            Ok(broker) => broker,
            Err(error) => {
                wire::write(&mut stream, &Response::Error(error.to_string())).await?;
                return Ok(());
            }
        };
        let client = self.clients.fetch_add(1, Ordering::Relaxed) + 1;
        let (sender, mut events) = mpsc::channel(24);
        broker.sender.send(Command::Attach(client, sender)).await?;
        if let Err(error) = wire::write(&mut stream, &Response::Ready).await {
            let (ack, _) = oneshot::channel();
            let _ = broker.sender.send(Command::Detach(client, ack)).await;
            return Err(error.into());
        }
        let (reader, mut writer) = stream.into_split();
        let (mut intents, reading) = read_frames(reader);
        let mut graceful = false;
        let outcome: Result<()> = async {
            loop {
                tokio::select! {
                    _ = stop.cancelled() => break,
                    intent = intents.recv() => match intent {
                        Some(Intent::Close) => { graceful = true; break; }
                        Some(intent) => broker.sender.send(Command::Intent(client, intent)).await?,
                        None => break,
                    },
                    event = events.recv() => match event {
                        Some(event) => wire::write(&mut writer, &event).await?,
                        None => break,
                    }
                }
            }
            Ok(())
        }
        .await;
        reading.abort();
        let (ack, done) = oneshot::channel();
        if broker
            .sender
            .send(Command::Detach(client, ack))
            .await
            .is_ok()
        {
            let _ = tokio::time::timeout(super::HANDSHAKE, done).await;
        }
        if graceful {
            let _ = wire::write(&mut writer, &Event::Closed).await;
        }
        outcome
    }
}

enum Command {
    Attach(u64, mpsc::Sender<Event>),
    Intent(u64, Intent),
    Detach(u64, oneshot::Sender<()>),
}

struct Broker {
    sender: mpsc::Sender<Command>,
    cancel: CancellationToken,
    closed: Arc<AtomicBool>,
}

impl Broker {
    fn start(plan: lsp::Plan) -> (Arc<Self>, tokio::task::JoinHandle<()>) {
        let (sender, receiver) = mpsc::channel(64);
        let cancel = CancellationToken::new();
        let closed = Arc::new(AtomicBool::new(false));
        let worker = tokio::spawn(run(plan, receiver, cancel.clone(), closed.clone()));
        (
            Arc::new(Self {
                sender,
                cancel,
                closed,
            }),
            worker,
        )
    }
}

impl Drop for Broker {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[derive(Clone, Copy)]
struct ActiveQuery {
    client: u64,
    original: u64,
    global: u64,
    action: lsp::Action,
}

#[derive(Default)]
struct Queue {
    active: Option<ActiveQuery>,
    pending: VecDeque<(u64, lsp::Query)>,
    next: u64,
    sync: BTreeMap<PathBuf, lsp::Document>,
}

impl Queue {
    async fn cancel(&mut self, client: u64, server: &lsp::Client) {
        self.pending.retain(|(owner, _)| *owner != client);
        if self.active.is_some_and(|active| active.client == client) {
            let _ = server.enqueue(lsp::Intent::Cancel).await;
            self.active = None;
        }
    }

    async fn submit(
        &mut self,
        client: u64,
        query: lsp::Query,
        server: &lsp::Client,
        clients: &mut HashMap<u64, mpsc::Sender<Event>>,
    ) {
        if query.action == lsp::Action::Highlights {
            self.pending.push_back((client, query));
            return;
        }
        if let Some(active) = self
            .active
            .filter(|active| active.action == lsp::Action::Highlights)
        {
            let _ = server.enqueue(lsp::Intent::Cancel).await;
            self.active = None;
            send(
                clients,
                active.client,
                Event::Reply {
                    query: active.original,
                    result: Err(lsp::HIGHLIGHT_DEFERRED.into()),
                },
            );
        }
        let position = self
            .pending
            .iter()
            .position(|(_, query)| query.action == lsp::Action::Highlights)
            .unwrap_or(self.pending.len());
        self.pending.insert(position, (client, query));
    }

    async fn dispatch(
        &mut self,
        server: &lsp::Client,
        clients: &mut HashMap<u64, mpsc::Sender<Event>>,
    ) {
        if self.active.is_some() {
            return;
        }
        while let Some((client, mut query)) = self.pending.pop_front() {
            if !clients.contains_key(&client) {
                continue;
            }
            let original = query.id;
            self.next += 1;
            query.id = self.next;
            let action = query.action;
            match server.enqueue(lsp::Intent::Query(Box::new(query))).await {
                Ok(()) => {
                    self.active = Some(ActiveQuery {
                        client,
                        original,
                        global: self.next,
                        action,
                    });
                    return;
                }
                Err(error) => send(
                    clients,
                    client,
                    Event::Reply {
                        query: original,
                        result: Err(error.to_string()),
                    },
                ),
            }
        }
        // Keep document updates bounded and allow queries to take priority.
        if let Some((_, document)) = self.sync.pop_first() {
            let _ = server.enqueue(lsp::Intent::Sync(document)).await;
        }
    }
}

fn send(clients: &mut HashMap<u64, mpsc::Sender<Event>>, client: u64, event: Event) {
    // A client which cannot receive a reply loses the attachment explicitly.
    // The other readers retain their requests and the shared server.
    if clients
        .get(&client)
        .is_some_and(|sender| sender.try_send(event).is_err())
    {
        clients.remove(&client);
    }
}

async fn run(
    plan: lsp::Plan,
    mut commands: mpsc::Receiver<Command>,
    cancel: CancellationToken,
    closed: Arc<AtomicBool>,
) {
    let (events, mut receive) = mpsc::channel(24);
    let server = lsp::Client::start(1, plan, events);
    let mut clients = HashMap::new();
    let mut semantic_clients = HashMap::new();
    let mut queue = Queue::default();
    let mut ready = false;
    let mut last_ack = None;
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = tick.tick() => {}
            command = commands.recv() => match command {
                Some(Command::Attach(client, sender)) => {
                    if ready { let _ = sender.try_send(Event::Ready); }
                    clients.insert(client, sender);
                }
                Some(Command::Detach(client, ack)) => {
                    clients.remove(&client);
                    semantic_clients.remove(&client);
                    queue.cancel(client, &server).await;
                    if clients.is_empty() { last_ack = Some(ack); break; }
                    let _ = ack.send(());
                }
                Some(Command::Intent(client, intent)) => {
                    if !clients.contains_key(&client) { continue; }
                    match intent {
                        Intent::Query { id, action, document, line, byte, text, hierarchy_item } => {
                            queue.cancel(client, &server).await;
                            match document.into_native() {
                                Ok(document) => queue.submit(client, lsp::Query { id, action, document, line, byte, text, hierarchy_item }, &server, &mut clients).await,
                                Err(error) => send(&mut clients, client, Event::Reply { query: id, result: Err(error.to_string()) }),
                            }
                        }
                        Intent::Sync(document) => if let Ok(document) = document.into_native()
                            && (queue.sync.len() < 32 || queue.sync.contains_key(&document.source.path)) {
                            if document.semantic_tokens { semantic_clients.insert(client, document.source.path.clone()); } else { semantic_clients.remove(&client); }
                            let mut document = document;
                            document.semantic_tokens |= semantic_clients.values().any(|path| path == &document.source.path);
                            if let Some(prior) = queue.sync.get(&document.source.path) && prior.source.identity == document.source.identity { document.semantic_tokens |= prior.semantic_tokens; }
                            queue.sync.insert(document.source.path.clone(), document);
                        },
                        Intent::Cancel => queue.cancel(client, &server).await,
                        Intent::Close => unreachable!(),
                    }
                }
                None => break,
            },
            event = receive.recv() => match event {
                Some(lsp::Event::Ready(_)) => {
                    ready = true;
                    for sender in clients.values() { let _ = sender.try_send(Event::Ready); }
                }
                Some(lsp::Event::Error(_, error)) => {
                    for sender in clients.values() { let _ = sender.try_send(Event::Error(error.clone())); }
                    break;
                }
                Some(lsp::Event::Reply { query, result, .. }) => {
                    if let Some(active) = queue.active && active.global == query {
                        queue.active = None;
                        send(&mut clients, active.client, Event::Reply { query: active.original, result: result.map(Answer::from).map_err(|error| error.to_string()) });
                    }
                }
                Some(lsp::Event::SemanticTokens { path, identity, items, .. }) => {
                    for (client, sender) in &clients {
                        if !semantic_clients.contains_key(client) { continue; }
                        let _ = sender.try_send(Event::SemanticTokens { path: store::encode_path(path.as_os_str()), identity: *identity.as_bytes(), items: items.clone() });
                    }
                }
                Some(lsp::Event::Diagnostics { path, identity, items, .. }) => {
                    for sender in clients.values() {
                        let _ = sender.try_send(Event::Diagnostics { path: store::encode_path(path.as_os_str()), identity: *identity.as_bytes(), items: items.clone() });
                    }
                }
                None => break,
            }
        }
        if ready {
            queue.dispatch(&server, &mut clients).await;
        }
    }
    closed.store(true, Ordering::Release);
    server.cancel();
    server.stop().await;
    if let Some(ack) = last_ack {
        let _ = ack.send(());
    }
}

fn read_frames<T: serde::de::DeserializeOwned + Send + 'static>(
    mut reader: tokio::net::tcp::OwnedReadHalf,
) -> (mpsc::Receiver<T>, tokio::task::JoinHandle<()>) {
    let (sender, receiver) = mpsc::channel(16);
    let worker = tokio::spawn(async move {
        while let Ok(message) = wire::read(&mut reader).await {
            if sender.send(message).await.is_err() {
                break;
            }
        }
    });
    (receiver, worker)
}

/// The interactive client keeps its native request/event contract. The
/// broker grants each attachment its own query namespace.
pub(crate) struct Client {
    sender: mpsc::Sender<lsp::Intent>,
    cancel: CancellationToken,
    worker: tokio::task::JoinHandle<()>,
}

impl Client {
    pub(crate) fn start(id: u64, plan: lsp::Plan, events: mpsc::Sender<lsp::Event>) -> Self {
        let (sender, receiver) = mpsc::channel(8);
        let cancel = CancellationToken::new();
        let lifetime = cancel.clone();
        let worker = tokio::spawn(async move {
            if let Err(error) = client_loop(id, plan, receiver, &events, &lifetime).await
                && !lifetime.is_cancelled()
            {
                tokio::select! {
                    _ = lifetime.cancelled() => {},
                    _ = events.send(lsp::Event::Error(id, error.to_string())) => {},
                }
            }
        });
        Self {
            sender,
            cancel,
            worker,
        }
    }

    pub(crate) fn send(&self, intent: lsp::Intent) -> io::Result<()> {
        self.sender
            .try_send(intent)
            .map_err(|_| io::Error::other("Shared language server request queue unavailable"))
    }

    pub(crate) fn cancel(&self) {
        self.cancel.cancel();
    }

    pub(crate) async fn stop(self) {
        let _ = self.worker.await;
    }
}

async fn client_loop(
    id: u64,
    plan: lsp::Plan,
    mut intents: mpsc::Receiver<lsp::Intent>,
    events: &mpsc::Sender<lsp::Event>,
    cancel: &CancellationToken,
) -> Result<()> {
    let launch = Launch::new(&plan)?;
    let (stream, response) = tokio::task::spawn_blocking(move || {
        super::connect(&super::available()?, Request::Language(Box::new(launch)))
    })
    .await??;
    ensure!(
        matches!(response, Response::Ready),
        "Unexpected shared language server response"
    );
    stream.set_nonblocking(true)?;
    let stream = TcpStream::from_std(stream)?;
    let (reader, mut writer) = stream.into_split();
    let (mut incoming, reading) = read_frames(reader);
    let result: Result<()> = async {
        loop {
            tokio::select! {
                _ = cancel.cancelled() => {
                    wire::write(&mut writer, &Intent::Close).await?;
                    let _ = tokio::time::timeout(super::HANDSHAKE, async {
                        while let Some(event) = incoming.recv().await {
                            if matches!(event, Event::Closed) { break; }
                        }
                    }).await;
                    break;
                }
                intent = intents.recv() => match intent {
                    Some(intent) => wire::write(&mut writer, &Intent::from(intent)).await?,
                    None => break,
                },
                event = incoming.recv() => match event {
                    Some(event) => if let Some(event) = event.into_native(id)? {
                        if matches!(event, lsp::Event::Diagnostics { .. } | lsp::Event::SemanticTokens { .. }) { let _ = events.try_send(event); }
                        else {
                            tokio::select! {
                                _ = cancel.cancelled() => {},
                                result = events.send(event) => if result.is_err() { break; },
                            }
                        }
                    },
                    None => anyhow::bail!("Shared language server disconnected"),
                }
            }
        }
        Ok(())
    }.await;
    reading.abort();
    result
}
