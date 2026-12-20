# Remeow roadmap

[Vision](project/vision.md) · [Research #1](https://github.com/meowshed/remeow/issues/1) · [Issues](https://github.com/meowshed/remeow/issues)

The first result is a local review loop that other tools can embed. GitHub
Features hold the decisions, UX, implementation and detailed acceptance
criteria. Waves below derive from blockers and can overlap as work becomes ready.

## MVP exit

From an existing Git worktree, use the TUI to read code, pin a selection, mark a
hunk as reviewed, and attach a directive. Inspect exactly what will be sent and
to which receiver. Deliver it through a user-authored Starlark adapter without
rebuilding Remeow. Run the same handoff from a headless CLI. After an external
edit and a restart, find the directive and compare the new tree to the last
successful handoff. Demonstrate a scripted receiver and a Rex smoke run in
[#8](https://github.com/meowshed/remeow/issues/8) and [#14](https://github.com/meowshed/remeow/issues/14). Use Starlark to change the theme,
Leader, pointer behavior and language-server configuration. The client for
live language-server features follows during v1. Git is the first provider of
the shared version control contract, with backend-scoped workspace identity
and explicit capabilities from [#4](https://github.com/meowshed/remeow/issues/4).

## v1 exit

Support guarded Reject and Undo where a backend passes the write conformance
suite, explicit Git staging, responsive unified and split
projections, context/drawer navigation, syntax and LSP, search and explainable
risk signals. Provide verified local transports for Rex, tmux, zellij, file,
clipboard and MCP pull. Exercise the full flow with live worktree changes,
terminal resize, a failed delivery and recovery. Publish measured interaction
and terminal compatibility results through [#21](https://github.com/meowshed/remeow/issues/21).

Support Git and [Jujutsu](https://github.com/meowshed/remeow/issues/24) with
native backends and [Sapling](https://github.com/meowshed/remeow/issues/26) as a
reference [Starlark backend](https://github.com/meowshed/remeow/issues/25).
Exercise comparison, review, snapshot and handoff on all three. Staging is a
Git capability. Additional systems can be integrated through the same provider
contract. Mercurial is a candidate for another provider.

## Implementation waves

| Wave | Target | Feature | Blocked by |
| --- | --- | --- | --- |
| 1 | MVP | [#3](https://github.com/meowshed/remeow/issues/3) Build the Rust terminal runtime and bounded worker loop | — |
| 1 | MVP | [#4](https://github.com/meowshed/remeow/issues/4) Define the version control backend contract and ship Git | — |
| 1 | MVP | [#5](https://github.com/meowshed/remeow/issues/5) Configure Remeow, themes and language servers in Starlark | — |
| 1 | MVP | [#2](https://github.com/meowshed/remeow/issues/2) Define a portable review packet and interchange format | — |
| 2 | MVP | [#7](https://github.com/meowshed/remeow/issues/7) Persist sessions, iteration snapshots and recoverable operations | [#4](https://github.com/meowshed/remeow/issues/4) |
| 2 | MVP | [#6](https://github.com/meowshed/remeow/issues/6) Review a continuous unified diff with a stable logical cursor | [#3](https://github.com/meowshed/remeow/issues/3), [#4](https://github.com/meowshed/remeow/issues/4) |
| 2 | MVP | [#8](https://github.com/meowshed/remeow/issues/8) Implement Starlark adapters with recipient selection and delivery plans | [#5](https://github.com/meowshed/remeow/issues/5), [#2](https://github.com/meowshed/remeow/issues/2) |
| 2 | MVP | [#22](https://github.com/meowshed/remeow/issues/22) Design Neovim-style Leader hints and ergonomic mouse interaction | [#3](https://github.com/meowshed/remeow/issues/3), [#5](https://github.com/meowshed/remeow/issues/5) |
| 3 | MVP | [#10](https://github.com/meowshed/remeow/issues/10) Browse read-only source and collect task context | [#3](https://github.com/meowshed/remeow/issues/3), [#4](https://github.com/meowshed/remeow/issues/4), [#7](https://github.com/meowshed/remeow/issues/7) |
| 3 | MVP | [#11](https://github.com/meowshed/remeow/issues/11) Refresh changed worktrees without jumping the review viewport | [#6](https://github.com/meowshed/remeow/issues/6), [#7](https://github.com/meowshed/remeow/issues/7) |
| 3 | v1 | [#9](https://github.com/meowshed/remeow/issues/9) Add side-by-side review and semantic auxiliary panes | [#6](https://github.com/meowshed/remeow/issues/6), [#3](https://github.com/meowshed/remeow/issues/3) |
| 3 | v1 | [#25](https://github.com/meowshed/remeow/issues/25) Make version control backends extensible in Starlark | [#4](https://github.com/meowshed/remeow/issues/4), [#5](https://github.com/meowshed/remeow/issues/5), [#8](https://github.com/meowshed/remeow/issues/8) |
| 4 | MVP | [#12](https://github.com/meowshed/remeow/issues/12) Track review directives and decisions across iterations | [#6](https://github.com/meowshed/remeow/issues/6), [#10](https://github.com/meowshed/remeow/issues/10), [#7](https://github.com/meowshed/remeow/issues/7) |
| 4 | v1 | [#13](https://github.com/meowshed/remeow/issues/13) Reject and undo a hunk without losing unrelated changes | [#6](https://github.com/meowshed/remeow/issues/6), [#7](https://github.com/meowshed/remeow/issues/7), [#11](https://github.com/meowshed/remeow/issues/11) |
| 5 | MVP | [#14](https://github.com/meowshed/remeow/issues/14) Connect Send to Agent and the headless CLI to a durable outbox | [#2](https://github.com/meowshed/remeow/issues/2), [#7](https://github.com/meowshed/remeow/issues/7), [#11](https://github.com/meowshed/remeow/issues/11), [#12](https://github.com/meowshed/remeow/issues/12), [#8](https://github.com/meowshed/remeow/issues/8), [#22](https://github.com/meowshed/remeow/issues/22) |
| 5 | v1 | [#16](https://github.com/meowshed/remeow/issues/16) Stage accepted hunks as an explicit Git action | [#13](https://github.com/meowshed/remeow/issues/13), [#12](https://github.com/meowshed/remeow/issues/12) |
| 5 | v1 | [#15](https://github.com/meowshed/remeow/issues/15) Add Tree-sitter highlighting, syntax selections and better anchors | [#10](https://github.com/meowshed/remeow/issues/10), [#12](https://github.com/meowshed/remeow/issues/12), [#11](https://github.com/meowshed/remeow/issues/11) |
| 6 | v1 | [#18](https://github.com/meowshed/remeow/issues/18) Build file, text, directive and symbol pickers with quickfix | [#10](https://github.com/meowshed/remeow/issues/10), [#9](https://github.com/meowshed/remeow/issues/9), [#15](https://github.com/meowshed/remeow/issues/15) |
| 6 | v1 | [#17](https://github.com/meowshed/remeow/issues/17) Ship interoperable Rex, tmux, zellij and MCP adapters | [#14](https://github.com/meowshed/remeow/issues/14), [#8](https://github.com/meowshed/remeow/issues/8) |
| 6 | v1 | [#24](https://github.com/meowshed/remeow/issues/24) Review Jujutsu workspaces using native revision semantics | [#4](https://github.com/meowshed/remeow/issues/4), [#7](https://github.com/meowshed/remeow/issues/7), [#11](https://github.com/meowshed/remeow/issues/11), [#13](https://github.com/meowshed/remeow/issues/13), [#14](https://github.com/meowshed/remeow/issues/14) |
| 6 | v1 | [#26](https://github.com/meowshed/remeow/issues/26) Ship a Sapling backend written in Starlark | [#25](https://github.com/meowshed/remeow/issues/25), [#14](https://github.com/meowshed/remeow/issues/14) |
| 7 | v1 | [#19](https://github.com/meowshed/remeow/issues/19) Navigate current code and diagnostics through configured language servers | [#5](https://github.com/meowshed/remeow/issues/5), [#15](https://github.com/meowshed/remeow/issues/15), [#9](https://github.com/meowshed/remeow/issues/9), [#18](https://github.com/meowshed/remeow/issues/18) |
| 8 | v1 | [#20](https://github.com/meowshed/remeow/issues/20) Prioritize review using explainable risk tags and reference counts | [#15](https://github.com/meowshed/remeow/issues/15), [#19](https://github.com/meowshed/remeow/issues/19), [#11](https://github.com/meowshed/remeow/issues/11), [#9](https://github.com/meowshed/remeow/issues/9) |
| 9 | v1 | [#21](https://github.com/meowshed/remeow/issues/21) Validate the embedded workflow, data recovery and release readiness | [#14](https://github.com/meowshed/remeow/issues/14), [#13](https://github.com/meowshed/remeow/issues/13), [#16](https://github.com/meowshed/remeow/issues/16), [#9](https://github.com/meowshed/remeow/issues/9), [#18](https://github.com/meowshed/remeow/issues/18), [#19](https://github.com/meowshed/remeow/issues/19), [#20](https://github.com/meowshed/remeow/issues/20), [#17](https://github.com/meowshed/remeow/issues/17), [#24](https://github.com/meowshed/remeow/issues/24), [#26](https://github.com/meowshed/remeow/issues/26) |

## Coverage of the original brief

| Area | Issues |
| --- | --- |
| Worktree/base selection, atomic local state, snapshots and iteration comparison | [#4](https://github.com/meowshed/remeow/issues/4), [#7](https://github.com/meowshed/remeow/issues/7), [#14](https://github.com/meowshed/remeow/issues/14), [#11](https://github.com/meowshed/remeow/issues/11) |
| Review stream, file filter, cursor, Accept/Reject/Undo, stage, folds and layout | [#6](https://github.com/meowshed/remeow/issues/6), [#12](https://github.com/meowshed/remeow/issues/12), [#13](https://github.com/meowshed/remeow/issues/13), [#16](https://github.com/meowshed/remeow/issues/16), [#9](https://github.com/meowshed/remeow/issues/9) |
| Explore, editor escape, jump list, pins, sticky context and directive history | [#10](https://github.com/meowshed/remeow/issues/10), [#12](https://github.com/meowshed/remeow/issues/12), [#15](https://github.com/meowshed/remeow/issues/15), [#9](https://github.com/meowshed/remeow/issues/9) |
| Picker previews, live grep scopes, symbols, diagnostics and references | [#18](https://github.com/meowshed/remeow/issues/18), [#19](https://github.com/meowshed/remeow/issues/19) |
| Weakened tests, swallowed errors, API surface, blast radius and untracked evidence | [#20](https://github.com/meowshed/remeow/issues/20) |
| Handoff preview, portable packet, adapters, delivery and retry semantics | [#2](https://github.com/meowshed/remeow/issues/2), [#8](https://github.com/meowshed/remeow/issues/8), [#14](https://github.com/meowshed/remeow/issues/14), [#17](https://github.com/meowshed/remeow/issues/17) |
| Runtime isolation, Starlark configuration with themes and LSP, Leader and mouse | [#3](https://github.com/meowshed/remeow/issues/3), [#5](https://github.com/meowshed/remeow/issues/5), [#22](https://github.com/meowshed/remeow/issues/22), [#21](https://github.com/meowshed/remeow/issues/21) |
| Native Git and Jujutsu backends, Starlark VCS extension API and Sapling reference backend | [#4](https://github.com/meowshed/remeow/issues/4), [#24](https://github.com/meowshed/remeow/issues/24), [#25](https://github.com/meowshed/remeow/issues/25), [#26](https://github.com/meowshed/remeow/issues/26) |

The initial assumptions about timing, risk precision, target discovery and
usability remain hypotheses until the corresponding fixtures or product trial run.
