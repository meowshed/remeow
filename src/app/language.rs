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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Work {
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
    stopped_workspace: Option<Workspace>,
    pub send: Option<(u64, lsp::Intent)>,
    active: BTreeMap<u64, Active>,
    failed: BTreeMap<lsp::Key, std::time::Instant>,
    diagnostics: BTreeMap<PathBuf, Coverage>,
    semantic: BTreeMap<PathBuf, SemanticCoverage>,
    pending: Option<Pending>,
    sequence: u64,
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
                    Row::Gap(_) => Err("Select a source line in the gap before using LSP"),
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
            Command::LanguageStart => Some(self.repository.is_some()),
            Command::LanguageStop => Some(!self.language.active.is_empty()),
            Command::LanguageDefinition
            | Command::LanguageContext
            | Command::LanguageReferences
            | Command::LanguageImplementations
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
            Command::LanguageStart => return Some(self.prepare_language()),
            Command::LanguageStop => {
                self.language.stopped_workspace = self
                    .repository
                    .as_ref()
                    .map(|view| view.comparison.workspace.clone());
                let active: Vec<_> = self.language.active.keys().copied().collect();
                for id in active {
                    self.forget_language(id);
                }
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
            Command::LanguageHover => Action::Hover,
            Command::DiagnosticNext | Command::DiagnosticPrevious => {
                return Some(self.jump_diagnostic(command == Command::DiagnosticPrevious));
            }
            _ => return None,
        };
        let site = match self.language_site() {
            Ok(site) => site,
            Err(message) => return Some(self.language_notice(message)),
        };
        if self.language_client(site.path).is_none() {
            return Some(
                self.language_notice("Language server unavailable for this source · :lsp_start"),
            );
        }
        if self.source_line_in(self.focus).is_none() {
            return Some(self.language_notice("Move the caret to a source line"));
        }
        let byte = site.byte;
        Some(self.language_query(action, byte, String::new(), None, None))
    }

    fn language_notice(&mut self, message: impl Into<String>) -> Update {
        self.language.notice = Some(message.into());
        Update::Redraw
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
                    "Language-server configuration changed; prepare a new launch",
                );
            }
            Err(error) => return self.language_notice(error.to_string()),
        };
        if remembering {
            if choice == Some(true) {
                return self.start_language(plan);
            }
            self.language.notice = Some("Language server declined · :lsp_start to change".into());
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
                None => {}
            }
        }
        self.language.preview = Some(plan);
        self.modal = Some(Modal::LanguagePreview { offset: 0 });
        Update::Redraw
    }

    pub(super) fn remember_language(&mut self, allow: bool) -> Update {
        let Some(plan) = self.language.preview.take() else {
            return Update::Unchanged;
        };
        if !self.plan_current(&plan) {
            self.modal = None;
            return self
                .language_notice("Language-server configuration changed; prepare a new launch");
        }
        self.language.remember = Some((plan, allow));
        self.language.remembering = true;
        self.modal = Some(Modal::LanguageLoading);
        Update::Language(Work::Remember)
    }

    pub(crate) fn language_choice_failed(&mut self, error: io::Error) {
        self.language.remembering = false;
        self.modal = None;
        self.language_notice(format!(
            "Could not remember language-server choice · {error}"
        ));
    }

    fn start_language(&mut self, plan: Box<lsp::Plan>) -> Update {
        self.modal = None;
        if !self.plan_current(&plan) {
            return self
                .language_notice("Language-server configuration changed; prepare a new launch");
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
                .language_notice("Language server unavailable for this source · :lsp_start");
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
        self.language.notice = None;
        Update::Language(Work::Send)
    }

    pub(super) fn begin_hierarchy(&mut self, direction: lsp::hierarchy::Direction) -> Update {
        let site = match self.language_site() {
            Ok(site) => site,
            Err(message) => return self.language_notice(message),
        };
        let Some((client, language)) = self.language_client(site.path) else {
            return self
                .language_notice("Language server unavailable for this source · :lsp_start");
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
        let (id, query) = (picker.id, picker.query.clone());
        let error = match self.language_site() {
            Err(message) => Some(message),
            Ok(site) if self.language_client(site.path).is_none() => {
                Some("Workspace symbols require an active language server · :lsp_start")
            }
            Ok(_) => None,
        };
        if let Some(error) = error {
            return self.picker_batch(search::Batch::Done(id, search::Status::Error(error.into())));
        }
        self.language_query(Action::Symbols, 0, query, Some(id), None)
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
                let label = active.plan.key.id.clone();
                self.language_notice(format!("LSP ready · {label}"))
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
                self.language_notice(format!("LSP stopped · {error}"))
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
                            let rows = location_hits(locations.items);
                            let first = self.picker_batch(search::Batch::Hits(picker, rows));
                            self.picker_batch(search::Batch::Done(
                                picker,
                                search::Status::Ready {
                                    result_limit: false,
                                    scan_limit: false,
                                    skipped: 0,
                                },
                            ));
                            return first;
                        }
                        Ok(_) => return Update::Unchanged,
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
                                Action::Definition | Action::ContextDefinition
                            )
                        {
                            return self.open_search_hit(
                                rows.remove(0),
                                pending.action == Action::ContextDefinition,
                            );
                        }
                        self.install_quickfix(rows, 0)
                    }
                    Ok(lsp::Answer::Hierarchy(_)) => Update::Unchanged,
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
