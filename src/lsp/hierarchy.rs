// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Bounded LSP call/type hierarchy evidence, including opaque server items.

use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::{Path, PathBuf},
};

use lsp_types::Range;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    Location, Source, bounded_text, decode_range,
    source::{Encoding, relative_uri},
    verified_locations,
};
use crate::{
    store,
    vcs::{Workspace, display_path},
};

const MAX_ITEMS: usize = 200;
const MAX_SITES: usize = 64;
const MAX_CALL_SITES_TOTAL: usize = 512;
const MAX_ITEM_BYTES: usize = 8 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Direction {
    Callers,
    Callees,
    Supertypes,
    Subtypes,
}

impl Direction {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Callers => "Callers",
            Self::Callees => "Callees",
            Self::Supertypes => "Supertypes",
            Self::Subtypes => "Subtypes",
        }
    }
    pub(crate) fn calls(self) -> bool {
        matches!(self, Self::Callers | Self::Callees)
    }
    pub(crate) fn super_direction(self) -> Self {
        if self.calls() {
            Self::Callers
        } else {
            Self::Supertypes
        }
    }
    pub(crate) fn sub_direction(self) -> Self {
        if self.calls() {
            Self::Callees
        } else {
            Self::Subtypes
        }
    }
    pub(super) fn provider(self) -> &'static str {
        if self.calls() {
            "callHierarchyProvider"
        } else {
            "typeHierarchyProvider"
        }
    }
    pub(super) fn prepare(self) -> &'static str {
        if self.calls() {
            "textDocument/prepareCallHierarchy"
        } else {
            "textDocument/prepareTypeHierarchy"
        }
    }
    pub(super) fn children(self) -> &'static str {
        match self {
            Self::Callers => "callHierarchy/incomingCalls",
            Self::Callees => "callHierarchy/outgoingCalls",
            Self::Supertypes => "typeHierarchy/supertypes",
            Self::Subtypes => "typeHierarchy/subtypes",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct Site {
    pub path: Vec<u8>,
    pub line: usize,
    pub byte: usize,
    pub identity: [u8; 32],
}

impl Site {
    pub(crate) fn native_path(&self) -> Option<PathBuf> {
        store::decode_path(self.path.clone())
            .ok()
            .map(PathBuf::from)
    }
    pub(crate) fn label(&self) -> String {
        self.native_path().map_or_else(
            || "Unavailable source".into(),
            |path| format!("{}:{}", display_path(&path), self.line + 1),
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct Item {
    pub key: String,
    pub name: String,
    pub detail: String,
    pub path_label: String,
    pub kind: u64,
    pub raw: Value,
    pub definition: Option<Site>,
    pub call_sites: Vec<Site>,
    pub call_count: usize,
}

impl Item {
    pub(super) fn valid(&self) -> bool {
        item_key(&self.raw).is_some_and(|key| key == self.key)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ResultSet {
    pub items: Vec<Item>,
    pub partial: bool,
}

type SiteKey = (PathBuf, u32, u32, u32, u32);
fn key(location: &Location) -> SiteKey {
    (
        location.path.clone(),
        location.range.start.line,
        location.range.start.character,
        location.range.end.line,
        location.range.end.character,
    )
}

fn item_key(raw: &Value) -> Option<String> {
    if serde_json::to_vec(raw).ok()?.len() > MAX_ITEM_BYTES {
        return None;
    }
    let uri = raw.get("uri")?.as_str()?;
    if uri.is_empty() || uri.len() > 4096 || uri.chars().any(char::is_control) {
        return None;
    }
    let name = raw.get("name")?.as_str()?;
    let kind = raw.get("kind")?.as_u64()?;
    let range = decode_range(raw.get("range")?)?;
    let selection = decode_range(raw.get("selectionRange")?)?;
    if (range.start.line, range.start.character) > (selection.start.line, selection.start.character)
        || (selection.start.line, selection.start.character)
            > (selection.end.line, selection.end.character)
        || (selection.end.line, selection.end.character) > (range.end.line, range.end.character)
    {
        return None;
    }
    Some(
        blake3::hash(&serde_json::to_vec(&json!([uri, name, kind, selection])).ok()?)
            .to_hex()
            .to_string(),
    )
}

fn candidate(root: &Path, uri: &str, range: Range) -> Option<Location> {
    Some(Location {
        path: relative_uri(root, uri)?,
        range,
        byte: 0,
        label: String::new(),
        identity: None,
    })
}

pub(super) fn decode(
    workspace: Workspace,
    encoding: Encoding,
    docs: BTreeMap<PathBuf, Source>,
    direction: Direction,
    prepare: bool,
    parent: Option<Item>,
    result: Value,
) -> io::Result<ResultSet> {
    if result.is_null() {
        return Ok(ResultSet {
            items: Vec::new(),
            partial: false,
        });
    }
    let values = result
        .as_array()
        .ok_or_else(|| io::Error::other("Invalid hierarchy response"))?;
    let mut partial = values.len() > MAX_ITEMS;
    let mut locations = Vec::new();
    let mut items = Vec::new();
    let mut remaining_sites = MAX_CALL_SITES_TOTAL;
    for value in values.iter().take(MAX_ITEMS) {
        let raw = if prepare || !direction.calls() {
            value
        } else if direction == Direction::Callers {
            &value["from"]
        } else {
            &value["to"]
        };
        let Some(id) = item_key(raw) else {
            partial = true;
            continue;
        };
        let uri = raw["uri"].as_str().expect("validated hierarchy URI");
        let range = decode_range(&raw["selectionRange"]).expect("validated hierarchy range");
        let definition = candidate(&workspace.root, uri, range).map(|location| {
            let key = key(&location);
            locations.push(location);
            key
        });
        let ranges = if !prepare && direction.calls() {
            value
                .get("fromRanges")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default()
        } else {
            &[]
        };
        let source_uri = if direction == Direction::Callees && !prepare {
            parent
                .as_ref()
                .and_then(|item| item.raw["uri"].as_str())
                .unwrap_or_default()
        } else {
            uri
        };
        let available = MAX_SITES.min(remaining_sites);
        if ranges.len() > available {
            partial = true;
        }
        remaining_sites = remaining_sites.saturating_sub(ranges.len().min(available));
        let call_keys = ranges
            .iter()
            .take(available)
            .filter_map(|range| {
                let range = decode_range(range)?;
                let location = candidate(&workspace.root, source_uri, range)?;
                let key = key(&location);
                locations.push(location);
                Some(key)
            })
            .collect::<Vec<_>>();
        let path_label = relative_uri(&workspace.root, uri).map_or_else(
            || {
                format!(
                    "external/{}",
                    bounded_text(uri.rsplit('/').next().unwrap_or(uri), 120)
                )
            },
            |path| display_path(&path),
        );
        items.push((
            Item {
                key: id,
                name: bounded_text(raw["name"].as_str().unwrap_or_default(), 256),
                detail: bounded_text(raw["detail"].as_str().unwrap_or_default(), 256),
                path_label,
                kind: raw["kind"].as_u64().unwrap_or_default(),
                raw: raw.clone(),
                definition: None,
                call_sites: Vec::new(),
                call_count: ranges.len(),
            },
            definition,
            call_keys,
        ));
    }
    let verified = verified_locations(workspace, encoding, docs, locations)?
        .into_iter()
        .filter_map(|location| {
            let site = Site {
                path: store::encode_path(location.path.as_os_str()),
                line: location.range.start.line as usize,
                byte: location.byte,
                identity: *location.identity?.as_bytes(),
            };
            Some((key(&location), site))
        })
        .collect::<HashMap<_, _>>();
    Ok(ResultSet {
        partial,
        items: items
            .into_iter()
            .map(|(mut item, definition, call_keys)| {
                item.definition = definition.and_then(|key| verified.get(&key).cloned());
                for site in call_keys
                    .into_iter()
                    .filter_map(|key| verified.get(&key).cloned())
                {
                    if !item.call_sites.contains(&site) {
                        item.call_sites.push(site);
                    }
                }
                item
            })
            .collect(),
    })
}
