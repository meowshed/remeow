# ReMeow roadmap

[Vision](project/vision.md) · [Research #1](https://github.com/meowshed/remeow/issues/1) · [Issues](https://github.com/meowshed/remeow/issues)

The delivery phases follow the review workflow in the vision. Implementation
waves record issue dependencies. Phase 1 uses an existing worktree and a
running agent. Prioritize its prerequisites while the full review loop is
being implemented.

## Current priorities

Use the maintained interactive agent sessions to validate review and workspace
improvements. Schedule additional agent presets after the product backlog.

| Order | Work |
| --- | --- |
| 1 | Stabilize the intermittent review-navigation PTY test [#94](https://github.com/meowshed/remeow/issues/94). |
| 2 | Restore review context when switching worktrees [#51](https://github.com/meowshed/remeow/issues/51), then restore the workspace session and its worktree list [#52](https://github.com/meowshed/remeow/issues/52). |
| 3 | Build the workspace dashboard [#53](https://github.com/meowshed/remeow/issues/53) and surface fresh worktree and agent status there [#54](https://github.com/meowshed/remeow/issues/54). |
| 4 | Show CI evidence for the revision under review [#49](https://github.com/meowshed/remeow/issues/49). Land the shared workflow support [#50](https://github.com/meowshed/remeow/issues/50) required for thread attachments [#56](https://github.com/meowshed/remeow/issues/56). |
| 5 | Verify release readiness [#21](https://github.com/meowshed/remeow/issues/21) once its implementation-wave prerequisites pass. |

Agent setup automation [#58](https://github.com/meowshed/remeow/issues/58)
and the Pi [#88](https://github.com/meowshed/remeow/issues/88), Copilot
[#87](https://github.com/meowshed/remeow/issues/87), and Antigravity CLI
[#89](https://github.com/meowshed/remeow/issues/89) presets follow this product
work.

## Phase 1 exit. Verify an existing agent's work

In an existing Git worktree, bind a running agent to the active review session.
Use Explore, pins, review marks and shared threads to prepare a structured
`S` handoff. Confirm the recipient and payload, deliver it using Starlark,
and let the agent command, plugin or hook fetch the structured review and
reply over the cursor-based CLI. Exercise the same handoff headlessly.
Complete two iterations with a real agent that commits changes. Verify that
**Since checkpoint** shows the net file delta across those commits, that a
changed accepted region returns to review, and that snapshots and replies
remain available after restart. See [the outbox](https://github.com/meowshed/remeow/issues/14)
and [the checkpoint comparison](https://github.com/meowshed/remeow/issues/39).

Verify SQLite write-ahead logging with concurrent TUI and CLI readers and
writers, saved cursors, duplicate retries and interruption before and after
persistence. Rust owns typed execution, async state, deadlines and retry.
Starlark owns routing, formatting and launch plans.

Prototype the integration against Codex and Claude Code before expanding it.
Record which transitions each host can prove, including queue publication,
notification and consumption. Exercise a busy agent, a permission prompt,
an unavailable destination and an ambiguous anchor after an aggressive
source or Markdown rewrite. Preserve pending items and human review decisions
through each case.

## Phase 2 exit. Review and converse in the TUI

Read and send messages in the worktree's single General thread and inline
threads, with unread replies and delivery state. Complete a question and
follow-up from Remeow with the bound agent. Show idle, working, needs attention
or offline when supported by current evidence, and unknown otherwise. Open
the bound terminal through the adapter to see live logs, type terminal input
or handle approvals in the native agent host. See [the TUI conversation](https://github.com/meowshed/remeow/issues/44).

## Phase 3 exit. Start the task and configure destinations

Create or open a Git worktree, bind a running agent or launch one with the
chosen agent and model, and send a task from Remeow. Recover from launch and
delivery failures by retrying the affected step. Repeat checkpoint review in
a plain folder after verifying the Git worktree cycle. Use global, trusted
checked-in and private per-project Starlark settings for agent and model
defaults, routing and editor destinations. Verify detached editor tabs with
real source locations. See [worktree creation and task send](https://github.com/meowshed/remeow/issues/46),
[plain folders](https://github.com/meowshed/remeow/issues/42) and
[editor adapters](https://github.com/meowshed/remeow/issues/47).

## v1 release validation

Provide exact reverse patch previews and recovery evidence. Enable guarded
Reject and Undo when a backend proves write coordination. Deliver explicit
Git staging, responsive unified and split projections,
context/drawer navigation, syntax and LSP, search and explainable risk views.
Provide verified CLI receivers and local presets for Rex, tmux, zellij, file
and clipboard. Exercise the full flow with live worktree changes,
terminal resize, a failed delivery and recovery. Publish measured interaction
and terminal compatibility results through [#21](https://github.com/meowshed/remeow/issues/21).
Use the [release validation specification](project/specs/SPC-0050-release-validation.md)
to record evidence for the candidate revision and compatibility scope.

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
| 2 | MVP | [#22](https://github.com/meowshed/remeow/issues/22) Unify TUI commands, completion, chord hints and mouse actions | [#3](https://github.com/meowshed/remeow/issues/3), [#5](https://github.com/meowshed/remeow/issues/5) |
| 3 | MVP | [#10](https://github.com/meowshed/remeow/issues/10) Browse read-only source and collect task context | [#3](https://github.com/meowshed/remeow/issues/3), [#4](https://github.com/meowshed/remeow/issues/4), [#7](https://github.com/meowshed/remeow/issues/7) |
| 3 | MVP | [#11](https://github.com/meowshed/remeow/issues/11) Refresh changed worktrees without jumping the review viewport | [#6](https://github.com/meowshed/remeow/issues/6), [#7](https://github.com/meowshed/remeow/issues/7) |
| 3 | v1 | [#9](https://github.com/meowshed/remeow/issues/9) Add side-by-side review and semantic auxiliary panes | [#6](https://github.com/meowshed/remeow/issues/6), [#3](https://github.com/meowshed/remeow/issues/3) |
| 3 | v1 | [#25](https://github.com/meowshed/remeow/issues/25) Make version control backends extensible in Starlark | [#4](https://github.com/meowshed/remeow/issues/4), [#5](https://github.com/meowshed/remeow/issues/5), [#8](https://github.com/meowshed/remeow/issues/8) |
| 4 | Phase 1 | [#12](https://github.com/meowshed/remeow/issues/12) Track review directives and decisions across iterations | [#6](https://github.com/meowshed/remeow/issues/6), [#10](https://github.com/meowshed/remeow/issues/10), [#7](https://github.com/meowshed/remeow/issues/7) |
| 4 | v1 | [#13](https://github.com/meowshed/remeow/issues/13) Reject and undo a hunk without losing unrelated changes | [#6](https://github.com/meowshed/remeow/issues/6), [#7](https://github.com/meowshed/remeow/issues/7), [#11](https://github.com/meowshed/remeow/issues/11) |
| 4 | Phase 1 | [#38](https://github.com/meowshed/remeow/issues/38) Bind agent instances to the current worktree review session | [#7](https://github.com/meowshed/remeow/issues/7), [#8](https://github.com/meowshed/remeow/issues/8) |
| 4 | Phase 3 | [#40](https://github.com/meowshed/remeow/issues/40) Layer global and per-project Starlark configuration | [#5](https://github.com/meowshed/remeow/issues/5) |
| 5 | Phase 1 | [#14](https://github.com/meowshed/remeow/issues/14) Connect Send to Agent and the headless CLI to a durable outbox | [#2](https://github.com/meowshed/remeow/issues/2), [#7](https://github.com/meowshed/remeow/issues/7), [#11](https://github.com/meowshed/remeow/issues/11), [#12](https://github.com/meowshed/remeow/issues/12), [#8](https://github.com/meowshed/remeow/issues/8), [#22](https://github.com/meowshed/remeow/issues/22), [#38](https://github.com/meowshed/remeow/issues/38) |
| 5 | v1 | [#16](https://github.com/meowshed/remeow/issues/16) Stage accepted hunks as an explicit Git action | [#13](https://github.com/meowshed/remeow/issues/13), [#12](https://github.com/meowshed/remeow/issues/12) |
| 5 | v1 | [#15](https://github.com/meowshed/remeow/issues/15) Add Tree-sitter highlighting, syntax selections and better anchors | [#10](https://github.com/meowshed/remeow/issues/10), [#12](https://github.com/meowshed/remeow/issues/12), [#11](https://github.com/meowshed/remeow/issues/11) |
| 5 | Phase 1 | [#37](https://github.com/meowshed/remeow/issues/37) Model General and inline review threads | [#7](https://github.com/meowshed/remeow/issues/7), [#10](https://github.com/meowshed/remeow/issues/10), [#12](https://github.com/meowshed/remeow/issues/12) |
| 6 | v1 | [#18](https://github.com/meowshed/remeow/issues/18) Build file, text, directive and symbol pickers with quickfix | [#10](https://github.com/meowshed/remeow/issues/10), [#9](https://github.com/meowshed/remeow/issues/9), [#15](https://github.com/meowshed/remeow/issues/15) |
| 6 | v1 | [#24](https://github.com/meowshed/remeow/issues/24) Review Jujutsu workspaces using native revision semantics | [#4](https://github.com/meowshed/remeow/issues/4), [#7](https://github.com/meowshed/remeow/issues/7), [#11](https://github.com/meowshed/remeow/issues/11), [#13](https://github.com/meowshed/remeow/issues/13), [#14](https://github.com/meowshed/remeow/issues/14) |
| 6 | v1 | [#26](https://github.com/meowshed/remeow/issues/26) Ship a Sapling backend written in Starlark | [#25](https://github.com/meowshed/remeow/issues/25), [#14](https://github.com/meowshed/remeow/issues/14) |
| 6 | Phase 1 | [#36](https://github.com/meowshed/remeow/issues/36) Let agents read and post review comments through the CLI | [#7](https://github.com/meowshed/remeow/issues/7), [#12](https://github.com/meowshed/remeow/issues/12), [#37](https://github.com/meowshed/remeow/issues/37), [#38](https://github.com/meowshed/remeow/issues/38) |
| 7 | v1 | [#17](https://github.com/meowshed/remeow/issues/17) Ship Rex, tmux and zellij presets and CLI receiver wrappers | [#14](https://github.com/meowshed/remeow/issues/14), [#8](https://github.com/meowshed/remeow/issues/8), [#36](https://github.com/meowshed/remeow/issues/36) |
| 7 | Phase 1 | [#39](https://github.com/meowshed/remeow/issues/39) Review filesystem changes since a checkpoint | [#7](https://github.com/meowshed/remeow/issues/7), [#11](https://github.com/meowshed/remeow/issues/11), [#14](https://github.com/meowshed/remeow/issues/14), [#36](https://github.com/meowshed/remeow/issues/36) |
| 7 | v1 | [#19](https://github.com/meowshed/remeow/issues/19) Navigate current code and diagnostics through configured language servers | [#5](https://github.com/meowshed/remeow/issues/5), [#15](https://github.com/meowshed/remeow/issues/15), [#9](https://github.com/meowshed/remeow/issues/9), [#18](https://github.com/meowshed/remeow/issues/18) |
| 8 | Phase 2 | [#44](https://github.com/meowshed/remeow/issues/44) Chat with the bound agent from Remeow | [#8](https://github.com/meowshed/remeow/issues/8), [#14](https://github.com/meowshed/remeow/issues/14), [#36](https://github.com/meowshed/remeow/issues/36), [#37](https://github.com/meowshed/remeow/issues/37), [#38](https://github.com/meowshed/remeow/issues/38), [#39](https://github.com/meowshed/remeow/issues/39) |
| 8 | v1 | [#20](https://github.com/meowshed/remeow/issues/20) Prioritize review using explainable risk tags and reference counts | [#15](https://github.com/meowshed/remeow/issues/15), [#19](https://github.com/meowshed/remeow/issues/19), [#11](https://github.com/meowshed/remeow/issues/11), [#9](https://github.com/meowshed/remeow/issues/9) |
| 9 | Phase 3 | [#41](https://github.com/meowshed/remeow/issues/41) Make agent discovery, launch and routing extensible in Starlark | [#5](https://github.com/meowshed/remeow/issues/5), [#8](https://github.com/meowshed/remeow/issues/8), [#38](https://github.com/meowshed/remeow/issues/38) |
| 9 | Phase 3 | [#42](https://github.com/meowshed/remeow/issues/42) Review plain directories with filesystem checkpoints | [#7](https://github.com/meowshed/remeow/issues/7), [#11](https://github.com/meowshed/remeow/issues/11), [#39](https://github.com/meowshed/remeow/issues/39), [#44](https://github.com/meowshed/remeow/issues/44) |
| 9 | v1 | [#55](https://github.com/meowshed/remeow/issues/55) Protect selected regions and verify changes to reviewed code | [#12](https://github.com/meowshed/remeow/issues/12), [#13](https://github.com/meowshed/remeow/issues/13), [#39](https://github.com/meowshed/remeow/issues/39) |
| 9 | v1 | [#57](https://github.com/meowshed/remeow/issues/57) Review Markdown specifications and code in the same workflow | [#9](https://github.com/meowshed/remeow/issues/9), [#12](https://github.com/meowshed/remeow/issues/12), [#14](https://github.com/meowshed/remeow/issues/14), [#15](https://github.com/meowshed/remeow/issues/15), [#37](https://github.com/meowshed/remeow/issues/37), [#39](https://github.com/meowshed/remeow/issues/39) |
| 10 | Phase 3 | [#43](https://github.com/meowshed/remeow/issues/43) Start an agent session with an agent and model picker | [#38](https://github.com/meowshed/remeow/issues/38), [#40](https://github.com/meowshed/remeow/issues/40), [#41](https://github.com/meowshed/remeow/issues/41) |
| 10 | Phase 3 | [#47](https://github.com/meowshed/remeow/issues/47) Open source locations through Starlark editor adapters | [#10](https://github.com/meowshed/remeow/issues/10), [#11](https://github.com/meowshed/remeow/issues/11), [#40](https://github.com/meowshed/remeow/issues/40), [#41](https://github.com/meowshed/remeow/issues/41) |
| 10 | Follow-up | [#50](https://github.com/meowshed/remeow/issues/50) Make the review cycle embeddable in external development workflows | [#14](https://github.com/meowshed/remeow/issues/14), [#36](https://github.com/meowshed/remeow/issues/36), [#39](https://github.com/meowshed/remeow/issues/39), [#41](https://github.com/meowshed/remeow/issues/41) |
| 10 | Follow-up | [#58](https://github.com/meowshed/remeow/issues/58) Automate agent integration setup with install uninstall and doctor commands | [#17](https://github.com/meowshed/remeow/issues/17), [#36](https://github.com/meowshed/remeow/issues/36), [#40](https://github.com/meowshed/remeow/issues/40), [#41](https://github.com/meowshed/remeow/issues/41) |
| 11 | Phase 3 | [#46](https://github.com/meowshed/remeow/issues/46) Create a worktree and send an agent task from the TUI | [#4](https://github.com/meowshed/remeow/issues/4), [#10](https://github.com/meowshed/remeow/issues/10), [#14](https://github.com/meowshed/remeow/issues/14), [#22](https://github.com/meowshed/remeow/issues/22), [#38](https://github.com/meowshed/remeow/issues/38), [#40](https://github.com/meowshed/remeow/issues/40), [#41](https://github.com/meowshed/remeow/issues/41), [#43](https://github.com/meowshed/remeow/issues/43) |
| 11 | Follow-up | [#56](https://github.com/meowshed/remeow/issues/56) Attach visual artifacts and reports to review threads | [#36](https://github.com/meowshed/remeow/issues/36), [#37](https://github.com/meowshed/remeow/issues/37), [#50](https://github.com/meowshed/remeow/issues/50) |
| 12 | v1 | [#21](https://github.com/meowshed/remeow/issues/21) Validate the embedded workflow, data recovery and release readiness | [#14](https://github.com/meowshed/remeow/issues/14), [#13](https://github.com/meowshed/remeow/issues/13), [#16](https://github.com/meowshed/remeow/issues/16), [#9](https://github.com/meowshed/remeow/issues/9), [#18](https://github.com/meowshed/remeow/issues/18), [#19](https://github.com/meowshed/remeow/issues/19), [#20](https://github.com/meowshed/remeow/issues/20), [#17](https://github.com/meowshed/remeow/issues/17), [#24](https://github.com/meowshed/remeow/issues/24), [#26](https://github.com/meowshed/remeow/issues/26), [#42](https://github.com/meowshed/remeow/issues/42), [#44](https://github.com/meowshed/remeow/issues/44), [#46](https://github.com/meowshed/remeow/issues/46), [#47](https://github.com/meowshed/remeow/issues/47), [#55](https://github.com/meowshed/remeow/issues/55), [#57](https://github.com/meowshed/remeow/issues/57) |

## Product coverage

Later workspace navigation and task integrations are tracked in
[#48](https://github.com/meowshed/remeow/issues/48) through
[#54](https://github.com/meowshed/remeow/issues/54). The release phases use
per-worktree review sessions and the agent status supplied by the active binding.

| Area | Issues |
| --- | --- |
| Open or create a worktree, bind or launch an agent, and send a task | [#4](https://github.com/meowshed/remeow/issues/4), [#38](https://github.com/meowshed/remeow/issues/38), [#43](https://github.com/meowshed/remeow/issues/43), [#46](https://github.com/meowshed/remeow/issues/46) |
| Select a GitHub issue and create or open its linked worktree | [#48](https://github.com/meowshed/remeow/issues/48) |
| Maintained provider presets for OpenCode, Codex CLI, GitHub Copilot CLI, Pi and Antigravity CLI | [#85](https://github.com/meowshed/remeow/issues/85), [#86](https://github.com/meowshed/remeow/issues/86), [#87](https://github.com/meowshed/remeow/issues/87), [#88](https://github.com/meowshed/remeow/issues/88), [#89](https://github.com/meowshed/remeow/issues/89) |
| General and inline threads, cursor-based agent CLI and structured chat/review delivery | [#37](https://github.com/meowshed/remeow/issues/37), [#36](https://github.com/meowshed/remeow/issues/36), [#44](https://github.com/meowshed/remeow/issues/44) |
| Markdown specifications, agreements on reviewed regions and visual evidence | [#55](https://github.com/meowshed/remeow/issues/55), [#56](https://github.com/meowshed/remeow/issues/56), [#57](https://github.com/meowshed/remeow/issues/57) |
| VCS comparisons and filesystem checkpoint review in worktrees and plain folders | [#4](https://github.com/meowshed/remeow/issues/4), [#39](https://github.com/meowshed/remeow/issues/39), [#42](https://github.com/meowshed/remeow/issues/42) |
| Starlark configuration layers, agent integration and external editor destinations | [#40](https://github.com/meowshed/remeow/issues/40), [#41](https://github.com/meowshed/remeow/issues/41), [#47](https://github.com/meowshed/remeow/issues/47) |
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

## Release candidate 0.1.0-alpha

The initial release candidate follows the
[compatibility gate](project/specs/SPC-0050-release-validation.md) and
[readiness audit](https://github.com/meowshed/remeow/issues/125).

| Work | Issue |
| --- | --- |
| Notify the bound session and verify exact General pickup | [#128](https://github.com/meowshed/remeow/issues/128), [#139](https://github.com/meowshed/remeow/issues/139) |
| Keep workbench feedback current during the first review | [#140](https://github.com/meowshed/remeow/issues/140) |
| Build and verify Linux x86_64 and macOS ARM64 candidates | [#126](https://github.com/meowshed/remeow/issues/126) |
| Verify Linux candidate startup on Ubuntu 22.04 | [#151](https://github.com/meowshed/remeow/issues/151) |
| Walk through the first review from an installed candidate | [#127](https://github.com/meowshed/remeow/issues/127) |
| Inventory upstream dependency notices | [#136](https://github.com/meowshed/remeow/issues/136) |
| Record approved distribution terms and review notices before public publication | [#129](https://github.com/meowshed/remeow/issues/129) |
