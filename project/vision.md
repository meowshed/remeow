---
id: vision
artifact: vision
status: live
revised: 2026-12-23
---

# ReMeow

ReMeow is a local, Vim-like terminal workbench for reviewing changes made by
coding agents. It shows what changed since the last handoff, keeps discussion
beside the code, and lets the reviewer decide what to accept and what to send
back. That matters when an agent can produce changes faster than a reviewer
can inspect them. Agents, models, terminal hosts and editors are replaceable through
Starlark and the headless CLI. Threads, snapshots and review decisions survive
those changes. The command is `remeow`.

## Who it is for

Developers who delegate changes to coding agents and still own the code,
specifications and review decisions. The TUI fits a terminal workflow in which
the reviewer moves among projects, code, diffs and an external editor.

## Phase 1. Review with a running agent

Open an existing Git worktree. Read the code in Explore, pin files or source
ranges, and record feedback in shared review threads. Bind a concrete running
agent instance to the current review session. A structured handoff through
`S` previews that recipient, the review directives and pinned context.
Accept records the bytes the reviewer inspected. Changed bytes return to
review. The reviewer resolves a directive after verifying the result.
Confirmation records a filesystem checkpoint and an outbox item. A configured
agent command, plugin or hook receives a delivery reference and can fetch the
structured payload through the CLI. The outbox records queue publication,
notification and acknowledgement separately. A queued item remains available
when the agent is busy or its state is unknown.

The agent discovers published threads, reads changes after a saved cursor,
and posts replies or new inline comments via the comments CLI. A cursor can
resume across process restarts. Stable thread and message IDs keep replies
attached to the right conversation and make retries safe. The workspace,
review session and binding limit what an agent can read and where it can reply.

A VCS comparison shows changes against a chosen native revision. A filesystem
comparison shows net additions, edits and deletions between two observed sets
of working-file contents. The earlier endpoint can be a manual checkpoint or
the last published handoff. The delta still shows the net edits when the
agent commits them or updates the index.
Prove this phase with two review and reply iterations using a real agent that
commits changes. Confirm that the checkpoint diff still shows those edits.

## Phase 2. Converse in ReMeow

Each worktree has one durable **General** thread for task context, questions
and progress. It follows the worktree across review sessions, base changes and
restarts. An inline thread follows a source location in Explore or Review.
It holds questions, replies and review directives alongside the affected code.
An ambiguous location remains visible for the reviewer to reattach. Read and
write both kinds of thread in ReMeow, see unread replies, and retry failed
messages. Ordinary chat leaves the review checkpoint intact.
A native notification carries a delivery ID. The agent can read an exact
notified message with the CLI while keeping its history cursor.

Show the bound agent's status as idle, working, needs attention or offline
when the integration supplies fresh evidence for that instance. Otherwise show
unknown. Filesystem activity has a separate indicator.
**Open agent terminal** uses an adapter to bring up the bound session in its
native host. Live logs, terminal input and approvals stay in that host.

## Phase 3. Start work in ReMeow

Create a linked Git worktree from a chosen base, branch and checkout path or
use one already open. Start from a GitHub issue to link its task context
to the new checkout. Choose the integration, agent and model to open a
normal interactive agent session in the configured terminal host. Bind the
review to that concrete instance or to an existing interactive session.
A task preview shows the worktree, recipient, goal and context.
The combined flow creates the checkout, launches or binds the agent, and sends
the task. If a step fails, the reviewer can resume with the checkout and all
completed steps still available.

After the Git worktree loop works, open a plain project folder and use the
same filesystem checkpoints, Explore, pins, threads and configured handoff.
Checkpoints use a bounded, visible file scope and report exclusions. They show
net changes, including edits made by the reviewer in a shared worktree.

## Quality goals

The terminal UI, headless CLI and adapter processes share a durable protocol.
General and anchored threads carry messages, advancing cursors expose new
changes, and structured handoffs refer to disk snapshots and review decisions.
Each tool can operate on those records through its own interface.
The CLI is the integration contract for agents, wrappers and hooks.
A user-local service shares filesystem observations and approved language
servers across simultaneously running TUI clients. Each reviewer retains its
own caret, layout, navigation and request state. Named views preserve
independent reading positions across restarts.

Starlark selects recipients, formats payloads, and plans routing and launch for
Rex, tmux and other hosts. Rust executes typed plans and owns asynchronous state,
timeouts and retries. The same configuration covers editor tabs and panes,
VCS adapters, themes, keymaps and language servers. Reviewers can set personal
defaults globally, share trusted project settings in the repository, and keep
private per-project overrides outside it. Linked worktrees share the external
project configuration. Built-in defaults come first and CLI overrides come last.

Threads, read cursors and delivery records live in SQLite. They survive a
restart with their worktree and session identities intact. Verify write-ahead
logging with the TUI and CLI running concurrently, including retries and
interruption around writes and delivery. A receipt records what the host
confirmed and an uncertain result remains visible for recovery.

Named commands are shared by key bindings, the command prompt, and relevant
pointer actions. Completion and hints for every active chord make actions
discoverable. Review opens a continuous unified stream. Side-by-side and risk
views keep the same logical source position. On larger diffs, a summary of
changed contracts and risks links back to the evidence and the full diff.
An explicit Protect action adds a preservation instruction to later handoffs
and flags verified changes to the selected region for the reviewer.
Explore stays read-only. Source panes share a Vim-style block caret,
character, line and rectangular Visual selections, and labelled Flash jumps.
LSP navigation targets the symbol beneath the caret when a configured server
is available. The external editor opens the precise working source location in
the foreground or in the configured tab or pane.

Specifications and ADRs use the same review loop. Read Markdown sections,
attach a thread to a passage, and pin the agreed text for implementation.
Open the spec beside its code diff to verify the result. A thread with an
ambiguous anchor preserves its excerpt and offers explicit reattachment.
Agents can link review evidence such as test reports and screenshots for
opening in an appropriate external viewer.

## What it will not do

The local scope covers worktree setup for an agent task, conversation and
review before push. Source edits go through the external editor. Dedicated
VCS tools handle history and hosted pull-request operations. The agent's
native host handles terminal sessions and approvals.

## Risks

Delivery reliability depends on what the receiver actually confirms.
Reattachment depends on evidence that survives a rewrite. Large projects may
need a narrower checkpoint inventory to keep capture responsive. Test these
assumptions with real agent versions, deliberate
rewrites and mixed edits before expanding automation. Measure input latency
under tool and filesystem activity.

[Roadmap](../roadmap.md) · [Initial product and technical research](https://github.com/meowshed/remeow/issues/1)
