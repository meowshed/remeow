---
id: SPC-0013
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0026]
---

# Review threads

## Scope

One conversation model stores worktree-wide and source-specific discussions.
The store exposes shared operations for the TUI and local integrations.

## Boundary

Thread IDs are stable within the workspace identity. Each worktree has one
General thread. General messages retain their review session, agent binding
and delivery reference when present. Source threads belong to a review
session and keep their original and last confirmed source anchors. A
directive links to one source thread and controls its review decision.

Messages have an ordered ID. Publication allocates a separate ordered
sequence for a specific agent binding. Reviewer read positions are
independent. SQLite write-ahead logging lets a reader see committed
history while a separate process writes.

## Behaviour

- A new directive creates a source thread and a local draft in the same
  transaction. Editing an unpublished directive updates its draft. Changing
  a published instruction adds a new draft and preserves the earlier
  published message. The reviewer resolves or reopens the directive.
- `:comment_history ID` opens the evidence of a thread. The history shows recent
  messages and available source evidence. Escape returns to the
  existing source cursor.
- General retains its history across session and comparison changes.
  A code thread follows its text when the lines move. When the text was
  rewritten or removed, the thread stays at the nearest place in the file.
  The surest sign wins: the lines around it, what is left of the text, the
  symbol it was in, and at last the old line number. The thread then says
  that the code changed and shows the earlier text. The places with the same
  text are offered, and moving the thread confirms a new anchor.
- An agent reads only messages published to its verified binding.
  It can post a General message or reply to a published thread, subject
  to the active binding and worktree check. A reply is published for the
  same binding in the transaction that allocates its message ID. Agent
  operations leave reviewer read positions and directive decisions intact.

## Failure paths

If a document is missing or empty, the thread has no place. It stays readable and keeps
its messages, previous locations and review status. Reattachment changes
the confirmed anchor and retains the original. A writer that exits before
commit leaves the visible history unchanged. Migration creates a thread
and local draft for each earlier stored directive and retains the source
evidence available in the prior record.

A message has a 16 KiB limit. A review session has up to 1,024 threads. The
threads of directives are created above that limit too, because directives have
[their own](SPC-0011-review-directives.md).
