---
id: SPC-0039
artifact: spec
status: live
revised: 2026-12-22
states: [REQ-0044]
---

# Live worktree status

## Scope

Leader `m` shows unread replies, unacknowledged deliveries, failed handoffs,
observed agent activity and filesystem changes for attached worktrees.
Groups summarize unread replies and current attention requests. The
dashboard shows the same signals in Recent worktrees. Its Needs attention
widget opens Threads for unread replies or Agent Status for an active
attention request. Agent Status offers the configured terminal focus command.
Leader `T` uses that command directly for the current agent.

## Behaviour

- ReMeow samples local state on a background worker every two to three
  seconds when the worker is available. It keeps polling attached worktrees
  while the reviewer is in a different checkout.
- Unread replies and delivery counts come from the worktree store. The
  pending total includes published chat messages and review packets awaiting
  acknowledgement. Failed and interrupted handoffs use the latest recorded
  delivery attempt for the current binding.
- A filesystem monitor reports paths observed since it started or last
  confirmed a scan. The result can carry a count, last path and observation
  time. A file write establishes activity on disk. A successful repository
  refresh updates the review comparison and clears the active monitor's
  count when no changes arrived during the scan.
- Provider hooks can record a status with
  `remeow agent activity BINDING --observed TARGET_FILE --state STATE
  --sequence N --observed-at UNIX_SECONDS --ttl SECONDS`. The optional
  `--detail` carries a short tool label or the reason for an attention request.
  The store verifies the exact binding and checks sequence and observation
  time. An expired report is labeled stale. An absent report is unknown.
  A disconnected or replaced binding loses the previous instance's status.

## Failure paths

A source that cannot be read retains its last inbox observation with a
stale label. Filesystem monitoring can report an unknown count or require
manual refresh. Silence leaves the agent status unknown when there is
no provider event. Permission prompts are handled in the agent terminal.

## Boundary

A custom widget may declare the `status` input documented under
[Workspace dashboard](SPC-0038-workspace-dashboard.md). Its value is an
array of records for active and attached worktrees. A record includes
`path`, a byte-preserving `id`, a `files` observation and an `inbox`
observation. Each observation can be null. The inbox carries unread,
pending, and failed counts, the binding ID, and the optional provider
report with source, expiry and freshness. A refresh preserves the focused
widget row when its identity still matches.

CI results for explicit Git revisions are tracked in
[#49](https://github.com/meowshed/remeow/issues/49).
