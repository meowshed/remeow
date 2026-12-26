---
id: SPC-0027
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0015]
---

# Source syntax

## Scope

Explore, Context and Review highlight source with Tree-sitter grammars. Review
uses the source revision on each side of the diff. The grammar follows from the
file name:

| Language               | Files                                                               |
| ---------------------- | ------------------------------------------------------------------- |
| Rust, Markdown         | `.rs`, `.md`, `.markdown`                                           |
| Shell, fish            | `.sh`, `.bash`, `.zsh`, `.ksh`, shell profiles, `PKGBUILD`, `.fish` |
| C, C++                 | `.c`, `.h`, `.cc`, `.cpp`, `.cxx`, `.hh`, `.hpp`, `.hxx`            |
| Go, Java, Kotlin       | `.go`, `.java`, `.kt`, `.kts`                                       |
| JavaScript, TypeScript | `.js`, `.jsx`, `.mjs`, `.cjs`, `.ts`, `.mts`, `.cts`, `.tsx`        |
| Python, Starlark       | `.py`, `.pyi`, `.star`, `.bzl`, `.bazel`, `BUILD`, `WORKSPACE`      |
| Lua                    | `.lua`                                                              |
| HTML, CSS              | `.html`, `.htm`, `.css`                                             |
| JSON                   | `.json`, `.jsonc`, `.json5`, `.webmanifest`                         |
| TOML, YAML             | `.toml`, TOML lock files, `.yml`, `.yaml`                           |

The shell profiles are `.bashrc`, `.bash_profile`, `.profile`, `.zshrc` and
`.zshenv`. The TOML lock files are `Cargo.lock`, `uv.lock` and `poetry.lock`. A
`.h` file uses the C++ grammar. The case of an extension does not matter.
Every extension also accepts the template suffix `.in`. The enclosing definition
or section in the header, folds and text objects need Rust or Markdown. The
queries come from the grammar crates. Kotlin has its own query in
`src/syntax_queries`, because its crate has none.

The [Markdown review workflow](SPC-0031-markdown-review.md) adds an
outline and a source-line-preserving display for specifications.

## Boundary

Workers parse source documents up to 192 KiB with Tree-sitter. One analysis takes
at most one second and keeps at most 24,000 highlights. Workers cache queries and
reuse the last 16 parse results by grammar and content identity.

A review keeps colors only for files near the screen. A file appears as plain
text first. A worker then colors the files on the screen, those one screen below
and those one screen above, in this order. When the colored source exceeds 1 MiB,
the files farthest from the cursor lose their colors, but never those near the
screen. A file that had colors before a refresh gets them again before it is
shown. A new comment and the list of symbols read the syntax that they need.

[Risk evidence](SPC-0030-risk-evidence.md) needs the trees of Rust files. A
refresh parses new and changed ones on half of the processors, at most eight,
and for at most 1.5 seconds, and drops the trees afterwards. The next refresh
tries the others again.

The renderer uses byte ranges on raw source and escapes control
characters for the terminal. It keeps both sides available in Review.

## Behaviour

The keys in this section belong to the Vim set. The classic set has the commands
without keys. Use `za`, `zm` and `zR` in Explore to toggle a definition or
section fold, fold all definitions or sections, and expand all folds. Movement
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
line when syntax cannot supply a range. A fold command says that no fold is
available there. When exact text and symbol
evidence leave more than one candidate, the thread preserves its
existing anchor. Directive history shows saved text and current candidate
context together. Tab cycles candidate previews for manual reattachment.
