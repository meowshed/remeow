---
id: SPC-0027
artifact: spec
status: live
revised: 2026-12-22
states: [REQ-0015]
---

# Source syntax

## Scope

Explore, Context and Review highlight source with Tree-sitter grammars. Review
uses the source revision on each side of the diff. The grammar follows from the
file name:

| Language               | Files                                                                  |
| ---------------------- | ---------------------------------------------------------------------- |
| Rust, Markdown         | `.rs`, `.md`, `.markdown`                                              |
| Shell, fish            | `.sh`, `.bash`, `.zsh`, `.ksh`, shell profiles, `.fish`                |
| C, C++                 | `.c`, `.h`, `.cc`, `.cpp`, `.cxx`, `.hh`, `.hpp`, `.hxx`               |
| Go, Java, Kotlin       | `.go`, `.java`, `.kt`, `.kts`                                          |
| JavaScript, TypeScript | `.js`, `.jsx`, `.mjs`, `.cjs`, `.ts`, `.mts`, `.cts`, `.tsx`           |
| Python, Starlark       | `.py`, `.pyi`, `.star`, `.bzl`, `.bazel`, `BUILD`, `WORKSPACE`         |
| Lua                    | `.lua`                                                                 |
| HTML, CSS              | `.html`, `.htm`, `.css`                                                |
| JSON, TOML, YAML       | `.json`, `.jsonc`, `.json5`, `.toml`, TOML lock files, `.yml`, `.yaml` |

Every extension also accepts the template suffix `.in`. The enclosing definition
or section in the header, folds and text objects need Rust or Markdown. The
queries come from the grammar crates. Kotlin has its own query in
`src/syntax_queries`, because its crate has none.

The [Markdown review workflow](SPC-0031-markdown-review.md) adds an
outline and a source-line-preserving display for specifications.

## Boundary

Workers parse small source documents with Tree-sitter. They cache
queries and reuse a bounded number of parse results by grammar and
content identity. Refresh reparses changed source within size and time
budgets. A review analyses its files on up to eight threads and for at most 1.5
seconds. A file that did not fit into the time is shown as plain text, and the
next refresh tries it again. The renderer uses byte ranges on raw source and escapes control
characters for the terminal. It keeps both sides available in Review.

## Behaviour

Use `za`, `zm` and `zR` in Explore to toggle a definition or section
fold, fold all definitions or sections, and expand all folds. Movement
skips the hidden lines. A direct jump can reopen a fold to reveal its
destination.

In Visual mode, `if` selects the body of a function or section and `af`
selects the whole definition or section. Selections use source lines.
Use `ih` and `ah` in Review to select changed lines or the whole hunk
with its context. Normal-mode `a` accepts a hunk. Use `c` on a selection
to write a directive and `p` in Explore to pin its context.

If a selection has a unique enclosing symbol, the directive stores that
symbol as evidence alongside the original text and nearby context. A pin
shows the enclosing symbol where available. To reattach a directive by
syntax, the original text must identify one range inside the same
uniquely identified symbol. A rename can follow the repository's existing
unambiguous path mapping. Syntax keys use source names and enclosing
scopes across reparses.

## Failure paths

Unsupported or over-budget source remains readable as plain text.
Parse errors can retain highlights and valid enclosing definitions in
other parts of the file. Text objects fall back to the current hunk or
line when syntax cannot supply a range. When exact text and symbol
evidence leave more than one candidate, the thread preserves its
existing anchor. Directive history shows saved text and current candidate
context together. Tab cycles candidate previews for manual reattachment.
