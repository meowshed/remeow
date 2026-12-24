// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    cell::RefCell,
    cmp::Reverse,
    collections::{BTreeSet, VecDeque},
    ops::{ControlFlow, Range},
    path::Path,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use tokio_util::sync::CancellationToken;
use tree_sitter::{
    Language, Node, ParseOptions, Parser, Query, QueryCursor, QueryCursorOptions,
    StreamingIterator, Tree,
};

pub(crate) const MAX_BYTES: usize = 192 * 1024;
const MAX_CAPTURE_COUNT: usize = 24_000;
const CACHE_SIZE: usize = 16;
const ANALYSIS_LIMIT: Duration = Duration::from_millis(80);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Grammar {
    Rust,
    Markdown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Role {
    Keyword,
    String,
    Comment,
    Constant,
    Type,
    Function,
    Heading,
    Variable,
    Parameter,
    Property,
    Namespace,
    Operator,
    Macro,
}

#[derive(Debug)]
pub(crate) struct Highlight {
    pub bytes: Range<usize>,
    pub role: Role,
}

#[derive(Debug)]
pub(crate) struct Scope {
    pub label: String,
    pub key: String,
    pub outer: Range<usize>,
    pub inner: Range<usize>,
    pub is_block: bool,
}

#[derive(Debug)]
pub(crate) struct Syntax {
    tree: Tree,
    highlights: Vec<Highlight>,
    scopes: Vec<Scope>,
    pub(crate) markdown: Option<crate::markdown::Metadata>,
}

struct Queries {
    language: Language,
    highlights: Query,
}

#[derive(Eq, PartialEq)]
struct Key {
    grammar: Grammar,
    bytes: blake3::Hash,
}

type SyntaxCache = VecDeque<(Key, Arc<Syntax>)>;
static CACHE: Mutex<SyntaxCache> = Mutex::new(VecDeque::new());
thread_local! {
    static PARSER: RefCell<Parser> = RefCell::new(Parser::new());
}

impl Grammar {
    fn for_path(path: &Path) -> Option<Self> {
        let path = if path.extension()?.eq_ignore_ascii_case("in") {
            Path::new(path.file_stem()?)
        } else {
            path
        };
        let extension = path.extension()?.to_str()?;
        if extension.eq_ignore_ascii_case("rs") {
            Some(Self::Rust)
        } else if extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown")
        {
            Some(Self::Markdown)
        } else {
            None
        }
    }

    fn queries(self) -> Option<&'static Queries> {
        static RUST: OnceLock<Option<Queries>> = OnceLock::new();
        static MARKDOWN: OnceLock<Option<Queries>> = OnceLock::new();
        let (slot, language, query) = match self {
            Self::Rust => (
                &RUST,
                tree_sitter_rust::LANGUAGE,
                tree_sitter_rust::HIGHLIGHTS_QUERY,
            ),
            Self::Markdown => (
                &MARKDOWN,
                tree_sitter_md::LANGUAGE,
                tree_sitter_md::HIGHLIGHT_QUERY_BLOCK,
            ),
        };
        slot.get_or_init(|| {
            let language = Language::new(language);
            let highlights = Query::new(&language, query).ok()?;
            Some(Queries {
                language,
                highlights,
            })
        })
        .as_ref()
    }
}

