// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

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
    store::{DEFAULT_SESSION, Store},
    vcs::{Baseline, Revision, Workspace, WorkspaceId, display_path},
};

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

#[derive(Clone, Debug)]
pub(crate) struct Document {
    pub path: PathBuf,
    text: Arc<str>,
    starts: Arc<[usize]>,
    identity: blake3::Hash,
    revision: Option<Revision>,
    pub(crate) syntax: Option<Arc<crate::syntax::Syntax>>,
}

impl Document {
    pub(crate) fn open(
        context: &ContextData,
        path: PathBuf,
        cancel: &CancellationToken,
    ) -> Result<Self> {
        let revision = context
            .workspace
            .backend()
            .resolve_base(&context.workspace, "HEAD")?
            .revision;
        let raw = context
            .workspace
            .source_text(&path)
            .with_context(|| format!("open {}", display_path(&path)))?;
        Self::from_bytes(path, &raw, revision, cancel)
    }

    pub(crate) fn from_bytes(
        path: PathBuf,
        raw: &[u8],
        revision: Option<Revision>,
        cancel: &CancellationToken,
    ) -> Result<Self> {
        let text = std::str::from_utf8(raw)?;
        let syntax = crate::syntax::Syntax::analyse(&path, text, cancel);
        let starts = std::iter::once(0)
            .chain(text.bytes().enumerate().filter_map(|(index, ch)| {
                (ch == b'\n' && index + 1 < text.len()).then_some(index + 1)
            }))
            .collect();
        Ok(Self {
            path,
            text: Arc::from(text),
            starts,
            identity: blake3::hash(raw),
            revision,
            syntax,
        })
    }

