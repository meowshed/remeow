// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use serde::{Deserialize, Serialize};

use super::{
    App, Pane, RepositoryRequest, Update,
    auxiliary::ContextSource,
    explore::MajorMode,
    search::{Hit, Location},
};
use crate::{
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    review::{Cursor, File, Side},
    vcs::{Baseline, Revision, display_path, git::HistoricalSelection},
};

const LIMIT: usize = 32;
const MARK_LIMIT: usize = 12;
// Up to 32 worktrees share one 512 KiB navigation manifest.
const SAVED_BYTES: usize = 8 * 1024;
const MARK_BYTES: usize = 4 * 1024;

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub(crate) struct History {
    pub(crate) entries: Vec<Record>,
    pub(crate) marks: BTreeMap<String, Record>,
    #[serde(default)]
    pub(crate) back: Vec<Record>,
    #[serde(default)]
    pub(crate) forward: Vec<Record>,
}

impl History {
    pub(super) fn same_source(
        &self,
        path: &std::path::Path,
        line: usize,
        byte: usize,
        identity: Option<blake3::Hash>,
        record: &Record,
    ) -> bool {
        record.path == path
            && record.line == line
            && record.byte == byte
            && identity.is_some_and(|id| record.identity == id.to_hex().as_str())
            && matches!(record.endpoint, Endpoint::Live)
    }

    pub(super) fn bounded(mut self) -> Self {
        while serde_json::to_vec(&self).is_ok_and(|bytes| bytes.len() > SAVED_BYTES) {
            if !self.entries.is_empty() {
                self.entries.remove(0);
            } else if !self.back.is_empty() {
                self.back.remove(0);
            } else if !self.forward.is_empty() {
                self.forward.remove(0);
            } else {
                break;
            }
        }
        self
    }

    fn remember(&mut self, record: Record) {
        self.entries.retain(|entry| entry != &record);
        self.entries.push(record);
        if self.entries.len() > LIMIT {
            self.entries.remove(0);
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub(crate) struct Record {
    #[serde(with = "native_path")]
    pub path: PathBuf,
    pub(crate) line: usize,
    pub(crate) byte: usize,
    column: usize,
    identity: String,
    pub(crate) snippet: String,
    endpoint: Endpoint,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
enum Endpoint {
    Live,
    Diff {
        base: Baseline,
        target: Option<Revision>,
        checkpoint: Option<i64>,
        old: bool,
    },
}

mod native_path {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};
    use std::path::{Path, PathBuf};
    pub(super) fn serialize<S: Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&crate::store::encode_path(path.as_os_str()))
    }
    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<PathBuf, D::Error> {
        let bytes = Vec::<u8>::deserialize(deserializer)?;
        crate::store::decode_path(bytes)
            .map(PathBuf::from)
            .map_err(D::Error::custom)
    }
}

impl Record {
    fn new(
        path: PathBuf,
        line: usize,
        byte: usize,
        text: &str,
        identity: blake3::Hash,
        endpoint: Endpoint,
    ) -> Self {
        Self {
            path,
            line,
            byte,
            column: super::caret::cell_column(text, byte),
            identity: identity.to_hex().to_string(),
            snippet: text
                .trim_end_matches(['\r', '\n'])
                .chars()
                .take(120)
                .collect(),
            endpoint,
        }
    }

    pub(crate) fn label(&self) -> String {
        let side = match &self.endpoint {
            Endpoint::Live => "disk".into(),
            Endpoint::Diff {
                target,
                base,
                checkpoint,
                old,
            } => {
                if *old {
                    if let Some(id) = checkpoint {
                        format!("checkpoint #{id}")
                    } else {
                        format!(
                            "base {}",
                            base.revision
                                .as_ref()
                                .map_or("empty", |version| &version.id[..12.min(version.id.len())])
                        )
                    }
                } else if let Some(target) = target {
                    format!("revision {}", &target.id[..12.min(target.id.len())])
                } else {
                    "current".into()
                }
            }
        };
        format!(
            "{}:{}:{} · {side}",
            display_path(&self.path),
            self.line + 1,
            self.column + 1
        )
    }

