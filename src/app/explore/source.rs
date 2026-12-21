use std::{
    io,
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, ensure};
use tokio_util::sync::CancellationToken;

use crate::{
    packet::{LineRange, Location, MAX_EXCERPT_BYTES, Pin, RepoPath, Side},
    store::Store,
    vcs::{Baseline, Revision, VcsBackend, Workspace, WorkspaceId, display_path, git::GitBackend},
};

const SESSION: &str = "default";
const MAX_PINS: usize = 256;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceLocation {
    pub workspace: WorkspaceId,
    pub path: PathBuf,
    pub revision: Option<Revision>,
    pub side: Side,
    pub range: Option<Range<usize>>,
    pub lines: Option<LineRange>,
    pub symbol: Option<String>,
    identity: blake3::Hash,
}

#[derive(Debug)]
pub(crate) struct Document {
    pub path: PathBuf,
    text: Arc<str>,
    starts: Vec<usize>,
    identity: blake3::Hash,
    revision: Option<Revision>,
}

impl Document {
    fn open(context: &ContextData, path: PathBuf) -> Result<Self> {
        let revision = GitBackend
            .resolve_base(&context.workspace, "HEAD")?
            .revision;
        let raw = GitBackend
            .source_text(&context.workspace, &path)
            .with_context(|| format!("open {}", display_path(&path)))?;
        let text = std::str::from_utf8(&raw)?;
        let starts = std::iter::once(0)
            .chain(text.bytes().enumerate().filter_map(|(index, ch)| {
                (ch == b'\n' && index + 1 < text.len()).then_some(index + 1)
            }))
            .collect();
        Ok(Self {
            path,
            text: Arc::from(text),
            starts,
            identity: blake3::hash(&raw),
            revision,
        })
    }

    pub(crate) fn len(&self) -> usize {
        self.starts.len()
    }

    pub(super) fn same_contents(&self, document: &Self) -> bool {
        self.path == document.path && self.identity == document.identity
    }

    pub(crate) fn line(&self, index: usize) -> &str {
        &self.text[self.line_start(index)..self.line_start(index + 1)]
    }

    fn line_start(&self, index: usize) -> usize {
        self.starts.get(index).copied().unwrap_or(self.text.len())
    }

