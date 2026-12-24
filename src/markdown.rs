// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Markdown navigation and display metadata. Every rendered row retains the
//! source row used by review, pins, directives and external editing.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::{ControlFlow, Range},
    path::{Component, Path, PathBuf},
};

use tree_sitter::{Node, ParseOptions, Parser};

use crate::syntax::nodes;

const MAX_INLINE_REGIONS: usize = 1024;
const MAX_LINKS: usize = 512;
const MAX_DISPLAY_EDITS: usize = 4096;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Heading {
    pub title: String,
    pub key: String,
    pub breadcrumb: String,
    pub level: usize,
    pub bytes: Range<usize>,
    pub section: Range<usize>,
    pub line: usize,
    fragment: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Link {
    pub bytes: Range<usize>,
    pub title: String,
    pub destination: String,
    pub lines: Range<usize>,
}

#[derive(Debug)]
struct Edit {
    bytes: Range<usize>,
    glyph: char,
    repeat: bool,
}

#[derive(Debug)]
pub(crate) struct Metadata {
    pub headings: Vec<Heading>,
    links: Vec<Link>,
    edits: Vec<Edit>,
}

impl Metadata {
    pub(crate) fn build(
        root: Node<'_>,
        source: &str,
        interrupted: impl Fn() -> bool,
    ) -> Option<Self> {
        let mut headings = Vec::<Heading>::new();
        let mut sections = Vec::<usize>::new();
        let mut fragments = BTreeMap::<String, usize>::new();
        let mut used = BTreeSet::new();
        let mut edits = Vec::new();
        let mut regions = Vec::new();
        for node in nodes(root) {
            if interrupted() {
                return None;
            }
            if let Some((title, level)) = heading_name(node, source) {
                while sections
                    .last()
                    .is_some_and(|&index| headings[index].level >= level)
                {
                    let index = sections.pop().expect("open Markdown section");
                    headings[index].section.end = node.start_byte();
                }
                let mut key = String::from("markdown:");
                let mut breadcrumb = String::new();
                for part in sections
                    .iter()
                    .map(|&index| headings[index].title.as_str())
                    .chain(std::iter::once(title))
                {
                    use std::fmt::Write;
                    let _ = write!(key, "{}:{part}", part.len());
                    if !breadcrumb.is_empty() {
                        breadcrumb.push_str(" › ");
                    }
                    breadcrumb.push_str(part);
                }
                let mut heading = Heading {
                    title: title.into(),
                    key,
                    breadcrumb,
                    level,
                    bytes: node.byte_range(),
                    section: node.start_byte()..source.len(),
                    line: node.start_position().row,
                    fragment: slug(title),
                };
                let base = heading.fragment.clone();
                let same = fragments.entry(base.clone()).or_default();
                while !used.insert(heading.fragment.clone()) {
                    *same += 1;
                    heading.fragment = format!("{base}-{same}");
                }
                sections.push(headings.len());
                headings.push(heading);
            }
            let kind = node.kind();
            if matches!(kind, "inline" | "pipe_table_cell") && regions.len() < MAX_INLINE_REGIONS {
                regions.push(node.byte_range());
            }
            if edits.len() >= MAX_DISPLAY_EDITS {
                continue;
            }
            let (glyph, repeat) = match kind {
                "task_list_marker_checked" => ('✓', false),
                "task_list_marker_unchecked" => ('□', false),
                "fenced_code_block_delimiter" => ('─', true),
                "|" if node.parent().is_some_and(|parent| {
                    matches!(
                        parent.kind(),
                        "pipe_table_header" | "pipe_table_row" | "pipe_table_delimiter_row"
                    )
                }) =>
                {
                    ('│', true)
                }
                "setext_h1_underline" | "setext_h2_underline" => ('─', true),
                "atx_h1_marker" | "atx_h2_marker" | "atx_h3_marker" | "atx_h4_marker"
                | "atx_h5_marker" | "atx_h6_marker" => ('▏', true),
                _ => continue,
            };
            let mut range = node.byte_range();
            if source
                .get(range.clone())
                .is_some_and(|text| text.ends_with('\n'))
            {
                range.end -= 1;
                if source.as_bytes().get(range.end.saturating_sub(1)) == Some(&b'\r') {
                    range.end -= 1;
                }
            }
            if !range.is_empty()
                && source.get(range.clone()).is_some_and(|text| {
                    text.bytes()
                        .all(|byte| byte.is_ascii_graphic() || byte == b' ')
                })
            {
                edits.push(Edit {
                    bytes: range,
                    glyph,
                    repeat,
                });
            }
        }
        let mut links = Vec::new();
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_md::INLINE_LANGUAGE.into())
            .ok()?;
        let starts: Vec<_> = std::iter::once(0)
            .chain(
                source
                    .bytes()
                    .enumerate()
                    .filter_map(|(index, ch)| (ch == b'\n').then_some(index + 1)),
            )
            .collect();
        for region in regions {
            if interrupted() || links.len() >= MAX_LINKS {
                break;
            }
            let fragment = source.get(region.clone())?;
            let mut read = |offset, _| fragment.as_bytes().get(offset..).unwrap_or_default();
            let mut progress = |_: &tree_sitter::ParseState| {
                if interrupted() {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            };
            let Some(tree) = parser.parse_with_options(
                &mut read,
                None,
                Some(ParseOptions::new().progress_callback(&mut progress)),
            ) else {
                break;
            };
            for node in nodes(tree.root_node()) {
                if interrupted() || links.len() >= MAX_LINKS {
                    break;
                }
                let Some((title, destination)) = inline_link(node, fragment) else {
                    continue;
                };
                let absolute_start = region.start + node.start_byte();
                let absolute_end = region.start + node.end_byte().saturating_sub(1);
                let row = |offset| {
                    starts
                        .partition_point(|start| *start <= offset)
                        .saturating_sub(1)
                };
                links.push(Link {
                    bytes: absolute_start..absolute_end + 1,
                    title: title.into(),
                    destination: destination.into(),
                    lines: row(absolute_start)..row(absolute_end) + 1,
                });
            }
        }
        edits.sort_unstable_by_key(|edit| edit.bytes.start);
        let mut previous_end = 0;
        edits.retain(|edit| {
            if edit.bytes.start < previous_end {
                return false;
            }
            previous_end = edit.bytes.end;
            true
        });
        Some(Self {
            headings,
            links,
            edits,
        })
    }

    pub(crate) fn at(&self, byte: usize) -> Option<&Heading> {
        self.headings
            .iter()
            .filter(|heading| heading.section.contains(&byte))
            .min_by_key(|heading| heading.section.len())
    }

    pub(crate) fn fragment(&self, fragment: &str) -> Option<&Heading> {
        let mut matching = self
            .headings
            .iter()
            .filter(|heading| heading.fragment == fragment);
        let one = matching.next()?;
        matching.next().is_none().then_some(one)
    }

    pub(crate) fn links(&self, line: usize) -> impl Iterator<Item = &Link> {
        self.links
            .iter()
            .filter(move |link| link.lines.contains(&line))
    }

    /// One replacement cell for a single source ASCII byte. Decorations are
    /// limited to ranges with one source byte per displayed cell, so existing
    /// caret, selection, wrapping and pointer geometry remains exact.
    pub(crate) fn display_cell(&self, offset: usize, cluster: &str) -> Option<char> {
        if cluster.len() != 1 || !cluster.is_ascii() {
            return None;
        }
        let index = self.edits.partition_point(|edit| edit.bytes.end <= offset);
        let edit = self.edits.get(index)?;
        edit.bytes
            .contains(&offset)
            .then_some(if edit.repeat || offset == edit.bytes.start {
                edit.glyph
            } else {
                ' '
            })
    }

    pub(crate) fn render(&self, text: &str, start: usize) -> Option<String> {
        let end = start + text.len();
        let first = self.edits.partition_point(|edit| edit.bytes.end <= start);
        if self
            .edits
            .get(first)
            .is_none_or(|edit| edit.bytes.start >= end)
        {
            return None;
        }
        let mut output = String::new();
        use unicode_segmentation::UnicodeSegmentation;
        for (byte, cluster) in text.grapheme_indices(true) {
            if let Some(glyph) = self.display_cell(start + byte, cluster) {
                output.push(glyph);
            } else {
                output.push_str(cluster);
            }
        }
        Some(output)
    }
}

fn heading_name<'a>(node: Node<'_>, source: &'a str) -> Option<(&'a str, usize)> {
    let level = match node.kind() {
        "atx_heading" => node.named_child(0)?.byte_range().len().clamp(1, 6),
        "setext_heading" if node.named_child(1)?.kind() == "setext_h1_underline" => 1,
        "setext_heading" => 2,
        _ => return None,
    };
    if node.has_error()
        || std::iter::successors(node.parent(), |parent| parent.parent())
            .any(|parent| !matches!(parent.kind(), "section" | "document"))
    {
        return None;
    }
    let title = source
        .get(node.child_by_field_name("heading_content")?.byte_range())?
        .trim();
    (!title.is_empty()).then_some((title, level))
}

