// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Read-only language-server sessions. Approved configuration owns process
//! launch. Protocol messages can only produce in-workspace source evidence.

pub(crate) mod hierarchy;
pub(crate) mod semantic;
mod source;
mod transport;

use std::{
    collections::{BTreeMap, VecDeque},
    env,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Result, ensure};
use lsp_types::{Position, Range};
use serde_json::{Value, json};
use tokio::{sync::mpsc, time::Instant};
use tokio_util::sync::CancellationToken;

use crate::{
    adapter::profile,
    config::{Entry, LanguageServer},
    vcs::Workspace,
};
pub(crate) use source::Source;
use source::{Encoding, file_uri, relative_uri};
use transport::Transport;

pub(crate) const MAX_SERVERS: usize = 64;
pub(crate) const HIGHLIGHT_DEFERRED: &str =
    "Background document highlights deferred for interactive navigation";
const MAX_DOCUMENTS: usize = 8;
const MAX_RESULTS: usize = 200;
const MAX_OCCURRENCES: usize = 10_000;
const INIT_TIMEOUT: Duration = Duration::from_secs(8);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(7);

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) struct Key {
    pub id: String,
    pub root: PathBuf,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Plan {
    pub key: Key,
    pub workspace: Workspace,
    pub declaration: Entry<LanguageServer>,
    pub executable: PathBuf,
    pub(crate) executable_identity: String,
    pub(crate) environment: BTreeMap<String, Option<OsString>>,
    /// Replace a server that already runs for this profile and root.
    pub(crate) fresh: bool,
}

impl Plan {
    pub(crate) fn prepare(
        workspace: Workspace,
        id: String,
        declaration: Entry<LanguageServer>,
        path: &Path,
        cancel: &CancellationToken,
    ) -> Result<Self> {
        declaration.origin.verify()?;
        let server = &declaration.value;
        ensure!(
            server.workspace_enabled(&workspace.root),
            "This language server requires an exact workspace opt-in in Starlark"
        );
        ensure!(
            workspace.backend().discover(&workspace.root)?.as_ref() == Some(&workspace),
            "Language-server workspace identity changed"
        );
        let root = path
            .parent()
            .into_iter()
            .flat_map(Path::ancestors)
            .map(|site| workspace.root.join(site))
            .find(|site| {
                server
                    .root_markers
                    .iter()
                    .any(|marker| site.join(marker).exists())
            })
            .unwrap_or_else(|| workspace.root.clone())
            .canonicalize()?;
        ensure!(
            root.starts_with(&workspace.root),
            "Language-server root is outside the workspace"
        );
        let executable = profile::resolve_executable(&server.argv[0])?;
        let executable_identity = profile::fingerprint(&executable, cancel)?;
        let environment = server
            .env_allow
            .iter()
            .map(|name| (name.clone(), env::var_os(name)))
            .collect();
        Ok(Self {
            key: Key { id, root },
            workspace,
            declaration,
            executable,
            executable_identity,
            environment,
            fresh: false,
        })
    }

    /// What an approval covers. It has the names of the environment and not their
    /// values, which come from the reviewer and differ between terminals.
    pub(crate) fn approval_digest(&self) -> Result<String> {
        let encode = crate::store::encode_path;
        let data = serde_json::to_vec(&(
            &self.key.id,
            encode(self.key.root.as_os_str()),
            &self.declaration.value,
            self.declaration.origin.layer,
            self.declaration
                .origin
                .source
                .as_ref()
                .map(|path| encode(path.as_os_str())),
            encode(self.executable.as_os_str()),
            &self.executable_identity,
            self.environment.keys().collect::<Vec<_>>(),
        ))?;
        Ok(blake3::hash(&data).to_hex().to_string())
    }

    fn command(&self, cancel: &CancellationToken) -> Result<std::process::Command> {
        self.declaration.origin.verify()?;
        ensure!(
            profile::fingerprint(&self.executable, cancel)? == self.executable_identity,
            "Language-server executable changed after approval"
        );
        ensure!(
            self.key.root.canonicalize()? == self.key.root
                && self
                    .workspace
                    .backend()
                    .discover(&self.workspace.root)?
                    .as_ref()
                    == Some(&self.workspace),
            "Language-server workspace or root changed after approval"
        );
        let mut command = std::process::Command::new(&self.executable);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.arg0(&self.declaration.value.argv[0]);
        }
        command
            .args(&self.declaration.value.argv[1..])
            .current_dir(&self.key.root)
            .env_clear()
            .envs(
                self.environment
                    .iter()
                    .filter_map(|(name, value)| Some((name, value.as_ref()?))),
            );
        Ok(command)
    }
}

