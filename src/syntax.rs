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
/// A busy computer needs many times the usual few milliseconds. Analysis runs
/// outside the interface and can be cancelled, so it does not have to be short.
const ANALYSIS_LIMIT: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Grammar {
    Rust,
    Markdown,
    Bash,
    C,
    Cpp,
    Css,
    Fish,
    Go,
    Html,
    Java,
    JavaScript,
    Json,
    Kotlin,
    Lua,
    Python,
    Toml,
    TypeScript,
    Tsx,
    Yaml,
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
    pub(crate) markdown: Option<Arc<crate::markdown::Metadata>>,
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
    const ALL: [Self; 19] = [
        Self::Rust,
        Self::Markdown,
        Self::Bash,
        Self::C,
        Self::Cpp,
        Self::Css,
        Self::Fish,
        Self::Go,
        Self::Html,
        Self::Java,
        Self::JavaScript,
        Self::Json,
        Self::Kotlin,
        Self::Lua,
        Self::Python,
        Self::Toml,
        Self::TypeScript,
        Self::Tsx,
        Self::Yaml,
    ];

    fn for_path(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?;
        match name {
            ".bashrc" | ".bash_profile" | ".profile" | ".zshrc" | ".zshenv" | "PKGBUILD" => {
                return Some(Self::Bash);
            }
            "Cargo.lock" | "uv.lock" | "poetry.lock" => return Some(Self::Toml),
            "BUILD" | "WORKSPACE" => return Some(Self::Python),
            _ => {}
        }
        let path = if path.extension()?.eq_ignore_ascii_case("in") {
            Path::new(path.file_stem()?)
        } else {
            path
        };
        Some(
            match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
                "rs" => Self::Rust,
                "md" | "markdown" => Self::Markdown,
                "sh" | "bash" | "zsh" | "ksh" => Self::Bash,
                "c" => Self::C,
                // A header can belong to either language. C++ reads both.
                "h" | "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" => Self::Cpp,
                "css" => Self::Css,
                "fish" => Self::Fish,
                "go" => Self::Go,
                "html" | "htm" => Self::Html,
                "java" => Self::Java,
                "js" | "jsx" | "mjs" | "cjs" => Self::JavaScript,
                "json" | "jsonc" | "json5" | "webmanifest" => Self::Json,
                "kt" | "kts" => Self::Kotlin,
                "lua" => Self::Lua,
                // Starlark has the syntax of Python.
                "py" | "pyi" | "star" | "bzl" | "bazel" => Self::Python,
                "toml" => Self::Toml,
                "ts" | "mts" | "cts" => Self::TypeScript,
                "tsx" => Self::Tsx,
                "yml" | "yaml" => Self::Yaml,
                _ => return None,
            },
        )
    }

    fn source(self) -> (Language, String) {
        use tree_sitter_javascript as js;
        let (language, queries): (Language, &[&str]) = match self {
            Self::Rust => (
                tree_sitter_rust::LANGUAGE.into(),
                &[tree_sitter_rust::HIGHLIGHTS_QUERY],
            ),
            Self::Markdown => (
                tree_sitter_md::LANGUAGE.into(),
                &[tree_sitter_md::HIGHLIGHT_QUERY_BLOCK, MARKDOWN_MARKUP],
            ),
            Self::Bash => (
                tree_sitter_bash::LANGUAGE.into(),
                &[tree_sitter_bash::HIGHLIGHT_QUERY],
            ),
            Self::C => (
                tree_sitter_c::LANGUAGE.into(),
                &[tree_sitter_c::HIGHLIGHT_QUERY],
            ),
            Self::Cpp => (
                tree_sitter_cpp::LANGUAGE.into(),
                &[
                    tree_sitter_c::HIGHLIGHT_QUERY,
                    tree_sitter_cpp::HIGHLIGHT_QUERY,
                ],
            ),
            Self::Css => (
                tree_sitter_css::LANGUAGE.into(),
                &[tree_sitter_css::HIGHLIGHTS_QUERY],
            ),
            Self::Fish => (
                tree_sitter_fish::language(),
                &[tree_sitter_fish::HIGHLIGHTS_QUERY],
            ),
            Self::Go => (
                tree_sitter_go::LANGUAGE.into(),
                &[tree_sitter_go::HIGHLIGHTS_QUERY],
            ),
            Self::Html => (
                tree_sitter_html::LANGUAGE.into(),
                &[tree_sitter_html::HIGHLIGHTS_QUERY],
            ),
            Self::Java => (
                tree_sitter_java::LANGUAGE.into(),
                &[tree_sitter_java::HIGHLIGHTS_QUERY],
            ),
            Self::JavaScript => (
                js::LANGUAGE.into(),
                &[js::HIGHLIGHT_QUERY, js::JSX_HIGHLIGHT_QUERY],
            ),
            Self::Json => (
                tree_sitter_json::LANGUAGE.into(),
                &[tree_sitter_json::HIGHLIGHTS_QUERY],
            ),
            Self::Kotlin => (
                tree_sitter_kotlin_ng::LANGUAGE.into(),
                &[include_str!("syntax_queries/kotlin.scm")],
            ),
            Self::Lua => (
                tree_sitter_lua::LANGUAGE.into(),
                &[tree_sitter_lua::HIGHLIGHTS_QUERY],
            ),
            Self::Python => (
                tree_sitter_python::LANGUAGE.into(),
                &[tree_sitter_python::HIGHLIGHTS_QUERY],
            ),
            Self::Toml => (
                tree_sitter_toml_ng::LANGUAGE.into(),
                // The last pattern makes a key of a pair no type, unlike a table name.
                &[
                    tree_sitter_toml_ng::HIGHLIGHTS_QUERY,
                    "(pair [(bare_key) @property (dotted_key (bare_key) @property)])",
                ],
            ),
            // These queries only add to the ones for JavaScript.
            Self::TypeScript => (
                tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
                &[
                    js::HIGHLIGHT_QUERY,
                    tree_sitter_typescript::HIGHLIGHTS_QUERY,
                ],
            ),
            Self::Tsx => (
                tree_sitter_typescript::LANGUAGE_TSX.into(),
                &[
                    js::HIGHLIGHT_QUERY,
                    js::JSX_HIGHLIGHT_QUERY,
                    tree_sitter_typescript::HIGHLIGHTS_QUERY,
                ],
            ),
            Self::Yaml => (
                tree_sitter_yaml::LANGUAGE.into(),
                &[tree_sitter_yaml::HIGHLIGHTS_QUERY],
            ),
        };
        (language, queries.join("\n"))
    }

    fn queries(self) -> Option<&'static Queries> {
        static QUERIES: [OnceLock<Option<Queries>>; Grammar::ALL.len()] =
            [const { OnceLock::new() }; Grammar::ALL.len()];
        QUERIES[self as usize]
            .get_or_init(|| {
                let (language, query) = self.source();
                let highlights = Query::new(&language, &query).ok()?;
                Some(Queries {
                    language,
                    highlights,
                })
            })
            .as_ref()
    }
}

