// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, ensure};
use tokio_util::sync::CancellationToken;

use crate::{
    app::composer::RetainedDraft,
    packet::{
        Directive, DirectiveKind, LineRange, Location, MAX_INSTRUCTION_BYTES, RepoPath, Side,
    },
    review::{
        anchor::{Attachment, SourceLines},
        protection,
    },
    store::{
        DEFAULT_SESSION, DirectiveEvidence, DirectiveStatus, Message, ReviewMark, ReviewState,
        Session, Store, StoredDirective, Thread,
    },
    syntax::Syntax,
    vcs::{Baseline, Comparison, Content, FileVersion},
};

const MAX_DIRECTIVES: usize = 256;
type SourceCache = HashMap<(PathBuf, Side, Option<String>), Option<Arc<[u8]>>>;

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Capture {
    pub(crate) location: Location,
    evidence: Option<DirectiveEvidence>,
    /// The last line that was asked for, when the excerpt ends earlier.
    asked_end: Option<u32>,
}

impl Capture {
    pub(crate) fn new(
        path: &Path,
        side: Side,
        revision: &str,
        text: &str,
        range: LineRange,
    ) -> Result<Self> {
        let source = SourceLines::new(text);
        let asked = range;
        let range = source
            .fitting(asked)
            .context("This line is empty at the end of the file or longer than 16 KiB")?;
        let excerpt = source.excerpt(range).context("Invalid source range")?;
        let evidence = source.capture(range).context("Invalid source range")?;
        let location = Location {
            path: RepoPath::from_relative(path)?,
            side,
            range: Some(range),
            symbol: None,
            source_generation: format!("{revision}:{}", evidence.document),
            excerpt: Some(excerpt.to_owned()),
            provenance: None,
        };
        Ok(Self {
            location,
            evidence: Some(evidence),
            asked_end: (range.end < asked.end).then_some(asked.end),
        })
    }

    /// A whole file, found again by its path.
    pub(crate) fn file(
        path: &Path,
        side: Side,
        revision: &str,
        text: Option<&str>,
    ) -> Result<Self> {
        let digest = blake3::hash(text.unwrap_or_default().as_bytes());
        Ok(Self {
            location: Location {
                path: RepoPath::from_relative(path)?,
                side,
                range: None,
                symbol: None,
                source_generation: format!("{revision}:{}", digest.to_hex()),
                excerpt: None,
                provenance: None,
            },
            evidence: None,
            asked_end: None,
        })
    }

    /// Protection and restoring need exact text, so nothing may be left out.
    pub(crate) fn exact(self) -> Result<Self> {
        ensure!(
            self.asked_end.is_none()
                && self
                    .location
                    .excerpt
                    .as_deref()
                    .is_some_and(|text| !text.trim().is_empty()),
            "Select lines with text, up to 16 KiB"
        );
        Ok(self)
    }

    pub(crate) fn thread_anchor(&self) -> crate::store::ThreadAnchor {
        crate::store::ThreadAnchor {
            location: self.location.clone(),
            evidence: self.evidence.clone(),
        }
    }