    pub(crate) fn len(&self) -> usize {
        self.starts.len()
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn identity(&self) -> blake3::Hash {
        self.identity
    }

    pub(super) fn same_contents(&self, document: &Self) -> bool {
        self.path == document.path && self.identity == document.identity
    }

    pub(crate) fn line(&self, index: usize) -> &str {
        &self.text[self.line_start(index)..self.line_start(index + 1)]
    }

    pub(crate) fn line_start(&self, index: usize) -> usize {
        self.starts.get(index).copied().unwrap_or(self.text.len())
    }

    pub(crate) fn scope(&self, index: usize, blocks_only: bool) -> Option<&crate::syntax::Scope> {
        let line = self.line(index);
        let indentation = line.len() - line.trim_start_matches([' ', '\t']).len();
        self.syntax
            .as_deref()?
            .scope(self.line_start(index) + indentation, blocks_only)
    }

    pub(crate) fn lines_for_bytes(&self, range: Range<usize>) -> Range<usize> {
        let line = |byte| {
            self.starts
                .partition_point(|start| *start <= byte)
                .saturating_sub(1)
        };
        let first = line(range.start);
        first..line(range.end.saturating_sub(1)).max(first) + 1
    }

    pub(crate) fn location(
        &self,
        workspace: &WorkspaceId,
        selection: Option<(usize, usize)>,
    ) -> SourceLocation {
        let span = selection.map(|(start, end)| start.min(end)..start.max(end) + 1);
        let symbol = span.as_ref().and_then(|lines| {
            let syntax = self.syntax.as_deref()?;
            syntax
                .anchor(
                    &self.text,
                    self.line_start(lines.start)..self.line_start(lines.end),
                )
                .map(|scope| scope.label.clone())
        });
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
            symbol,
            identity: self.identity,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceRequest {
    pub path: PathBuf,
    pub line: usize,
    pub byte: usize,
    pub(in crate::app) navigation: super::Navigation,
    pub(in crate::app) expected: Option<blake3::Hash>,
    pub(in crate::app) selection_end: Option<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FollowRequest {
    pub(in crate::app) origin: PathBuf,
    pub(in crate::app) identity: blake3::Hash,
    pub(in crate::app) destination: crate::markdown::Destination,
    pub(in crate::app) navigation: super::Navigation,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SearchPin {
    pub(crate) path: PathBuf,
    pub(crate) line: Option<usize>,
    pub(crate) identity: Option<blake3::Hash>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Request {
    Open(SourceRequest),
    OpenChecked(SourceRequest, crate::vcs::Revision),
    OpenSnapshot(SourceRequest, i64),
    Follow(FollowRequest),
    Basket,
    Toggle(SourceLocation),
    AddPin(SourceLocation),
    AddSearchPins(Vec<SearchPin>),
    Unpin(String),
    /// Put a removed pin back where it was.
    RestorePin(Box<Pin>, usize),
}

impl Request {
    pub(crate) fn navigation(&self) -> Option<super::Navigation> {
        match self {
            Self::Open(request)
            | Self::OpenChecked(request, _)
            | Self::OpenSnapshot(request, _) => Some(request.navigation),
            Self::Follow(request) => Some(request.navigation),
            _ => None,
        }
    }

    pub(crate) fn is_ordered(&self) -> bool {
        !matches!(
            self,
            Self::Open(_) | Self::OpenChecked(..) | Self::OpenSnapshot(..) | Self::Follow(_)
        )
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
        let toggle = matches!(self, Self::Toggle(_));
        match self {
            Self::Open(request) => {
                let document = Document::open(&context, request.path.clone(), cancel)?;
                ensure!(
                    request
                        .expected
                        .is_none_or(|identity| document.identity == identity),
                    "Search result changed on disk; run the search again"
                );
                Ok(Response::Opened(request, Box::new(document)))
            }
            Self::OpenChecked(request, revision) => {
                let checked = context
                    .workspace
                    .backend()
                    .read_revision_file(&context.workspace, &revision, &request.path)?
                    .context("Check location is absent in the checked revision")?;
                let crate::vcs::Content::Text(bytes) = checked.content else {
                    anyhow::bail!("Check source is unavailable as text");
                };
                let document = Document::open(&context, request.path.clone(), cancel)?;
                ensure!(
                    document.identity == blake3::hash(&bytes),
                    "Check location changed since the checked commit"
                );
                ensure!(
                    request.line < document.len(),
                    "Check line is outside the checked source"
                );
                Ok(Response::Opened(request, Box::new(document)))
            }
            Self::OpenSnapshot(request, id) => {
                let snapshot = Store::open(&context.workspace)?.snapshot(DEFAULT_SESSION, id)?;
                let Some(crate::vcs::snapshot::SnapshotFile::Regular { bytes, .. }) =
                    snapshot.manifest.get(&request.path)
                else {
                    anyhow::bail!("Reference source was not retained in the checked checkpoint");
                };
                let document = Document::open(&context, request.path.clone(), cancel)?;
                ensure!(
                    document.identity == blake3::hash(bytes),
                    "Reference source changed since the checked checkpoint"
                );
                Ok(Response::Opened(request, Box::new(document)))
            }
            Self::Follow(FollowRequest {
                origin,
                identity,
                destination,
                navigation,
            }) => {
                let raw = context.workspace.source_text(&origin)?;
                ensure!(
                    blake3::hash(&raw) == identity,
                    "Reference source changed; refresh it before following links"
                );
                let path = destination.path;
                ensure!(
                    context
                        .workspace
                        .source_paths()?
                        .binary_search(&path)
                        .is_ok(),
                    "Reference is outside the tracked or nonignored catalog"
                );
                let document = Document::open(&context, path.clone(), cancel)?;
                let (line, selection_end) = reference_line(&document, destination.fragment)?;
                Ok(Response::Opened(
                    SourceRequest {
                        path,
                        line,
                        byte: 0,
                        navigation,
                        expected: None,
                        selection_end,
                    },
                    Box::new(document),
                ))
            }
            Self::Basket => {
                let store = Store::open(&context.workspace)?;
                let saved = store
                    .session(DEFAULT_SESSION)?
                    .map(|session| session.state.pins)
                    .unwrap_or_default();
                Ok(Response::Basket(basket_rows(&context, saved, cancel)?))
            }
            Self::Toggle(location) | Self::AddPin(location) => {
                ensure!(
                    location.workspace == context.workspace.id && location.side == Side::Current,
                    "source belongs to another workspace or revision side"
                );
                if !toggle {
                    ensure!(
                        context
                            .workspace
                            .source_paths()?
                            .binary_search(&location.path)
                            .is_ok(),
                        "Search pin is outside the tracked or nonignored catalog"
                    );
                }
                let document = Document::open(&context, location.path.clone(), cancel)?;
                ensure!(
                    document.identity == location.identity,
                    "source changed; refresh the file before pinning"
                );
                let pin = capture_pin(&document, location)?;
                mutate(
                    &context,
                    |pins| {
                        if let Some(index) = pins.iter().position(|existing| existing.id == pin.id)
                        {
                            if toggle {
                                pins.remove(index);
                                Ok("Pin removed")
                            } else {
                                pins[index] = pin.clone();
                                Ok("Pinned. It goes with your next review.")
                            }
                        } else {
                            ensure!(
                                pins.len() < MAX_PINS,
                                "No more sections can be pinned. Unpin one first."
                            );
                            pins.push(pin.clone());
                            Ok("Pinned. It goes with your next review.")
                        }
                    },
                    false,
                    cancel,
                )
            }
            Self::AddSearchPins(results) => {
                let catalog = context.workspace.source_paths()?;
                let mut captured = Vec::new();
                for result in results {
                    ensure!(!cancel.is_cancelled(), "pin collection cancelled");
                    ensure!(
                        catalog.binary_search(&result.path).is_ok(),
                        "Search pin is outside the tracked or nonignored catalog"
                    );
                    let document = Document::open(&context, result.path, cancel)?;
                    ensure!(
                        result
                            .identity
                            .is_none_or(|identity| identity == document.identity),
                        "source changed; repeat the search before pinning"
                    );
                    ensure!(
                        result.line.is_none_or(|line| line < document.len()),
                        "search result line no longer exists"
                    );
                    let location = document
                        .location(&context.workspace.id, result.line.map(|line| (line, line)));
                    captured.push(capture_pin(&document, location)?);
                }
                mutate(
                    &context,
                    |pins| {
                        for pin in &captured {
                            if let Some(index) =
                                pins.iter().position(|existing| existing.id == pin.id)
                            {
                                pins[index] = pin.clone();
                            } else {
                                ensure!(
                                    pins.len() < MAX_PINS,
                                    "No more sections can be pinned. Unpin one first."
                                );
                                pins.push(pin.clone());
                            }
                        }
                        Ok("Pinned. It goes with your next review.")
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
            Self::RestorePin(pin, index) => mutate(
                &context,
                |pins| {
                    if !pins.iter().any(|existing| existing.id == pin.id) {
                        ensure!(
                            pins.len() < MAX_PINS,
                            "No more sections can be pinned. Unpin one first."
                        );
                        pins.insert(index.min(pins.len()), (*pin).clone());
                    }
                    Ok("Pin restored")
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

fn reference_line(
    document: &Document,
    fragment: crate::markdown::Fragment,
) -> Result<(usize, Option<usize>)> {
    use crate::markdown::Fragment;
    match fragment {
        Fragment::Start => Ok((0, None)),
        Fragment::Line(line) => {
            ensure!(line < document.len(), "Reference line is outside the file");
            Ok((line, None))
        }
        Fragment::Lines { start, end } => {
            ensure!(end < document.len(), "Reference range is outside the file");
            Ok((start, Some(end)))
        }
        Fragment::Name(name) => {
            let syntax = document
                .syntax
                .as_deref()
                .context("Reference requires parsed source")?;
            if let Some(markdown) = &syntax.markdown {
                return markdown
                    .fragment(&name)
                    .map(|heading| (heading.line, None))
                    .context("No unique Markdown heading for this fragment");
            }
            let name = name.strip_prefix("symbol=").unwrap_or(&name);
            let mut matching = syntax
                .scopes()
                .filter(|scope| scope.label == name || scope.key == name);
            let scope = matching.next().context("No matching source symbol")?;
            ensure!(
                matching.next().is_none(),
                "Reference matches more than one source symbol"
            );
            Ok((document.lines_for_bytes(scope.outer.clone()).start, None))
        }
    }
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
                        context
                            .workspace
                            .source_text(&path)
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

fn capture_pin(document: &Document, location: SourceLocation) -> Result<Pin> {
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
    Ok(Pin {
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
    })
}

fn mutate(
    context: &ContextData,
    change: impl Fn(&mut Vec<Pin>) -> Result<&'static str>,
    include_basket: bool,
    cancel: &CancellationToken,
) -> Result<Response> {
    let mut store = Store::open(&context.workspace)?;
    let (session, notice) =
        store.edit_default(&context.baseline, |session| change(&mut session.state.pins))?;
    let rows = include_basket
        .then(|| basket_rows(context, session.state.pins, cancel))
        .transpose()?;
    Ok(Response::Saved(notice, rows))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EditorRequest {
    pub(crate) draft: bool,
    pub byte: usize,
    pub(crate) workspace: Workspace,
    pub path: PathBuf,
    pub line: usize,
}

impl EditorRequest {
    pub(crate) fn validate(&self) -> io::Result<()> {
        if self.draft {
            if !self.path.is_absolute()
                || self.path.starts_with(&self.workspace.root)
                || !std::fs::symlink_metadata(&self.path)?.is_file()
            {
                return Err(io::Error::other(
                    "draft editor requires a regular private file outside the worktree",
                ));
            }
            Ok(())
        } else {
            self.workspace.source_text(&self.path).map(|_| ())
        }
    }
    pub(crate) fn observe(&self, limit: u64) -> io::Result<crate::vcs::snapshot::SnapshotFile> {
        crate::vcs::checkpoint::observe_file(&self.workspace, &self.path, limit)
    }

    pub(crate) fn finish_observation(
        &self,
        base: &crate::vcs::Baseline,
        before: crate::vcs::snapshot::SnapshotFile,
        storage: &crate::config::Storage,
    ) -> anyhow::Result<Option<crate::store::EditorWindow>> {
        let after = self.observe(storage.capture.file_bytes)?;
        if before == after {
            return Ok(None);
        }
        let mut store = Store::open_with_retention(&self.workspace, storage.retention)?;
        if store.session(DEFAULT_SESSION)?.is_none() {
            store.open_session(DEFAULT_SESSION, base)?;
        }
        store.record_editor_window(DEFAULT_SESSION, &self.path, before, after)
    }

    pub(crate) fn run(&self) -> io::Result<()> {
        self.validate()?;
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
        let position = if Path::new(&program.value)
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| matches!(name, "vi" | "vim" | "nvim" | "gvim"))
        {
            format!("+call cursor({},{})", self.line + 1, self.byte + 1)
        } else {
            format!("+{}", self.line + 1)
        };
        let status = std::process::Command::new(&program.value)
            .args(flags.iter().map(|word| &word.value))
            .arg(position)
            .arg(self.workspace.root.join(Path::new(&self.path)))
            .current_dir(&self.workspace.root)
            .status()?;
        if !status.success() {
            return Err(io::Error::other(format!("editor exited with {status}")));
        }
        Ok(())
    }
}