    pub(crate) fn resolve(&self, app: &App) -> Option<Location> {
        let identity = blake3::Hash::from_hex(&self.identity).ok()?;
        let view = app.repository.as_ref()?;
        match &self.endpoint {
            Endpoint::Live => (!app.historical()).then(|| Location::Live {
                path: self.path.clone(),
                line: Some(self.line),
                byte: self.byte,
                identity: Some(identity),
            }),
            Endpoint::Diff {
                base,
                target,
                checkpoint,
                old,
            } => {
                if view.comparison.base.revision != base.revision
                    || view.comparison.target != *target
                    || view.checkpoint.as_ref().map(|value| value.id) != *checkpoint
                {
                    return None;
                }
                let side = if *old { Side::Base } else { Side::Current };
                if let Some((index, file)) =
                    view.review.files.iter().enumerate().find(|(_, file)| {
                        let path = if *old {
                            file.renamed_from.as_ref().unwrap_or(&file.path)
                        } else {
                            &file.path
                        };
                        path == &self.path && file.source_identity(side) == Some(identity)
                    })
                {
                    let row = file.row_for_source(side, u32::try_from(self.line).ok()?)?;
                    return Some(Location::Diff {
                        file: Arc::clone(file),
                        side,
                        line: self.line,
                        byte: self.byte,
                        cursor: Cursor { file: index, row },
                        version: view.review.generation,
                    });
                }
                if !old && target.is_none() {
                    return Some(Location::Live {
                        path: self.path.clone(),
                        line: Some(self.line),
                        byte: self.byte,
                        identity: Some(identity),
                    });
                }
                None
            }
        }
    }

    fn comparison_request(&self, app: &App) -> Option<RepositoryRequest> {
        let view = app.repository.as_ref()?;
        match &self.endpoint {
            Endpoint::Live => app.historical().then(|| app.live_request()),
            Endpoint::Diff {
                base,
                target,
                checkpoint,
                ..
            } => {
                if view.comparison.base.revision == base.revision
                    && view.comparison.target == *target
                    && view.checkpoint.as_ref().map(|value| value.id) == *checkpoint
                {
                    return None;
                }
                if let Some(target) = target {
                    return Some(RepositoryRequest::Historical(HistoricalSelection::Pinned {
                        base: base.clone(),
                        target: target.clone(),
                    }));
                }
                if let Some(id) = checkpoint {
                    return Some(RepositoryRequest::Checkpoint(*id));
                }
                if view.git_base.revision == base.revision {
                    return Some(RepositoryRequest::Git);
                }
                base.revision
                    .as_ref()
                    .map(|revision| RepositoryRequest::Base(revision.id.clone()))
            }
        }
    }
}

impl App {
    pub(super) fn review_jump_record(
        &self,
        cursor: Cursor,
        side: Side,
        byte: usize,
    ) -> Option<Record> {
        let view = self.repository.as_ref()?;
        let file = view.review.files.get(cursor.file)?;
        let row = file.row_line(cursor.row)?;
        let line = if side == Side::Base {
            row.base?
        } else {
            row.current?
        };
        self.diff_jump_record(file, side, line as usize, byte)
    }

    fn diff_jump_record(
        &self,
        file: &File,
        side: Side,
        line: usize,
        byte: usize,
    ) -> Option<Record> {
        let view = self.repository.as_ref()?;
        let path = if side == Side::Base {
            file.renamed_from.as_ref().unwrap_or(&file.path)
        } else {
            &file.path
        };
        Some(Record::new(
            path.clone(),
            line,
            byte,
            file.source_line(side, u32::try_from(line).ok()?)?,
            file.source_identity(side)?,
            Endpoint::Diff {
                base: view.comparison.base.clone(),
                target: view.comparison.target.clone(),
                checkpoint: view.checkpoint.as_ref().map(|checkpoint| checkpoint.id),
                old: side == Side::Base,
            },
        ))
    }

    pub(super) fn current_jump_record(&self, pane: Pane) -> Option<Record> {
        let byte = self.caret_byte(pane);
        match pane {
            Pane::Main if self.explore.mode == MajorMode::Explore => {
                let doc = self.explore.document.as_deref()?;
                Some(Record::new(
                    doc.path.clone(),
                    self.explore.line,
                    byte,
                    doc.line(self.explore.line),
                    doc.identity(),
                    Endpoint::Live,
                ))
            }
            Pane::Main => {
                let view = self.repository.as_ref()?;
                let cursor = self.review.cursor();
                let file = view.review.files.get(cursor.file)?;
                let row = file.row_line(cursor.row)?;
                self.review_jump_record(cursor, self.review.line_side(row), byte)
            }
            Pane::Context => {
                let line = self.auxiliary.context_line;
                match self.auxiliary.context.as_ref()? {
                    ContextSource::Review { file, side } => {
                        self.diff_jump_record(file, *side, line, byte)
                    }
                    ContextSource::Explore(doc) => Some(Record::new(
                        doc.path.clone(),
                        line,
                        byte,
                        doc.line(line),
                        doc.identity(),
                        Endpoint::Live,
                    )),
                }
            }
            _ => None,
        }
    }