pub(crate) fn matching_server<'a>(
    servers: &'a BTreeMap<String, Entry<LanguageServer>>,
    path: &Path,
) -> Option<(&'a str, &'a Entry<LanguageServer>, String)> {
    let extension = path.extension()?.to_str()?;
    let language = match extension {
        "rs" => "rust",
        "py" => "python",
        "md" => "markdown",
        "js" | "mjs" => "javascript",
        "ts" => "typescript",
        "tsx" => "typescriptreact",
        "jsx" => "javascriptreact",
        "cc" | "cpp" | "cxx" | "hh" | "hpp" => "cpp",
        "h" | "c" => "c",
        "go" => "go",
        "sh" => "shellscript",
        "yml" | "yaml" => "yaml",
        _ => extension,
    };
    servers
        .iter()
        .filter_map(|(id, entry)| {
            let server = &entry.value;
            let filetype = server
                .filetypes
                .iter()
                .find(|name| *name == language || *name == extension);
            let glob = server.globs.iter().any(|pattern| {
                globset::Glob::new(pattern).is_ok_and(|glob| glob.compile_matcher().is_match(path))
            });
            if filetype.is_none() && !glob {
                return None;
            }
            let language = if filetype.is_some() || server.filetypes.len() != 1 {
                language
            } else {
                server.filetypes[0].as_str()
            };
            Some((id.as_str(), entry, language.to_owned()))
        })
        .max_by(|a, b| {
            a.1.value
                .priority
                .cmp(&b.1.value.priority)
                .then_with(|| b.0.cmp(a.0))
        })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Action {
    Definition,
    ContextDefinition,
    Declaration,
    TypeDefinition,
    DocumentSymbols,
    Highlights,
    OccurrenceNavigation,
    References,
    Blast,
    Implementations,
    Hover,
    Symbols,
    HierarchyPrepare(hierarchy::Direction),
    HierarchyChildren(hierarchy::Direction),
}

impl Action {
    fn method(self) -> (&'static str, &'static str) {
        match self {
            Self::Definition | Self::ContextDefinition => {
                ("textDocument/definition", "definitionProvider")
            }
            Self::Declaration => ("textDocument/declaration", "declarationProvider"),
            Self::TypeDefinition => ("textDocument/typeDefinition", "typeDefinitionProvider"),
            Self::DocumentSymbols => ("textDocument/documentSymbol", "documentSymbolProvider"),
            Self::Highlights | Self::OccurrenceNavigation => (
                "textDocument/documentHighlight",
                "documentHighlightProvider",
            ),
            Self::References | Self::Blast => ("textDocument/references", "referencesProvider"),
            Self::Implementations => ("textDocument/implementation", "implementationProvider"),
            Self::Hover => ("textDocument/hover", "hoverProvider"),
            Self::Symbols => ("workspace/symbol", "workspaceSymbolProvider"),
            Self::HierarchyPrepare(direction) => (direction.prepare(), direction.provider()),
            Self::HierarchyChildren(direction) => (direction.children(), direction.provider()),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Document {
    pub source: Source,
    pub language: String,
    pub semantic_tokens: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Query {
    pub id: u64,
    pub action: Action,
    pub document: Document,
    pub line: usize,
    pub byte: usize,
    pub text: String,
    pub hierarchy_item: Option<Box<hierarchy::Item>>,
}

pub(crate) enum Intent {
    Query(Box<Query>),
    Sync(Document),
    Cancel,
}

#[derive(Clone, Debug)]
pub(crate) struct Location {
    pub path: PathBuf,
    pub range: Range,
    pub byte: usize,
    pub label: String,
    pub identity: Option<blake3::Hash>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Diagnostic {
    pub range: Range,
    pub severity: Option<u16>,
    pub text: String,
}

pub(crate) enum Answer {
    Locations(Locations),
    Hover(String),
    Hierarchy(hierarchy::ResultSet),
    Highlights(Vec<Occurrence>),
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Occurrence {
    pub bytes: std::ops::Range<usize>,
    pub line: usize,
    pub byte: usize,
    pub kind: u64,
}

pub(crate) struct Locations {
    pub items: Vec<Location>,
    pub partial: bool,
}

pub(crate) enum Event {
    Ready(u64),
    Error(u64, String),
    Reply {
        client: u64,
        query: u64,
        result: io::Result<Answer>,
    },
    SemanticTokens {
        client: u64,
        path: PathBuf,
        identity: blake3::Hash,
        items: Vec<semantic::Token>,
    },
    Diagnostics {
        client: u64,
        path: PathBuf,
        identity: blake3::Hash,
        items: Vec<Diagnostic>,
    },
}

pub(crate) struct Client {
    sender: mpsc::Sender<Intent>,
    cancel: CancellationToken,
    worker: tokio::task::JoinHandle<()>,
}

impl Client {
    pub(crate) fn start(id: u64, plan: Plan, events: mpsc::Sender<Event>) -> Self {
        let (sender, receiver) = mpsc::channel(8);
        let cancel = CancellationToken::new();
        let lifetime = cancel.clone();
        let worker = tokio::spawn(async move {
            let stop = lifetime.clone();
            let outcome = async {
                let command = tokio::task::spawn_blocking(move || {
                    plan.command(&stop).map(|command| (plan, command))
                })
                .await
                .map_err(io::Error::other)?
                .map_err(io::Error::other)?;
                if lifetime.is_cancelled() {
                    return Ok(());
                }
                let (plan, command) = command;
                let mut transport = Transport::spawn(command)?;
                let worker = Server::new(id, plan, receiver, &events, &lifetime, &mut transport);
                let result = worker.run().await;
                transport.stop().await;
                result
            }
            .await;
            if let Err(error) = outcome
                && !lifetime.is_cancelled()
            {
                emit(&events, &lifetime, Event::Error(id, error.to_string())).await;
            }
        });
        Self {
            sender,
            cancel,
            worker,
        }
    }

    pub(crate) fn send(&self, intent: Intent) -> io::Result<()> {
        self.sender.try_send(intent).map_err(|error| {
            io::Error::other(match error {
                mpsc::error::TrySendError::Full(_) => "Language-server queue is full",
                mpsc::error::TrySendError::Closed(_) => "Language server is stopped",
            })
        })
    }

    pub(crate) async fn enqueue(&self, intent: Intent) -> io::Result<()> {
        tokio::time::timeout(Duration::from_secs(2), self.sender.send(intent))
            .await
            .map_err(io::Error::other)?
            .map_err(io::Error::other)
    }

    pub(crate) async fn stop(self) {
        self.cancel.cancel();
        let _ = self.worker.await;
    }

    pub(crate) fn cancel(&self) {
        self.cancel.cancel();
    }
}

struct OpenDocument {
    version: i32,
    semantic_tokens: bool,
    source: Source,
}

struct Pending {
    id: u64,
    action: Action,
    hierarchy_item: Option<Box<hierarchy::Item>>,
    source: Source,
    text: String,
    expires: Instant,
}

struct SyncOptions {
    open_close: bool,
    change: u64,
}

struct Server<'a> {
    id: u64,
    plan: Plan,
    receiver: mpsc::Receiver<Intent>,
    events: &'a mpsc::Sender<Event>,
    cancel: &'a CancellationToken,
    transport: &'a mut Transport,
    options: SyncOptions,
    capabilities: Value,
    encoding: Encoding,
    documents: VecDeque<OpenDocument>,
    version: i32,
    pending: Option<Pending>,
    semantic_pending: BTreeMap<u64, (Source, Instant)>,
    semantic_sequence: u64,
    semantic_refresh: Option<Instant>,
}

impl<'a> Server<'a> {
    fn new(
        id: u64,
        plan: Plan,
        receiver: mpsc::Receiver<Intent>,
        events: &'a mpsc::Sender<Event>,
        cancel: &'a CancellationToken,
        transport: &'a mut Transport,
    ) -> Self {
        Self {
            id,
            plan,
            receiver,
            events,
            cancel,
            transport,
            options: SyncOptions {
                open_close: false,
                change: 0,
            },
            capabilities: Value::Null,
            encoding: Encoding::Utf16,
            documents: VecDeque::new(),
            version: 0,
            pending: None,
            semantic_pending: BTreeMap::new(),
            semantic_sequence: u64::MAX,
            semantic_refresh: None,
        }
    }

    async fn run(mut self) -> io::Result<()> {
        tokio::select! {
            () = self.cancel.cancelled() => return Ok(()),
            result = tokio::time::timeout(INIT_TIMEOUT, self.initialize()) => result.map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "Language server did not initialize"))??,
        }
        emit(self.events, self.cancel, Event::Ready(self.id)).await;
        loop {
            let expires = self
                .pending
                .as_ref()
                .map(|pending| pending.expires)
                .into_iter()
                .chain(
                    self.semantic_pending
                        .values()
                        .map(|(_, deadline)| *deadline),
                )
                .chain(self.semantic_refresh.filter(|_| self.pending.is_none()))
                .min();
            tokio::select! {
                () = self.cancel.cancelled() => return Ok(()),
                intent = self.receiver.recv() => match intent {
                    None => return Ok(()),
                    Some(Intent::Sync(document)) => {
                        if self.document_is_current(&document).await? {
                            let source = document.semantic_tokens.then(|| document.source.clone());
                            self.sync(document).await?;
                            if let Some(source) = source { self.request_semantic(source, false).await?; }
                        }
                    }
                    Some(Intent::Cancel) => { self.cancel_query().await?; }
                    Some(Intent::Query(query)) => self.query(*query).await?,
                },
                value = self.transport.receive() => self.message(value?).await?,
                () = request_deadline(expires) => {
                    if let Some(id) = self.pending.as_ref().filter(|pending| pending.expires <= Instant::now()).map(|pending| pending.id) {
                        self.cancel_query().await?;
                        self.reply(id, Err(io::Error::new(io::ErrorKind::TimedOut, "Language-server request timed out"))).await;
                    }
                    let expired = self.semantic_pending.iter().filter(|(_, (_, expires))| *expires <= Instant::now()).map(|(id, _)| *id).collect::<Vec<_>>();
                    for id in expired { self.cancel_semantic(id).await?; }
                    if self.pending.is_none() && self.semantic_refresh.is_some_and(|deadline| deadline <= Instant::now()) {
                        self.semantic_refresh = None;
                        let sources = self.documents.iter().filter(|doc| doc.semantic_tokens).map(|doc| doc.source.clone()).collect::<Vec<_>>();
                        for source in sources { self.request_semantic(source, true).await?; }
                    }
                }
            }
        }
    }

    async fn initialize(&mut self) -> io::Result<()> {
        let uri = file_uri(&self.plan.key.root);
        let name = self
            .plan
            .key
            .root
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        let request = json!({"jsonrpc":"2.0", "id":0,"method":"initialize","params":{
            "processId": std::process::id(), "rootUri":uri, "workspaceFolders":[{"uri":uri,"name":name}],
            "initializationOptions":self.plan.declaration.value.initialization_options,
            "capabilities": {
                "general":{"positionEncodings":["utf-8","utf-16","utf-32"]},
                "workspace":{"configuration":true,"workspaceFolders":true,"applyEdit":false,"semanticTokens":{"refreshSupport":true}},
                "textDocument":{"callHierarchy":{"dynamicRegistration":false},"typeHierarchy":{"dynamicRegistration":false},"semanticTokens":semantic::capability(),"definition":{"linkSupport":true},"declaration":{"linkSupport":true},"typeDefinition":{"linkSupport":true},"documentSymbol":{"hierarchicalDocumentSymbolSupport":true},"documentHighlight":{"dynamicRegistration":false},"implementation":{"linkSupport":true},"publishDiagnostics":{"versionSupport":true},"hover":{"contentFormat":["plaintext","markdown"]}}
            }
        }});
        self.send(request).await?;
        loop {
            let message = self.transport.receive().await?;
            if message.get("method").is_some() {
                self.server_request(&message).await?;
                continue;
            }
            if message.get("id").and_then(Value::as_u64) != Some(0) {
                continue;
            }
            self.capabilities = message
                .pointer("/result/capabilities")
                .filter(|caps| caps.is_object())
                .cloned()
                .ok_or_else(|| io::Error::other("Language server rejected initialization"))?;
            self.encoding = Encoding::negotiated(
                self.capabilities
                    .get("positionEncoding")
                    .and_then(Value::as_str),
            )?;
            if let Some(sync) = self.capabilities.get("textDocumentSync") {
                self.options = SyncOptions {
                    open_close: sync.as_u64().map_or_else(
                        || {
                            sync.get("openClose")
                                .and_then(Value::as_bool)
                                .unwrap_or(false)
                        },
                        |kind| kind != 0,
                    ),
                    change: sync
                        .as_u64()
                        .or_else(|| sync.get("change").and_then(Value::as_u64))
                        .unwrap_or(0),
                };
            }
            self.notify("initialized", json!({})).await?;
            if !self.plan.declaration.value.settings.is_null() {
                self.notify(
                    "workspace/didChangeConfiguration",
                    json!({"settings":self.plan.declaration.value.settings}),
                )
                .await?;
            }
            return Ok(());
        }
    }

    async fn sync(&mut self, document: Document) -> io::Result<()> {
        let Document {
            source,
            language,
            semantic_tokens,
        } = document;
        let prior = self
            .documents
            .iter()
            .position(|doc| doc.source.path == source.path);
        let uri = file_uri(&self.plan.workspace.root.join(&source.path));
        if let Some(prior) = prior
            && self.documents[prior].source.identity == source.identity
        {
            self.documents[prior].semantic_tokens = semantic_tokens;
            return Ok(());
        }
        self.version = self
            .version
            .checked_add(1)
            .ok_or_else(|| io::Error::other("Language-server version space exhausted"))?;
        if let Some(prior) = prior {
            let previous = self.documents.remove(prior).expect("located document");
            if self.options.change == 0 && self.options.open_close {
                self.notify("textDocument/didClose", json!({"textDocument":{"uri":uri}}))
                    .await?;
                self.did_open(&uri, &language, &source).await?;
            } else if self.options.change != 0 {
                let change = if self.options.change == 2 {
                    json!({"range":previous.source.full_range(self.encoding),"text":&*source.text})
                } else {
                    json!({"text":&*source.text})
                };
                self.notify("textDocument/didChange", json!({"textDocument":{"uri":uri,"version":self.version},"contentChanges":[change]})).await?;
            }
        } else {
            if self.documents.len() >= MAX_DOCUMENTS {
                let previous = self.documents.pop_front().expect("full document queue");
                if self.options.open_close {
                    let old_uri = file_uri(&self.plan.workspace.root.join(previous.source.path));
                    self.notify(
                        "textDocument/didClose",
                        json!({"textDocument":{"uri":old_uri}}),
                    )
                    .await?;
                }
            }
            if self.options.open_close {
                self.did_open(&uri, &language, &source).await?;
            }
        }
        self.documents.push_back(OpenDocument {
            version: self.version,
            source,
            semantic_tokens,
        });
        Ok(())
    }

    async fn did_open(&mut self, uri: &str, language: &str, source: &Source) -> io::Result<()> {
        self.notify("textDocument/didOpen", json!({"textDocument":{"uri":uri,"languageId":language,"version":self.version,"text":&*source.text}})).await
    }

    async fn document_is_current(&self, document: &Document) -> io::Result<bool> {
        self.source_is_current(&document.source).await
    }

    async fn source_is_current(&self, source: &Source) -> io::Result<bool> {
        let workspace = self.plan.workspace.clone();
        let path = source.path.clone();
        let identity = source.identity;
        tokio::task::spawn_blocking(move || {
            workspace
                .source_text(&path)
                .is_ok_and(|bytes| blake3::hash(&bytes) == identity)
        })
        .await
        .map_err(io::Error::other)
    }

    async fn query(&mut self, query: Query) -> io::Result<()> {
        self.cancel_query().await?;
        let (method, provider) = query.action.method();
        if !self
            .capabilities
            .get(provider)
            .is_some_and(|value| value == true || value.is_object())
        {
            self.reply(
                query.id,
                Err(io::Error::other(format!(
                    "Language server does not support {method}"
                ))),
            )
            .await;
            return Ok(());
        }
        let current = self.document_is_current(&query.document).await?;
        if !current {
            self.reply(
                query.id,
                Err(io::Error::other(
                    "Source changed on disk; refresh before asking the language server",
                )),
            )
            .await;
            return Ok(());
        }
        let params = if matches!(query.action, Action::HierarchyChildren(_)) {
            let Some(item) = query.hierarchy_item.as_ref().filter(|item| item.valid()) else {
                self.reply(query.id, Err(io::Error::other("Invalid hierarchy item")))
                    .await;
                return Ok(());
            };
            if let Some(site) = &item.definition {
                let Some(path) = site.native_path() else {
                    self.reply(query.id, Err(io::Error::other("Invalid hierarchy source")))
                        .await;
                    return Ok(());
                };
                let workspace = self.plan.workspace.clone();
                let identity = site.identity;
                let current = tokio::task::spawn_blocking(move || {
                    workspace
                        .source_text(&path)
                        .is_ok_and(|bytes| blake3::hash(&bytes).as_bytes() == &identity)
                })
                .await
                .map_err(io::Error::other)?;
                if !current {
                    self.reply(
                        query.id,
                        Err(io::Error::other(
                            "Hierarchy source changed; reopen the hierarchy",
                        )),
                    )
                    .await;
                    return Ok(());
                }
            }
            json!({"item":item.raw})
        } else if query.action == Action::Symbols {
            json!({"query":query.text})
        } else if query.action == Action::DocumentSymbols {
            json!({"textDocument":{"uri":file_uri(&self.plan.workspace.root.join(&query.document.source.path))}})
        } else {
            let Some(position) =
                query
                    .document
                    .source
                    .position(query.line, query.byte, self.encoding)
            else {
                self.reply(
                    query.id,
                    Err(io::Error::other("Source position is unavailable")),
                )
                .await;
                return Ok(());
            };
            let uri = file_uri(&self.plan.workspace.root.join(&query.document.source.path));
            let mut params = json!({"textDocument":{"uri":uri},"position":position});
            if matches!(query.action, Action::References | Action::Blast) {
                params["context"] =
                    json!({"includeDeclaration":query.action == Action::References});
            }
            params
        };
        let source = query.document.source.clone();
        self.sync(query.document).await?;
        self.send(json!({"jsonrpc":"2.0","id":query.id,"method":method,"params":params}))
            .await?;
        self.pending = Some(Pending {
            id: query.id,
            action: query.action,
            hierarchy_item: query.hierarchy_item,
            source,
            text: query.text,
            expires: Instant::now() + REQUEST_TIMEOUT,
        });
        Ok(())
    }

    async fn request_semantic(&mut self, source: Source, refresh: bool) -> io::Result<()> {
        if refresh && !self.source_is_current(&source).await? {
            return Ok(());
        }
        if !semantic::supported(&self.capabilities["semanticTokensProvider"]) {
            return Ok(());
        }
        if !refresh
            && self.semantic_pending.values().any(|(pending, _)| {
                pending.path == source.path && pending.identity == source.identity
            })
        {
            return Ok(());
        }
        let obsolete = self
            .semantic_pending
            .iter()
            .filter(|(_, (pending, _))| pending.path == source.path)
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in obsolete {
            self.cancel_semantic(id).await?;
        }
        if self.semantic_pending.len() >= MAX_DOCUMENTS
            && let Some(id) = self.semantic_pending.keys().next_back().copied()
        {
            self.cancel_semantic(id).await?;
        }
        let id = self.semantic_sequence;
        self.semantic_sequence = self
            .semantic_sequence
            .checked_sub(1)
            .ok_or_else(|| io::Error::other("Semantic token request IDs exhausted"))?;
        let uri = file_uri(&self.plan.workspace.root.join(&source.path));
        self.send(json!({"jsonrpc":"2.0","id":format!("semantic-{id}"),"method":"textDocument/semanticTokens/full","params":{"textDocument":{"uri":uri}}})).await?;
        self.semantic_pending
            .insert(id, (source, Instant::now() + REQUEST_TIMEOUT));
        Ok(())
    }

    async fn cancel_semantic(&mut self, id: u64) -> io::Result<()> {
        self.semantic_pending.remove(&id);
        self.notify("$/cancelRequest", json!({"id":format!("semantic-{id}")}))
            .await
    }

    fn semantic_reply(&mut self, message: &Value) -> bool {
        let Some(id) = message
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| id.strip_prefix("semantic-"))
            .and_then(|id| id.parse::<u64>().ok())
        else {
            return false;
        };
        if let Some((source, _)) = self.semantic_pending.remove(&id)
            && self
                .documents
                .iter()
                .any(|doc| doc.source.path == source.path && doc.source.identity == source.identity)
        {
            let items = semantic::decode(
                &source,
                self.encoding,
                &self.capabilities["semanticTokensProvider"],
                &message["result"],
            )
            .unwrap_or_default();
            let _ = self.events.try_send(Event::SemanticTokens {
                client: self.id,
                path: source.path,
                identity: source.identity,
                items,
            });
        }
        true
    }

    async fn cancel_query(&mut self) -> io::Result<()> {
        if let Some(pending) = self.pending.take() {
            self.notify("$/cancelRequest", json!({"id":pending.id}))
                .await?;
        }
        Ok(())
    }

    async fn message(&mut self, message: Value) -> io::Result<()> {
        if let Some(method) = message.get("method").and_then(Value::as_str) {
            if method == "textDocument/publishDiagnostics" {
                if let Some(event) = self.diagnostics(&message["params"]) {
                    // Diagnostics are evidence for the current projection only.
                    let _ = self.events.try_send(event);
                }
            } else {
                self.server_request(&message).await?;
            }
        } else if self.semantic_reply(&message) {
            return Ok(());
        } else if self
            .pending
            .as_ref()
            .is_some_and(|pending| message.get("id").and_then(Value::as_u64) == Some(pending.id))
        {
            let pending = self.pending.take().expect("matching pending request");
            let answer = match message.get("error") {
                Some(error) => Err(io::Error::other(bounded_text(
                    error
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("Language server rejected the request"),
                    1024,
                ))),
                None => self.answer(&pending, &message["result"]).await,
            };
            self.reply(pending.id, answer).await;
        }
        Ok(())
    }

    async fn server_request(&mut self, message: &Value) -> io::Result<()> {
        let Some(id) = message
            .get("id")
            .filter(|id| id.is_number() || id.is_string())
        else {
            return Ok(());
        };
        let result = match message["method"].as_str() {
            Some("workspace/configuration") => {
                let settings = &self.plan.declaration.value.settings;
                let items = message.pointer("/params/items").and_then(Value::as_array).into_iter().flatten().take(100);
                Value::Array(items.map(|item| {
                    item.get("section").and_then(Value::as_str).filter(|section| !section.is_empty()).map_or(settings, |section| {
                        section.split('.').fold(settings, |value, part| &value[part])
                    }).clone()
                }).collect())
            }
            Some("workspace/workspaceFolders") => json!([{"uri":file_uri(&self.plan.key.root),"name":self.plan.key.root.file_name().unwrap_or_default().to_string_lossy()}]),
            Some("window/workDoneProgress/create") => Value::Null,
            Some("workspace/semanticTokens/refresh") => {
                self.semantic_refresh.get_or_insert(Instant::now() + Duration::from_millis(150));
                Value::Null
            }
            _ => return self.send(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Request unavailable in the read-only LSP client"}})).await,
        };
        self.send(json!({"jsonrpc":"2.0","id":id,"result":result}))
            .await
    }

    fn diagnostics(&self, params: &Value) -> Option<Event> {
        let path = relative_uri(&self.plan.workspace.root, params.get("uri")?.as_str()?)?;
        let doc = self.documents.iter().find(|doc| doc.source.path == path)?;
        // Unversioned reports cannot prove which observed source they describe.
        if params.get("version")?.as_i64() != Some(i64::from(doc.version)) {
            return None;
        }
        let items = params
            .get("diagnostics")?
            .as_array()?
            .iter()
            .take(MAX_RESULTS)
            .filter_map(|item| {
                let range = decode_range(item.get("range")?)?;
                doc.source
                    .valid_range(range, self.encoding)
                    .then(|| Diagnostic {
                        range,
                        severity: item
                            .get("severity")
                            .and_then(Value::as_u64)
                            .and_then(|value| value.try_into().ok()),
                        text: bounded_text(
                            item.get("message")
                                .and_then(Value::as_str)
                                .unwrap_or_default(),
                            2048,
                        ),
                    })
            })
            .collect();
        Some(Event::Diagnostics {
            client: self.id,
            path,
            identity: doc.source.identity,
            items,
        })
    }

    async fn answer(&self, pending: &Pending, result: &Value) -> io::Result<Answer> {
        let action = pending.action;
        if let Action::HierarchyPrepare(direction) | Action::HierarchyChildren(direction) = action {
            let workspace = self.plan.workspace.clone();
            let encoding = self.encoding;
            let docs = self
                .documents
                .iter()
                .map(|doc| (doc.source.path.clone(), doc.source.clone()))
                .collect();
            let result = result.clone();
            let prepare = matches!(action, Action::HierarchyPrepare(_));
            let pending_item = pending.hierarchy_item.clone();
            return tokio::task::spawn_blocking(move || {
                hierarchy::decode(
                    workspace,
                    encoding,
                    docs,
                    direction,
                    prepare,
                    pending_item.map(|item| *item),
                    result,
                )
            })
            .await
            .map_err(io::Error::other)?
            .map(Answer::Hierarchy);
        }
        if action == Action::Hover {
            return Ok(Answer::Hover(hover_text(&result["contents"])));
        }
        if matches!(action, Action::Highlights | Action::OccurrenceNavigation) {
            let items = parse_highlights(&pending.source, self.encoding, result);
            if !self.source_is_current(&pending.source).await? {
                return Err(io::Error::other(
                    "Source changed on disk; refresh before asking the language server",
                ));
            }
            return Ok(Answer::Highlights(items));
        }
        let values = match result {
            Value::Array(values) => values.as_slice(),
            Value::Null => &[],
            value => std::slice::from_ref(value),
        };
        let mut locations = Vec::new();
        let mut partial = values.len() > MAX_RESULTS;
        if action == Action::DocumentSymbols {
            if !self.source_is_current(&pending.source).await? {
                return Err(io::Error::other(
                    "Source changed on disk; refresh before asking the language server",
                ));
            }
            (locations, partial) = document_symbols(
                &pending.source,
                self.encoding,
                &self.plan.workspace.root,
                values,
                &pending.text,
            );
        }
        for value in values
            .iter()
            .take(MAX_RESULTS)
            .filter(|_| action != Action::DocumentSymbols)
        {
            let point = value.get("location").unwrap_or(value);
            let uri = point
                .get("uri")
                .or_else(|| point.get("targetUri"))
                .and_then(Value::as_str);
            let range = point
                .get("range")
                .or_else(|| point.get("targetSelectionRange"))
                .and_then(decode_range);
            if let Some(path) = uri.and_then(|uri| relative_uri(&self.plan.workspace.root, uri)) {
                let Some(range) = range else {
                    partial = true;
                    continue;
                };
                let label = value
                    .get("name")
                    .and_then(Value::as_str)
                    .map_or_else(String::new, |name| bounded_text(name, 256));
                locations.push(Location {
                    path,
                    range,
                    byte: 0,
                    label,
                    identity: None,
                });
            }
        }
        if locations.is_empty() {
            return Ok(Answer::Locations(Locations {
                items: locations,
                partial,
            }));
        }
        let workspace = self.plan.workspace.clone();
        let encoding = self.encoding;
        let mut docs: BTreeMap<_, _> = self
            .documents
            .iter()
            .map(|doc| (doc.source.path.clone(), doc.source.clone()))
            .collect();
        if action == Action::DocumentSymbols {
            docs.insert(pending.source.path.clone(), pending.source.clone());
        }
        let expected = locations.len();
        let locations = tokio::task::spawn_blocking(move || {
            verified_locations(workspace, encoding, docs, locations)
        })
        .await
        .map_err(io::Error::other)??;
        Ok(Answer::Locations(Locations {
            partial: partial || locations.len() != expected,
            items: locations,
        }))
    }

    async fn reply(&self, id: u64, result: io::Result<Answer>) {
        emit(
            self.events,
            self.cancel,
            Event::Reply {
                client: self.id,
                query: id,
                result,
            },
        )
        .await;
    }

    async fn notify(&mut self, method: &str, params: Value) -> io::Result<()> {
        self.send(json!({"jsonrpc":"2.0","method":method,"params":params}))
            .await
    }

    async fn send(&mut self, value: Value) -> io::Result<()> {
        self.transport.send(&value, self.cancel).await
    }
}

fn parse_highlights(source: &Source, encoding: Encoding, result: &Value) -> Vec<Occurrence> {
    let Some(values) = result.as_array() else {
        return Vec::new();
    };
    let mut items: Vec<_> = values
        .iter()
        .take(MAX_OCCURRENCES)
        .filter_map(|value| {
            let range = decode_range(value.get("range")?)?;
            let start = source.byte_offset(range.start, encoding)?;
            let end = source.byte_offset(range.end, encoding)?;
            let line = range.start.line as usize;
            let byte = source.line_byte(range.start, encoding)?;
            if start >= end
                || source.position(line, byte, encoding)? != range.start
                || source.position(
                    range.end.line as usize,
                    source.line_byte(range.end, encoding)?,
                    encoding,
                )? != range.end
            {
                return None;
            }
            Some(Occurrence {
                bytes: start..end,
                line,
                byte,
                kind: value["kind"].as_u64().unwrap_or(1).clamp(1, 3),
            })
        })
        .collect();
    items.sort_by_key(|item| (item.bytes.start, item.bytes.end, item.kind));
    items.dedup();
    items
}

fn document_symbols(
    source: &Source,
    encoding: Encoding,
    root: &Path,
    values: &[Value],
    query: &str,
) -> (Vec<Location>, bool) {
    let query = query.to_lowercase();
    const MAX_VISITED: usize = 4096;
    let mut partial = values.len() > MAX_VISITED;
    let mut stack: Vec<_> = values
        .iter()
        .take(MAX_VISITED)
        .rev()
        .map(|value| (value, String::new(), 0usize))
        .collect();
    let mut items = Vec::new();
    let mut visited = 0;
    while let Some((value, parent, depth)) = stack.pop() {
        visited += 1;
        if visited > MAX_VISITED || items.len() == MAX_RESULTS {
            return (items, true);
        }
        let Some(name) = value.get("name").and_then(Value::as_str) else {
            continue;
        };
        let name = bounded_text(name, 128);
        let container = value["containerName"]
            .as_str()
            .map(|name| bounded_text(name, 128))
            .unwrap_or(parent);
        let qualified = if container.is_empty() {
            name
        } else {
            format!("{container}::{name}")
        };
        if let Some(children) = value["children"].as_array() {
            let capacity = if depth < 16 {
                MAX_VISITED.saturating_sub(visited + stack.len())
            } else {
                0
            };
            partial |= children.len() > capacity;
            stack.extend(
                children
                    .iter()
                    .take(capacity)
                    .rev()
                    .map(|child| (child, qualified.clone(), depth + 1)),
            );
        }
        let range = if let Some(location) = value.get("location") {
            if location["uri"]
                .as_str()
                .and_then(|uri| relative_uri(root, uri))
                .as_ref()
                != Some(&source.path)
            {
                continue;
            }
            decode_range(&location["range"])
        } else {
            decode_range(&value["selectionRange"])
        };
        let Some(range) = range.filter(|range| source.valid_range(*range, encoding)) else {
            continue;
        };
        let kind = value["kind"].as_u64().unwrap_or(0);
        let label = format!("{} · {}", qualified, symbol_kind(kind));
        if label.to_lowercase().contains(&query) {
            items.push(Location {
                path: source.path.clone(),
                range,
                byte: 0,
                label,
                identity: None,
            });
        }
    }
    (items, partial)
}

fn symbol_kind(kind: u64) -> &'static str {
    match kind {
        2 => "module",
        3 => "namespace",
        5 => "class",
        6 => "method",
        7 => "property",
        8 => "field",
        9 => "constructor",
        10 => "enum",
        11 => "interface",
        12 => "function",
        13 => "variable",
        14 => "constant",
        15 => "string",
        23 => "struct",
        26 => "type parameter",
        _ => "symbol",
    }
}

fn decode_range(value: &Value) -> Option<Range> {
    fn position(value: &Value) -> Option<Position> {
        Some(Position {
            line: value.get("line")?.as_u64()?.try_into().ok()?,
            character: value.get("character")?.as_u64()?.try_into().ok()?,
        })
    }
    Some(Range::new(
        position(value.get("start")?)?,
        position(value.get("end")?)?,
    ))
}

fn verified_locations(
    workspace: Workspace,
    encoding: Encoding,
    docs: BTreeMap<PathBuf, Source>,
    locations: Vec<Location>,
) -> io::Result<Vec<Location>> {
    let paths = workspace.source_paths()?;
    let reader = crate::vcs::git::TextReader::open(&workspace)?;
    let mut loaded = BTreeMap::<PathBuf, Option<Source>>::new();
    let mut budget = 16usize * 1024 * 1024;
    Ok(locations
        .into_iter()
        .filter_map(|mut location| {
            if paths.binary_search(&location.path).is_err() {
                return None;
            }
            let source = loaded.entry(location.path.clone()).or_insert_with(|| {
                if budget == 0 {
                    return None;
                }
                let bytes = reader.read(&location.path).ok()?;
                budget = budget.saturating_sub(bytes.len());
                let text = std::str::from_utf8(&bytes).ok()?;
                let source = Source::new(location.path.clone(), text.into());
                if docs
                    .get(&location.path)
                    .is_some_and(|open| open.identity != source.identity)
                {
                    return None;
                }
                Some(source)
            });
            let source = source.as_ref()?;
            if !source.valid_range(location.range, encoding) {
                return None;
            }
            location.byte = source.line_byte(location.range.start, encoding)?;
            location.identity = Some(source.identity);
            Some(location)
        })
        .collect())
}

fn hover_text(contents: &Value) -> String {
    let mut text = String::new();
    let values = match contents {
        Value::Array(values) => values.as_slice(),
        value => std::slice::from_ref(value),
    };
    for value in values.iter().take(12) {
        if let Some(body) = value
            .as_str()
            .or_else(|| value.get("value").and_then(Value::as_str))
        {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&bounded_text(body, 8192usize.saturating_sub(text.len())));
            if text.len() >= 8192 {
                break;
            }
        }
    }
    text
}

fn bounded_text(text: &str, bytes: usize) -> String {
    text[..text.floor_char_boundary(text.len().min(bytes))].to_owned()
}

async fn request_deadline(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

async fn emit(events: &mpsc::Sender<Event>, cancel: &CancellationToken, event: Event) {
    tokio::select! {
        _ = events.send(event) => {},
        () = cancel.cancelled() => {},
    }
}

#[cfg(all(test, unix))]
mod tests;