impl Syntax {
    /// Only the tree, for work that needs no colors.
    pub(crate) fn tree_until(
        path: &Path,
        text: &str,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Option<Tree> {
        if text.len() > MAX_BYTES {
            return None;
        }
        let queries = Grammar::for_path(path)?.queries()?;
        let interrupted = || cancel.is_cancelled() || Instant::now() >= deadline;
        parse(&queries.language, text.as_bytes(), &interrupted)
    }

    pub(crate) fn tree(&self) -> &Tree {
        &self.tree
    }

    /// The lines and bytes where a file gives something this name. It goes by the
    /// shape of the code and knows nothing about scopes and types.
    pub(crate) fn definitions(
        path: &Path,
        text: &str,
        named: impl Fn(&str) -> bool,
        cancel: &CancellationToken,
    ) -> Vec<(usize, usize)> {
        let Some(queries) = Grammar::for_path(path)
            .filter(|_| text.len() <= MAX_BYTES)
            .and_then(Grammar::queries)
        else {
            return Vec::new();
        };
        let deadline = Instant::now() + ANALYSIS_LIMIT;
        let interrupted = || cancel.is_cancelled() || Instant::now() >= deadline;
        let Some(tree) = parse(&queries.language, text.as_bytes(), &interrupted) else {
            return Vec::new();
        };
        let mut found: Vec<_> = nodes(tree.root_node())
            .filter_map(defined_name)
            .filter_map(|node| {
                let label = &text[node.byte_range()];
                // Lua and C++ write the owner in front of the name.
                let own = label.rsplit(['.', ':']).next()?;
                let start = node.start_position();
                named(own).then(|| (start.row, start.column + label.len() - own.len()))
            })
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    pub(crate) fn is_markdown(path: &Path) -> bool {
        Grammar::for_path(path) == Some(Grammar::Markdown)
    }

    pub(crate) fn supports(path: &Path) -> bool {
        Grammar::for_path(path).is_some()
    }

    pub(crate) fn analyse(
        path: &Path,
        text: &str,
        cancel: &CancellationToken,
    ) -> Option<Arc<Self>> {
        // The first file of a language also compiles its queries. That happens
        // once and does not count as time for this file.
        Grammar::for_path(path)?.queries()?;
        Self::analyse_until(path, text, Instant::now() + ANALYSIS_LIMIT, cancel)
    }

    pub(crate) fn analyse_until(
        path: &Path,
        text: &str,
        deadline: Instant,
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
        let interrupted = || cancel.is_cancelled() || Instant::now() >= deadline;
        let tree = parse(language, source, &interrupted)?;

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
            .flatten()
            .map(Arc::new);
        let scopes = match grammar {
            Grammar::Rust => scopes(&tree, text, interrupted)?,
            _ => markdown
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

fn parse(language: &Language, source: &[u8], interrupted: &dyn Fn() -> bool) -> Option<Tree> {
    PARSER.with(|parser| {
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
    })
}

/// The name that a node gives to something, in any of the grammars.
fn defined_name(node: Node<'_>) -> Option<Node<'_>> {
    let kind = node.kind();
    match kind {
        "function_declarator" | "type_definition" => {
            return node
                .child_by_field_name("declarator")
                .filter(|name| name.child_count() == 0 || name.kind() == "qualified_identifier");
        }
        // Only a name at the top of a Python file is more than a local variable.
        "assignment" => {
            let top = node.parent()?.parent()?.kind() == "module";
            return node
                .child_by_field_name("left")
                .filter(|name| top && name.kind() == "identifier");
        }
        _ => {}
    }
    let defines = [
        "_item",
        "_definition",
        "_declaration",
        "_declarator",
        "_signature",
        "_spec",
        "_variant",
        "_assignment",
    ]
    .iter()
    .any(|end| kind.ends_with(end))
        || matches!(kind, "associated_type" | "method_elem")
        // A type in C is only defined where its fields are.
        || kind.ends_with("_specifier") && node.child_by_field_name("body").is_some();
    if !defines || kind.contains("import") {
        return None;
    }
    node.child_by_field_name("name")
}

pub(crate) fn trimmed(text: &str, bytes: Range<usize>) -> Option<Range<usize>> {
    let slice = text.get(bytes.clone())?;
    let start = bytes.start + (slice.len() - slice.trim_start().len());
    let end = bytes.start + slice.trim_end().len();
    (start < end).then_some(start..end)
}

/// The bundled query gives markup no color of its own.
const MARKDOWN_MARKUP: &str = r#"
[(atx_h1_marker) (atx_h2_marker) (atx_h3_marker) (atx_h4_marker) (atx_h5_marker) (atx_h6_marker)
 (setext_h1_underline) (setext_h2_underline)] @text.title
[(list_marker_plus) (list_marker_minus) (list_marker_star) (list_marker_dot)
 (list_marker_parenthesis) (task_list_marker_checked) (task_list_marker_unchecked)
 (block_quote_marker) (thematic_break) (fenced_code_block_delimiter)
 (pipe_table_delimiter_row)] @operator
(pipe_table_header "|" @operator)
(pipe_table_row "|" @operator)
"#;

fn role(capture: &str) -> Option<Role> {
    // JSON and YAML keys are strings by their grammar.
    if capture == "string.special.key" {
        return Some(Role::Property);
    }
    match capture.split('.').next()? {
        "keyword" | "attribute" | "conditional" | "repeat" | "preproc" | "tag" | "import"
        | "media" | "charset" | "supports" | "keyframes" => Some(Role::Keyword),
        "string" | "character" | "escape" => Some(Role::String),
        "comment" => Some(Role::Comment),
        "constant" | "number" | "boolean" | "label" => Some(Role::Constant),
        "type" | "constructor" => Some(Role::Type),
        "function" if capture.ends_with("macro") => Some(Role::Macro),
        "function" | "method" => Some(Role::Function),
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
    let mut active: BTreeSet<(usize, u8, Reverse<usize>)> = BTreeSet::new();
    let mut result: Vec<Highlight> = Vec::new();
    let mut start = 0;
    for (end, open, index) in edges {
        if start < end
            && let Some(&(_, _, Reverse(winner))) = active.first()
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
        // Grammars disagree on whether the first or the last pattern wins. A
        // name is a variable, and a key is a string, only when nothing else fits.
        let entry = &highlights[index];
        let priority = (
            entry.bytes.len(),
            match entry.role {
                Role::Variable => 2,
                Role::String => 1,
                _ => 0,
            },
            Reverse(index),
        );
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
    fn definitions_are_found_by_name_and_uses_are_not() {
        let cancel = CancellationToken::new();
        for (path, text, expected) in [
            (
                "a.rs",
                "use x::item;\nfn item() {}\nstruct S { item: u8 }\nfn other() { item(); }\n",
                vec![(1, 3), (2, 11)],
            ),
            (
                "a.py",
                "from x import item\nitem = 1\ndef f():\n    item = 2\nclass C:\n    def item(self): pass\n",
                vec![(1, 0), (5, 8)],
            ),
            (
                "a.go",
                "package a\ntype item struct{}\nfunc (s S) item() {}\nfunc f() { item() }\n",
                vec![(1, 5), (2, 11)],
            ),
            (
                "a.ts",
                "import { item } from 'x';\nconst item = 1;\ninterface I { item(): void }\nitem();\n",
                vec![(1, 6), (2, 14)],
            ),
            (
                "a.c",
                "struct item { int a; };\nstruct item *item(void) { struct item x; return item(); }\n",
                vec![(0, 7), (1, 13)],
            ),
            ("a.lua", "function M.item() end\nM.item()\n", vec![(0, 11)]),
            ("a.txt", "item\n", vec![]),
        ] {
            let found = Syntax::definitions(Path::new(path), text, |name| name == "item", &cancel);
            assert_eq!(found, expected, "{path}");
        }
    }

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
    fn every_grammar_highlights_its_language() {
        let cancel = CancellationToken::new();
        for grammar in Grammar::ALL {
            let (language, query) = grammar.source();
            if let Err(error) = Query::new(&language, &query) {
                panic!("{grammar:?}: {error}");
            }
        }
        use Role::{Comment, Constant, Function, Keyword, Property, String, Type};
        let mut wrong = Vec::new();
        for (path, text, expected) in [
            (
                "a.sh",
                "# note\nif true; then echo \"hi\"; fi\n",
                &[("# note", Comment), ("if", Keyword), ("\"hi\"", String)][..],
            ),
            (
                "a.c",
                "int main(void) { return 42; }\n",
                &[
                    ("int", Type),
                    ("main", Function),
                    ("return", Keyword),
                    ("42", Constant),
                ],
            ),
            (
                "a.h",
                "class Cat { public: void meow(); }; // note\n",
                &[("class", Keyword), ("Cat", Type), ("// note", Comment)],
            ),
            (
                "a.css",
                "/* note */ .cat { color: red; }\n",
                &[("/* note */", Comment), ("color", Property)],
            ),
            (
                "a.fish",
                "function meow\n  echo 'hi' # note\nend\n",
                &[("function", Keyword), ("meow", Function), ("'hi'", String)],
            ),
            (
                "a.go",
                "func run() string { return \"hi\" }\n",
                &[
                    ("func", Keyword),
                    ("run", Function),
                    ("string", Type),
                    ("\"hi\"", String),
                ],
            ),
            (
                "a.html",
                "<!-- note --><p class=\"cat\">hi</p>\n",
                &[("<!-- note -->", Comment), ("p", Keyword), ("cat", String)],
            ),
            (
                "a.java",
                "class Cat { int age() { return 3; } }\n",
                &[
                    ("class", Keyword),
                    ("Cat", Type),
                    ("age", Function),
                    ("3", Constant),
                ],
            ),
            (
                "a.jsx",
                "function run() { return <Cat name=\"a\" />; } // note\n",
                &[
                    ("function", Keyword),
                    ("run", Function),
                    ("// note", Comment),
                ],
            ),
            (
                "a.json",
                "{\"name\": \"cat\", \"age\": 3}\n",
                &[("\"name\"", Property), ("\"cat\"", String), ("3", Constant)],
            ),
            (
                "a.kt",
                "data class Cat(val name: String) {\n  fun meow() = println(\"hi\") // note\n}\n",
                &[
                    ("data", Keyword),
                    ("Cat", Type),
                    ("name", Property),
                    ("String", Type),
                    ("meow", Function),
                    ("println", Function),
                    ("\"hi\"", String),
                    ("// note", Comment),
                ],
            ),
            (
                "a.lua",
                "local function run() return 'hi' end -- note\n",
                &[
                    ("local", Keyword),
                    ("run", Function),
                    ("'hi'", String),
                    ("-- note", Comment),
                ],
            ),
            (
                "rules.star",
                "def run():\n    return \"hi\" # note\n",
                &[
                    ("def", Keyword),
                    ("run", Function),
                    ("\"hi\"", String),
                    ("# note", Comment),
                ],
            ),
            (
                "Cargo.lock",
                "# note\nname = \"cat\"\nage = 3\n",
                &[
                    ("# note", Comment),
                    ("name", Property),
                    ("\"cat\"", String),
                    ("3", Constant),
                ],
            ),
            (
                "a.ts",
                "interface Cat { age: number }\nfunction run(): Cat { return x; }\n",
                &[
                    ("interface", Keyword),
                    ("Cat", Type),
                    ("run", Function),
                    ("return", Keyword),
                ],
            ),
            (
                "a.tsx",
                "const run = (): Cat => <p>hi</p>; // note\n",
                &[("const", Keyword), ("Cat", Type), ("// note", Comment)],
            ),
            (
                "a.yml",
                "# note\nname: cat\nage: 3\n",
                &[("# note", Comment), ("name", Property), ("3", Constant)],
            ),
        ] {
            let syntax = Syntax::analyse(Path::new(path), text, &cancel).unwrap();
            assert!(syntax.parsed_without_errors(), "{path}");
            for (word, role) in expected {
                let start = text.find(word).unwrap();
                let found = syntax.highlights(start..start + word.len()).first();
                let found = found.map(|highlight| highlight.role);
                if found != Some(*role) {
                    wrong.push(format!("{path}: {word} is {found:?}, not {role:?}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn markdown_markup_has_a_color() {
        let text = "## Use\n\n- [x] done\n\n> quote\n\n| A | B |\n|---|---|\n| x | y |\n\n```sh\nls\n```\n";
        let cancel = CancellationToken::new();
        let syntax = Syntax::analyse(Path::new("markup.md"), text, &cancel).unwrap();
        for (part, role) in [
            ("##", Role::Heading),
            ("Use", Role::Heading),
            ("- ", Role::Operator),
            ("[x]", Role::Operator),
            ("> ", Role::Operator),
            ("| A", Role::Operator),
            ("|---", Role::Operator),
            ("| y", Role::Operator),
            ("```sh", Role::Operator),
        ] {
            let at = text.find(part).unwrap();
            let found = syntax
                .highlights(at..at + 1)
                .first()
                .map(|found| found.role);
            assert_eq!(found, Some(role), "{part}");
        }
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
