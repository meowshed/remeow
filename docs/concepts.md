# Review and delivery state

## Source and comparison identities

ReMeow observes file contents and exact immutable VCS revisions. Review
projection, syntax highlighting, Markdown formatting, word emphasis and
risk filters all preserve the raw source coordinate. The base is a resolved
revision. The live target is the observed disk; historical targets are
immutable revisions. The Git index is a separate observation used for staging.

A filesystem checkpoint records included file bytes at a review boundary.
The checkpoint comparison detects changes across commits and amendments,
including new and deleted files. In a shared worktree, disk changes can come
from you, the agent or another process. A snapshot identifies the changed
bytes and iteration boundary; agent attribution requires separate evidence.
Ignore rules, scope limits and unsupported files are shown as separate
coverage information. A stale indicator calls for a refresh before mutation
or another review outcome.

## Review decisions

A reviewed hunk or file records inspected source bytes. A newly modified
accepted hunk requires another decision. A thread can be open or resolved
independently of that approval. Staging is a separate Git operation; an
outcome records a local review round and does not commit or push.

Risk labels are explainable hints derived from available source evidence.
A clean structural summary provides no guarantee of correctness. Expand
all source and inspect affected tests and contracts as appropriate.
Exact relocation evidence identifies unique identical blocks within bounded
analysis. Ambiguity and skipped analysis remain visible.

## Threads and deliveries

General belongs to the worktree review session. A code thread has a stable
ID, original source excerpt and source identity, a sequence of messages,
and resolution controlled by the reviewer. After an ambiguous rewrite it
may require reattachment. The original source evidence and the conversation
remain available. Agent and reviewer unread cursors are independent.

A handoff is a durable packet with a recipient binding and checkpoint. The
queue, notification, agent acknowledgement and review resolution represent
separate transitions. A successful notification indicates that the configured
adapter requested pickup. Acknowledgement requires the exact receiver to
consume that item. If the agent is busy or unavailable, ordinary conversation
and review packets remain queued for that recipient. Inspect activity and
focus the native terminal for permission prompts. Retry a request with the
same ID and input to prevent duplicate messages.

## Local agent and reviewer integration

The [configuration reference](configuration.md) explains how Starlark
registers supported agent and terminal profiles. Headless `remeow comments`,
`remeow handoff`, `remeow agent`, and `remeow state` share the durable state
with the running TUI. A receiver must supply its verified agent target and
worktree scope. The service daemon shares native watchers and LSP connections;
SQLite stores source snapshots, messages, review state and view bookmarks.
