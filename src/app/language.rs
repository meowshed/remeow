// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use super::{
    App, HitMap, Modal, Pane, Update,
    auxiliary::ContextSource,
    explore::{self, MajorMode},
    search::{self, Hit, Location},
};
use crate::{
    config::{Command, Entry, LanguageServer, invocation::Invocation},
    domain::{Ticket, WorkspaceVersion},
    lsp::{self, Action},
    review::{Row, Side},
    vcs::Workspace,
};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Work {
    Resume,
    Prepare,
    Remember,
    Start,
    Send,
    Stop,
}

#[derive(Clone, PartialEq)]
pub(crate) struct Preparation {
    pub workspace: Workspace,
    pub id: String,
    pub entry: Entry<LanguageServer>,
    pub path: PathBuf,
}

impl Preparation {
    fn same_scope(&self, other: &Self) -> bool {
        self.workspace == other.workspace
            && self.id == other.id
            && self.entry == other.entry
            && self.path.parent() == other.path.parent()
    }
}

/// What has to be looked up to start the servers of the last run.
pub(crate) struct Resume {
    workspace: Workspace,
    servers: BTreeMap<String, Entry<LanguageServer>>,
}

impl Resume {
    /// The servers that ran, as far as their approval still holds.
    pub(crate) fn plans(self, cancel: &CancellationToken) -> io::Result<Vec<lsp::Plan>> {
        let Some(store) =
            crate::store::Store::existing(&self.workspace).map_err(io::Error::other)?
        else {
            return Ok(Vec::new());
        };
        let mut plans = Vec::new();
        for (root, id, digest) in store.running_languages().map_err(io::Error::other)? {
            let Some(entry) = self.servers.get(&id) else {
                continue;
            };
            let Ok(folder) = root.strip_prefix(&self.workspace.root) else {
                continue;
            };
            // Any name in the folder leads to its root.
            let path = folder.join("source");
            let plan = lsp::Plan::prepare(self.workspace.clone(), id, entry.clone(), &path, cancel);
            // A server that cannot start asks again when one of its files opens.
            if let Ok(plan) = plan
                && plan.key.root == root
                && plan.approval_digest().is_ok_and(|now| now == digest)
            {
                plans.push(plan);
            }
        }
        Ok(plans)
    }
}

struct Active {
    plan: lsp::Plan,
    ready: bool,
    sent: Option<(PathBuf, blake3::Hash, bool)>,
}

struct SemanticCoverage {
    client: u64,
    identity: blake3::Hash,
    items: Vec<lsp::semantic::Token>,
}

struct Coverage {
    client: u64,
    identity: blake3::Hash,
    items: Vec<lsp::Diagnostic>,
}

#[derive(Clone)]
pub(super) struct Origin {
    pane: Pane,
    pub(super) version: WorkspaceVersion,
    path: PathBuf,
    identity: blake3::Hash,
    line: usize,
    byte: usize,
}

struct Pending {
    client: u64,
    id: u64,
    action: Action,
    origin: Origin,
    picker: Option<u64>,
    blast: Option<(super::risk::BlastKey, crate::review::risk::Symbol)>,
    hierarchy: Option<super::hierarchy::RequestId>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct OccurrenceSite {
    key: super::caret::LineKey,
    identity: blake3::Hash,
    version: WorkspaceVersion,
    byte: usize,
    offset: usize,
    word: String,
}

struct OccurrenceReport {
    site: OccurrenceSite,
    items: Vec<lsp::Occurrence>,
}

impl OccurrenceReport {
    fn applies(&self, site: &OccurrenceSite) -> bool {
        self.site.version == site.version
            && self.site.identity == site.identity
            && self.site.key.path == site.key.path
            && self.site.key.pane == site.key.pane
            && self.site.key.side == site.key.side
            && (self.site == *site
                || self
                    .items
                    .iter()
                    .any(|item| item.bytes.contains(&site.offset)))
    }
}

#[derive(Default)]
pub(crate) struct State {
    pub ticket: Option<Ticket>,
    pub notice: Option<String>,
    pub preview: Option<Box<lsp::Plan>>,
    pub preparation: Option<Preparation>,
    pub launch: Option<(u64, lsp::Plan)>,
    pub remember: Option<(Box<lsp::Plan>, bool)>,
    automatic: bool,
    remembering: bool,
    last_offer: Option<Preparation>,
    /// The reviewer said "not now", so these are not offered again in this run.
    later: std::collections::BTreeSet<lsp::Key>,
    stopped_workspace: Option<Workspace>,
    /// The workspace whose servers of the last run were looked up.
    resumed: Option<Workspace>,
    pub resume: Option<Resume>,
    /// Servers that start one after another.
    queue: std::collections::VecDeque<lsp::Plan>,
    pub stop: Option<Workspace>,
    pub send: Option<(u64, lsp::Intent)>,
    active: BTreeMap<u64, Active>,
    failed: BTreeMap<lsp::Key, std::time::Instant>,
    diagnostics: BTreeMap<PathBuf, Coverage>,
    semantic: BTreeMap<PathBuf, SemanticCoverage>,
    pending: Option<Pending>,
    sequence: u64,
    occurrence_candidate: Option<(OccurrenceSite, std::time::Instant)>,
    occurrence_report: Option<OccurrenceReport>,
    occurrence_motion: Option<(OccurrenceSite, bool)>,
}

impl State {
    pub(crate) fn is_automatic(&self) -> bool {
        self.automatic
    }
}

struct Site<'a> {
    path: &'a Path,
    text: &'a str,
    identity: blake3::Hash,
    line: usize,
    byte: usize,
}

impl Site<'_> {
    fn document(&self, language: String, semantic_tokens: bool) -> lsp::Document {
        lsp::Document {
            source: lsp::Source::with_identity(
                self.path.to_owned(),
                Arc::from(self.text),
                self.identity,
            ),
            language,
            semantic_tokens,
        }
    }

    fn origin(&self, version: WorkspaceVersion, pane: Pane) -> Origin {
        Origin {
            pane,
            version,
            path: self.path.to_owned(),
            identity: self.identity,
            line: self.line,
            byte: self.byte,
        }
    }
}

