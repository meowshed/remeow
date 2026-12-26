// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    io,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use regex::{Regex, RegexBuilder};
use tokio_util::sync::CancellationToken;

use crate::{
    domain::WorkspaceVersion,
    review::{Cursor, File, Review, Row, Side},
    vcs::{Workspace, display_path, git::TextReader},
};

pub(super) const RESULT_LIMIT: usize = 200;
const BYTE_LIMIT: usize = 96 * 1024 * 1024;
const PATH_LIMIT: usize = 100_000;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Scope {
    #[default]
    Files,
    Repo,
    Tracked,
    Open,
    Todos,
    Changed,
    Diff,
    Directives,
    Threads,
    Symbols,
    DocumentSymbols,
    SyntaxSymbols,
    Jumps,
    /// Found by the shape of the code, without a language server.
    Definitions,
    /// Every place with the word.
    Uses,
}

impl Scope {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Files => "Find files",
            Self::Repo => "Find text · All files",
            Self::Tracked => "Find text · Files in version control",
            Self::Open => "Find text · Open files",
            Self::Todos => "Find text · To-do notes",
            Self::DocumentSymbols => "Symbols in this file",
            Self::SyntaxSymbols => "Symbols in this file · no language server",
            Self::Changed => "Find text · Changed files",
            Self::Diff => "Find text · Changed lines",
            Self::Directives => "Find text · Comments",
            Self::Threads => "Find text · Threads",
            Self::Symbols => "Find symbols",
            Self::Jumps => "Recent places and marks",
            Self::Definitions => "Definitions · by name, no language server",
            Self::Uses => "Uses · by name, no language server",
        }
    }

    pub(crate) fn is_text(self) -> bool {
        !matches!(
            self,
            Self::Files | Self::Jumps | Self::Definitions | Self::Uses
        ) && !self.is_symbols()
    }

    pub(crate) fn is_symbols(self) -> bool {
        matches!(
            self,
            Self::Symbols | Self::DocumentSymbols | Self::SyntaxSymbols
        )
    }

    pub(super) fn next(self) -> Self {
        match self {
            Self::Repo => Self::Changed,
            Self::Changed => Self::Diff,
            Self::Diff => Self::Directives,
            Self::Directives => Self::Threads,
            Self::Threads => Self::Tracked,
            Self::Tracked => Self::Open,
            Self::Open => Self::Todos,
            Self::Todos => Self::Repo,
            _ => self,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Options {
    pub case_sensitive: bool,
    pub literal: bool,
    /// A definition may only contain the text, for a search while typing.
    pub part_of_name: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            case_sensitive: true,
            literal: true,
            part_of_name: false,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Identity {
    Live(PathBuf, Option<usize>, usize, Option<blake3::Hash>),
    Diff(PathBuf, Side, usize, usize, WorkspaceVersion),
    Directive(String),
    Thread(i64),
    Jump(super::super::jumps::Record, Option<String>),
}

#[derive(Clone)]
pub(crate) struct Hit {
    pub location: Location,
    pub snippet: String,
}

#[derive(Clone)]
pub(crate) enum Location {
    Live {
        path: PathBuf,
        line: Option<usize>,
        byte: usize,
        identity: Option<blake3::Hash>,
    },
    Diff {
        file: Arc<File>,
        side: Side,
        line: usize,
        byte: usize,
        cursor: Cursor,
        version: WorkspaceVersion,
    },
    Directive {
        id: String,
        path: PathBuf,
        line: Option<usize>,
    },
    Thread {
        id: i64,
        path: PathBuf,
        line: Option<usize>,
    },
    Jump {
        record: super::super::jumps::Record,
        mark: Option<String>,
    },
}

impl Location {
    pub(crate) fn identity(&self) -> Identity {
        match self {
            Self::Live {
                path,
                line,
                byte,
                identity,
            } => Identity::Live(path.clone(), *line, *byte, *identity),
            Self::Diff {
                side,
                line,
                byte,
                version,
                ..
            } => Identity::Diff(self.path().to_owned(), *side, *line, *byte, *version),
            Self::Directive { id, .. } => Identity::Directive(id.clone()),
            Self::Thread { id, .. } => Identity::Thread(*id),
            Self::Jump { record, mark } => Identity::Jump(record.clone(), mark.clone()),
        }
    }

    pub(crate) fn path(&self) -> &std::path::Path {
        match self {
            Self::Live { path, .. } | Self::Directive { path, .. } | Self::Thread { path, .. } => {
                path
            }
            Self::Diff {
                file,
                side: Side::Base,
                ..
            } => file.renamed_from.as_deref().unwrap_or(&file.path),
            Self::Diff { file, .. } => &file.path,
            Self::Jump { record, .. } => &record.path,
        }
    }

    pub(crate) fn label(&self) -> String {
        match self {
            Self::Live { path, line, .. } => line_label(path, *line),
            Self::Diff {
                file, side, line, ..
            } => {
                let (mark, path) = match side {
                    Side::Base => ('-', file.renamed_from.as_ref().unwrap_or(&file.path)),
                    Side::Current => ('+', &file.path),
                };
                format!("{mark} {}", line_label(path, Some(*line)))
            }
            Self::Directive { id, path, line } => format!("{id} {}", line_label(path, *line)),
            Self::Jump { record, mark } => mark.as_ref().map_or_else(
                || record.label(),
                |name| format!("[{name}] {}", record.label()),
            ),
            Self::Thread { id, path, line } => {
                if *id == crate::store::GENERAL_THREAD {
                    "Main thread".into()
                } else {
                    format!("#{id} {}", line_label(path, *line))
                }
            }
        }
    }
}

fn line_label(path: &std::path::Path, line: Option<usize>) -> String {
    let mut label = display_path(path);
    if let Some(line) = line {
        label.push_str(&format!(":{}", line + 1));
    }
    label
}

#[derive(Default)]
pub(crate) struct FileCatalog {
    files: Mutex<Option<Arc<[FileCandidate]>>>,
    lifetime: CancellationToken,
}

struct FileCandidate {
    path: PathBuf,
    label: String,
    basename: String,
}

impl FileCatalog {
    pub(super) fn cancel(&self) {
        self.lifetime.cancel();
    }

    fn files(
        &self,
        workspace: &Workspace,
        cancel: &CancellationToken,
    ) -> io::Result<Arc<[FileCandidate]>> {
        let mut cached = self
            .files
            .lock()
            .map_err(|_| io::Error::other("File catalog lock poisoned"))?;
        if let Some(files) = &*cached {
            return Ok(Arc::clone(files));
        }
        if cancel.is_cancelled() {
            return Ok(Arc::from([]));
        }
        if workspace.backend().discover(&workspace.root)?.as_ref() != Some(workspace) {
            return Err(io::Error::other("Search workspace identity changed"));
        }
        let mut files = Vec::new();
        for path in workspace.source_paths()? {
            if self.lifetime.is_cancelled() {
                return Ok(Arc::from([]));
            }
            // Some backends retain deleted or non-regular tracked entries. The
            // source reader still performs its own exact validation on open.
            if !std::fs::symlink_metadata(workspace.root.join(&path))
                .is_ok_and(|metadata| metadata.is_file())
            {
                continue;
            }
            let label = display_path(&path).to_lowercase();
            #[cfg(windows)]
            let label = label.replace('\\', "/");
            let basename = path.file_name().map_or_else(String::new, |name| {
                display_path(std::path::Path::new(name)).to_lowercase()
            });
            files.push(FileCandidate {
                path,
                label,
                basename,
            });
        }
        let files: Arc<[FileCandidate]> = files.into();
        *cached = Some(Arc::clone(&files));
        Ok(files)
    }
}

pub(crate) struct Query {
    pub id: u64,
    pub scope: Scope,
    pub query: String,
    pub options: Options,
    pub workspace: Workspace,
    pub catalog: Arc<FileCatalog>,
    pub review: Arc<Review>,
    pub file_scope: Option<usize>,
    pub notes: Vec<(Location, String)>,
    pub sources: Vec<super::super::auxiliary::ContextSource>,
    pub todo_markers: Vec<String>,
}

#[derive(Debug)]
pub(crate) enum Status {
    Working,
    Ready {
        result_limit: bool,
        scan_limit: bool,
        skipped: usize,
    },
    Error(String),
}

pub(crate) enum Batch {
    Hits(u64, Vec<Hit>),
    Done(u64, Status),
}

pub(crate) fn run(query: Query, cancel: &CancellationToken, send: impl FnMut(Batch)) {
    let mut output = Output::new(query.id, send);
    let outcome = query.collect(cancel, &mut output);
    if !cancel.is_cancelled() {
        output.flush();
        let status = match outcome {
            Ok(()) => Status::Ready {
                result_limit: output.count >= RESULT_LIMIT,
                scan_limit: output.scan_limit,
                skipped: output.skipped,
            },
            Err(error) => Status::Error(error.to_string()),
        };
        (output.send)(Batch::Done(query.id, status));
    }
}

struct Output<F> {
    id: u64,
    send: F,
    rows: Vec<Hit>,
    count: usize,
    skipped: usize,
    scan_limit: bool,
    last: Instant,
}

impl<F: FnMut(Batch)> Output<F> {
    fn new(id: u64, send: F) -> Self {
        Self {
            id,
            send,
            rows: Vec::new(),
            count: 0,
            skipped: 0,
            scan_limit: false,
            last: Instant::now(),
        }
    }

    fn push(&mut self, location: Location, text: &str) -> bool {
        if self.count >= RESULT_LIMIT {
            return false;
        }
        self.count += 1;
        self.rows.push(Hit {
            location,
            snippet: excerpt(text),
        });
        if self.count == 1
            || self.rows.len() == 12
            || self.last.elapsed() >= Duration::from_millis(40)
        {
            self.flush();
        }
        self.count < RESULT_LIMIT
    }

    fn flush(&mut self) {
        if !self.rows.is_empty() {
            (self.send)(Batch::Hits(self.id, std::mem::take(&mut self.rows)));
            self.last = Instant::now();
        }
    }
}

impl Query {
    fn collect(
        &self,
        cancel: &CancellationToken,
        output: &mut Output<impl FnMut(Batch)>,
    ) -> io::Result<()> {
        match self.scope {
            Scope::Jumps => {
                let query = self.query.to_lowercase();
                for (location, text) in &self.notes {
                    if cancel.is_cancelled() {
                        break;
                    }
                    let candidate = format!("{} {text}", location.label()).to_lowercase();
                    if fuzzy_score(&candidate, &query).is_some()
                        && !output.push(location.clone(), text)
                    {
                        break;
                    }
                }
                return Ok(());
            }
            Scope::Files => {
                return self.fuzzy(cancel, output);
            }
            Scope::SyntaxSymbols => return self.syntax_symbols(cancel, output),
            Scope::Symbols | Scope::DocumentSymbols => {
                return Err(io::Error::other("Symbols need a running language server"));
            }
            _ if self.query.is_empty() && self.scope != Scope::Todos => return Ok(()),
            _ => {}
        }
        let by_name = matches!(self.scope, Scope::Definitions | Scope::Uses);
        let part = self.scope == Scope::Definitions && self.options.part_of_name;
        let expression = if part {
            regex::escape(&self.query)
        } else if by_name {
            format!(r"\b{}\b", regex::escape(&self.query))
        } else if self.options.literal {
            regex::escape(&self.query)
        } else {
            self.query.clone()
        };
        let pattern = RegexBuilder::new(&expression)
            .case_insensitive(part || !self.options.case_sensitive)
            .size_limit(1024 * 1024)
            .dfa_size_limit(1024 * 1024)
            .build()
            .map_err(|error| {
                let detail = error.to_string();
                let reason = detail.lines().last().unwrap_or(&detail);
                io::Error::other(format!("Invalid regex · {reason}"))
            })?;
        match self.scope {
            Scope::Definitions => self.definitions(&pattern, cancel, output),
            Scope::Repo | Scope::Tracked | Scope::Todos | Scope::Changed | Scope::Uses => {
                self.grep(&pattern, cancel, output)
            }
            Scope::Open => self.grep_open(&pattern, cancel, output),
            Scope::Diff => {
                self.diff(&pattern, cancel, output);
                Ok(())
            }
            Scope::Threads => self.threads(&pattern, cancel, output),
            Scope::Directives => {
                for (location, text) in &self.notes {
                    if cancel.is_cancelled() {
                        break;
                    }
                    if let Some(line) = text.lines().find(|line| pattern.is_match(line))
                        && !output.push(location.clone(), line)
                    {
                        break;
                    }
                }
                Ok(())
            }
            _ => unreachable!("scope handled before compiling the pattern"),
        }
    }

    fn threads(
        &self,
        pattern: &Regex,
        cancel: &CancellationToken,
        output: &mut Output<impl FnMut(Batch)>,
    ) -> io::Result<()> {
        use crate::store::{DEFAULT_SESSION, Store};
        let Some(store) = Store::existing(&self.workspace).map_err(io::Error::other)? else {
            return Ok(());
        };
        let mut after = 0;
        let mut bytes = 0;
        loop {
            let threads = store
                .threads(DEFAULT_SESSION, after, 128)
                .map_err(io::Error::other)?;
            if threads.is_empty() || cancel.is_cancelled() {
                break;
            }
            for thread in threads {
                after = thread.id;
                let mut message_after = 0;
                let location = thread
                    .confirmed_anchor
                    .as_ref()
                    .map(|anchor| &anchor.location);
                let path = location
                    .and_then(|location| location.path.to_native().ok())
                    .unwrap_or_default();
                let line = location.and_then(|location| {
                    location
                        .range
                        .map(|range| range.start.saturating_sub(1) as usize)
                });
                'messages: loop {
                    if cancel.is_cancelled() {
                        return Ok(());
                    }
                    let messages = store
                        .thread_messages(DEFAULT_SESSION, thread.id, message_after, 128)
                        .map_err(io::Error::other)?;
                    if messages.is_empty() {
                        break;
                    }
                    for message in messages {
                        message_after = message.id;
                        bytes += message.body.len();
                        if bytes > BYTE_LIMIT {
                            output.scan_limit = true;
                            return Ok(());
                        }
                        if let Some(text) = message.body.lines().find(|line| pattern.is_match(line))
                        {
                            if !output.push(
                                Location::Thread {
                                    id: thread.id,
                                    path: path.clone(),
                                    line,
                                },
                                text,
                            ) {
                                return Ok(());
                            }
                            break 'messages;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn fuzzy(
        &self,
        cancel: &CancellationToken,
        output: &mut Output<impl FnMut(Batch)>,
    ) -> io::Result<()> {
        let query = self.query.to_lowercase();
        #[cfg(windows)]
        let query = query.replace('\\', "/");
        let files = self.catalog.files(&self.workspace, cancel)?;
        let mut best = std::collections::BinaryHeap::new();
        for (index, file) in files.iter().enumerate() {
            if cancel.is_cancelled() {
                return Ok(());
            }
            if query.is_empty() && index == RESULT_LIMIT {
                break;
            }
            if let Some(score) = file_score(&file.label, &file.basename, &query) {
                best.push((score, index));
                if best.len() > RESULT_LIMIT {
                    best.pop();
                }
            }
        }
        for (_, index) in best.into_sorted_vec() {
            if cancel.is_cancelled()
                || !output.push(
                    Location::Live {
                        path: files[index].path.clone(),
                        line: None,
                        byte: 0,
                        identity: None,
                    },
                    "",
                )
            {
                break;
            }
        }
        Ok(())
    }

    fn grep(
        &self,
        pattern: &Regex,
        cancel: &CancellationToken,
        output: &mut Output<impl FnMut(Batch)>,
    ) -> io::Result<()> {
        if self
            .workspace
            .backend()
            .discover(&self.workspace.root)?
            .as_ref()
            != Some(&self.workspace)
        {
            return Err(io::Error::other("Search workspace identity changed"));
        }
        let reader = TextReader::open(&self.workspace)?;
        let catalog = if self.scope == Scope::Tracked && self.workspace.is_git() {
            crate::vcs::git::GitBackend.tracked_source_paths(&self.workspace)?
        } else {
            self.workspace.source_paths()?
        };
        let todo_pattern = if self.scope == Scope::Todos {
            Some(
                Regex::new(&format!(
                    r"\b(?:{})\b",
                    self.todo_markers
                        .iter()
                        .map(|marker| regex::escape(marker))
                        .collect::<Vec<_>>()
                        .join("|")
                ))
                .map_err(io::Error::other)?,
            )
        } else {
            None
        };
        let paths: Vec<_> = if self.scope == Scope::Changed {
            let mut paths: Vec<_> = self
                .review
                .files
                .iter()
                .filter_map(|file| {
                    catalog
                        .binary_search(&file.path)
                        .ok()
                        .map(|index| &catalog[index])
                })
                .collect();
            paths.sort_unstable();
            paths.dedup();
            paths
        } else {
            catalog.iter().collect()
        };
        let mut bytes = 0usize;
        for (index, path) in paths.into_iter().enumerate() {
            if cancel.is_cancelled() {
                break;
            }
            if index >= PATH_LIMIT || bytes >= BYTE_LIMIT {
                output.scan_limit = true;
                break;
            }
            let Ok(raw) = reader.read(path) else {
                output.skipped += 1;
                continue;
            };
            bytes += raw.len();
            let text = std::str::from_utf8(&raw).expect("text reader validates UTF-8");
            let mut identity = None;
            for (line, content) in text.lines().enumerate() {
                if cancel.is_cancelled() {
                    return Ok(());
                }
                let found = if let Some(markers) = &todo_pattern {
                    if !pattern.is_match(content) {
                        continue;
                    }
                    markers.find(content)
                } else {
                    pattern.find(content)
                };
                if let Some(found) = found {
                    let identity = *identity.get_or_insert_with(|| blake3::hash(&raw));
                    if !output.push(
                        Location::Live {
                            path: path.clone(),
                            line: Some(line),
                            byte: found.start(),
                            identity: Some(identity),
                        },
                        content,
                    ) {
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }

    fn definitions(
        &self,
        pattern: &Regex,
        cancel: &CancellationToken,
        output: &mut Output<impl FnMut(Batch)>,
    ) -> io::Result<()> {
        let workspace = &self.workspace;
        if workspace.backend().discover(&workspace.root)?.as_ref() != Some(workspace) {
            return Err(io::Error::other("Search workspace identity changed"));
        }
        let reader = TextReader::open(workspace)?;
        let mut paths = workspace.source_paths()?;
        paths.retain(|path| crate::syntax::Syntax::supports(path));
        // The file that the question comes from is the best place to look.
        if let Some(source) = self.sources.first() {
            paths.sort_by_key(|path| path != source.path());
        }
        let mut bytes = 0;
        for (index, path) in paths.iter().enumerate() {
            if cancel.is_cancelled() {
                break;
            }
            if index >= PATH_LIMIT || bytes >= BYTE_LIMIT {
                output.scan_limit = true;
                break;
            }
            let Ok(raw) = reader.read(path) else {
                output.skipped += 1;
                continue;
            };
            bytes += raw.len();
            let text = std::str::from_utf8(&raw).expect("text reader validates UTF-8");
            if !pattern.is_match(text) {
                continue;
            }
            if text.len() > crate::syntax::MAX_BYTES {
                output.skipped += 1;
                continue;
            }
            let named = |name: &str| {
                if self.options.part_of_name {
                    pattern.is_match(name)
                } else {
                    name == self.query
                }
            };
            let found = crate::syntax::Syntax::definitions(path, text, named, cancel);
            for (line, byte) in found {
                let location = Location::Live {
                    path: path.clone(),
                    line: Some(line),
                    byte,
                    identity: Some(blake3::hash(&raw)),
                };
                if !output.push(location, text.lines().nth(line).unwrap_or_default()) {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    fn snapshot_location(
        &self,
        source: &super::super::auxiliary::ContextSource,
        line: usize,
        byte: usize,
    ) -> Option<Location> {
        use super::super::auxiliary::ContextSource;
        match source {
            ContextSource::Explore(document) => Some(Location::Live {
                path: document.path.clone(),
                line: Some(line),
                byte,
                identity: Some(document.identity()),
            }),
            ContextSource::Review { file, side } => {
                let index = self
                    .review
                    .files
                    .iter()
                    .position(|candidate| Arc::ptr_eq(candidate, file))?;
                let row = file.row_for_source(*side, line.try_into().ok()?)?;
                Some(Location::Diff {
                    file: file.clone(),
                    side: *side,
                    line,
                    byte,
                    cursor: Cursor { file: index, row },
                    version: self.review.generation,
                })
            }
        }
    }

    fn grep_open(
        &self,
        pattern: &Regex,
        cancel: &CancellationToken,
        output: &mut Output<impl FnMut(Batch)>,
    ) -> io::Result<()> {
        for source in &self.sources {
            for line in 0..source.len() {
                if cancel.is_cancelled() {
                    return Ok(());
                }
                let Some(text) = source.line(line) else {
                    continue;
                };
                if let Some(found) = pattern.find(text)
                    && let Some(location) = self.snapshot_location(source, line, found.start())
                    && !output.push(location, text)
                {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    fn syntax_symbols(
        &self,
        cancel: &CancellationToken,
        output: &mut Output<impl FnMut(Batch)>,
    ) -> io::Result<()> {
        use super::super::auxiliary::ContextSource;
        let Some(source) = self.sources.first() else {
            return Ok(());
        };
        let syntax = match source {
            ContextSource::Explore(document) => document.syntax.clone(),
            ContextSource::Review { file, side } => file.read_syntax(*side, cancel),
        };
        let Some(syntax) = syntax else {
            return Err(io::Error::other(
                "No syntax symbol provider for this filetype",
            ));
        };
        let text = match source {
            ContextSource::Explore(document) => document.text(),
            ContextSource::Review { file, side } => file.source_text(*side).unwrap_or_default(),
        };
        let starts: Vec<_> = std::iter::once(0)
            .chain(
                text.bytes()
                    .enumerate()
                    .filter_map(|(index, byte)| (byte == b'\n').then_some(index + 1)),
            )
            .collect();
        let query = self.query.to_lowercase();
        for scope in syntax.scopes() {
            if cancel.is_cancelled() {
                return Ok(());
            }
            let label = if let Some((kind, rest)) = scope.key.split_once(':') {
                if let Some((parent, name)) = rest.rsplit_once(':') {
                    if parent.is_empty() {
                        format!("{name} · {kind}")
                    } else {
                        format!("{parent}::{name} · {kind}")
                    }
                } else {
                    format!("{} · {kind}", scope.label)
                }
            } else {
                scope.label.clone()
            };
            if !label.to_lowercase().contains(&query) {
                continue;
            }
            let line = starts
                .partition_point(|start| *start <= scope.outer.start)
                .saturating_sub(1);
            let byte = scope.outer.start.saturating_sub(starts[line]);
            if let Some(location) = self.snapshot_location(source, line, byte)
                && !output.push(location, &label)
            {
                break;
            }
        }
        Ok(())
    }

    fn diff(
        &self,
        pattern: &Regex,
        cancel: &CancellationToken,
        output: &mut Output<impl FnMut(Batch)>,
    ) {
        for (index, file) in self.review.files.iter().enumerate() {
            if self.file_scope.is_some_and(|scope| scope != index) {
                continue;
            }
            for (hunk_index, hunk) in file.hunks.iter().enumerate() {
                for (line_index, row) in hunk.lines.iter().enumerate() {
                    if cancel.is_cancelled() {
                        return;
                    }
                    let (side, line) = match (row.base, row.current) {
                        (Some(line), None) => (Side::Base, line),
                        (None, Some(line)) => (Side::Current, line),
                        _ => continue,
                    };
                    let content = file
                        .source_line(side, line)
                        .unwrap_or_default()
                        .trim_end_matches(['\r', '\n']);
                    if let Some(found) = pattern.find(content)
                        && !output.push(
                            Location::Diff {
                                file: Arc::clone(file),
                                side,
                                line: line as usize,
                                byte: found.start(),
                                cursor: Cursor {
                                    file: index,
                                    row: Row::Line(hunk_index, line_index),
                                },
                                version: self.review.generation,
                            },
                            content,
                        )
                    {
                        return;
                    }
                }
            }
        }
    }
}

fn excerpt(text: &str) -> String {
    let end = text.floor_char_boundary(text.len().min(384));
    text[..end].to_owned()
}

/// Lower scores prefer contiguous matches, then smaller gaps and earlier starts.
fn file_score(path: &str, basename: &str, query: &str) -> Option<(u8, usize, usize, usize)> {
    if query.is_empty() {
        return Some((0, 0, 0, 0));
    }
    if basename == query {
        return Some((0, 0, 0, path.len()));
    }
    if basename.starts_with(query) {
        return Some((1, 0, basename.len(), path.len()));
    }
    if let Some(index) = basename.find(query) {
        return Some((2, index, basename.len(), path.len()));
    }
    if let Some(index) = path.find(query) {
        return Some((3, index, path.len(), 0));
    }
    if let Some((_, gaps, start)) = fuzzy_score(basename, query) {
        return Some((4, gaps, start, path.len()));
    }
    fuzzy_score(path, query).map(|(_, gaps, start)| (5, gaps, start, path.len()))
}

pub(in crate::app) fn fuzzy_score(path: &str, query: &str) -> Option<(bool, usize, usize)> {
    if let Some(start) = path.find(query) {
        return Some((false, 0, start));
    }
    let mut letters = path.char_indices();
    let mut start = None;
    let mut end = 0;
    for next in query.chars() {
        let (index, letter) = letters.find(|&(_, letter)| letter == next)?;
        start.get_or_insert(index);
        end = index + letter.len_utf8();
    }
    let start = start?;
    Some((true, end - start - query.len(), start))
}

#[cfg(all(test, unix))]
mod tests {
    use std::{fs, path::Path, process::Command};

    use super::*;
    use crate::vcs::{VcsBackend, git::GitBackend};

    fn git(root: &Path, args: &[&str]) {
        let output = Command::new("git")
            .args([
                "-c",
                "user.name=Search Test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn fixture() -> (tempfile::TempDir, Query, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        git(root, &["init"]);
        fs::write(root.join(".gitignore"), "artifact.txt\n").unwrap();
        fs::write(root.join("source.rs"), "RED needle\nKEPT needle\n").unwrap();
        fs::write(root.join("deleted.rs"), "DELETED needle\n").unwrap();
        fs::write(root.join("stable.txt"), "STABLE needle\n").unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-m", "search test"]);
        fs::write(root.join("source.rs"), "BLUE needle\nKEPT needle\n").unwrap();
        fs::remove_file(root.join("deleted.rs")).unwrap();
        fs::write(root.join("artifact.txt"), "IGNORED needle\n").unwrap();
        #[cfg(target_os = "linux")]
        let unusual = {
            use std::{ffi::OsString, os::unix::ffi::OsStringExt};
            PathBuf::from(OsString::from_vec(b"non utf8 \xff\nname.txt".to_vec()))
        };
        #[cfg(not(target_os = "linux"))]
        let unusual = PathBuf::from("non ascii ž\nname.txt");
        fs::write(root.join(&unusual), "UNICODE žirafa needle\n").unwrap();
        let workspace = GitBackend.discover(root).unwrap().unwrap();
        let catalog = Arc::new(FileCatalog::default());
        let base = GitBackend.resolve_base(&workspace, "HEAD").unwrap();
        let cancel = CancellationToken::new();
        let comparison = GitBackend.compare(&workspace, &base, &cancel).unwrap();
        let review = Arc::new(Review::build(&comparison, Default::default(), &cancel).unwrap());
        let query = Query {
            id: 2,
            scope: Scope::Repo,
            query: "needle".into(),
            options: Options::default(),
            workspace,
            catalog,
            review,
            file_scope: None,
            notes: Vec::new(),
            sources: Vec::new(),
            todo_markers: Vec::new(),
        };
        (temp, query, unusual)
    }

    fn collect(query: Query) -> (Vec<Hit>, Status) {
        let (mut rows, mut status) = (Vec::new(), Status::Working);
        run(query, &CancellationToken::new(), |batch| match batch {
            Batch::Hits(2, hits) => rows.extend(hits),
            Batch::Done(2, result) => status = result,
            _ => panic!("wrong query generation"),
        });
        (rows, status)
    }

    #[test]
    fn a_file_that_is_too_large_for_the_definitions_is_counted() {
        let (temp, mut query, _) = fixture();
        fs::write(temp.path().join("source.rs"), "fn needle() {}\n").unwrap();
        fs::write(temp.path().join("deleted.rs"), "").unwrap();
        let filler = "// filler\n".repeat(crate::syntax::MAX_BYTES / 10 + 1);
        fs::write(
            temp.path().join("large.rs"),
            format!("fn needle() {{}}\n{filler}"),
        )
        .unwrap();
        query.scope = Scope::Definitions;
        let (rows, status) = collect(query);
        assert_eq!(rows.len(), 1);
        assert!(
            matches!(status, Status::Ready { skipped: 1, .. }),
            "{status:?}"
        );
    }

    #[test]
    fn live_paths_exclude_ignored_files_and_preserve_unusual_names() {
        let (_temp, query, unusual) = fixture();
        let (rows, status) = collect(query);
        assert!(matches!(status, Status::Ready { .. }));
        let snippets: Vec<_> = rows.iter().map(|row| row.snippet.as_str()).collect();
        assert_eq!(
            snippets,
            [
                "UNICODE žirafa needle",
                "BLUE needle",
                "KEPT needle",
                "STABLE needle"
            ]
        );
        assert!(
            matches!(&rows[0].location, Location::Live { path, line: Some(0), identity: Some(_), .. } if *path == unusual)
        );

        let (_temp, mut query, _) = fixture();
        query.scope = Scope::Changed;
        let (rows, _) = collect(query);
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|row| !row.snippet.contains("STABLE")));
    }

    #[test]
    fn diff_search_carries_both_sides_and_honors_single_file_scope() {
        let (_temp, mut query, _) = fixture();
        query.scope = Scope::Diff;
        query.file_scope = query
            .review
            .files
            .iter()
            .position(|file| file.path == Path::new("source.rs"));
        let (rows, _) = collect(query);
        assert_eq!(rows.len(), 2);
        assert!(matches!(
            &rows[0].location,
            Location::Diff {
                side: Side::Base,
                line: 0,
                ..
            }
        ));
        assert_eq!(rows[0].snippet, "RED needle");
        assert!(matches!(
            &rows[1].location,
            Location::Diff {
                side: Side::Current,
                line: 0,
                ..
            }
        ));
        assert_eq!(rows[1].snippet, "BLUE needle");
        let (_temp, mut query, _) = fixture();
        query.scope = Scope::Diff;
        let (rows, _) = collect(query);
        assert!(rows.iter().any(|row| matches!(&row.location, Location::Diff { file, side: Side::Base, .. } if file.path == Path::new("deleted.rs"))));
    }

    #[test]
    fn literal_and_case_controls_apply_to_the_same_source_coordinates() {
        let (_temp, mut query, _) = fixture();
        query.scope = Scope::Repo;
        query.query = "NEEDLE".into();
        query.options.case_sensitive = false;
        assert!(!collect(query).0.is_empty());
        let (_temp, mut query, _) = fixture();
        query.scope = Scope::Repo;
        query.query = "[".into();
        query.options.literal = true;
        assert!(matches!(collect(query), (rows, Status::Ready { .. }) if rows.is_empty()));
    }

    #[test]
    fn empty_invalid_bounded_and_cancelled_queries_have_distinct_outcomes() {
        let (temp, mut query, _) = fixture();
        query.query = String::new();
        assert!(collect(query).0.is_empty());
        drop(temp);
        let (_temp, mut query, _) = fixture();
        query.query = "[".into();
        query.options.literal = false;
        assert!(
            matches!(collect(query).1, Status::Error(error) if error.contains("Invalid regex"))
        );
        let (_temp, query, _) = fixture();
        fs::write(
            query.workspace.root.join("a-many.txt"),
            "repeat needle\n".repeat(RESULT_LIMIT + 10),
        )
        .unwrap();
        let cancel = CancellationToken::new();
        let mut partial = Vec::new();
        run(
            Query {
                workspace: query.workspace.clone(),
                review: Arc::clone(&query.review),
                catalog: Arc::clone(&query.catalog),
                notes: Vec::new(),
                sources: Vec::new(),
                todo_markers: Vec::new(),
                query: query.query.clone(),
                options: query.options,
                scope: query.scope,
                id: query.id,
                file_scope: None,
            },
            &cancel,
            |batch| {
                assert!(matches!(batch, Batch::Hits(2, _)));
                partial.push(batch);
                cancel.cancel();
            },
        );
        assert_eq!(partial.len(), 1);
        let (rows, status) = collect(query);
        assert_eq!(rows.len(), RESULT_LIMIT);
        assert!(matches!(
            status,
            Status::Ready {
                result_limit: true,
                ..
            }
        ));
    }

    #[test]
    fn file_catalog_observes_new_files_and_refresh_drops_deleted_paths() {
        let (_temp, query, _) = fixture();
        let root = &query.workspace.root;
        fs::create_dir(root.join("mod_docs")).unwrap();
        fs::write(root.join("mod_docs/file.rs"), "source").unwrap();
        fs::write(root.join("mod.rs"), "source").unwrap();
        let cancel = CancellationToken::new();
        let files = query.catalog.files(&query.workspace, &cancel).unwrap();
        assert!(files.iter().any(|file| file.path == Path::new("mod.rs")));
        assert!(
            file_score("mod.rs", "mod.rs", "mod")
                < file_score("mod_docs/file.rs", "file.rs", "mod")
        );
        fs::remove_file(root.join("mod.rs")).unwrap();
        fs::write(root.join("module.rs"), "source").unwrap();
        let files = FileCatalog::default()
            .files(&query.workspace, &cancel)
            .unwrap();
        assert!(!files.iter().any(|file| file.path == Path::new("mod.rs")));
        assert!(files.iter().any(|file| file.path == Path::new("module.rs")));
        assert!(
            !files
                .iter()
                .any(|file| file.path == Path::new("artifact.txt"))
        );
    }

    #[test]
    fn fuzzy_matching_prefers_contiguous_names_and_accepts_unicode() {
        assert!(fuzzy_score("src/notes.rs", "notes") < fuzzy_score("notes/te.rs", "ntrs"));
        assert!(fuzzy_score("src/žirafa.rs", "žrf").is_some());
        assert!(fuzzy_score("src/žirafa.rs", "žzx").is_none());
    }
}