    pub(super) fn remember_jump(&mut self, pane: Pane) {
        if let Some(record) = self.current_jump_record(pane) {
            self.jumps.remember(record);
        }
    }

    pub(super) fn jump_available(&self, command: Command) -> Option<bool> {
        match command {
            Command::JumpMark | Command::SetJumpMark | Command::JumpHistory => Some(
                self.repository.is_some()
                    && matches!(self.modal, None | Some(super::Modal::Prompt(_))),
            ),
            _ => None,
        }
    }

    pub(super) fn jump_action(&mut self, action: &Invocation) -> Option<Update> {
        match action.command {
            Command::SetJumpMark => {
                let Argument::Text(name) = &action.argument else {
                    return None;
                };
                if name.is_empty() || name.len() > 32 || name.chars().any(|ch| ch.is_control()) {
                    self.explore.notice = Some("Mark name must use 1–32 printable bytes".into());
                    return Some(Update::Redraw);
                }
                let Some(record) = self.current_jump_record(self.focus) else {
                    self.explore.notice = Some("Place the caret on a source line".into());
                    return Some(Update::Redraw);
                };
                if !self.jumps.marks.contains_key(name) && self.jumps.marks.len() >= MARK_LIMIT {
                    self.explore.notice =
                        Some("Mark limit reached; replace an existing named mark".into());
                    return Some(Update::Redraw);
                }
                let mut marks = self.jumps.marks.clone();
                marks.insert(name.clone(), record);
                if serde_json::to_vec(&marks).is_ok_and(|bytes| bytes.len() > MARK_BYTES) {
                    self.explore.notice = Some(
                        "Named marks exceed the saved view budget; replace a shorter mark".into(),
                    );
                    return Some(Update::Redraw);
                }
                self.jumps.marks = marks;
                self.explore.notice = Some(format!("Saved mark {name}"));
                Some(Update::Redraw)
            }
            Command::JumpMark => {
                let Argument::Text(name) = &action.argument else {
                    return None;
                };
                if let Some(record) = self.jumps.marks.get(name).cloned() {
                    Some(self.open_jump(record, false))
                } else {
                    self.explore.notice = Some(format!("Unknown mark {name}"));
                    Some(Update::Redraw)
                }
            }
            _ => None,
        }
    }

    pub(super) fn open_jump(&mut self, record: Record, context: bool) -> Update {
        if let Some(location) = record.resolve(self) {
            return self.open_search_hit(
                Hit {
                    location,
                    snippet: record.snippet,
                },
                context,
            );
        }
        if let Some(request) = record.comparison_request(self) {
            self.pending_jump = Some((record, context));
            return Update::Repository(request);
        }
        self.explore.notice =
            Some("Jump source changed or is unavailable; inspect the saved location".into());
        Update::Redraw
    }

    pub(crate) fn finish_pending_jump(&mut self) -> Option<Update> {
        let (record, context) = self.pending_jump.take()?;
        if let Some(location) = record.resolve(self) {
            return Some(self.open_search_hit(
                Hit {
                    location,
                    snippet: record.snippet,
                },
                context,
            ));
        }
        self.explore.notice =
            Some("Jump source changed or is unavailable in this comparison".into());
        Some(Update::Redraw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_manifest_prunes_old_evidence_and_keeps_named_marks() {
        let mut history = History::default();
        let record = |index| {
            Record::new(
                PathBuf::from(format!("{}/file-{index}.rs", "nested/".repeat(32))),
                index,
                0,
                "noteworthy source",
                blake3::hash(b"source"),
                Endpoint::Live,
            )
        };
        let mark = record(0);
        history.marks.insert("entry".into(), mark.clone());
        for index in 1..=LIMIT {
            history.remember(record(index));
            history.back.push(record(index));
        }
        let saved = history.bounded();
        assert_eq!(saved.marks.get("entry"), Some(&mark));
        assert!(serde_json::to_vec(&saved).unwrap().len() <= SAVED_BYTES);
        assert!(saved.back.contains(&record(LIMIT)));
    }
}
