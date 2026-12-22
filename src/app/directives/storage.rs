use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, ensure};
use tokio_util::sync::CancellationToken;

use crate::{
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
    vcs::{Comparison, Content, FileVersion},
};

const MAX_DIRECTIVES: usize = 256;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Capture {
    pub(crate) location: Location,
    evidence: DirectiveEvidence,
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
        let excerpt = source
            .excerpt(range)
            .filter(|text| !text.trim().is_empty())
            .context("Select a nonblank source range within the excerpt limit")?;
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
        Ok(Self { location, evidence })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Entry {
    pub saved: StoredDirective,
    pub attached: Option<Location>,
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
}

impl State {
    pub(crate) fn load(comparison: &Comparison, cancel: &CancellationToken) -> Self {
        let session = Store::existing(&comparison.workspace).and_then(|store| {
            store
                .map(|store| store.session(DEFAULT_SESSION))
                .transpose()
                .map(Option::flatten)
        });
        match session {
            Ok(Some(session)) => Self::from_session(comparison, session, cancel),
            Ok(None) => Self::default(),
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
            let attached = attach(comparison, &saved, &mut sources);
            entries.push(Entry { saved, attached });
        }
        Self {
            version: Some(session.version),
            marks: session.state.marks,
            entries,
            notice: None,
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
            if let Some(change) = comparison.changes.iter().find(|change| change.path == path) {
                return change.working.clone().and_then(text);
            }
            comparison.workspace.source_text(path).ok()
        }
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
    sources: &mut HashMap<(PathBuf, Side), Option<Arc<[u8]>>>,
) -> Option<Location> {
    let AnchorProjection::Exact(location) = project_anchor(
        comparison,
        &saved.directive.location,
        saved.evidence.as_ref(),
        sources,
        false,
    )?
    else {
        return None;
    };
    Some(location)
}

fn find_candidates(
    comparison: &Comparison,
    location: &Location,
    evidence: Option<&DirectiveEvidence>,
) -> Vec<(RepoPath, LineRange)> {
    if let Some(AnchorProjection::Unbound(candidates)) =
        project_anchor(comparison, location, evidence, &mut HashMap::new(), true)
    {
        return candidates;
    }
    Vec::new()
}

enum AnchorProjection {
    Exact(Location),
    Unbound(Vec<(RepoPath, LineRange)>),
}

fn project_anchor(
    comparison: &Comparison,
    location: &Location,
    evidence: Option<&DirectiveEvidence>,
    sources: &mut HashMap<(PathBuf, Side), Option<Arc<[u8]>>>,
    include_candidates: bool,
) -> Option<AnchorProjection> {
    let original = location.range?;
    let mut path = location.path.to_native().ok()?;
    let side = location.side;
    let revision = match side {
        Side::Current => {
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
        .entry((path.clone(), side))
        .or_insert_with(|| read(comparison, &path, side))
        .as_ref()?;
    let source = SourceLines::new(std::str::from_utf8(bytes).ok()?);
    let excerpt = location.excerpt.as_deref()?;
    let repo_path = RepoPath::from_relative(&path).ok()?;
    let Attachment::Exact(range) = source.locate(original, excerpt, evidence) else {
        let candidates = if include_candidates {
            source
                .candidates(excerpt)
                .take(16)
                .map(|range| (repo_path.clone(), range))
                .collect()
        } else {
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

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Draft {
    pub kind: DirectiveKind,
    pub instruction: String,
    capture: Option<Capture>,
    existing: Option<(String, u64)>,
    reference: Option<Location>,
}

impl Draft {
    pub(super) fn new(capture: Capture) -> Self {
        Self {
            kind: DirectiveKind::Fix,
            instruction: String::new(),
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
            capture: None,
            existing: Some((directive.id.clone(), entry.saved.delivery_version)),
            reference: Some(entry.location().clone()),
        }
    }

    pub(crate) fn reference(&self) -> Option<&Location> {
        self.capture
            .as_ref()
            .map(|capture| &capture.location)
            .or(self.reference.as_ref())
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
        resolve: bool,
    },
    Reattach {
        id: String,
        version: u64,
        capture: Box<Capture>,
    },
    Mark {
        ids: Vec<String>,
        accept: bool,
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
    pub candidates: Vec<(RepoPath, LineRange)>,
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
                        &capture.evidence,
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
                let thread = store.directive_thread(DEFAULT_SESSION, &id)?;
                let messages = store.latest_thread_messages(DEFAULT_SESSION, thread.id, 128)?;
                let candidates = if let Some(anchor) = &thread.confirmed_anchor {
                    find_candidates(comparison, &anchor.location, anchor.evidence.as_ref())
                } else {
                    Vec::new()
                };
                return Ok(Response::History(Box::new(History {
                    thread,
                    messages,
                    candidates,
                })));
            }
            let (session, retired) = store.edit_default(&comparison.base, |session| {
                let count = session.state.marks.len();
                self.apply(session)?;
                Ok(session.state.marks.len() < count)
            })?;
            let mut state = State::from_session(comparison, session, cancel);
            state.notice = match self {
                Self::Save(_) => Some("Directive saved"),
                Self::Resolution { resolve: true, .. } => Some("Directive resolved"),
                Self::Resolution { resolve: false, .. } => Some("Directive reopened"),
                Self::Reattach { .. } => Some("Directive reattached"),
                Self::Mark { accept: true, .. } => Some("Review state saved"),
                Self::Mark { accept: false, .. } => Some("Review decision reopened"),
                Self::Expire { .. } if retired => {
                    Some("Changed accepted content returned to review")
                }
                Self::Expire { .. } | Self::ReadThread(_) => None,
                Self::Protect(_) | Self::Unprotect(_) => {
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
                .context("Directive no longer exists")?;
            ensure!(
                entries[index].delivery_version == version,
                "Directive changed in another process; refresh before editing"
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
                    "Directive text must be nonblank and fit the packet limit"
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
                        "The session reached its directive limit"
                    );
                    let capture = draft
                        .capture
                        .as_ref()
                        .context("Directive requires a source range")?;
                    let serial = session
                        .version
                        .checked_add(1)
                        .context("session version exhausted")?;
                    let id = format!("d-{serial}");
                    ensure!(
                        !entries.iter().any(|entry| entry.directive.id == id),
                        "Directive ID already exists"
                    );
                    entries.push(StoredDirective {
                        directive: Directive {
                            id,
                            kind: draft.kind,
                            location: capture.location.clone(),
                            instruction: instruction.into(),
                        },
                        status: DirectiveStatus::Open,
                        evidence: Some(capture.evidence.clone()),
                        original_location: None,
                        delivery_version: 0,
                    });
                }
            }
            Self::Resolution {
                id,
                version,
                resolve,
            } => {
                let index = find(entries, id, *version)?;
                let entry = &mut entries[index];
                entry.status = if *resolve {
                    DirectiveStatus::Resolved
                } else {
                    DirectiveStatus::Open
                };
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
                entry.evidence = Some(capture.evidence.clone());
                if entry.status != DirectiveStatus::Resolved {
                    entry.status = DirectiveStatus::Open;
                }
                entry.delivery_version += 1;
            }
            Self::Mark { ids, accept } => {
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