    pub(crate) fn location(
        &self,
        workspace: &WorkspaceId,
        selection: Option<(usize, usize)>,
    ) -> SourceLocation {
        let span = selection.map(|(start, end)| start.min(end)..start.max(end) + 1);
        SourceLocation {
            workspace: workspace.clone(),
            path: self.path.clone(),
            revision: self.revision.clone(),
            side: Side::Current,
            range: span
                .as_ref()
                .map(|lines| self.line_start(lines.start)..self.line_start(lines.end)),
            lines: span.map(|lines| LineRange {
                start: u32::try_from(lines.start + 1).expect("bounded source"),
                end: u32::try_from(lines.end).expect("bounded source"),
            }),
            symbol: None,
            identity: self.identity,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceRequest {
    pub path: PathBuf,
    pub line: usize,
    pub(super) navigation: super::Navigation,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Request {
    Open(SourceRequest),
    Basket,
    Toggle(SourceLocation),
    Unpin(String),
}

impl Request {
    pub(crate) fn navigation(&self) -> Option<super::Navigation> {
        match self {
            Self::Open(request) => Some(request.navigation),
            _ => None,
        }
    }

    pub(crate) fn is_ordered(&self) -> bool {
        !matches!(self, Self::Open(_))
    }

    pub(crate) fn execute(
        self,
        context: ContextData,
        cancel: &CancellationToken,
    ) -> io::Result<Response> {
        self.run(context, cancel)
            .map_err(|error| io::Error::other(format!("{error:#}")))
    }

    fn run(self, context: ContextData, cancel: &CancellationToken) -> Result<Response> {
        ensure!(!cancel.is_cancelled(), "source request cancelled");
        match self {
            Self::Open(request) => {
                let document = Document::open(&context, request.path.clone())?;
                Ok(Response::Opened(request, Box::new(document)))
            }
            Self::Basket => {
                let store = Store::open(&context.workspace)?;
                let saved = store
                    .session(SESSION)?
                    .map(|session| session.state.pins)
                    .unwrap_or_default();
                Ok(Response::Basket(basket_rows(&context, saved, cancel)?))
            }
            Self::Toggle(location) => {
                ensure!(
                    location.workspace == context.workspace.id && location.side == Side::Current,
                    "source belongs to another workspace or revision side"
                );
                let document = Document::open(&context, location.path.clone())?;
                ensure!(
                    document.identity == location.identity,
                    "source changed; refresh the file before pinning"
                );
                let path = RepoPath::from_relative(&location.path)?;
                let key = serde_json::to_vec(&(&path, location.lines))?;
                let id = blake3::hash(&key).to_hex().to_string();
                let excerpt = location
                    .range
                    .clone()
                    .and_then(|range| document.text.get(range))
                    .filter(|text| text.len() <= MAX_EXCERPT_BYTES)
                    .map(str::to_owned);
                let generation = format!(
                    "{}:{}",
                    location
                        .revision
                        .as_ref()
                        .map_or("empty", |revision| &revision.id),
                    location.identity
                );
                let pin = Pin {
                    id,
                    location: Location {
                        path,
                        side: location.side,
                        range: location.lines,
                        symbol: location.symbol,
                        source_generation: generation,
                        excerpt,
                        provenance: None,
                    },
                };
                mutate(
                    &context,
                    |pins| {
                        if let Some(index) = pins.iter().position(|existing| existing.id == pin.id)
                        {
                            pins.remove(index);
                            Ok("Pin removed")
                        } else {
                            ensure!(pins.len() < MAX_PINS, "context basket is full");
                            pins.push(pin.clone());
                            Ok("Pinned to Context Basket")
                        }
                    },
                    false,
                    cancel,
                )
            }
            Self::Unpin(id) => mutate(
                &context,
                |pins| {
                    pins.retain(|pin| pin.id != id);
                    Ok("Pin removed")
                },
                true,
                cancel,
            ),
        }
    }
}

pub(crate) struct ContextData {
    pub workspace: Workspace,
    pub baseline: Baseline,
}

#[derive(Debug)]
pub(crate) enum Response {
    Opened(SourceRequest, Box<Document>),
    Basket(Vec<BasketRow>),
    Saved(&'static str, Option<Vec<BasketRow>>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BasketRow {
    pub pin: Pin,
    pub active: bool,
}

fn basket_rows(
    context: &ContextData,
    pins: Vec<Pin>,
    cancel: &CancellationToken,
) -> Result<Vec<BasketRow>> {
    let mut identities = std::collections::BTreeMap::new();
    pins.into_iter()
        .map(|pin| {
            ensure!(!cancel.is_cancelled(), "basket read cancelled");
            let active = pin.location.side == Side::Current
                && pin.location.path.to_native().ok().is_some_and(|path| {
                    let observed = identities.entry(path.clone()).or_insert_with(|| {
                        GitBackend
                            .source_text(&context.workspace, &path)
                            .ok()
                            .map(|bytes| blake3::hash(&bytes).to_hex().to_string())
                    });
                    observed.as_deref().is_some_and(|hash| {
                        pin.location
                            .source_generation
                            .rsplit_once(':')
                            .is_some_and(|(_, stored)| stored == hash)
                    })
                });
            Ok(BasketRow { pin, active })
        })
        .collect()
}

fn mutate(
    context: &ContextData,
    change: impl Fn(&mut Vec<Pin>) -> Result<&'static str>,
    include_basket: bool,
    cancel: &CancellationToken,
) -> Result<Response> {
    let mut store = Store::open(&context.workspace)?;
    // The existing default session keeps its starting baseline if Review
    // has since selected a different comparison base.
    for _ in 0..3 {
        let mut session = if let Some(session) = store.session(SESSION)? {
            session
        } else {
            match store.open_session(SESSION, &context.baseline) {
                Ok(session) => session,
                Err(error) => store.session(SESSION)?.ok_or(error)?,
            }
        };
        let notice = change(&mut session.state.pins)?;
        match store.save_state(&session) {
            Ok(_) => {
                let rows = include_basket
                    .then(|| basket_rows(context, session.state.pins, cancel))
                    .transpose()?;
                return Ok(Response::Saved(notice, rows));
            }
            Err(error) => {
                // Retry a concurrent version edit, preserving the other
                // fields. Propagate actual storage and budget failures.
                let current = store
                    .session(SESSION)?
                    .context("saved session disappeared")?;
                if current.version == session.version {
                    return Err(error);
                }
            }
        }
    }
    anyhow::bail!("session is changing in another instance; retry the pin")
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EditorRequest {
    pub(crate) workspace: Workspace,
    pub path: PathBuf,
    pub line: usize,
}

impl EditorRequest {
    pub(crate) fn run(&self) -> io::Result<()> {
        GitBackend.source_text(&self.workspace, &self.path)?;
        let configured = ["VISUAL", "EDITOR"]
            .into_iter()
            .filter_map(std::env::var_os)
            .find(|value| !value.is_empty())
            .unwrap_or_else(|| "vi".into());
        let value = configured
            .to_str()
            .ok_or_else(|| io::Error::other("editor configuration must be UTF-8"))?;
        let words = crate::config::invocation::words(value, false)
            .map_err(|error| io::Error::other(format!("invalid editor argv: {error}")))?;
        let (program, flags) = words
            .split_first()
            .ok_or_else(|| io::Error::other("editor command is empty"))?;
        let status = std::process::Command::new(&program.value)
            .args(flags.iter().map(|word| &word.value))
            .arg(format!("+{}", self.line + 1))
            .arg(self.workspace.root.join(Path::new(&self.path)))
            .current_dir(&self.workspace.root)
            .status()?;
        if !status.success() {
            return Err(io::Error::other(format!("editor exited with {status}")));
        }
        Ok(())
    }
}