    pub(crate) fn with_syntax(mut self, text: &str, syntax: Option<&Syntax>) -> Self {
        if let Some(syntax) = syntax
            && let Some(range) = self.location.range
            && let Some(bytes) = SourceLines::new(text).byte_range(range)
            && !text[bytes.clone()].trim().is_empty()
            && let Some(evidence) = &mut self.evidence
            && let Some(scope) = syntax.anchor(text, bytes)
        {
            let label: String = scope.label.chars().filter(|ch| !ch.is_control()).collect();
            if !label.trim().is_empty() {
                self.location.symbol = Some(label);
            }
            evidence.syntax_key = Some(scope.key.clone());
        }
        self
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Entry {
    pub saved: StoredDirective,
    pub attached: Option<Location>,
    /// The text at this place is not the one of the comment any more.
    pub rewritten: bool,
}

impl Entry {
    pub(crate) fn location(&self) -> &Location {
        self.attached
            .as_ref()
            .unwrap_or(&self.saved.directive.location)
    }

    pub(crate) fn actionable(&self) -> bool {
        self.saved.status != DirectiveStatus::Resolved
    }
}

#[derive(Default)]
pub(crate) struct State {
    pub version: Option<i64>,
    pub marks: Vec<ReviewMark>,
    pub entries: Vec<Entry>,
    pub notice: Option<String>,
    /// The open Fix that the notice is about.
    pub blocking: Option<String>,
    /// Comments that were not saved yet, when the store was read for them.
    pub drafts: Option<Vec<Kept>>,
}

/// A comment that was closed before it was saved.
#[derive(Clone, Debug)]
pub(crate) struct Kept {
    pub draft: Draft,
    pub retained: RetainedDraft,
    /// Its place in the files as they are now.
    pub attached: Option<Location>,
}

impl Kept {
    /// Nothing for the edit of a saved comment, which has its own place.
    pub(crate) fn of(draft: &Draft) -> Option<Self> {
        draft.capture.as_ref()?;
        Some(Self {
            retained: draft.editor.retained.clone()?,
            attached: draft.reference().cloned(),
            draft: draft.clone(),
        })
    }

    fn load(
        comparison: &Comparison,
        store: &Store,
        cancel: &CancellationToken,
    ) -> Result<Vec<Self>> {
        let mut sources = HashMap::new();
        let mut kept = Vec::new();
        for mut draft in crate::app::composer::kept_comments(store)? {
            let Some(capture) = &draft.capture else {
                continue;
            };
            let place = project_anchor(
                comparison,
                &capture.location,
                capture.evidence.as_ref(),
                &mut sources,
                false,
                cancel,
            );
            if let Some((location, _)) = place.and_then(AnchorProjection::place) {
                draft.reference = Some(location);
                kept.extend(Self::of(&draft));
            } else {
                kept.extend(Self::of(&draft).map(|kept| Self {
                    attached: None,
                    ..kept
                }));
            }
        }
        Ok(kept)
    }
}

impl State {
    pub(crate) fn load(comparison: &Comparison, cancel: &CancellationToken) -> Self {
        let read = Store::existing(&comparison.workspace).and_then(|store| {
            let Some(store) = store else {
                return Ok((None, Vec::new()));
            };
            let drafts = Kept::load(comparison, &store, cancel)?;
            Ok((store.session(DEFAULT_SESSION)?, drafts))
        });
        match read {
            Ok((session, drafts)) => Self {
                drafts: Some(drafts),
                ..session.map_or_else(Self::default, |session| {
                    Self::from_session(comparison, session, cancel)
                })
            },
            Err(error) => Self {
                notice: Some(format!("Review state: {error:#}")),
                ..Self::default()
            },
        }
    }

    pub(crate) fn from_session(
        comparison: &Comparison,
        session: Session,
        cancel: &CancellationToken,
    ) -> Self {
        let mut sources = HashMap::new();
        let mut entries = Vec::new();
        for saved in session.state.directives {
            if cancel.is_cancelled() {
                return Self::default();
            }
            let place = attach(comparison, &saved, &mut sources, cancel);
            let rewritten = place.as_ref().is_some_and(|(_, rewritten)| *rewritten);
            entries.push(Entry {
                saved,
                attached: place.map(|(location, _)| location),
                rewritten,
            });
        }
        Self {
            version: Some(session.version),
            marks: if comparison.historical() {
                Vec::new()
            } else {
                session.state.marks
            },
            entries,
            notice: None,
            blocking: None,
            drafts: None,
        }
    }
}

fn text(version: FileVersion) -> Option<Arc<[u8]>> {
    match version.content {
        Content::Text(bytes) => Some(bytes),
        _ => None,
    }
}

fn read(comparison: &Comparison, path: &Path, side: Side) -> Option<Arc<[u8]>> {
    match side {
        Side::Current => {
            if comparison.historical() {
                return None;
            }
            if let Some(change) = comparison.changes.iter().find(|change| change.path == path) {
                return change.working.clone().and_then(text);
            }
            comparison.workspace.source_text(path).ok()
        }
        Side::Revision => None,
        Side::Baseline => comparison
            .workspace
            .backend()
            .read_revision_file(
                &comparison.workspace,
                comparison.base.revision.as_ref()?,
                path,
            )
            .ok()
            .flatten()
            .and_then(text),
        Side::PreviousSnapshot => comparison
            .changes
            .iter()
            .find(|change| change.renamed_from.as_deref().unwrap_or(&change.path) == path)
            .and_then(|change| change.base.clone())
            .and_then(text),
    }
}

fn attach(
    comparison: &Comparison,
    saved: &StoredDirective,
    sources: &mut SourceCache,
    cancel: &CancellationToken,
) -> Option<(Location, bool)> {
    project_anchor(
        comparison,
        &saved.directive.location,
        saved.evidence.as_ref(),
        sources,
        false,
        cancel,
    )?
    .place()
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ProjectedThread {
    pub preview: crate::store::ConversationPreview,
    pub attached: Option<Location>,
    /// The text at this place is not the one of the thread any more.
    pub rewritten: bool,
    pub path: Option<PathBuf>,
    pub identity: Option<blake3::Hash>,
}

/// Resolve both reviewer directives and agent-created code threads with the
/// same attachment engine. Cache unchanged anchors within an observed source
/// generation so polling for new replies does not reread their files.
pub(crate) fn project_threads(
    comparison: &Comparison,
    previews: &[crate::store::ConversationPreview],
    previous: &[ProjectedThread],
    cancel: &CancellationToken,
) -> Vec<ProjectedThread> {
    let mut sources = HashMap::new();
    let previous: HashMap<_, _> = previous
        .iter()
        .map(|thread| (thread.preview.thread.id, thread))
        .collect();
    let mut output = Vec::new();
    for preview in previews {
        if cancel.is_cancelled() {
            break;
        }
        if let Some(old) = previous.get(&preview.thread.id)
            && old.preview.thread.confirmed_anchor == preview.thread.confirmed_anchor
        {
            let mut projected = (**old).clone();
            projected.preview = preview.clone();
            output.push(projected);
            continue;
        }
        let place = preview.thread.confirmed_anchor.as_ref().and_then(|anchor| {
            project_anchor(
                comparison,
                &anchor.location,
                anchor.evidence.as_ref(),
                &mut sources,
                false,
                cancel,
            )?
            .place()
        });
        let rewritten = place.as_ref().is_some_and(|(_, rewritten)| *rewritten);
        let attached = place.map(|(location, _)| location);
        let path = attached
            .as_ref()
            .and_then(|location| location.path.to_native().ok());
        let identity = attached
            .as_ref()
            .and_then(|location| location.source_generation.rsplit_once(':'))
            .and_then(|(_, digest)| blake3::Hash::from_hex(digest).ok());
        output.push(ProjectedThread {
            preview: preview.clone(),
            attached,
            rewritten,
            path,
            identity,
        });
    }
    output
}

pub(crate) fn thread_candidates(
    comparison: &Comparison,
    thread: &Thread,
    cancel: &CancellationToken,
) -> Vec<Candidate> {
    thread
        .confirmed_anchor
        .as_ref()
        .map_or_else(Vec::new, |anchor| {
            find_candidates(
                comparison,
                &anchor.location,
                anchor.evidence.as_ref(),
                cancel,
            )
        })
}

fn find_candidates(
    comparison: &Comparison,
    location: &Location,
    evidence: Option<&DirectiveEvidence>,
    cancel: &CancellationToken,
) -> Vec<Candidate> {
    if let Some(AnchorProjection::Unbound(candidates)) = project_anchor(
        comparison,
        location,
        evidence,
        &mut HashMap::new(),
        true,
        cancel,
    ) {
        return candidates;
    }
    Vec::new()
}

enum AnchorProjection {
    Exact(Location),
    /// The nearest place of text that was rewritten.
    Near(Location),
    Unbound(Vec<Candidate>),
}

impl AnchorProjection {
    /// The place, and whether its text was rewritten.
    fn place(self) -> Option<(Location, bool)> {
        match self {
            Self::Exact(location) => Some((location, false)),
            Self::Near(location) => Some((location, true)),
            Self::Unbound(_) => None,
        }
    }
}

fn project_anchor(
    comparison: &Comparison,
    location: &Location,
    evidence: Option<&DirectiveEvidence>,
    sources: &mut SourceCache,
    include_candidates: bool,
    cancel: &CancellationToken,
) -> Option<AnchorProjection> {
    let mut path = location.path.to_native().ok()?;
    let side = location.side;
    let revision = match side {
        Side::Current => {
            if comparison.historical() {
                return None;
            }
            let mut aliases = comparison
                .changes
                .iter()
                .filter(|change| change.renamed_from.as_ref() == Some(&path));
            if let Some(first) = aliases.next()
                && aliases.next().is_none()
            {
                path.clone_from(&first.path);
            }
            comparison.head.as_ref().map_or("empty", |rev| &rev.id)
        }
        Side::Revision => {
            let Some(original) = location.range else {
                return Some(AnchorProjection::Exact(location.clone()));
            };
            let (id, digest) = location.source_generation.rsplit_once(':')?;
            let bytes = sources
                .entry((path.clone(), side, Some(id.to_owned())))
                .or_insert_with(|| {
                    let backend = comparison.workspace.backend();
                    let revision = backend
                        .resolve_base(&comparison.workspace, id)
                        .ok()?
                        .revision?;
                    if revision.id != id {
                        return None;
                    }
                    backend
                        .read_revision_file(&comparison.workspace, &revision, &path)
                        .ok()?
                        .and_then(text)
                })
                .as_ref()?;
            if blake3::hash(bytes).to_hex().as_str() != digest {
                return None;
            }
            let source = SourceLines::new(std::str::from_utf8(bytes).ok()?);
            if source.excerpt(original)? != location.excerpt.as_deref()? {
                return None;
            }
            return Some(AnchorProjection::Exact(location.clone()));
        }
        Side::Baseline => {
            let revision = &comparison.base.revision.as_ref()?.id;
            if location.source_generation.split_once(':')?.0 != revision {
                return None;
            }
            revision
        }
        Side::PreviousSnapshot => {
            let revision = comparison.base.revision.as_ref()?;
            if revision.backend.0 != crate::vcs::checkpoint::CHECKPOINT_BACKEND
                || location.source_generation.split_once(':')?.0 != revision.id
            {
                return None;
            }
            &revision.id
        }
    };
    let bytes = sources
        .entry((path.clone(), side, None))
        .or_insert_with(|| read(comparison, &path, side))
        .as_ref();
    let Some(original) = location.range else {
        return whole_file(comparison, location, &path, revision, bytes)
            .map(AnchorProjection::Exact);
    };
    let bytes = bytes?;
    let text = std::str::from_utf8(bytes).ok()?;
    let source = SourceLines::new(text);
    let excerpt = location.excerpt.as_deref()?;
    let repo_path = RepoPath::from_relative(&path).ok()?;
    let ordinary = source.locate(original, excerpt, evidence);
    let key = evidence.and_then(|evidence| evidence.syntax_key.as_deref());
    let syntax = key.and_then(|_| Syntax::analyse(&path, text, cancel));
    let attached = match (key, &syntax) {
        (Some(key), Some(syntax)) => {
            syntax_attachment(syntax, &source, text, excerpt, key, ordinary)
        }
        (Some(key), None) if markdown_key(key) => {
            if evidence.is_some_and(|item| item.document == blake3::hash(bytes).to_hex().as_str()) {
                ordinary
            } else {
                Attachment::Unbound
            }
        }
        _ => ordinary,
    };
    let Attachment::Exact(range) = attached else {
        let identity = blake3::hash(bytes);
        let candidates = if include_candidates {
            candidate_ranges(&source, excerpt, evidence, syntax.as_deref(), cancel)
                .into_iter()
                .map(|(range, reason)| Candidate {
                    path: repo_path.clone(),
                    range,
                    context: source
                        .excerpt(range)
                        .unwrap_or_default()
                        .chars()
                        .take(768)
                        .collect(),
                    reason,
                    current: side == Side::Current,
                    identity,
                })
                .collect()
        } else {
            let symbol = key
                .zip(syntax.as_deref())
                .and_then(|(key, syntax)| syntax.unique_scope(key))
                .map(|scope| scope.outer.clone());
            // The old text stays with the place, to compare it.
            if let Some(range) = source.nearest(original, excerpt, evidence, symbol) {
                return Some(AnchorProjection::Near(Location {
                    path: repo_path,
                    range: Some(range),
                    source_generation: format!("{revision}:{}", identity.to_hex()),
                    ..location.clone()
                }));
            }
            Vec::new()
        };
        return Some(AnchorProjection::Unbound(candidates));
    };
    let evidence = source.capture(range)?;
    let mut location = location.clone();
    location.path = repo_path;
    location.range = Some(range);
    location.source_generation = format!("{revision}:{}", evidence.document);
    Some(AnchorProjection::Exact(location))
}

/// A comment on a whole file stays attached while the file is there.
fn whole_file(
    comparison: &Comparison,
    location: &Location,
    path: &Path,
    revision: &str,
    bytes: Option<&Arc<[u8]>>,
) -> Option<Location> {
    if location.side == Side::Current && bytes.is_none() {
        // Without readable text the comparison or the directory still knows it.
        let listed = comparison.changes.iter().find(|change| change.path == path);
        let present = listed.map_or_else(
            || {
                comparison
                    .workspace
                    .root
                    .join(path)
                    .symlink_metadata()
                    .is_ok()
            },
            |change| change.working.is_some(),
        );
        if !present {
            return None;
        }
    }
    let mut location = location.clone();
    location.path = RepoPath::from_relative(path).ok()?;
    if let Some(bytes) = bytes {
        location.source_generation = format!("{revision}:{}", blake3::hash(bytes).to_hex());
    }
    Some(location)
}

fn candidate_ranges(
    source: &SourceLines<'_>,
    excerpt: &str,
    evidence: Option<&DirectiveEvidence>,
    syntax: Option<&Syntax>,
    cancel: &CancellationToken,
) -> Vec<(LineRange, &'static str)> {
    let mut ranked = Vec::new();
    for range in source.candidates(excerpt).take(16) {
        let contextual = evidence.is_some_and(|evidence| source.shares_context(range, evidence));
        ranked.push(if contextual {
            (0, range, "The same text between the same lines")
        } else {
            (2, range, "The same text")
        });
    }
    if let Some(evidence) = evidence
        && !cancel.is_cancelled()
        && let Some((_, bytes)) = source.bracket(evidence)
        && let Some(range) = source.line_range(bytes)
    {
        ranked.push((1, range, "New text between the same lines"));
    }
    if let Some(evidence) = evidence
        && let Some(markdown) = syntax.and_then(|syntax| syntax.markdown.as_ref())
        && !cancel.is_cancelled()
        && let Some(key) = evidence.syntax_key.as_deref()
    {
        for heading in markdown
            .headings
            .iter()
            .filter(|heading| {
                heading.key == key
                    || key
                        .strip_prefix("section:")
                        .is_some_and(|title| title.trim_start_matches('#').trim() == heading.title)
            })
            .take(16)
        {
            if let Some(range) = source.line_range(heading.bytes.clone()) {
                ranked.push((3, range, "The same heading"));
            }
        }
    }
    ranked.sort_by_key(|(priority, range, _)| (*priority, range.start, range.end));
    let mut seen = HashSet::new();
    ranked
        .into_iter()
        .filter(|(_, range, _)| {
            source
                .excerpt(*range)
                .is_some_and(|text| excerpt.trim().is_empty() || !text.trim().is_empty())
                && seen.insert((range.start, range.end))
        })
        .take(16)
        .map(|(_, range, reason)| (range, reason))
        .collect()
}

fn syntax_attachment(
    syntax: &Syntax,
    source: &SourceLines<'_>,
    text: &str,
    excerpt: &str,
    key: &str,
    ordinary: Attachment,
) -> Attachment {
    let Some(scope) = syntax.unique_scope(key) else {
        if markdown_key(key)
            || syntax.parsed_without_errors()
            || syntax.scopes().any(|scope| scope.key == key)
        {
            return Attachment::Unbound;
        }
        return ordinary;
    };
    let matches_scope = |range| {
        source.byte_range(range).is_some_and(|bytes| {
            crate::syntax::trimmed(text, bytes.clone()).is_some_and(|trimmed| {
                trimmed.start >= scope.outer.start
                    && trimmed.end <= scope.outer.end
                    && syntax
                        .anchor(text, bytes)
                        .is_some_and(|candidate| candidate.key == scope.key)
            })
        })
    };
    if let Attachment::Exact(range) = ordinary
        && matches_scope(range)
    {
        return Attachment::Exact(range);
    }
    let mut candidates = source
        .candidates(excerpt)
        .filter(|range| matches_scope(*range));
    match (candidates.next(), candidates.next()) {
        (Some(range), None) => Attachment::Exact(range),
        _ => Attachment::Unbound,
    }
}

fn markdown_key(key: &str) -> bool {
    key.starts_with("markdown:") || key.starts_with("section:")
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Draft {
    pub kind: DirectiveKind,
    pub instruction: String,
    pub(crate) editor: crate::app::composer::Composer,
    /// The type has the focus instead of the text.
    pub(crate) choosing: bool,
    capture: Option<Capture>,
    existing: Option<(String, u64)>,
    reference: Option<Location>,
}

impl Draft {
    pub(crate) fn new(capture: Capture) -> Self {
        Self {
            kind: DirectiveKind::Fix,
            instruction: String::new(),
            editor: Default::default(),
            choosing: false,
            capture: Some(capture),
            existing: None,
            reference: None,
        }
    }

    pub(super) fn edit(entry: &Entry) -> Self {
        let directive = &entry.saved.directive;
        Self {
            kind: directive.kind,
            instruction: directive.instruction.clone(),
            editor: Default::default(),
            choosing: false,
            capture: None,
            existing: Some((directive.id.clone(), entry.saved.delivery_version)),
            reference: Some(entry.location().clone()),
        }
    }

    pub(crate) fn reference(&self) -> Option<&Location> {
        self.reference
            .as_ref()
            .or_else(|| self.capture.as_ref().map(|capture| &capture.location))
    }

    pub(crate) fn capture(&self) -> Option<&Capture> {
        self.capture.as_ref()
    }

    /// The last selected line, when the excerpt had to end earlier.
    pub(crate) fn asked_end(&self) -> Option<u32> {
        self.capture.as_ref()?.asked_end
    }

    pub(crate) fn recovery_key(&self) -> Option<String> {
        self.existing
            .as_ref()
            .map(|(id, version)| format!("{id}:{version}"))
    }

    pub(crate) fn id(&self) -> Option<&str> {
        self.existing.as_ref().map(|(id, _)| id.as_str())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Request {
    Save(Box<Draft>),
    Protect(Box<Capture>),
    Unprotect(String),
    ReadThread(String),
    Resolution {
        id: String,
        version: u64,
        status: DirectiveStatus,
    },
    Reattach {
        id: String,
        version: u64,
        capture: Box<Capture>,
    },
    ReattachCandidate {
        id: String,
        version: u64,
        candidate: Box<Candidate>,
    },
    Mark {
        ids: Vec<String>,
        accept: bool,
        /// Hunks left out because of an open Fix, for the message.
        skipped: usize,
    },
    Expire {
        ids: Vec<String>,
        version: i64,
    },
}

#[derive(Debug, Eq, PartialEq)]
pub struct History {
    pub thread: Thread,
    pub messages: Vec<Message>,
    pub candidates: Vec<Candidate>,
    pub version: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Candidate {
    pub path: RepoPath,
    pub range: LineRange,
    pub context: String,
    pub reason: &'static str,
    pub current: bool,
    identity: blake3::Hash,
}

impl Candidate {
    pub(crate) fn identity(&self) -> blake3::Hash {
        self.identity
    }
}

pub(crate) enum Response {
    State(State),
    History(Box<History>),
    ProtectionChanged,
}

impl Request {
    pub(crate) fn run(
        self,
        comparison: &Comparison,
        session_base: &Baseline,
        cancel: &CancellationToken,
    ) -> io::Result<Response> {
        let result = (|| -> Result<Response> {
            ensure!(!cancel.is_cancelled(), "review edit cancelled");
            match &self {
                Self::Protect(capture) => {
                    protection::save(
                        &comparison.workspace,
                        &comparison.base,
                        &capture.location,
                        capture
                            .evidence
                            .as_ref()
                            .context("Select lines to protect")?,
                    )?;
                    return Ok(Response::ProtectionChanged);
                }
                Self::Unprotect(id) => {
                    protection::remove(&comparison.workspace, &comparison.base, id)?;
                    return Ok(Response::ProtectionChanged);
                }
                _ => {}
            }
            let mut store = Store::open(&comparison.workspace)?;
            if let Self::ReadThread(id) = self {
                let version = store.session(DEFAULT_SESSION)?.and_then(|session| {
                    session
                        .state
                        .directives
                        .into_iter()
                        .find(|entry| entry.directive.id == id)
                        .map(|entry| entry.delivery_version)
                });
                let thread = store.directive_thread(DEFAULT_SESSION, &id)?;
                let messages = store.latest_thread_messages(DEFAULT_SESSION, thread.id, 128)?;
                let candidates = if let Some(anchor) = &thread.confirmed_anchor {
                    find_candidates(
                        comparison,
                        &anchor.location,
                        anchor.evidence.as_ref(),
                        cancel,
                    )
                } else {
                    Vec::new()
                };
                return Ok(Response::History(Box::new(History {
                    thread,
                    messages,
                    candidates,
                    version,
                })));
            }
            let request = match self {
                Self::ReattachCandidate {
                    id,
                    version,
                    candidate,
                } => {
                    ensure!(candidate.current, "Choose a current source range");
                    let path = candidate.path.to_native()?;
                    let workspace = &comparison.workspace;
                    ensure!(
                        workspace.source_paths()?.binary_search(&path).is_ok(),
                        "Candidate is outside the current source catalog"
                    );
                    let raw = workspace.source_text(&path)?;
                    ensure!(
                        blake3::hash(&raw) == candidate.identity,
                        "The code changed. Open the comment again."
                    );
                    let text = std::str::from_utf8(&raw)?;
                    let syntax = Syntax::analyse(&path, text, cancel);
                    ensure!(!cancel.is_cancelled(), "review edit cancelled");
                    let revision = workspace
                        .backend()
                        .resolve_base(workspace, "HEAD")?
                        .revision;
                    let capture = Capture::new(
                        &path,
                        Side::Current,
                        revision.as_ref().map_or("empty", |revision| &revision.id),
                        text,
                        candidate.range,
                    )?
                    .with_syntax(text, syntax.as_deref());
                    Self::Reattach {
                        id,
                        version,
                        capture: Box::new(capture),
                    }
                }
                request => request,
            };
            let retained = match &request {
                Self::Save(draft) => draft
                    .editor
                    .retained
                    .as_ref()
                    .map(|retained| (retained.key.as_str(), retained.payload.as_str())),
                _ => None,
            };
            let (session, retired) =
                store.edit_default_retained(session_base, retained, |session| {
                    let count = session.state.marks.len();
                    request.apply(session)?;
                    Ok(session.state.marks.len() < count)
                })?;
            let mut state = State::from_session(comparison, session, cancel);
            if let Self::Mark {
                accept: true,
                skipped,
                ..
            } = request
            {
                let mut text = "Accepted. Your files are not changed.".to_owned();
                if skipped > 0 {
                    let changes = if skipped == 1 { "change" } else { "changes" };
                    write!(text, " Skipped {skipped} {changes} with an open Fix.")?;
                }
                state.notice = Some(text);
                return Ok(Response::State(state));
            }
            state.notice = match request {
                Self::Save(_) => Some("Comment saved, not sent."),
                Self::Resolution {
                    status: DirectiveStatus::Resolved,
                    ..
                } => Some("Comment done."),
                Self::Resolution { .. } => Some("Comment open again."),
                Self::Reattach { .. } => Some("Comment moved."),
                Self::Mark { .. } => Some("No longer accepted"),
                Self::Expire { .. } if retired => {
                    Some("Changed accepted content returned to review")
                }
                Self::Expire { .. } | Self::ReadThread(_) => None,
                Self::Protect(_) | Self::Unprotect(_) | Self::ReattachCandidate { .. } => {
                    unreachable!("protection writes return above")
                }
            }
            .map(str::to_owned);
            Ok(Response::State(state))
        })();
        result.map_err(|error| io::Error::other(format!("{error:#}")))
    }

    fn apply(&self, session: &mut Session) -> Result<()> {
        let entries = &mut session.state.directives;
        let find = |entries: &mut Vec<StoredDirective>, id: &str, version: u64| -> Result<usize> {
            let index = entries
                .iter()
                .position(|entry| entry.directive.id == id)
                .context("The comment is gone")?;
            ensure!(
                entries[index].delivery_version == version,
                "The comment was changed somewhere else. Refresh first."
            );
            Ok(index)
        };
        match self {
            Self::ReadThread(_) => unreachable!("read threads before editing review state"),
            Self::Protect(_) | Self::Unprotect(_) => unreachable!("protection writes return above"),
            Self::Save(draft) => {
                let instruction = draft.instruction.trim();
                ensure!(
                    !instruction.is_empty() && instruction.len() <= MAX_INSTRUCTION_BYTES,
                    "A comment needs text and must fit into one message"
                );
                if let Some((id, version)) = &draft.existing {
                    let index = find(entries, id, *version)?;
                    let entry = &mut entries[index];
                    if entry.directive.instruction != instruction
                        || entry.directive.kind != draft.kind
                    {
                        entry.directive.instruction = instruction.into();
                        entry.directive.kind = draft.kind;
                        if entry.status != DirectiveStatus::Resolved {
                            entry.status = DirectiveStatus::Open;
                        }
                        entry.delivery_version += 1;
                    }
                } else {
                    ensure!(
                        entries.len() < MAX_DIRECTIVES,
                        "There are too many comments"
                    );
                    let capture = draft.capture.as_ref().context("The comment has no lines")?;
                    let serial = session
                        .version
                        .checked_add(1)
                        .context("session version exhausted")?;
                    let id = format!("d-{serial}");
                    ensure!(
                        !entries.iter().any(|entry| entry.directive.id == id),
                        "This comment already exists"
                    );
                    entries.push(StoredDirective {
                        directive: Directive {
                            id,
                            kind: draft.kind,
                            location: capture.location.clone(),
                            instruction: instruction.into(),
                        },
                        status: DirectiveStatus::Open,
                        evidence: capture.evidence.clone(),
                        original_location: None,
                        delivery_version: 0,
                    });
                }
            }
            Self::Resolution {
                id,
                version,
                status,
            } => {
                let index = find(entries, id, *version)?;
                let entry = &mut entries[index];
                entry.status = *status;
                entry.delivery_version += 1;
            }
            Self::Reattach {
                id,
                version,
                capture,
            } => {
                let index = find(entries, id, *version)?;
                let entry = &mut entries[index];
                entry
                    .original_location
                    .get_or_insert_with(|| entry.directive.location.clone());
                entry.directive.location.clone_from(&capture.location);
                entry.evidence.clone_from(&capture.evidence);
                if entry.status != DirectiveStatus::Resolved {
                    entry.status = DirectiveStatus::Open;
                }
                entry.delivery_version += 1;
            }
            Self::ReattachCandidate { .. } => unreachable!("candidate verified before edit"),
            Self::Mark { ids, accept, .. } => {
                let ids: HashSet<_> = ids.iter().collect();
                let marks = &mut session.state.marks;
                marks.retain(|mark| !ids.contains(&mark.hunk_id));
                if *accept {
                    marks.extend(ids.into_iter().map(|id| ReviewMark {
                        hunk_id: id.clone(),
                        state: ReviewState::Accepted,
                    }));
                    marks.sort_by(|a, b| a.hunk_id.cmp(&b.hunk_id));
                }
            }
            Self::Expire { ids, version } if session.version == *version => {
                let ids: HashSet<_> = ids.iter().collect();
                session
                    .state
                    .marks
                    .retain(|mark| !ids.contains(&mark.hunk_id));
            }
            Self::Expire { .. } => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod syntax_tests {
    use super::*;

    #[test]
    fn markdown_rewrite_candidates_require_confirmation_even_if_the_heading_survives() {
        let path = Path::new("design.md");
        let cancel = CancellationToken::new();
        let text =
            "# Design\n\n## Contract\n\nKeep this requirement.\n\n## Tests\n\nExercise it.\n";
        let original = LineRange { start: 5, end: 5 };
        let tree = Syntax::analyse(path, text, &cancel).unwrap();
        let captured = Capture::new(path, Side::Current, "disk", text, original)
            .unwrap()
            .with_syntax(text, Some(&tree));
        let key = captured
            .evidence
            .as_ref()
            .unwrap()
            .syntax_key
            .as_deref()
            .unwrap();
        let excerpt = captured.location.excerpt.as_deref().unwrap();
        let variants = [
            (
                text.replacen("# Design", "# Design\n\nNew introduction.", 1),
                true,
            ),
            (text.replace("## Contract", "## Interface"), false),
            (
                text.replace("## Tests", "## Contract")
                    .replace("Exercise it.", "Keep this requirement."),
                false,
            ),
            (
                text.replace("Keep this requirement.", "- Revised rule.\n- More detail."),
                false,
            ),
        ];
        let mut auto = 0;
        for (index, (text, expected_exact)) in variants.iter().enumerate() {
            let syntax = Syntax::analyse(path, text, &cancel).unwrap();
            let source = SourceLines::new(text);
            let ordinary = source.locate(original, excerpt, captured.evidence.as_ref());
            let attachment = syntax_attachment(&syntax, &source, text, excerpt, key, ordinary);
            let exact = matches!(attachment, Attachment::Exact(_));
            assert_eq!(exact, *expected_exact, "fixture {index}");
            auto += usize::from(exact);
            if exact {
                continue;
            }
            let candidates = candidate_ranges(
                &source,
                excerpt,
                captured.evidence.as_ref(),
                Some(&syntax),
                &cancel,
            );
            assert!(!candidates.is_empty(), "fixture {index}");
            if index == 3 {
                let (range, reason) = candidates[0];
                assert_eq!(range, LineRange { start: 5, end: 6 });
                assert_eq!(reason, "New text between the same lines");
                let fallback =
                    candidate_ranges(&source, excerpt, captured.evidence.as_ref(), None, &cancel);
                assert_eq!(fallback[0], (range, reason));
            }
        }
        assert_eq!(
            auto, 1,
            "one automatic attachment across four synthetic variations"
        );
    }

    #[test]
    fn syntax_moves_an_exact_excerpt_only_within_the_unique_saved_symbol() {
        let path = Path::new("demo.rs");
        let cancel = CancellationToken::new();
        let before = "fn target() {\n    let value = 5;\n}\n";
        let tree = Syntax::analyse(path, before, &cancel).unwrap();
        let captured = Capture::new(
            path,
            Side::Current,
            "disk",
            before,
            LineRange { start: 2, end: 2 },
        )
        .unwrap()
        .with_syntax(before, Some(&tree));
        let key = captured
            .evidence
            .as_ref()
            .unwrap()
            .syntax_key
            .as_deref()
            .unwrap();
        let excerpt = captured.location.excerpt.as_deref().unwrap();
        let classify = |text| {
            let syntax = Syntax::analyse(path, text, &cancel).unwrap();
            let source = SourceLines::new(text);
            let ordinary = source.locate(
                LineRange { start: 2, end: 2 },
                excerpt,
                captured.evidence.as_ref(),
            );
            syntax_attachment(&syntax, &source, text, excerpt, key, ordinary)
        };
        let moved = "fn other() {\n    let value = 5;\n}\nfn target() {\n    let value = 5;\n}\n";
        assert_eq!(
            classify(moved),
            Attachment::Exact(LineRange { start: 5, end: 5 })
        );
        assert_eq!(
            classify("fn other() {\n    let value = 5;\n}\n"),
            Attachment::Unbound
        );
        let duplicate = format!("{before}{before}");
        assert_eq!(classify(&duplicate), Attachment::Unbound);
    }
}