fn slug(title: &str) -> String {
    title
        .chars()
        .flat_map(char::to_lowercase)
        .filter_map(|ch| match ch {
            ' ' => Some('-'),
            '-' => Some(ch),
            ch if ch.is_alphanumeric() => Some(ch),
            _ => None,
        })
        .collect()
}

fn inline_link<'a>(node: Node<'_>, source: &'a str) -> Option<(&'a str, &'a str)> {
    if node.has_error() {
        return None;
    }
    if node.kind() == "inline_link" {
        let mut cursor = node.walk();
        let target = node
            .named_children(&mut cursor)
            .find(|child| child.kind() == "link_destination")?;
        let target = source
            .get(target.byte_range())?
            .trim()
            .trim_start_matches('<')
            .trim_end_matches('>');
        let title = node
            .named_children(&mut cursor)
            .find(|child| child.kind() == "link_text")
            .and_then(|title| source.get(title.byte_range()))
            .unwrap_or(target);
        return Some((title, target));
    }
    if node.kind() == "code_span" {
        let text = source.get(node.byte_range())?.trim_matches('`').trim();
        if text.contains(['/', '.'])
            && text
                .rsplit_once(':')
                .is_some_and(|(_, line)| line.parse::<u32>().is_ok())
        {
            return Some((text, text));
        }
    }
    None
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Destination {
    pub path: PathBuf,
    pub fragment: Fragment,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Fragment {
    Start,
    Line(usize),
    Lines { start: usize, end: usize },
    Name(String),
}

pub(crate) fn destination(from: &Path, target: &str) -> Result<Destination, &'static str> {
    if target.starts_with("//") || target.contains(['\n', '\r', '?']) || target.is_empty() {
        return Err("Choose a local repository reference");
    }
    let (path, fragment) = target
        .split_once('#')
        .map_or((target, None), |(path, fragment)| (path, Some(fragment)));
    let line_suffix = path
        .rsplit_once(':')
        .and_then(|(path, line)| positive_line(line).map(|line| (path, line)));
    let path = line_suffix.map_or(path, |(path, _)| path);
    if path.chars().take_while(|ch| *ch != '/').any(|ch| ch == ':') {
        return Err("Choose a local repository reference");
    }
    let name = percent_decode(path.strip_prefix('/').unwrap_or(path))?;
    let mut resolved = if path.starts_with('/') {
        PathBuf::new()
    } else {
        from.parent().unwrap_or(Path::new("")).to_owned()
    };
    if path.is_empty() {
        resolved = from.to_owned();
    } else {
        let name = native_path(name)?;
        for part in name.components() {
            match part {
                Component::Normal(name) if name != ".git" => resolved.push(name),
                Component::CurDir => {}
                Component::ParentDir if resolved.pop() => {}
                _ => return Err("Reference escapes the repository source tree"),
            }
        }
    }
    if resolved.as_os_str().is_empty() {
        return Err("Reference does not name a source file");
    }
    let fragment = match (fragment, line_suffix) {
        (None | Some(""), Some((_, line))) => Fragment::Line(line),
        (None | Some(""), None) => Fragment::Start,
        (Some(fragment), None) => {
            let fragment = String::from_utf8(percent_decode(fragment)?)
                .map_err(|_| "Reference fragment is not UTF-8")?;
            if let Some((start, end)) = fragment
                .strip_prefix('L')
                .and_then(|value| value.split_once("-L"))
                && let (Some(start), Some(end)) = (positive_line(start), positive_line(end))
            {
                if end < start {
                    return Err("Reference range ends before it starts");
                }
                Fragment::Lines { start, end }
            } else if let Some(line) = fragment.strip_prefix('L').and_then(positive_line) {
                Fragment::Line(line)
            } else {
                Fragment::Name(fragment)
            }
        }
        (Some(_), Some(_)) => return Err("Reference has both a line suffix and a fragment"),
    };
    Ok(Destination {
        path: resolved,
        fragment,
    })
}

