// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Conservative source evidence tied to a single comparison. A hint can
//! prioritize review, while insufficient source remains visible as coverage.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    path::Path,
};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use tree_sitter::{Node, Tree};

use super::{File, Row, Side};
use crate::syntax::{Syntax, nodes};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    TestWeakened,
    SwallowedError,
    PublicApi,
    Dependency,
    Untracked,
}

impl Rule {
    /// The label for narrow lists.
    pub(crate) fn short(label: &str) -> &'static str {
        match label {
            "Weaker test" => "test",
            "Ignored error" => "error",
            "Public interface" => "API",
            "Dependency" => "deps",
            _ => "new",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::TestWeakened => "Weaker test",
            Self::SwallowedError => "Ignored error",
            Self::PublicApi => "Public interface",
            Self::Dependency => "Dependency",
            Self::Untracked => "Not in Git",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Preferences {
    pub disabled: BTreeSet<Rule>,
    pub summary_hunks: usize,
    pub assertion_drop_min: usize,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            disabled: BTreeSet::new(),
            summary_hunks: 0,
            assertion_drop_min: 1,
        }
    }
}

impl Preferences {
    pub(crate) fn shows(&self, evidence: &Evidence) -> bool {
        !self.disabled.contains(&evidence.rule)
            && evidence
                .assertions_lost
                .is_none_or(|count| count >= self.assertion_drop_min)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Coverage {
    Rust,
    Manifest,
    Partial,
    Unsupported,
}

impl Coverage {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Rust => "Rust syntax rules",
            Self::Manifest => "Cargo declaration rules",
            Self::Partial => "Source analysis incomplete",
            Self::Unsupported => "No source rule for this type",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Confidence {
    Direct,
    Heuristic,
}

impl Confidence {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Direct => "certain",
            Self::Heuristic => "likely",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Noise {
    Generated,
    Whitespace,
}

impl Noise {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Generated => "generated hint",
            Self::Whitespace => "whitespace hint",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Symbol {
    pub name: String,
    pub line: usize,
    pub byte: usize,
    pub declaration: Range<u32>,
}

#[derive(Clone, Debug)]
pub(crate) struct Evidence {
    pub rule: Rule,
    pub confidence: Confidence,
    pub explanation: String,
    pub side: Side,
    pub lines: Range<u32>,
    pub symbol: Option<Symbol>,
    pub row: Row,
    assertions_lost: Option<usize>,
}

pub(crate) struct FileRisk {
    pub coverage: Coverage,
    pub evidence: Vec<Evidence>,
    pub noise: Option<Noise>,
    pub symbols: Vec<ChangedSymbol>,
}

#[derive(Clone, Debug)]
pub(crate) struct ChangedSymbol {
    pub symbol: Symbol,
    pub lines: Range<u32>,
}

impl Default for FileRisk {
    fn default() -> Self {
        Self {
            coverage: Coverage::Unsupported,
            evidence: Vec::new(),
            noise: None,
            symbols: Vec::new(),
        }
    }
}

impl FileRisk {
    pub(crate) fn analyse(
        file: &File,
        trees: &[Option<Tree>; 2],
        cancel: &CancellationToken,
    ) -> Self {
        let mut risk = Self::default();
        let before = file.source_text(Side::Base);
        let after = file.source_text(Side::Current);
        let mut signals = Vec::new();
        if file.provenance.untracked {
            signals.push(signal(
                Rule::Untracked,
                Confidence::Direct,
                Side::Current,
                0..0,
                "Working file is outside the Git index",
                None,
            ));
        }
        if is_rust(&file.path) {
            let get = |side: Side, text: Option<&str>| match text {
                Some(text) => {
                    let root = clean_root(trees, side)?;
                    rust_facts(text, root, cancel)
                }
                None if file.side_absent(side) => Some(BTreeMap::new()),
                None => None,
            };
            if let (Some(old), Some(new)) = (get(Side::Base, before), get(Side::Current, after)) {
                risk.coverage = Coverage::Rust;
                rust_changes(&old, &new, &mut signals);
                let changed = file
                    .hunks
                    .iter()
                    .flat_map(|hunk| &hunk.lines)
                    .filter(|line| line.base.is_none())
                    .filter_map(|line| line.current)
                    .collect::<BTreeSet<_>>();
                risk.symbols = new
                    .values()
                    .filter_map(Option::as_ref)
                    .filter(|fact| changed.range(fact.lines.clone()).next().is_some())
                    .map(|fact| ChangedSymbol {
                        symbol: fact.symbol.clone(),
                        lines: fact.lines.clone(),
                    })
                    .collect();
            } else {
                risk.coverage = Coverage::Partial;
            }
        } else if file
            .path
            .file_name()
            .is_some_and(|name| name == "Cargo.toml")
        {
            if (before.is_some() || file.side_absent(Side::Base))
                && (after.is_some() || file.side_absent(Side::Current))
            {
                risk.coverage = Coverage::Manifest;
                manifest_changes(
                    before.unwrap_or_default(),
                    after.unwrap_or_default(),
                    &mut signals,
                );
            } else {
                risk.coverage = Coverage::Partial;
            }
        }
        risk.noise = noise(file, trees, before, after);
        for mut evidence in signals {
            if evidence.lines.is_empty() {
                risk.evidence.push(evidence);
                continue;
            }
            let first = file.hunks.partition_point(|hunk| {
                let lines = if evidence.side == Side::Base {
                    &hunk.base
                } else {
                    &hunk.current
                };
                lines.end <= evidence.lines.start
            });
            for (index, hunk) in file.hunks.iter().enumerate().skip(first) {
                let lines = if evidence.side == Side::Base {
                    &hunk.base
                } else {
                    &hunk.current
                };
                if lines.start >= evidence.lines.end {
                    break;
                }
                let intersects = hunk.lines.iter().any(|line| match evidence.side {
                    Side::Base => line.base.is_some_and(|line_no| {
                        line.current.is_none() && evidence.lines.contains(&line_no)
                    }),
                    Side::Current => line.current.is_some_and(|line_no| {
                        line.base.is_none() && evidence.lines.contains(&line_no)
                    }),
                });
                if intersects {
                    evidence.row = Row::Hunk(index);
                    risk.evidence.push(evidence.clone());
                    break;
                }
            }
        }
        risk.evidence
            .sort_by_key(|evidence| (evidence.row.hunk(), evidence.rule));
        risk.evidence.dedup_by(|a, b| {
            a.row == b.row
                && a.rule == b.rule
                && a.explanation == b.explanation
                && a.symbol == b.symbol
        });
        risk
    }
}

fn is_rust(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"))
        || path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("in"))
            && path.file_stem().is_some_and(|stem| {
                Path::new(stem)
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"))
            })
}

fn signal(
    rule: Rule,
    confidence: Confidence,
    side: Side,
    lines: Range<u32>,
    explanation: impl Into<String>,
    symbol: Option<Symbol>,
) -> Evidence {
    Evidence {
        rule,
        confidence,
        side,
        lines,
        explanation: explanation.into(),
        symbol,
        row: Row::File,
        assertions_lost: None,
    }
}

fn source_lines(node: Node<'_>) -> Range<u32> {
    let (a, b) = (node.start_position(), node.end_position());
    a.row as u32..(b.row + usize::from(b.column != 0 || a.row == b.row)) as u32
}

struct Fact {
    symbol: Symbol,
    lines: Range<u32>,
    signature_lines: Range<u32>,
    signature: Option<String>,
    assertions: usize,
    test: bool,
    skipped: Option<u32>,
    suppressed: Vec<(String, Range<u32>)>,
}

type Facts = BTreeMap<String, Option<Fact>>;

fn rust_facts(text: &str, root: Node<'_>, cancel: &CancellationToken) -> Option<Facts> {
    let mut facts = BTreeMap::new();
    for node in nodes(root) {
        if cancel.is_cancelled() {
            return None;
        }
        if !matches!(
            node.kind(),
            "function_item" | "struct_item" | "enum_item" | "trait_item"
        ) {
            continue;
        }
        let Some(scope) = Syntax::rust_scope(node, text) else {
            continue;
        };
        let Some(name) = node.child_by_field_name("name") else {
            continue;
        };
        let mut cursor = node.walk();
        let public = node.named_children(&mut cursor).any(|child| {
            child.kind() == "visibility_modifier" && text.get(child.byte_range()) == Some("pub")
        });
        let body = node.child_by_field_name("body");
        let stop = if node.kind() == "function_item" {
            body.map_or(node.end_byte(), |body| body.start_byte())
        } else {
            node.end_byte()
        };
        let signature_lines = node.start_position().row as u32
            ..body.filter(|_| node.kind() == "function_item").map_or_else(
                || source_lines(node).end,
                |body| body.start_position().row as u32 + 1,
            );
        let position = name.start_position();
        let mut test = false;
        let mut skipped = None;
        let mut lines = source_lines(node);
        for attribute in
            std::iter::successors(node.prev_named_sibling(), |node| node.prev_named_sibling())
                .take_while(|node| {
                    matches!(
                        node.kind(),
                        "attribute_item" | "line_comment" | "block_comment"
                    )
                })
        {
            let Some(value) = text
                .get(attribute.byte_range())
                .and_then(|value| value.trim().strip_prefix("#["))
                .and_then(|value| value.strip_suffix(']'))
            else {
                continue;
            };
            if matches!(value.trim(), "test" | "tokio::test" | "async_std::test") {
                test = true;
            }
            if value.trim() == "ignore" || value.trim_start().starts_with("ignore =") {
                skipped = Some(attribute.start_position().row as u32);
            }
            lines.start = attribute.start_position().row as u32;
        }
        let mut assertions = 0;
        let mut suppressed = Vec::new();
        if let Some(body) = body.filter(|_| node.kind() == "function_item") {
            for child in nodes(body) {
                if child.kind() == "macro_invocation" && test {
                    let name = child
                        .child_by_field_name("macro")
                        .and_then(|name| text.get(name.byte_range()))
                        .unwrap_or_default();
                    if matches!(name, "assert" | "assert_eq" | "assert_ne") {
                        assertions += 1;
                    }
                }
                if child.kind() == "match_arm"
                    && let Some(pattern) = child.child_by_field_name("pattern")
                    && let Some(value) = child.child_by_field_name("value")
                    && text.get(pattern.byte_range()).is_some_and(|pattern| {
                        pattern
                            .split_once('(')
                            .is_some_and(|(constructor, _)| constructor.trim() == "Err")
                    })
                    && (value.kind() == "unit_expression"
                        || value.kind() == "block" && value.named_child_count() == 0)
                {
                    suppressed.push((
                        tokens(pattern, text, pattern.end_byte()),
                        source_lines(child),
                    ));
                }
            }
        }
        let fact = Fact {
            symbol: Symbol {
                name: scope.label,
                line: position.row,
                byte: position.column,
                declaration: signature_lines.clone(),
            },
            lines,
            signature_lines,
            signature: public.then(|| tokens(node, text, stop)),
            assertions,
            test,
            skipped,
            suppressed,
        };
        match facts.entry(scope.key) {
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert(Some(fact));
            }
            std::collections::btree_map::Entry::Occupied(mut slot) => {
                slot.insert(None);
            }
        }
    }
    Some(facts)
}

fn rust_changes(old: &Facts, new: &Facts, output: &mut Vec<Evidence>) {
    for (key, fact) in new {
        let Some(fact) = fact.as_ref() else { continue };
        let prior = old.get(key).and_then(Option::as_ref);
        if prior.is_none() && old.contains_key(key) {
            continue;
        }
        let name = &fact.symbol.name;
        if let Some(prior) = prior {
            if prior.test
                && fact.test
                && prior.skipped.is_none()
                && let Some(skip) = fact.skipped
            {
                output.push(signal(
                    Rule::TestWeakened,
                    Confidence::Direct,
                    Side::Current,
                    skip..skip + 1,
                    format!("Test {name} gained #[ignore]"),
                    Some(fact.symbol.clone()),
                ));
            }
            if prior.test && (!fact.test || prior.assertions > fact.assertions) {
                let removed_marker = !fact.test;
                let explanation = if removed_marker {
                    format!("{name} lost its test marker")
                } else {
                    format!(
                        "Test {name} has fewer recognized assertions ({} → {})",
                        prior.assertions, fact.assertions
                    )
                };
                let mut evidence = signal(
                    Rule::TestWeakened,
                    Confidence::Heuristic,
                    Side::Base,
                    prior.lines.clone(),
                    explanation,
                    Some(fact.symbol.clone()),
                );
                evidence.assertions_lost =
                    (!removed_marker).then(|| prior.assertions - fact.assertions);
                output.push(evidence);
            }
        }
        let old_api = prior.and_then(|prior| prior.signature.as_ref());
        if fact.signature.as_ref() != old_api {
            if fact.signature.is_some() {
                let before_len = output.len();
                output.push(signal(
                    Rule::PublicApi,
                    Confidence::Direct,
                    Side::Current,
                    fact.signature_lines.clone(),
                    format!(
                        "Public declaration {name} {}",
                        if old_api.is_some() {
                            "changed"
                        } else {
                            "was added"
                        }
                    ),
                    Some(fact.symbol.clone()),
                ));
                // A shrinking signature can change only removed rows. Keep a
                // candidate on the old side as well for the evidence locator.
                if let Some(prior) = prior.filter(|prior| prior.signature.is_some()) {
                    let mut fallback = output[before_len].clone();
                    fallback.side = Side::Base;
                    fallback.lines = prior.signature_lines.clone();
                    output.push(fallback);
                }
            } else if let Some(prior) = prior {
                output.push(signal(
                    Rule::PublicApi,
                    Confidence::Direct,
                    Side::Base,
                    prior.signature_lines.clone(),
                    format!("Declaration {name} lost public visibility"),
                    Some(fact.symbol.clone()),
                ));
            }
        }
        let mut prior_suppressed: BTreeMap<&str, usize> = BTreeMap::new();
        for (body, _) in prior.into_iter().flat_map(|prior| prior.suppressed.iter()) {
            *prior_suppressed.entry(body).or_default() += 1;
        }
        for (body, lines) in &fact.suppressed {
            let count = prior_suppressed.entry(body).or_default();
            if *count > 0 {
                *count -= 1;
                continue;
            }
            output.push(signal(
                Rule::SwallowedError,
                Confidence::Heuristic,
                Side::Current,
                lines.clone(),
                format!("{name} adds an Err arm with a unit result"),
                Some(fact.symbol.clone()),
            ));
        }
    }
    for (key, old) in old {
        if new.contains_key(key) {
            continue;
        }
        let Some(old) = old.as_ref() else { continue };
        if old.signature.is_some() {
            output.push(signal(
                Rule::PublicApi,
                Confidence::Direct,
                Side::Base,
                old.signature_lines.clone(),
                format!("Public declaration {} left this file", old.symbol.name),
                None,
            ));
        }
        if old.test {
            output.push(signal(
                Rule::TestWeakened,
                Confidence::Heuristic,
                Side::Base,
                old.lines.clone(),
                format!("Test {} left this file", old.symbol.name),
                None,
            ));
        }
    }
}

fn manifest_changes(before: &str, after: &str, output: &mut Vec<Evidence>) {
    let old = dependencies(before);
    let new = dependencies(after);
    for ((section, name), (line, value)) in &new {
        if !old
            .get(&(section, name))
            .is_some_and(|(_, old)| old == value)
        {
            output.push(signal(
                Rule::Dependency,
                Confidence::Direct,
                Side::Current,
                *line..*line + 1,
                format!("Cargo declaration {name} in [{section}] changed"),
                None,
            ));
        }
    }
    for ((section, name), (line, _)) in &old {
        if !new.contains_key(&(section, name)) {
            output.push(signal(
                Rule::Dependency,
                Confidence::Direct,
                Side::Base,
                *line..*line + 1,
                format!("Cargo declaration {name} in [{section}] was removed"),
                None,
            ));
        }
    }
}

fn dependencies(text: &str) -> BTreeMap<(&str, &str), (u32, &str)> {
    let mut items = BTreeMap::new();
    let mut section = "";
    for (line, text) in text.lines().enumerate() {
        let value = text.trim();
        if value.starts_with('[') {
            section = value
                .strip_prefix('[')
                .and_then(|value| value.split_once(']'))
                .map_or("", |(section, _)| section);
            continue;
        }
        if !matches!(
            section,
            "dependencies" | "dev-dependencies" | "build-dependencies" | "workspace.dependencies"
        ) {
            continue;
        }
        if let Some((name, value)) = value.split_once('=') {
            let name = name.trim();
            let value = value.trim();
            if !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                && let Some(delimiter) = value
                    .as_bytes()
                    .first()
                    .copied()
                    .filter(|byte| matches!(byte, b'"' | b'\''))
                && let Some((version, tail)) = value[1..].split_once(char::from(delimiter))
                && !version.contains('\\')
                && (tail.trim().is_empty() || tail.trim_start().starts_with('#'))
            {
                items.insert((section, name), (line as u32, version));
            }
        }
    }
    items
}

/// Whether the risks of this file come from its syntax.
pub(super) fn needs_syntax(path: &Path) -> bool {
    is_rust(path)
}

fn clean_root(trees: &[Option<Tree>; 2], side: Side) -> Option<Node<'_>> {
    let root = trees[side.index()].as_ref()?.root_node();
    (!root.has_error()).then_some(root)
}

fn noise(
    file: &File,
    trees: &[Option<Tree>; 2],
    before: Option<&str>,
    after: Option<&str>,
) -> Option<Noise> {
    if file
        .path
        .file_name()
        .is_some_and(|name| name == "Cargo.lock")
        || after.is_some_and(|text| {
            text.lines()
                .take(6)
                .any(|line| line.starts_with(['/', '#']) && line.contains("@generated"))
        })
    {
        return Some(Noise::Generated);
    }
    let (before, after) = before.zip(after)?;
    let unchanged_nonspace = before
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .eq(after.bytes().filter(|byte| !byte.is_ascii_whitespace()));
    if !is_rust(&file.path)
        || before == after
        || after.len() > crate::syntax::MAX_BYTES
        || !unchanged_nonspace
    {
        return None;
    }
    let old = clean_root(trees, Side::Base)?;
    let new = clean_root(trees, Side::Current)?;
    (tokens(old, before, before.len()) == tokens(new, after, after.len()))
        .then_some(Noise::Whitespace)
}

fn tokens(root: Node<'_>, text: &str, stop: usize) -> String {
    let mut output = String::new();
    for node in nodes(root).take_while(|node| node.start_byte() < stop) {
        if node.child_count() == 0
            && node.end_byte() <= stop
            && let Some(value) = text.get(node.byte_range())
        {
            output.push_str(value);
            output.push('\0');
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{
        review::Review,
        vcs::{
            BackendId, Baseline, Change, ChangeKind, Comparison, Content, FileMode, FileVersion,
            Provenance, Workspace, WorkspaceId,
        },
    };

    fn analyse(path: &str, before: &str, after: &str) -> Arc<File> {
        let backend = BackendId("git".into());
        let version = |text: &str| FileVersion {
            mode: Some(FileMode::Regular),
            content: Content::Text(Arc::from(text.as_bytes())),
        };
        let comparison = Comparison {
            workspace: Workspace {
                id: WorkspaceId {
                    backend,
                    identity: "/demo/.git".into(),
                },
                root: "/demo".into(),
                script: None,
            },
            base: Baseline {
                label: "HEAD".into(),
                revision: None,
            },
            head: None,
            target: None,
            changes: vec![Change {
                path: path.into(),
                renamed_from: None,
                kind: ChangeKind::Modified,
                base: Some(version(before)),
                index: None,
                working: Some(version(after)),
                provenance: Provenance::default(),
            }],
            ignored: Vec::new(),
        };
        Review::build(&comparison, Default::default(), &CancellationToken::new())
            .unwrap()
            .files
            .remove(0)
    }

    #[test]
    fn labeled_rust_and_cargo_corpus_matches_the_reviewer_expectations() {
        let cases: &[(&str, &str, &str, &str, Option<Rule>)] = &[
            (
                "removed assertion",
                "tests.rs",
                "#[test]\nfn t() { assert!(passed()); }\n",
                "#[test]\nfn t() { passed(); }\n",
                Some(Rule::TestWeakened),
            ),
            (
                "debug-only assertion",
                "tests.rs",
                "#[test]\nfn t() { assert!(passed()); }\n",
                "#[test]\nfn t() { debug_assert!(passed()); }\n",
                Some(Rule::TestWeakened),
            ),
            (
                "new skip",
                "tests.rs",
                "#[test]\nfn t() { assert!(passed()); }\n",
                "#[test]\n#[ignore]\nfn t() { assert!(passed()); }\n",
                Some(Rule::TestWeakened),
            ),
            (
                "swallowed error",
                "lib.rs",
                "fn f() { match work() { Ok(_) => (), Err(e) => warn(e) } }\n",
                "fn f() { match work() { Ok(_) => (), Err(_) => () } }\n",
                Some(Rule::SwallowedError),
            ),
            (
                "public signature",
                "lib.rs",
                "pub fn api() -> u32 { 0 }\n",
                "pub fn api() -> u64 { 0 }\n",
                Some(Rule::PublicApi),
            ),
            (
                "generated public signature",
                "lib.rs",
                "// @generated\npub fn api() -> u32 { 0 }\n",
                "// @generated\npub fn api() -> u64 { 0 }\n",
                Some(Rule::PublicApi),
            ),
            (
                "literal manifest version",
                "Cargo.toml",
                "[dependencies]\nthing = \"1\"\n",
                "[dependencies]\nthing = \"2\"\n",
                Some(Rule::Dependency),
            ),
            (
                "test refactor",
                "tests.rs",
                "#[test]\nfn t() { assert!(a()); assert!(b()); }\n",
                "#[test]\nfn t() { assert!(b()); assert!(a()); }\n",
                None,
            ),
            (
                "body only",
                "lib.rs",
                "pub fn api() -> u32 { 0 }\n",
                "pub fn api() -> u32 { 1 }\n",
                None,
            ),
            (
                "whitespace",
                "lib.rs",
                "pub fn api() -> u32 {0}\n",
                "pub fn api() -> u32 { 0 }\n",
                None,
            ),
            (
                "private signature",
                "lib.rs",
                "fn api() -> u32 { 0 }\n",
                "fn api() -> u64 { 0 }\n",
                None,
            ),
            (
                "option default",
                "lib.rs",
                "fn f() { let x = value; }\n",
                "fn f() { let x = value.unwrap_or_default(); }\n",
                None,
            ),
            (
                "same swallow in different order",
                "lib.rs",
                "fn f() { match work() { Ok(_) => (), Err(_) => () } }\n",
                "fn f() { match work() { Err(_) => (), Ok(_) => () } }\n",
                None,
            ),
            (
                "manifest comment",
                "Cargo.toml",
                "[dependencies]\nthing = \"1\" # old\n",
                "[dependencies]\nthing = \"1\" # new\n",
                None,
            ),
            (
                "ambiguous declaration",
                "lib.rs",
                "pub fn api() -> u32 { 0 }\npub fn api() -> u32 { 1 }\n",
                "pub fn api() -> u64 { 0 }\npub fn api() -> u32 { 1 }\n",
                None,
            ),
        ];
        for (case, path, old, new, expected) in cases {
            let file = analyse(path, old, new);
            let tags = file
                .risk
                .evidence
                .iter()
                .map(|item| item.rule)
                .collect::<BTreeSet<_>>();
            assert_eq!(
                tags,
                expected.iter().copied().collect(),
                "{case}: {:?}",
                file.risk.evidence
            );
            if expected.is_some() {
                assert!(
                    file.risk
                        .evidence
                        .iter()
                        .all(|item| matches!(item.row, Row::Hunk(_)))
                );
            }
            if *case == "generated public signature" {
                assert_eq!(file.risk.noise, Some(Noise::Generated));
            }
            if *case == "whitespace" {
                assert_eq!(file.risk.noise, Some(Noise::Whitespace));
            }
        }
    }

    #[test]
    fn partial_syntax_is_visible_and_assertion_threshold_keeps_explicit_skips() {
        let file = analyse("parse.rs", "pub fn api() {}\n", "pub fn api(\n");
        assert_eq!(file.risk.coverage, Coverage::Partial);
        assert!(file.risk.evidence.is_empty());
        let file = analyse(
            "t.rs",
            "#[test]\nfn t() { assert!(ok()); }\n",
            "#[test]\n#[ignore]\nfn t() { ok(); }\n",
        );
        let preferences = Preferences {
            assertion_drop_min: 2,
            ..Preferences::default()
        };
        let visible = file
            .risk
            .evidence
            .iter()
            .filter(|item| preferences.shows(item))
            .collect::<Vec<_>>();
        assert_eq!(visible.len(), 1);
        assert!(visible[0].explanation.contains("#[ignore]"));
        let markdown = analyse("spec.md", "# Original heading\n", "# Rewritten heading\n");
        assert_eq!(markdown.risk.noise, None);
    }
}
