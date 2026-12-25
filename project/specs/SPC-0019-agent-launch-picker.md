---
id: SPC-0019
artifact: spec
status: live
revised: 2026-12-24
states: [REQ-0032]
---

# New agent session

## Scope

From an existing review worktree, press Leader `n`, run `:new_agent`, or
choose **Start new agent in this checkout** in Agent Status, the dashboard or the
main thread (General). It uses the open checkout and creates no worktree. ReMeow lists the
launch-capable adapters, agents and model choices for that worktree.
Configuration defaults appear first. An agent whose provider chooses the
model appears with **provider default**.

## Boundary

The picker uses the layered Starlark capability catalogue. Preview and
launch use the same validated lifecycle service as the
[headless commands](SPC-0018-agent-integration-lifecycle.md). A launch
request includes the selected worktree, adapter, agent and model. The
provider profile returns a concrete observation scoped to that worktree.

## Behaviour

Use j/k and Enter or click a row to preview. The preview identifies the
worktree, selection, configured profile and current agent, when bound.
Confirm **Launch** to run the approved plan. The ready receipt opens the
normal binding confirmation with the concrete instance identity and previous
binding. Confirm again to use the new instance in the current review session.
Esc before launch returns to the choices. Esc in binding confirmation leaves
the previous binding active.

Creating the session leaves the worktree and iteration checkpoint in place.
Use `S` separately to send a task or review. A provider with an external
session can be attached through `:agent_connect`.

## Failure paths

A missing launcher or invalid provider choice gives an actionable status.
A configuration, worktree or binding change can invalidate a pending launch
preview. A failed launcher returns to the selected option and preserves the
existing binding. Before binding, ReMeow again verifies the previous active
binding. If it changed while the provider started, the newer binding is
preserved.

## Interrupted launch recovery

Before invoking the selected external agent launcher, ReMeow retains a unique
pending attempt in the worktree store. An observed native target is retained
before displaying the binding confirmation. After restart, `:new_agent`
resumes the confirmation for that exact observed agent. An uncertain attempt
requires inspection of the terminal or binding an existing agent. The explicit
`:forget_launch confirm` command permits another launch after inspection; it
only removes the recovery record. Confirming a binding clears the attempt.