impl App {
    fn language_site(&self) -> Result<Site<'_>, &'static str> {
        if self.historical() {
            return Err("Historical bytes cannot be synchronized with the live language server");
        }
        fn from_document(doc: &explore::Document, line: usize, byte: usize) -> Site<'_> {
            Site {
                path: &doc.path,
                text: doc.text(),
                identity: doc.identity(),
                line,
                byte,
            }
        }
        fn from_diff(
            file: &crate::review::File,
            side: Side,
            line: usize,
            byte: usize,
        ) -> Result<Site<'_>, &'static str> {
            if side == Side::Base {
                return Err("Historical source supports syntax navigation");
            }
            Ok(Site {
                path: &file.path,
                text: file
                    .source_text(side)
                    .ok_or("Current source is unavailable")?,
                identity: file
                    .source_identity(side)
                    .ok_or("Current source is unavailable")?,
                line,
                byte,
            })
        }
        let error = "Open a current source file first";
        match self.focus {
            Pane::Context => match self.auxiliary.context.as_ref().ok_or(error)? {
                ContextSource::Review { file, side } => from_diff(
                    file,
                    *side,
                    self.auxiliary.context_line,
                    self.caret_byte(Pane::Context),
                ),
                ContextSource::Explore(doc) => Ok(from_document(
                    doc,
                    self.auxiliary.context_line,
                    self.caret_byte(Pane::Context),
                )),
            },
            Pane::Main if self.explore.mode == MajorMode::Explore => Ok(from_document(
                self.explore.document.as_deref().ok_or(error)?,
                self.explore.line,
                self.caret_byte(Pane::Main),
            )),
            Pane::Main => {
                let view = self.repository.as_ref().ok_or(error)?;
                let cursor = self.review.cursor();
                let file = view.review.files.get(cursor.file).ok_or(error)?;
                match cursor.row {
                    Row::Line(_, _) | Row::Context(_, _) => {
                        let row = file.row_line(cursor.row).ok_or(error)?;
                        let side = self.review.line_side(row);
                        from_diff(
                            file,
                            side,
                            row.current.unwrap_or_default() as usize,
                            self.caret_byte(Pane::Main),
                        )
                    }
                    Row::Hunk(hunk) => from_diff(
                        file,
                        Side::Current,
                        file.hunks[hunk].current.start as usize,
                        0,
                    ),
                    Row::Gap(_) => Err("Choose a line first."),
                    _ => from_diff(file, Side::Current, 0, 0),
                }
            }
            _ => Err(error),
        }
    }

    pub(crate) fn language_service_label(&self) -> String {
        format!(
            "{} active · {} failed{}",
            self.language.active.len(),
            self.language.failed.len(),
            if self.language.ticket.is_some() {
                " · request pending"
            } else {
                ""
            }
        )
    }

    pub(super) fn language_available(&self, command: Command) -> Option<bool> {
        if matches!(
            self.modal,
            Some(
                Modal::LanguagePreview { .. }
                    | Modal::LanguageLoading
                    | Modal::LanguageHover { .. }
            )
        ) {
            return Some(matches!(
                (&self.modal, command),
                (Some(Modal::LanguagePreview { .. }), Command::Choose)
                    | (
                        Some(Modal::LanguagePreview { .. } | Modal::LanguageHover { .. }),
                        Command::ReviewUp | Command::ReviewDown
                    )
                    | (_, Command::Close | Command::Help)
            ));
        }
        if self.modal.is_some() && !matches!(self.modal, Some(Modal::Prompt(_))) {
            return None;
        }
        match command {
            Command::OccurrenceNext | Command::OccurrencePrevious => {
                Some(self.source_line_in(self.focus).is_some())
            }
            Command::LanguageStart | Command::LanguageRestart => Some(self.repository.is_some()),
            Command::LanguageStop => Some(!self.language.active.is_empty()),
            Command::LanguageDefinition
            | Command::LanguageContext
            | Command::LanguageReferences
            | Command::LanguageImplementations
            | Command::LanguageDeclaration
            | Command::LanguageTypeDefinition
            | Command::LanguageHover
            | Command::DiagnosticNext
            | Command::DiagnosticPrevious => {
                Some(self.repository.is_some() && matches!(self.focus, Pane::Main | Pane::Context))
            }
            _ => None,
        }
    }

    pub(super) fn language_action(&mut self, invocation: &Invocation) -> Option<Update> {
        let command = invocation.command;
        if let Some(Modal::LanguagePreview { offset }) = &mut self.modal {
            match command {
                Command::ReviewUp => {
                    *offset = offset.saturating_sub(1);
                    return Some(Update::Redraw);
                }
                Command::ReviewDown => {
                    *offset = offset.saturating_add(1);
                    return Some(Update::Redraw);
                }
                _ => {}
            }
        }
        if let Some(Modal::LanguageHover { text, offset }) = &mut self.modal {
            match command {
                Command::ReviewUp => *offset = offset.saturating_sub(1),
                Command::ReviewDown => {
                    *offset = (*offset + 1).min(text.lines().count().saturating_sub(1))
                }
                _ => return None,
            }
            return Some(Update::Redraw);
        }
        let action = match command {
            Command::OccurrenceNext | Command::OccurrencePrevious => {
                return Some(self.occurrence_motion(command == Command::OccurrencePrevious));
            }
            Command::LanguageStart => return Some(self.prepare_language()),
            Command::LanguageRestart => return Some(self.restart_language()),
            Command::LanguageStop => {
                self.language.stopped_workspace = self
                    .repository
                    .as_ref()
                    .map(|view| view.comparison.workspace.clone());
                let active: Vec<_> = self.language.active.keys().copied().collect();
                for id in active {
                    self.forget_language(id);
                }
                self.language.queue.clear();
                self.language.stop = self.language.stopped_workspace.clone();
                self.language.diagnostics.clear();
                self.language.pending = None;
                self.language.notice = Some("Language servers stopped".into());
                return Some(Update::Language(Work::Stop));
            }
            Command::Choose if matches!(self.modal, Some(Modal::LanguagePreview { .. })) => {
                return Some(self.remember_language(true));
            }
            Command::LanguageDefinition => Action::Definition,
            Command::LanguageContext => Action::ContextDefinition,
            Command::LanguageReferences => Action::References,
            Command::LanguageImplementations => Action::Implementations,
            Command::LanguageDeclaration => Action::Declaration,
            Command::LanguageTypeDefinition => Action::TypeDefinition,
            Command::LanguageHover => Action::Hover,
            Command::DiagnosticNext | Command::DiagnosticPrevious => {
                return Some(self.jump_diagnostic(command == Command::DiagnosticPrevious));
            }
            _ => return None,
        };
        let served = self.language_ready();
        if !served
            && !self.historical()
            && matches!(
                action,
                Action::Definition | Action::ContextDefinition | Action::References
            )
        {
            let Some(name) = self.name_at_caret() else {
                return Some(self.language_notice("Put the cursor on a name first."));
            };
            return Some(self.find_by_name(
                name,
                action != Action::References,
                action == Action::ContextDefinition,
            ));
        }
        let site = match self.language_site() {
            Ok(site) => site,
            Err(message) => return Some(self.language_notice(message)),
        };
        if self.language_client(site.path).is_none() {
            return Some(
                self.language_notice(
                    "No language server runs for this file. :lsp_start starts one.",
                ),
            );
        }
        if self.source_line_in(self.focus).is_none() {
            return Some(self.language_notice("Move the caret to a source line"));
        }
        let byte = site.byte;
        Some(self.language_query(action, byte, String::new(), None, None))
    }

    fn name_at_caret(&self) -> Option<String> {
        let text = self.source_line_in(self.focus)?;
        let byte = self.caret_byte(self.focus).min(text.len());
        let part = |ch: char| ch.is_alphanumeric() || ch == '_';
        let start = text.get(..byte)?.trim_end_matches(part).len();
        let end = byte
            + text[byte..]
                .find(|ch| !part(ch))
                .unwrap_or(text.len() - byte);
        let name = &text[start..end];
        name.chars()
            .next()
            .is_some_and(|first| !first.is_numeric())
            .then(|| name.to_owned())
    }

    /// Whether a server answers questions about the code at the cursor.
    pub(crate) fn language_ready(&self) -> bool {
        self.language_site()
            .is_ok_and(|site| self.language_client(site.path).is_some())
    }

    fn language_notice(&mut self, message: impl Into<String>) -> Update {
        self.language.notice = Some(message.into());
        Update::Redraw
    }

    fn occurrence_source(&self) -> Option<ContextSource> {
        if self.focus == Pane::Context {
            return self.auxiliary.context.clone();
        }
        if self.focus != Pane::Main {
            return None;
        }
        if self.explore.mode == MajorMode::Explore {
            return self
                .explore
                .document
                .as_deref()
                .cloned()
                .map(ContextSource::Explore);
        }
        let (key, _, _) = self.thread_site()?;
        let file = self
            .repository
            .as_ref()?
            .review
            .files
            .get(self.review.cursor().file)?
            .clone();
        Some(ContextSource::Review {
            file,
            side: key.side,
        })
    }

    fn occurrence_site(&self) -> Option<OccurrenceSite> {
        let (key, identity, _) = self.thread_site()?;
        let source = self.occurrence_source()?;
        let text = source.line(key.line)?;
        let byte = self.caret_byte(self.focus);
        let word = text
            .get(super::caret::keyword_range(text, byte)?)?
            .to_owned();
        let (_, start) = source.syntax_site(key.line);
        Some(OccurrenceSite {
            key,
            identity,
            version: self.repository_version,
            byte,
            offset: start + byte,
            word,
        })
    }

    fn local_occurrences(&self, site: &OccurrenceSite) -> Vec<lsp::Occurrence> {
        let Some(source) = self.occurrence_source() else {
            return Vec::new();
        };
        let Ok(Some(pattern)) = super::source_search::compile(&site.word, true, true, true) else {
            return Vec::new();
        };
        let mut items = Vec::new();
        for line in 0..source.len() {
            let Some(text) = source.line(line) else {
                continue;
            };
            let (_, offset) = source.syntax_site(line);
            for found in pattern.find_iter(text) {
                items.push(lsp::Occurrence {
                    bytes: offset + found.start()..offset + found.end(),
                    line,
                    byte: found.start(),
                    kind: 1,
                });
                if items.len() >= super::source_search::MAX_MATCHES {
                    return items;
                }
            }
        }
        items
    }

    pub(crate) fn occurrence_tick(&mut self) -> Update {
        if self.modal.is_some()
            || self.mode != super::Mode::Normal
            || self.language.ticket.is_some()
        {
            return Update::Unchanged;
        }
        let Some(site) = self.occurrence_site() else {
            self.language.occurrence_candidate = None;
            self.language.occurrence_report = None;
            self.language.occurrence_motion = None;
            return Update::Unchanged;
        };
        if self
            .language
            .occurrence_report
            .as_ref()
            .is_some_and(|report| report.applies(&site))
        {
            return Update::Unchanged;
        }
        self.language.occurrence_report = None;
        let now = std::time::Instant::now();
        if self
            .language
            .occurrence_candidate
            .as_ref()
            .is_none_or(|(last, _)| last != &site)
        {
            self.language.occurrence_candidate = Some((site, now));
            self.language.occurrence_motion = None;
            return Update::Unchanged;
        }
        if self
            .language
            .occurrence_candidate
            .as_ref()
            .is_some_and(|(_, since)| now.duration_since(*since) < Duration::from_millis(150))
            || self.language.pending.is_some()
        {
            return Update::Unchanged;
        }
        self.request_occurrences(site)
    }

    fn request_occurrences(&mut self, site: OccurrenceSite) -> Update {
        if self
            .language_site()
            .is_ok_and(|source| self.language_client(source.path).is_some())
        {
            let action = if self.language.occurrence_motion.is_some() {
                Action::OccurrenceNavigation
            } else {
                Action::Highlights
            };
            return self.language_query(action, site.byte, String::new(), None, None);
        }
        let items = self.local_occurrences(&site);
        self.finish_occurrences(site, items)
    }

    fn occurrence_motion(&mut self, backwards: bool) -> Update {
        let Some(site) = self.occurrence_site() else {
            return Update::Unchanged;
        };
        if self
            .language
            .occurrence_report
            .as_ref()
            .is_some_and(|report| report.applies(&site))
        {
            return self.navigate_occurrences(&site, backwards);
        }
        self.language.occurrence_candidate = Some((site.clone(), std::time::Instant::now()));
        self.language.occurrence_motion = Some((site.clone(), backwards));
        if self.language.pending.as_ref().is_some_and(|pending| {
            pending.action == Action::OccurrenceNavigation && self.valid_language_reply(pending)
        }) {
            return Update::Unchanged;
        }
        self.request_occurrences(site)
    }

    fn finish_occurrences(&mut self, site: OccurrenceSite, items: Vec<lsp::Occurrence>) -> Update {
        self.language.occurrence_report = Some(OccurrenceReport {
            site: site.clone(),
            items,
        });
        if let Some((origin, backwards)) = self.language.occurrence_motion.take()
            && origin == site
        {
            return self.navigate_occurrences(&site, backwards);
        }
        Update::Redraw
    }

    fn navigate_occurrences(&mut self, site: &OccurrenceSite, backwards: bool) -> Update {
        let Some(report) = self.language.occurrence_report.as_ref() else {
            return Update::Unchanged;
        };
        let items = &report.items;
        let target = if backwards {
            items
                .iter()
                .rev()
                .find(|item| item.bytes.end <= site.offset)
                .or_else(|| items.last())
        } else {
            items
                .iter()
                .find(|item| item.bytes.start > site.offset)
                .or_else(|| items.first())
        };
        let Some(item) = target else {
            return self.language_notice("No symbol occurrences");
        };
        self.jump_occurrence(item.line, item.byte)
    }

    pub(crate) fn occurrence_ranges(
        &self,
        key: &super::caret::LineKey,
        identity: Option<blake3::Hash>,
        offset: usize,
        len: usize,
    ) -> &[lsp::Occurrence] {
        let Some(report) = self.language.occurrence_report.as_ref() else {
            return &[];
        };
        if Some(report.site.identity) != identity
            || report.site.key.path != key.path
            || report.site.key.side != key.side
            || report.site.key.pane != key.pane
            || report.site.version != self.repository_version
        {
            return &[];
        }
        let first = report
            .items
            .iter()
            .position(|item| item.bytes.end > offset)
            .unwrap_or(report.items.len());
        let last = report
            .items
            .partition_point(|item| item.bytes.start < offset + len);
        &report.items[first..last.max(first)]
    }

    fn language_preparation(&self) -> Result<Preparation, &'static str> {
        let site = self.language_site()?;
        let (id, entry, _) = lsp::matching_server(&self.settings.language_servers, site.path)
            .ok_or("No language server configured for this source")?;
        let view = self
            .repository
            .as_ref()
            .ok_or("Open a current source file first")?;
        Ok(Preparation {
            workspace: view.comparison.workspace.clone(),
            id: id.into(),
            entry: entry.clone(),
            path: site.path.to_owned(),
        })
    }

    pub(crate) fn offer_language(&mut self) -> Option<Work> {
        if self.modal.is_some()
            || self.mode != super::Mode::Normal
            || self.chord.is_some()
            || self.language.ticket.is_some()
            || self
                .repository
                .as_ref()
                .is_none_or(|view| view.review.generation != self.repository_version)
            || self.language.active.len() >= lsp::MAX_SERVERS
        {
            return None;
        }
        if let Some(plan) = self.language.queue.pop_front() {
            return match self.start_language(Box::new(plan)) {
                Update::Language(work) => Some(work),
                _ => None,
            };
        }
        let workspace = &self.repository.as_ref()?.comparison.workspace;
        if !self.settings.language_servers.is_empty()
            && self.language.resumed.as_ref() != Some(workspace)
        {
            self.language.resumed = Some(workspace.clone());
            self.language.resume = Some(Resume {
                workspace: workspace.clone(),
                servers: self.settings.language_servers.clone(),
            });
            return Some(Work::Resume);
        }
        let preparation = self.language_preparation().ok()?;
        if !preparation
            .entry
            .value
            .workspace_enabled(&preparation.workspace.root)
            || self.language.stopped_workspace.as_ref() == Some(&preparation.workspace)
            || self
                .language
                .last_offer
                .as_ref()
                .is_some_and(|last| last.same_scope(&preparation))
            || (preparation.entry.value.root_markers.is_empty()
                && self.language_client(&preparation.path).is_some())
        {
            return None;
        }
        self.language.last_offer = Some(preparation.clone());
        self.language.preparation = Some(preparation);
        self.language.automatic = true;
        self.language.remembering = false;
        Some(Work::Prepare)
    }

    /// The settings have other servers, so look again for those of the last run.
    pub(crate) fn language_servers_changed(&mut self) {
        self.language.resumed = None;
    }

    pub(crate) fn resume_languages(&mut self, ticket: Ticket, plans: Vec<lsp::Plan>) {
        if self.language.ticket == Some(ticket) {
            self.language.ticket = None;
            self.language.queue = plans
                .into_iter()
                .filter(|plan| {
                    let mut active = self.language.active.values();
                    !active.any(|entry| entry.plan.key == plan.key)
                })
                .collect();
        }
    }

    /// Give the server of this file, or every server, a new process.
    fn restart_language(&mut self) -> Update {
        self.language.failed.clear();
        self.language.stopped_workspace = None;
        let here = self.language_preparation();
        let running = here
            .as_ref()
            .ok()
            .and_then(|here| self.language_client(&here.path))
            .map(|(id, _)| id);
        let ids: Vec<_> = match (running, &here) {
            (Some(id), _) => vec![id],
            (None, Err(_)) if !self.language.active.is_empty() => {
                self.language.active.keys().copied().collect()
            }
            _ => return self.prepare_language(),
        };
        for id in ids {
            if let Some(active) = self.language.active.get(&id) {
                let mut plan = active.plan.clone();
                plan.fresh = true;
                self.language.queue.push_back(plan);
            }
            self.forget_language(id);
        }
        self.language.notice = Some("Language server restarting…".into());
        Update::Language(Work::Stop)
    }

    fn prepare_language(&mut self) -> Update {
        let preparation = match self.language_preparation() {
            Ok(preparation) => preparation,
            Err(message) => return self.language_notice(message),
        };
        self.language.preparation = Some(preparation);
        self.language.automatic = false;
        self.language.remembering = false;
        self.language.stopped_workspace = None;
        self.modal = Some(Modal::LanguageLoading);
        self.language.notice = None;
        Update::Language(Work::Prepare)
    }

    pub(crate) fn prepared_language(
        &mut self,
        ticket: Ticket,
        outcome: io::Result<(Box<lsp::Plan>, Option<bool>)>,
    ) -> Update {
        if self.language.ticket != Some(ticket) {
            return Update::Unchanged;
        }
        self.language.ticket = None;
        let automatic = std::mem::take(&mut self.language.automatic);
        let remembering = std::mem::take(&mut self.language.remembering);
        if automatic {
            if self.modal.is_some()
                || self.mode != super::Mode::Normal
                || self.chord.is_some()
                || !self
                    .language_preparation()
                    .ok()
                    .zip(self.language.last_offer.as_ref())
                    .is_some_and(|(current, last)| current.same_scope(last))
                || self.repository.as_ref().is_some_and(|view| {
                    self.language.stopped_workspace.as_ref() == Some(&view.comparison.workspace)
                })
            {
                self.language.last_offer = None;
                return Update::Unchanged;
            }
        } else if !matches!(self.modal, Some(Modal::LanguageLoading)) {
            return Update::Unchanged;
        }
        self.modal = None;
        let (plan, choice) = match outcome {
            Ok((plan, choice)) if self.plan_current(&plan) => (plan, choice),
            Ok(_) => {
                return self.language_notice(
                    "The settings of the language server changed. Start it again.",
                );
            }
            Err(error) => return self.language_notice(error.to_string()),
        };
        if remembering {
            if choice == Some(true) {
                return self.start_language(plan);
            }
            self.language.notice =
                Some("The language server does not start here. :lsp_start changes that.".into());
            if let Some(id) = self
                .language
                .active
                .iter()
                .find_map(|(&id, active)| (active.plan.key == plan.key).then_some(id))
            {
                self.forget_language(id);
                return Update::Language(Work::Stop);
            }
            return Update::Redraw;
        }
        if automatic {
            if self
                .language
                .active
                .values()
                .any(|entry| entry.plan.key == plan.key)
                || self.language.failed.contains_key(&plan.key)
            {
                return Update::Unchanged;
            }
            match choice {
                Some(true) => return self.start_language(plan),
                Some(false) => return Update::Unchanged,
                None if self.language.later.contains(&plan.key) => return Update::Unchanged,
                None => {}
            }
        }
        self.language.preview = Some(plan);
        if choice == Some(true) {
            // It was approved as it is, so there is nothing to ask.
            return self.remember_language(true);
        }
        self.modal = Some(Modal::LanguagePreview { offset: 0 });
        Update::Redraw
    }

    /// Close the question without an answer. It comes back in the next run.
    pub(super) fn postpone_language(&mut self) -> Update {
        self.modal = None;
        if let Some(plan) = self.language.preview.take() {
            self.language.later.insert(plan.key);
        }
        self.language_notice("Not started. :lsp_start asks again.")
    }

    pub(super) fn remember_language(&mut self, allow: bool) -> Update {
        let Some(plan) = self.language.preview.take() else {
            return Update::Unchanged;
        };
        if !self.plan_current(&plan) {
            self.modal = None;
            return self
                .language_notice("The settings of the language server changed. Start it again.");
        }
        self.language.remember = Some((plan, allow));
        self.language.remembering = true;
        self.modal = Some(Modal::LanguageLoading);
        Update::Language(Work::Remember)
    }

    pub(crate) fn language_choice_failed(&mut self, error: io::Error) {
        self.language.remembering = false;
        self.modal = None;
        self.language_notice(format!("The answer was not saved · {error}"));
    }

    fn start_language(&mut self, plan: Box<lsp::Plan>) -> Update {
        self.modal = None;
        if !self.plan_current(&plan) {
            return self
                .language_notice("The settings of the language server changed. Start it again.");
        }
        if self
            .language
            .active
            .values()
            .any(|entry| entry.plan.key == plan.key)
        {
            return self.language_notice("Language server is already started for this root");
        }
        if self.language.active.len() >= lsp::MAX_SERVERS {
            return self
                .language_notice("64 language servers are active · :lsp_stop to free slots");
        }
        if self
            .language
            .failed
            .get(&plan.key)
            .is_some_and(|then| then.elapsed() < Duration::from_secs(2))
        {
            return self.language_notice(
                "Language server recently exited; wait briefly before starting again",
            );
        }
        self.language.sequence += 1;
        let id = self.language.sequence;
        self.language.active.insert(
            id,
            Active {
                plan: (*plan).clone(),
                ready: false,
                sent: None,
            },
        );
        self.language.launch = Some((id, *plan));
        self.language_notice("Language server starting");
        Update::Language(Work::Start)
    }

    fn plan_current(&self, plan: &lsp::Plan) -> bool {
        self.repository
            .as_ref()
            .is_some_and(|view| view.comparison.workspace == plan.workspace)
            && self.settings.language_servers.get(&plan.key.id) == Some(&plan.declaration)
    }

    pub(crate) fn forget_stale_language_clients(&mut self) {
        if !self.language.remembering
            && self
                .language
                .ticket
                .is_some_and(|ticket| ticket.workspace != self.repository_version)
        {
            self.language.ticket = None;
            self.language.automatic = false;
            self.language.last_offer = None;
            if matches!(self.modal, Some(Modal::LanguageLoading)) {
                self.modal = None;
            }
        }
        let ids: Vec<_> = self
            .language
            .active
            .iter()
            .filter(|(_, active)| !self.plan_current(&active.plan))
            .map(|(&id, _)| id)
            .collect();
        for id in ids {
            self.forget_language(id);
        }
    }

    fn forget_language(&mut self, id: u64) {
        self.language.active.remove(&id);
        self.language
            .semantic
            .retain(|_, report| report.client != id);
        self.language
            .diagnostics
            .retain(|_, report| report.client != id);
        if self
            .language
            .pending
            .as_ref()
            .is_some_and(|pending| pending.client == id)
            && let Some(pending) = self.language.pending.take()
            && let Some(ticket) = pending.hierarchy
        {
            self.hierarchy
                .invalidate(ticket, "Hierarchy language server stopped");
        }
    }

    pub(crate) fn language_client_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.language.active.keys().copied()
    }

    pub(crate) fn obsolete_language_query(&mut self) -> Option<u64> {
        let pending = self.language.pending.as_ref()?;
        let picker_changed = pending.picker.is_some_and(|id| {
            self.search
                .picker
                .as_ref()
                .is_none_or(|picker| picker.id != id)
        });
        if picker_changed || !self.valid_language_reply(pending) {
            return self.take_obsolete_language_query();
        }
        None
    }

    fn take_obsolete_language_query(&mut self) -> Option<u64> {
        let pending = self.language.pending.take()?;
        if let Some(id) = pending.hierarchy {
            self.hierarchy
                .invalidate(id, "Hierarchy source changed; reopen the hierarchy");
        }
        if let Some((key, _)) = pending.blast {
            self.forget_blast(&key);
        }
        Some(pending.client)
    }

    pub(super) fn reference_client(&self, path: &Path) -> Option<u64> {
        if self.historical() {
            return None;
        }
        self.language_client(path).map(|(client, _)| client)
    }

    pub(super) fn query_blast(
        &mut self,
        key: super::risk::BlastKey,
        symbol: crate::review::risk::Symbol,
    ) -> Update {
        self.language_query(
            Action::Blast,
            key.byte,
            String::new(),
            None,
            Some((key, symbol)),
        )
    }

    fn language_client(&self, path: &Path) -> Option<(u64, String)> {
        let (id, _, language) = lsp::matching_server(&self.settings.language_servers, path)?;
        let client = self
            .language
            .active
            .iter()
            .filter(|(_, active)| {
                active.ready
                    && active.plan.key.id == id
                    && active
                        .plan
                        .workspace
                        .root
                        .join(path)
                        .starts_with(&active.plan.key.root)
            })
            .max_by_key(|(_, active)| active.plan.key.root.components().count())
            .map(|(&client, _)| client)?;
        Some((client, language))
    }

    pub(crate) fn language_sync(&mut self) -> Option<(u64, lsp::Document)> {
        let site = self.language_site().ok()?;
        let (id, language) = self.language_client(site.path)?;
        let observed = (
            site.path.to_owned(),
            site.identity,
            self.settings.reading.semantic_tokens,
        );
        if self.language.active.get(&id)?.sent.as_ref() == Some(&observed) {
            return None;
        }
        let document = site.document(language, self.settings.reading.semantic_tokens);
        self.language.active.get_mut(&id)?.sent = Some(observed);
        Some((id, document))
    }

    pub(crate) fn retry_language_sync(&mut self, id: u64) {
        if let Some(active) = self.language.active.get_mut(&id) {
            active.sent = None;
        }
    }

    fn language_query(
        &mut self,
        action: Action,
        byte: usize,
        text: String,
        picker: Option<u64>,
        blast: Option<(super::risk::BlastKey, crate::review::risk::Symbol)>,
    ) -> Update {
        let site = match self.language_site() {
            Ok(site) => site,
            Err(message) => return self.language_notice(message),
        };
        let Some((client, language)) = self.language_client(site.path) else {
            return self
                .language_notice("No language server runs for this file. :lsp_start starts one.");
        };
        let document = site.document(language, self.settings.reading.semantic_tokens);
        let origin = site.origin(self.repository_version, self.focus);
        let line = blast.as_ref().map_or(origin.line, |(key, _)| key.line);
        self.take_obsolete_language_query();
        self.language.sequence += 1;
        let id = self.language.sequence;
        self.language.send = Some((
            client,
            lsp::Intent::Query(Box::new(lsp::Query {
                id,
                action,
                document,
                line,
                byte,
                text,
                hierarchy_item: None,
            })),
        ));
        self.language.pending = Some(Pending {
            client,
            id,
            action,
            origin,
            picker,
            blast,
            hierarchy: None,
        });
        if action != Action::Highlights {
            self.language.notice = None;
        }
        Update::Language(Work::Send)
    }

    pub(super) fn begin_hierarchy(&mut self, direction: lsp::hierarchy::Direction) -> Update {
        let site = match self.language_site() {
            Ok(site) => site,
            Err(message) => return self.language_notice(message),
        };
        let Some((client, language)) = self.language_client(site.path) else {
            return self
                .language_notice("No language server runs for this file. :lsp_start starts one.");
        };
        let document = site.document(language, self.settings.reading.semantic_tokens);
        let origin = site.origin(self.repository_version, self.focus);
        self.hierarchy.start(client, document, origin, direction);
        self.modal = Some(Modal::Hierarchy);
        self.hierarchy_update()
    }

    pub(super) fn queue_hierarchy(
        &mut self,
        ticket: super::hierarchy::RequestId,
        action: Action,
        item: Option<Box<lsp::hierarchy::Item>>,
    ) -> Update {
        let Some(session) = self.hierarchy.session.as_ref() else {
            return Update::Unchanged;
        };
        let client = session.client;
        let document = session.document.clone();
        let origin = session.origin.clone();
        self.take_obsolete_language_query();
        if self
            .language
            .active
            .get(&client)
            .is_none_or(|active| !active.ready)
        {
            return self.hierarchy_reply(
                ticket,
                Err(io::Error::other("Hierarchy language server is unavailable")),
            );
        }
        self.language.sequence += 1;
        let id = self.language.sequence;
        self.language.send = Some((
            client,
            lsp::Intent::Query(Box::new(lsp::Query {
                id,
                action,
                document,
                line: origin.line,
                byte: origin.byte,
                text: String::new(),
                hierarchy_item: item,
            })),
        ));
        self.language.pending = Some(Pending {
            client,
            id,
            action,
            origin,
            picker: None,
            blast: None,
            hierarchy: Some(ticket),
        });
        Update::Language(Work::Send)
    }

    pub(crate) fn search_symbols(&mut self) -> Update {
        let Some(picker) = &self.search.picker else {
            return Update::Unchanged;
        };
        let (id, query, action) = (
            picker.id,
            picker.query.clone(),
            if picker.scope == search::Scope::DocumentSymbols {
                Action::DocumentSymbols
            } else {
                Action::Symbols
            },
        );
        let eligible = self
            .language_site()
            .is_ok_and(|site| self.language_client(site.path).is_some());
        if !eligible {
            return self.fallback_symbols(id);
        }
        self.language_query(action, 0, query, Some(id), None)
    }

    pub(crate) fn language_send_failed(&mut self, error: io::Error) -> Update {
        let pending = self.language.pending.take();
        if let Some(id) = pending.as_ref().and_then(|pending| pending.hierarchy) {
            return self.hierarchy_reply(id, Err(error));
        }
        if let Some(picker) = pending.as_ref().and_then(|pending| pending.picker) {
            self.picker_batch(search::Batch::Done(
                picker,
                search::Status::Error(error.to_string()),
            ))
        } else if let Some((key, symbol)) = pending.and_then(|pending| pending.blast) {
            self.finish_blast(key, &symbol, Err(error));
            Update::Redraw
        } else {
            self.language_notice(error.to_string())
        }
    }

    fn valid_origin(&self, origin: &Origin) -> bool {
        origin.version == self.repository_version
            && self.language_site().is_ok_and(|site| {
                site.path == origin.path
                    && site.identity == origin.identity
                    && site.line == origin.line
                    && site.byte == origin.byte
                    && self.focus == origin.pane
            })
    }

    fn valid_language_reply(&self, pending: &Pending) -> bool {
        if let Some(id) = pending.hierarchy {
            return self.hierarchy.valid(id, self.repository_version);
        }
        if pending.blast.is_none() {
            return self.valid_origin(&pending.origin);
        }
        let origin = &pending.origin;
        origin.version == self.repository_version
            && self.repository.as_ref().is_some_and(|view| {
                view.review.files.iter().any(|file| {
                    file.path == origin.path
                        && file.source_identity(Side::Current) == Some(origin.identity)
                })
            })
    }

    pub(crate) fn language_event(&mut self, event: lsp::Event) -> Update {
        match event {
            lsp::Event::Ready(id) => {
                let Some(active) = self.language.active.get_mut(&id) else {
                    return Update::Unchanged;
                };
                active.ready = true;
                self.language.failed.remove(&active.plan.key);
                self.language.occurrence_report = None;
                self.language.occurrence_candidate = None;
                let label = active.plan.key.id.clone();
                self.language_notice(format!("Language server ready · {label}"))
            }
            lsp::Event::Error(id, error) => {
                let Some(active) = self.language.active.get(&id) else {
                    return Update::Unchanged;
                };
                let key = active.plan.key.clone();
                let pending = self
                    .language
                    .pending
                    .as_ref()
                    .is_some_and(|pending| pending.client == id);
                if pending {
                    self.language_send_failed(io::Error::other(error.clone()));
                }
                self.language.failed.insert(key, std::time::Instant::now());
                self.forget_language(id);
                self.language_notice(format!("Language server stopped · {error}"))
            }
            lsp::Event::SemanticTokens {
                client,
                path,
                identity,
                items,
            } => {
                if !self.settings.reading.semantic_tokens
                    || self
                        .language
                        .active
                        .get(&client)
                        .is_none_or(|active| !active.ready)
                {
                    return Update::Unchanged;
                }
                if self.language.semantic.len() >= 16
                    && !self.language.semantic.contains_key(&path)
                    && let Some(key) = self.language.semantic.keys().next().cloned()
                {
                    self.language.semantic.remove(&key);
                }
                self.language.semantic.insert(
                    path,
                    SemanticCoverage {
                        client,
                        identity,
                        items,
                    },
                );
                Update::Redraw
            }
            lsp::Event::Diagnostics {
                client,
                path,
                identity,
                items,
            } => {
                if self
                    .language
                    .active
                    .get(&client)
                    .is_none_or(|active| !active.ready)
                {
                    return Update::Unchanged;
                }
                if self.language.diagnostics.len() >= 64
                    && !self.language.diagnostics.contains_key(&path)
                    && let Some(key) = self.language.diagnostics.keys().next().cloned()
                {
                    self.language.diagnostics.remove(&key);
                }
                self.language.diagnostics.insert(
                    path,
                    Coverage {
                        client,
                        identity,
                        items,
                    },
                );
                Update::Redraw
            }
            lsp::Event::Reply {
                client,
                query,
                result,
            } => {
                if self
                    .language
                    .pending
                    .as_ref()
                    .is_none_or(|pending| pending.client != client || pending.id != query)
                {
                    return Update::Unchanged;
                }
                let pending = self.language.pending.take().expect("matching query");
                if !self.valid_language_reply(&pending) {
                    if let Some(ticket) = pending.hierarchy {
                        self.hierarchy
                            .invalidate(ticket, "Hierarchy source changed; reopen the hierarchy");
                    }
                    if let Some((key, _)) = pending.blast {
                        self.forget_blast(&key);
                    }
                    return Update::Unchanged;
                }
                if matches!(
                    pending.action,
                    Action::Highlights | Action::OccurrenceNavigation
                ) {
                    let Some(site) = self.occurrence_site() else {
                        return Update::Unchanged;
                    };
                    let items = match result {
                        Ok(lsp::Answer::Highlights(items)) => items,
                        Err(error) if error.to_string() == lsp::HIGHLIGHT_DEFERRED => {
                            return Update::Unchanged;
                        }
                        Err(_) => self.local_occurrences(&site),
                        _ => Vec::new(),
                    };
                    return self.finish_occurrences(site, items);
                }
                if let Some(id) = pending.hierarchy {
                    return self.hierarchy_reply(id, result);
                }
                if let Some((key, symbol)) = pending.blast {
                    self.finish_blast(key, &symbol, result);
                    return Update::Redraw;
                }
                if let Some(picker) = pending.picker {
                    match result {
                        Ok(lsp::Answer::Locations(locations)) => {
                            let partial = locations.partial;
                            let capped = locations.items.len() >= 200;
                            let rows = location_hits(locations.items);
                            let first = self.picker_batch(search::Batch::Hits(picker, rows));
                            self.picker_batch(search::Batch::Done(
                                picker,
                                search::Status::Ready {
                                    result_limit: capped,
                                    scan_limit: partial,
                                    skipped: 0,
                                },
                            ));
                            return first;
                        }
                        Ok(_) => return Update::Unchanged,
                        Err(error) if error.to_string().contains("does not support") => {
                            return self.fallback_symbols(picker);
                        }
                        Err(error) => {
                            return self.picker_batch(search::Batch::Done(
                                picker,
                                search::Status::Error(error.to_string()),
                            ));
                        }
                    }
                }
                if self.modal.is_some() {
                    return Update::Unchanged;
                }
                match result {
                    Ok(lsp::Answer::Hover(text)) if !text.is_empty() => {
                        self.modal = Some(Modal::LanguageHover { text, offset: 0 });
                        self.hits = HitMap::default();
                        Update::Redraw
                    }
                    Ok(lsp::Answer::Hover(_)) => self.language_notice("No hover information"),
                    Ok(lsp::Answer::Locations(locations)) => {
                        let mut rows = location_hits(locations.items);
                        if rows.is_empty() {
                            return self.language_notice("No source locations in this workspace");
                        }
                        if rows.len() == 1
                            && matches!(
                                pending.action,
                                Action::Definition
                                    | Action::ContextDefinition
                                    | Action::Declaration
                                    | Action::TypeDefinition
                            )
                        {
                            return self.open_search_hit(
                                rows.remove(0),
                                pending.action == Action::ContextDefinition,
                            );
                        }
                        self.install_quickfix(rows, 0)
                    }
                    Ok(lsp::Answer::Hierarchy(_) | lsp::Answer::Highlights(_)) => Update::Unchanged,
                    Err(error) => self.language_notice(error.to_string()),
                }
            }
        }
    }

    pub(crate) fn semantic_tokens(
        &self,
        path: &Path,
        identity: Option<blake3::Hash>,
    ) -> &[lsp::semantic::Token] {
        if self.historical() || !self.settings.reading.semantic_tokens {
            return &[];
        }
        self.language
            .semantic
            .get(path)
            .filter(|report| Some(report.identity) == identity)
            .map_or(&[], |report| report.items.as_slice())
    }

    pub(crate) fn diagnostic_at(
        &self,
        path: &Path,
        identity: blake3::Hash,
        line: usize,
    ) -> Option<&lsp::Diagnostic> {
        if self.historical() {
            return None;
        }
        self.language
            .diagnostics
            .get(path)
            .filter(|report| report.identity == identity)?
            .items
            .iter()
            .filter(|item| item.range.start.line as usize == line)
            .min_by_key(|item| item.severity.unwrap_or(u16::MAX))
    }

    pub(crate) fn focused_diagnostic(&self) -> Option<&lsp::Diagnostic> {
        let site = self.language_site().ok()?;
        self.diagnostic_at(site.path, site.identity, site.line)
    }

    fn jump_diagnostic(&mut self, backwards: bool) -> Update {
        let site = match self.language_site() {
            Ok(site) => site,
            Err(message) => return self.language_notice(message),
        };
        let Some(report) = self
            .language
            .diagnostics
            .get(site.path)
            .filter(|report| report.identity == site.identity)
        else {
            return self.language_notice("No version-matched diagnostics in this source");
        };
        let line = site.line;
        let candidates = report
            .items
            .iter()
            .map(|item| item.range.start.line as usize);
        let destination = if backwards {
            candidates
                .clone()
                .filter(|&item| item < line)
                .max()
                .or_else(|| candidates.max())
        } else {
            candidates
                .clone()
                .filter(|&item| item > line)
                .min()
                .or_else(|| candidates.min())
        };
        let Some(line) = destination else {
            return self.language_notice("No diagnostics in this source");
        };
        let diff = (self.focus == Pane::Main && self.explore.mode == MajorMode::Review)
            .then_some(self.repository.as_ref())
            .flatten()
            .and_then(|view| {
                let file_index = self.review.cursor().file;
                let file = view.review.files.get(file_index)?;
                let source_line = u32::try_from(line).ok()?;
                let cursor = crate::review::Cursor {
                    file: file_index,
                    row: file.row_for_source(Side::Current, source_line)?,
                };
                Some(Location::Diff {
                    file: Arc::clone(file),
                    side: Side::Current,
                    line,
                    byte: 0,
                    cursor,
                    version: view.review.generation,
                })
            });
        let hit = Hit {
            location: diff.unwrap_or_else(|| Location::Live {
                path: site.path.to_owned(),
                line: Some(line),
                byte: 0,
                identity: Some(site.identity),
            }),
            snippet: String::new(),
        };
        let description = self
            .diagnostic_at(site.path, site.identity, line)
            .map(|item| item.text.clone());
        let context = self.focus == Pane::Context;
        let result = self.open_search_hit(hit, context);
        self.language.notice = description;
        result
    }
}

