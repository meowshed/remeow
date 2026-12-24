---
artifact: requirements
topic: explore
revised: 2026-12-24
---

# Explore requirements

## REQ-0007

- class: functional
- status: approved
- revised: 2026-12-21
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/pty.rs]

Remeow MUST let the reviewer pin a repository source location from a read-only Explore view.

Verification and scope are specified in [#10](https://github.com/meowshed/remeow/issues/10).

## REQ-0015

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [src/syntax.rs, src/app/directives/storage.rs, tests/pty.rs]

Remeow MUST provide syntax-aware context for supported languages with a usable text fallback.

Verification and scope are specified in [#15](https://github.com/meowshed/remeow/issues/15).

## REQ-0016

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [src/app/search/provider.rs, tests/pty.rs]

Remeow MUST preserve an actionable source location for results exposed by its file, text, directive and symbol pickers.

Verification and scope are specified in [#18](https://github.com/meowshed/remeow/issues/18).

## REQ-0017

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [src/lsp/source.rs, src/lsp/transport.rs, src/lsp/tests.rs, tests/pty.rs]

Remeow MUST apply configured language-server navigation and diagnostics to the document version and revision side they represent.

Verification and scope are specified in [#19](https://github.com/meowshed/remeow/issues/19), [#193](https://github.com/meowshed/remeow/issues/193) and [#196](https://github.com/meowshed/remeow/issues/196).

## REQ-0058

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: Owner follow-up
- tests: [src/app/caret.rs, src/ui/review.rs, tests/pty.rs]

ReMeow MUST expose a visible source caret with grapheme-safe Vim navigation,
precise language-server requests and source destinations in its reading panes.

Verification and scope are specified in [#199](https://github.com/meowshed/remeow/issues/199)
and [#206](https://github.com/meowshed/remeow/issues/206).

## REQ-0059

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: Owner follow-up
- tests: [src/app/caret.rs, src/ui/review.rs]

ReMeow MUST support character, line and rectangular source selections with
visible feedback, contextual review actions and exact text copying.

Verification and scope are specified in [#201](https://github.com/meowshed/remeow/issues/201).

## REQ-0060

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: Owner follow-up
- tests: [src/app/caret.rs, src/ui/review.rs]

ReMeow MUST provide labelled visible-source jumps, including character
motions, with temporary match highlighting and an unobstructed reading view
after the jump completes.

Verification and scope are specified in [#202](https://github.com/meowshed/remeow/issues/202).

## REQ-0062

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: Owner follow-up
- tests: [src/ui/icons.rs, src/ui/review.rs, tests/config.rs]

ReMeow MUST provide an opt-in Nerd Fonts glyph set with normal configuration
precedence, predictable terminal cell widths and usable default labels.

Verification and scope are specified in [#204](https://github.com/meowshed/remeow/issues/204).

## REQ-0071

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#215](https://github.com/meowshed/remeow/issues/215)
- tests: [src/app/composer.rs, src/app/tests.rs, src/app/search/provider.rs, tests/pty.rs]

ReMeow MUST provide a grapheme-safe editable query for prompts and source
pickers, display the active search scope and matching mode, and retain
recent queries within the worktree session. Results MUST retain their
identity and validated source coordinate through incremental arrivals and
query cancellation. Explicit marks MUST support source pin subsets and
Quickfix subsets. Narrow layouts MUST provide an accessible preview toggle.

Verification and scope are specified in
[#215](https://github.com/meowshed/remeow/issues/215).

## REQ-0077

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: Owner follow-up and UX research
- tests: [src/app/jumps.rs, tests/pty.rs]

ReMeow MUST let the reviewer search significant source jumps and named marks,
retain exact source identities and caret coordinates, and restore the history
within the named view's worktree. Unavailable or changed locations MUST be
reported explicitly.

Verification and scope are specified in [#220](https://github.com/meowshed/remeow/issues/220).

## REQ-0081

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#247](https://github.com/meowshed/remeow/issues/247)
- tests: [src/lsp/semantic.rs, src/lsp/tests.rs, src/app/language.rs, tests/pty.rs]

ReMeow MUST highlight semantic tokens from a configured and active language
server on the exact current source version, interpret the negotiated legend
and position encoding, retain syntax highlighting for uncovered text, and
fall back safely when the server does not supply usable tokens. The user MUST
be able to disable semantic tokens in Starlark. Historical or stale bytes
MUST retain their own syntax presentation. The client MUST respond to standard
server refresh requests after indexing or dependency changes. See [#254](https://github.com/meowshed/remeow/issues/254).

## REQ-0082

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#250](https://github.com/meowshed/remeow/issues/250)
- tests: [src/app/caret.rs, src/app/source_search.rs, src/ui/review.rs, tests/pty.rs]

ReMeow MUST provide editable forward and backward source-local search with
literal/regex and case controls, match highlighting and bounded preview
counts. Cancellation MUST retain the preceding search and caret. Word
search MUST respect whole-word boundaries, and character find motions MUST
retain their own independent history. Repeated matches MUST land on valid
source grapheme positions.

## REQ-0083

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#251](https://github.com/meowshed/remeow/issues/251)
- tests: [src/app/search/provider.rs, tests/pty.rs]

ReMeow MUST search a fresh live workspace file catalog on opening the file
picker and allow refreshing that catalog within the picker. Ranking MUST
prefer exact and contiguous basename matches while retaining fuzzy relative
path matching, ignore rules, and stable result identity. Deleted paths MUST
be removed on refresh. Query cancellation MUST leave the interface usable.

## REQ-0085

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#258](https://github.com/meowshed/remeow/issues/258)
- tests: [src/lsp/tests.rs, src/app/hierarchy.rs, tests/pty.rs]

ReMeow MUST expose LSP call and type hierarchies for the source symbol under
its caret. The owner’s meow.yarn workflow MUST retain expandable trees,
source preview, call sites, rerooting, breadcrumbs, selection, filtering,
sorting, Quickfix and reopening. The interaction MUST preserve the reading
view and support bounded asynchronous expansion, recursive edge detection,
verified source navigation, and explicit unavailable or stale source state.

## REQ-0086

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#265](https://github.com/meowshed/remeow/issues/265)
- tests: [src/lsp/mod.rs, src/store/mod.rs, tests/pty.rs]

ReMeow MUST offer an eligible language server on first opening a matching
current source file and remember approval or refusal in private worktree
state. Automatic attachment MUST require unchanged launch evidence and the
existing workspace opt-in. The reviewer MUST be able to override a saved
decision explicitly. Distinct worktree roots and language profiles MUST
retain independent choices. Each TUI and the shared daemon MUST support up
to 64 active servers.

## REQ-0087

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#255](https://github.com/meowshed/remeow/issues/255)
- tests: [src/lsp/tests.rs, tests/pty.rs]

ReMeow MUST request declarations and type definitions from the active
language server at the current source caret, negotiate support, verify
returned locations, open one destination directly and expose multiple
destinations through Quickfix.

## REQ-0088

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#256](https://github.com/meowshed/remeow/issues/256)
- tests: [src/lsp/tests.rs, tests/pty.rs]

ReMeow MUST provide a focused-document symbol picker supporting hierarchical
and flat results, qualified names and kinds, with syntax-derived fallback
for supported grammars when the LSP provider is unavailable. Historical
source MUST use the inspected bytes. Workspace symbol search MUST offer
local text search when the provider is unavailable.

## REQ-0089

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#257](https://github.com/meowshed/remeow/issues/257)
- tests: [src/lsp/tests.rs, tests/pty.rs]

ReMeow MUST debounce document-highlight queries, display exact source
occurrences of the symbol under the caret, distinguish text/read/write
evidence and navigate in either direction. A missing provider MUST use
whole-word matches in the focused source. Occurrence navigation MUST
preserve the separate source-search query.

## REQ-0090

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#259](https://github.com/meowshed/remeow/issues/259)
- tests: [src/app/search/provider.rs, tests/pty.rs]

ReMeow MUST support search over Git-tracked working source, the displayed
Main and Context sources and configurable TODO-style markers, using verified
locations and the shared picker actions. In a non-Git workspace the
tracked-source scope MUST expose its repository-search fallback.
