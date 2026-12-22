---
id: SPC-0027
artifact: spec
status: live
revised: 2026-12-22
states: [REQ-0015]
---

# Source syntax

## Scope

Explore, Context and Review highlight Rust source and Markdown block
structure. Review uses the source revision on each side of the diff.
The header shows the enclosing definition or section when one is known.
Rust `.rs` and Markdown `.md` and `.markdown` also accept the template
suffix `.in`. [Rust grammar](https://docs.rs/tree-sitter-rust/)
[Markdown grammar](https://docs.rs/tree-sitter-md/)

The [Markdown review workflow](SPC-0031-markdown-review.md) adds an
outline and a source-line-preserving display for specifications.

## Boundary

Workers parse small source documents with Tree-sitter. They cache
queries and reuse a bounded number of parse results by grammar and
content identity. Refresh reparses changed source within size and time
budgets. The renderer uses byte ranges on raw source and escapes control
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