fn positive_line(text: &str) -> Option<usize> {
    text.parse::<usize>().ok()?.checked_sub(1)
}

fn percent_decode(text: &str) -> Result<Vec<u8>, &'static str> {
    let mut bytes = text.bytes();
    let mut out = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        let byte = if byte == b'%' {
            let mut next = || {
                bytes
                    .next()
                    .and_then(|digit| char::from(digit).to_digit(16))
                    .ok_or("Invalid percent escape in reference")
            };
            let decoded = (next()? * 16 + next()?) as u8;
            if decoded == b'/' || decoded == b'\\' {
                return Err("Encoded separators are unavailable in repository references");
            }
            decoded
        } else {
            byte
        };
        if byte.is_ascii_control() {
            return Err("Reference contains a control character");
        }
        out.push(byte);
    }
    Ok(out)
}

#[cfg(unix)]
fn native_path(bytes: Vec<u8>) -> Result<PathBuf, &'static str> {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};
    Ok(PathBuf::from(OsString::from_vec(bytes)))
}

#[cfg(not(unix))]
fn native_path(bytes: Vec<u8>) -> Result<PathBuf, &'static str> {
    String::from_utf8(bytes)
        .map(PathBuf::from)
        .map_err(|_| "Reference path is not UTF-8")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::Syntax;

    #[test]
    fn markdown_outline_keeps_duplicate_headings_distinct_and_rows_stable() {
        let text = concat!(
            "# Design\n\n## Café\n\n",
            "- [x] Review [span](../src/engine.rs#L2-L4)\n\n",
            "```md\n# Inside fence\n```\n\n",
            "## Café\n\nSee `../src/engine.rs:12`.\n\n",
            "Another\n=======\n\n## Café\n",
        );
        let cancel = tokio_util::sync::CancellationToken::new();
        let syntax = Syntax::analyse(Path::new("design.md"), text, &cancel).unwrap();
        let meta = syntax.markdown.as_ref().unwrap();
        let [design, first, second, another, third] = meta.headings.as_slice() else {
            panic!("unexpected Markdown headings: {:?}", meta.headings);
        };
        assert_eq!(design.breadcrumb, "Design");
        assert_eq!(first.breadcrumb, "Design › Café");
        assert_eq!(first.key, second.key);
        assert_ne!(second.key, third.key);
        assert_eq!(another.level, 1);
        assert_eq!(meta.fragment("café-1"), Some(second));
        assert_eq!(meta.fragment("café-2"), Some(third));
        assert_eq!(meta.at(text.find("- [x]").unwrap()), Some(first));
        assert_eq!(
            meta.links(4).next().unwrap().destination,
            "../src/engine.rs#L2-L4"
        );
        assert_eq!(
            meta.links(12).next().unwrap().destination,
            "../src/engine.rs:12"
        );
        let mut start = 0;
        let rendered = text
            .split_inclusive('\n')
            .map(|line| {
                let result = meta.render(line, start).unwrap_or_else(|| line.to_owned());
                start += line.len();
                result
            })
            .collect::<Vec<_>>();
        assert_eq!(rendered.len(), text.lines().count());
        assert_eq!(rendered[0], "▏ Design\n");
        for (raw, rendered) in text.split_inclusive('\n').zip(&rendered) {
            assert_eq!(
                unicode_width::UnicodeWidthStr::width(raw),
                unicode_width::UnicodeWidthStr::width(rendered.as_str())
            );
        }
        assert!(rendered[4].contains('✓'));
        assert_eq!(rendered[7], "# Inside fence\n");
    }

    #[test]
    fn markdown_reference_paths_and_fragments_are_bounded_to_local_source() {
        let from = Path::new("spec/design.md");
        assert_eq!(
            destination(from, "../src/engine.rs#L2-L4"),
            Ok(Destination {
                path: PathBuf::from("src/engine.rs"),
                fragment: Fragment::Lines { start: 1, end: 3 },
            })
        );
        assert_eq!(
            destination(from, "/src/with%20space.rs#symbol=run")
                .unwrap()
                .fragment,
            Fragment::Name("symbol=run".into()),
        );
        assert_eq!(
            destination(from, "#caf%C3%A9").unwrap().fragment,
            Fragment::Name("café".into())
        );
        assert_eq!(
            destination(from, "../src/engine.rs:12").unwrap().fragment,
            Fragment::Line(11)
        );
        for reference in [
            "https://example.test/a.md",
            "//example.test/a.md",
            "file:///tmp/file",
            "../../outside.md",
            "../%2e%2e/outside.md",
            "../.git/config",
            "#L9-L2",
            "/path%2fother.md",
            "/invalid%00.md",
        ] {
            assert!(destination(from, reference).is_err(), "{reference}");
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            assert_eq!(
                destination(from, "/%ff.md")
                    .unwrap()
                    .path
                    .as_os_str()
                    .as_bytes(),
                b"\xff.md"
            );
        }
    }
}