fn location_hits(locations: Vec<lsp::Location>) -> Vec<Hit> {
    locations
        .into_iter()
        .map(|location| Hit {
            location: Location::Live {
                path: location.path,
                line: Some(location.range.start.line as usize),
                byte: location.byte,
                identity: location.identity,
            },
            snippet: location.label,
        })
        .collect()
}

#[cfg(test)]
mod semantic_tests {
    use super::*;

    #[test]
    fn tokens_are_only_exposed_for_the_matching_content_and_enabled_reading() {
        let mut app = App::new("workspace", 80, 24);
        let path = PathBuf::from("source.rs");
        let identity = blake3::hash(b"old");
        app.language.semantic.insert(
            path.clone(),
            SemanticCoverage {
                client: 1,
                identity,
                items: vec![lsp::semantic::Token {
                    bytes: 0..3,
                    role: crate::syntax::Role::Variable,
                    deprecated: false,
                    declaration: false,
                    readonly: false,
                }],
            },
        );
        assert_eq!(app.semantic_tokens(&path, Some(identity)).len(), 1);
        assert!(
            app.semantic_tokens(&path, Some(blake3::hash(b"new")))
                .is_empty()
        );
        assert!(app.semantic_tokens(&path, None).is_empty());
        app.settings.reading.semantic_tokens = false;
        assert!(app.semantic_tokens(&path, Some(identity)).is_empty());
    }
}