impl Syntax {
    pub(crate) fn prepare<'a>(
        paths: impl Iterator<Item = &'a Path> + Clone,
        cancel: &CancellationToken,
    ) {
        for grammar in [Grammar::Rust, Grammar::Markdown] {
            if cancel.is_cancelled() {
                return;
            }
            if paths
                .clone()
                .any(|path| Grammar::for_path(path) == Some(grammar))
            {
                grammar.queries();
            }
        }
    }

    pub(crate) fn supports(path: &Path) -> bool {
        Grammar::for_path(path).is_some()
    }

    pub(crate) fn analyse(
        path: &Path,
        text: &str,
        cancel: &CancellationToken,
    ) -> Option<Arc<Self>> {
        if text.len() > MAX_BYTES || cancel.is_cancelled() {
            return None;
        }
        let grammar = Grammar::for_path(path)?;
        let key = Key {
            grammar,
            bytes: blake3::hash(text.as_bytes()),
        };
        {
            let mut cache = CACHE.lock().ok()?;
            if let Some(position) = cache.iter().position(|(existing, _)| existing == &key) {
                let item = cache.remove(position)?;
                let syntax = Arc::clone(&item.1);
                cache.push_front(item);
                return Some(syntax);
            }
        }
        let Queries {
            language,
            highlights,
        } = grammar.queries()?;
        let source = text.as_bytes();
        let deadline = Instant::now() + ANALYSIS_LIMIT;
        let interrupted = || cancel.is_cancelled() || Instant::now() >= deadline;
        let tree = PARSER.with(|parser| {
            let mut parser = parser.borrow_mut();
            parser.set_language(language).ok()?;
            let mut read = |offset, _| source.get(offset..).unwrap_or_default();
            let mut progress = |_: &tree_sitter::ParseState| {
                if interrupted() {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            };
            let tree = parser.parse_with_options(
                &mut read,
                None,
                Some(ParseOptions::new().progress_callback(&mut progress)),
            );
            if tree.is_none() {
                parser.reset();
            }
            tree
        })?;

        let mut cursor = QueryCursor::new();
        cursor.set_match_limit(4096);
        let mut captures = Vec::new();
        {
            let mut progress = |_: &tree_sitter::QueryCursorState| {
                if interrupted() {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            };
            let mut query = cursor.captures_with_options(
                highlights,
                tree.root_node(),
                source,
                QueryCursorOptions::new().progress_callback(&mut progress),
            );
            while let Some((matched, index)) = query.next() {
                let capture = matched.captures[*index];
                let name = highlights.capture_names()[capture.index as usize];
                let bytes = capture.node.byte_range();
                if let Some(role) = role(name)
                    && !bytes.is_empty()
                {
                    captures.push(Highlight { bytes, role });
                }
                if interrupted() || captures.len() > MAX_CAPTURE_COUNT {
                    return None;
                }
            }
        }
        if interrupted() || cursor.did_exceed_match_limit() {
            return None;
        }

        let highlights = flatten(captures);
        let markdown = (grammar == Grammar::Markdown)
            .then(|| crate::markdown::Metadata::build(tree.root_node(), text, interrupted))
            .flatten();
        let scopes = match grammar {
            Grammar::Rust => scopes(&tree, text, interrupted)?,
            Grammar::Markdown => markdown
                .as_ref()
                .map(|meta| {
                    meta.headings
                        .iter()
                        .map(|heading| Scope {
                            key: heading.key.clone(),
                            label: heading.title.clone(),
                            outer: heading.section.clone(),
                            inner: heading.bytes.end..heading.section.end,
                            is_block: true,
                        })
                        .collect()
                })
                .unwrap_or_default(),
        };
        let syntax = Arc::new(Self {
            tree,
            markdown,
            highlights,
            scopes,
        });
        let mut cache = CACHE.lock().ok()?;
        cache.retain(|(existing, _)| existing != &key);
        while cache.len() >= CACHE_SIZE {
            cache.pop_back();
        }
        cache.push_front((key, Arc::clone(&syntax)));
        Some(syntax)
    }

    pub(crate) fn highlights(&self, bytes: Range<usize>) -> &[Highlight] {
        let start = self
            .highlights
            .partition_point(|entry| entry.bytes.end <= bytes.start);
        let end = self
            .highlights
            .partition_point(|entry| entry.bytes.start < bytes.end);
        &self.highlights[start..end.max(start)]
    }

    pub(crate) fn scope(&self, offset: usize, blocks_only: bool) -> Option<&Scope> {
        self.scopes
            .iter()
            .filter(|scope| scope.outer.contains(&offset) && (!blocks_only || scope.is_block))
            .min_by_key(|scope| scope.outer.len())
    }

    pub(crate) fn unique_scope(&self, key: &str) -> Option<&Scope> {
        let legacy = self
            .markdown
            .as_ref()
            .and_then(|_| key.strip_prefix("section:"))
            .map(|title| title.trim_start_matches('#').trim());
        let mut matching = self
            .scopes
            .iter()
            .filter(|scope| scope.key == key || legacy == Some(scope.label.as_str()));
        let scope = matching.next()?;
        matching.next().is_none().then_some(scope)
    }

    pub(crate) fn anchor(&self, text: &str, bytes: Range<usize>) -> Option<&Scope> {
        let selected = text.get(bytes.clone())?;
        let start = bytes.start + (selected.len() - selected.trim_start().len());
        let end = bytes.start + selected.trim_end().len();
        if start >= end {
            return None;
        }
        let scope = self.scope(start, false)?;
        (scope.outer.end >= end && self.unique_scope(&scope.key).is_some()).then_some(scope)
    }

    pub(crate) fn scopes(&self) -> impl Iterator<Item = &Scope> {
        self.scopes.iter()
    }

    pub(crate) fn parsed_without_errors(&self) -> bool {
        !self.tree.root_node().has_error()
    }

    pub(crate) fn root(&self) -> Node<'_> {
        self.tree.root_node()
    }

    pub(crate) fn rust_scope(node: Node<'_>, source: &str) -> Option<Scope> {
        scope_for(node, source)
    }
}

