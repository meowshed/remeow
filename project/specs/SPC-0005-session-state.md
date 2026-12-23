---
id: SPC-0005
artifact: spec
status: live
revised: 2026-12-23
states: [REQ-0005]
---

# Session storage and iteration snapshots

## Scope

Remeow stores local review state and observed working-tree snapshots. It
provides a storage API for review marks, directives, pins, mutation recovery
and handoff attempts. The headless `state` commands capture, inspect, compare,
pin and prune history. The review viewport and its Tab switch are in
[#6](https://github.com/meowshed/remeow/issues/6) and
[#11](https://github.com/meowshed/remeow/issues/11). The handoff interface and
transport execution are in [#14](https://github.com/meowshed/remeow/issues/14).

## Boundary

Each backend-scoped worktree has a SQLite database under
`$XDG_STATE_HOME/remeow` or `~/.local/state/remeow` on Unix.
Windows can use `%LOCALAPPDATA%/remeow`. Git capture requires Unix.
The database directory is keyed by backend and canonical workspace identity.
The database checks the stored identity, worktree root and SQLite
application/schema versions on open. The initial schema is installed in one
transaction. Concurrent opens retry transient SQLite busy errors within the
database's startup wait budget. The store rejects locations under the worktree
or its backend metadata. Unix database and lock files are private to the
current user.
The bundled runtime uses SQLite 3.54 or later. This includes the fix for
[RUSTSEC-2026-0459](https://rustsec.org/advisories/RUSTSEC-2026-0459).

Multiple named sessions in the same worktree each hold an immutable starting
revision, including an explicit empty baseline. Reopening with a supplied
different revision is an error. The saved revision is provenance. Reopening
an existing session and reading its history require only local database data.

## Behaviour

- State writes persist review order, marks, pins and directives, including
  directive status. Version checks detect commits from another instance.
  SQLite coordinates schema creation and transactions across processes.
- Git snapshots include the selected baseline's known paths for the first
  capture, plus observed HEAD and index paths and nonignored untracked files.
  Later captures combine paths present in the last stored snapshot with
  the current inventory. A deleted file has an explicit absent entry. Regular
  files retain their raw bytes and permission bits, and symlinks retain the
  target bytes without being followed. Submodules and nested repositories are
  opaque entries. Submodule object IDs are recorded when available.
- Capture repeats the working file reads and checks Git inventory and
  filesystem identity. Each read checks the open file and the path it came
  from. A detected edit triggers a bounded retry. This is an observed
  snapshot of the worktree. Independent filesystem writes can still race
  with observation.
- Snapshots and packet records are published in one SQLite transaction when
  a handoff is staged. A packet and its snapshot are available for retry after
  restart. Attempts are independent of immutable packet contents. Completion
  records the transport outcome. The highest successfully completed
  snapshot ID is the previous-iteration baseline. Pending, interrupted and
  failed attempts remain visible without advancing it. A caller can mark an
  abandoned attempt interrupted after confirming its transport has stopped.
- A mutation journal holds references to its retained pre- and post-images.
  The caller holds a lock shared by backends at the same worktree root
  across filesystem writes. Recovery
  acquires the same lock, observes affected paths, and records applied,
  unapplied or needs attention. Mixed or externally edited paths retain the
  recovery images. Recovery classification reads the worktree and updates the
  journal. The TUI exposes this journal as
  [read-only Undo evidence](SPC-0023-reverse-patch.md).
- The default retention budget is 64 snapshots, 400,000 manifest rows and
  512 MiB of unique blob bytes per worktree. Pruning selects the oldest
  eligible snapshot and removes blobs only when no snapshot refers to them.
  Pinned snapshots and snapshots used by pending, delivered or recovery
  records are protected. SQLite can reuse freed pages. Reported usage
  describes live data in the store.

## Failure paths

Git capture defaults to 8 MiB per file, 96 MiB of raw content and 50,000
paths. Budgets include unchanged content. Oversized, unreadable, unsupported
or persistently changing in-scope content returns an error. Capture either
publishes the full supported scope or leaves history as it was. A retention
failure with protected history also rolls back the transaction. SQLite
recovers interrupted transactions on reopen. A recovery record with
unobserved or mixed affected paths needs attention.

## CLI

```sh
remeow state capture --base HEAD
remeow state status
remeow state diff 1
remeow state pin 1
remeow state unpin 1
remeow state prune --snapshots 8
```

`remeow state --session NAME` chooses a named session before the subcommand.
Set capture and retention budgets in `config.star` with
`storage(file_bytes = ..., capture_bytes = ..., capture_paths = ...,
retained_snapshots = ..., manifest_rows = ..., blob_bytes = ...)` inside
`config(...)`. Storage settings follow the usual configuration precedence.
A manual capture creates a snapshot and reports any automatic pruning. `state diff` without an ID shows the
current comparison after a successful handoff or reports the empty state.
The CLI lists path-level changes. The storage API exposes the retained bytes
for future hunk projection.