pub(crate) fn trimmed(text: &str, bytes: Range<usize>) -> Option<Range<usize>> {
    let slice = text.get(bytes.clone())?;
    let start = bytes.start + (slice.len() - slice.trim_start().len());
    let end = bytes.start + slice.trim_end().len();
    (start < end).then_some(start..end)
}

fn role(capture: &str) -> Option<Role> {
    match capture.split('.').next()? {
        "keyword" | "attribute" => Some(Role::Keyword),
        "string" | "character" | "escape" => Some(Role::String),
        "comment" => Some(Role::Comment),
        "constant" | "number" | "boolean" => Some(Role::Constant),
        "type" | "constructor" => Some(Role::Type),
        "function" if capture.ends_with("macro") => Some(Role::Macro),
        "function" => Some(Role::Function),
        "variable" if capture.ends_with("parameter") => Some(Role::Parameter),
        "variable" => Some(Role::Variable),
        "parameter" => Some(Role::Parameter),
        "property" | "field" => Some(Role::Property),
        "namespace" | "module" => Some(Role::Namespace),
        "operator" => Some(Role::Operator),
        "macro" => Some(Role::Macro),
        "text" if capture == "text.title" => Some(Role::Heading),
        "text" if capture == "text.literal" => Some(Role::String),
        "markup" if capture.starts_with("markup.heading") => Some(Role::Heading),
        _ => None,
    }
}

fn flatten(highlights: Vec<Highlight>) -> Vec<Highlight> {
    let mut edges = Vec::with_capacity(highlights.len() * 2);
    for (index, highlight) in highlights.iter().enumerate() {
        edges.push((highlight.bytes.start, true, index));
        edges.push((highlight.bytes.end, false, index));
    }
    edges.sort_unstable();
    let mut active: BTreeSet<(usize, Reverse<usize>)> = BTreeSet::new();
    let mut result: Vec<Highlight> = Vec::new();
    let mut start = 0;
    for (end, open, index) in edges {
        if start < end
            && let Some(&(_, Reverse(winner))) = active.first()
        {
            let role = highlights[winner].role;
            if let Some(previous) = result.last_mut()
                && previous.role == role
                && previous.bytes.end == start
            {
                previous.bytes.end = end;
            } else {
                result.push(Highlight {
                    bytes: start..end,
                    role,
                });
            }
        }
        let priority = (highlights[index].bytes.len(), Reverse(index));
        if open {
            active.insert(priority);
        } else {
            active.remove(&priority);
        }
        start = end;
    }
    result
}

fn scopes(tree: &Tree, text: &str, interrupted: impl Fn() -> bool) -> Option<Vec<Scope>> {
    let mut scopes = Vec::new();
    let mut cursor = tree.walk();
    loop {
        if interrupted() {
            return None;
        }
        if let Some(scope) = scope_for(cursor.node(), text) {
            scopes.push(scope);
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return Some(scopes);
            }
        }
    }
}

fn scope_for(node: Node<'_>, source: &str) -> Option<Scope> {
    if node.has_error() {
        return None;
    }
    let kind = node.kind();
    if !matches!(
        kind,
        "function_item" | "struct_item" | "enum_item" | "trait_item" | "impl_item" | "mod_item"
    ) {
        return None;
    }
    let name = name_in(node, source)?;
    let label = limited(name);
    let prefix = std::iter::successors(node.parent(), |parent| parent.parent())
        .filter(|parent| matches!(parent.kind(), "impl_item" | "trait_item" | "mod_item"))
        .take(3)
        .filter_map(|parent| name_in(parent, source))
        .map(limited)
        .collect::<Vec<_>>()
        .join("::");
    let outer = node.byte_range();
    let inner = node.child_by_field_name("body").map_or_else(
        || outer.clone(),
        |body| {
            let start = body.start_byte();
            let end = body.end_byte();
            if source.as_bytes().get(start) == Some(&b'{')
                && source.as_bytes().get(end - 1) == Some(&b'}')
            {
                start + 1..end - 1
            } else {
                body.byte_range()
            }
        },
    );
    Some(Scope {
        key: format!("{kind}:{prefix}:{label}"),
        label,
        outer,
        inner,
        is_block: kind == "function_item",
    })
}

fn name_in<'a>(node: Node<'_>, source: &'a str) -> Option<&'a str> {
    let name = node.child_by_field_name("name").or_else(|| {
        (node.kind() == "impl_item")
            .then(|| node.child_by_field_name("type"))
            .flatten()
    })?;
    source
        .get(name.byte_range())
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

fn limited(text: &str) -> String {
    text.chars().take(64).collect()
}

pub(crate) fn nodes(root: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    let mut cursor = root.walk();
    let mut available = true;
    std::iter::from_fn(move || {
        if !available {
            return None;
        }
        let node = cursor.node();
        if !cursor.goto_first_child() {
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() || cursor.node() == root {
                    available = false;
                    break;
                }
            }
        }
        Some(node)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_queries_reuse_content_across_paths_and_keep_multiline_unicode_ranges() {
        let text = "fn café() {\n    /* first\n       second */\n    let café = \"λ\";\n}\n";
        let cancel = CancellationToken::new();
        let rust = Syntax::analyse(Path::new("source.rs.in"), text, &cancel).unwrap();
        let same = Syntax::analyse(Path::new("reopened.RS"), text, &cancel).unwrap();
        assert!(Arc::ptr_eq(&rust, &same));
        let scope = rust.scope(text.find("let café").unwrap(), true).unwrap();
        assert_eq!(scope.label, "café");
        assert_eq!(scope.outer.start, 0);
        let inside = text.find("second").unwrap();
        let region = rust.highlights(inside..inside + 6);
        assert!(
            region
                .iter()
                .any(|entry| entry.role == Role::Comment && entry.bytes.start < inside)
        );
        assert!(Syntax::analyse(Path::new("readme.txt"), text, &cancel).is_none());
        cancel.cancel();
        assert!(Syntax::analyse(Path::new("reopened.rs"), text, &cancel).is_none());
    }

    #[test]
    fn markdown_sections_and_rust_parse_errors_deliver_bounded_context() {
        let cancel = CancellationToken::new();
        let markdown =
            "# Design\n\n## Contract\n\nProtect existing work.\n\n## Plan\n\nCheck it.\n";
        let syntax = Syntax::analyse(Path::new("spec.markdown"), markdown, &cancel).unwrap();
        let body = markdown.find("Protect").unwrap();
        let section = syntax.scope(body, true).unwrap();
        assert_eq!(section.label, "Contract");
        assert!(markdown[section.inner.clone()].contains("Protect existing work."));
        assert!(!markdown[section.outer.clone()].contains("## Plan"));
        assert!(
            syntax
                .highlights(0..markdown.len())
                .iter()
                .any(|mark| mark.role == Role::Heading)
        );
        let rust = "fn good() { let x = 1; }\nfn broken(";
        let syntax = Syntax::analyse(Path::new("broken.rs"), rust, &cancel).unwrap();
        assert!(!syntax.parsed_without_errors());
        assert_eq!(
            syntax
                .scope(rust.find("let x").unwrap(), true)
                .unwrap()
                .label,
            "good"
        );
    }
}
