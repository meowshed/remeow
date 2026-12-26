---
id: SPC-0010
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0011]
---

# Worktree invalidation and refresh

## Scope

The Git worktree watcher reports filesystem changes while Review and
Explore remain usable. Manual refresh reads the selected worktree and
publishes a new comparison generation.

## Boundary

Notify observes worktree files and local Git metadata used for comparison
and discovery. Git metadata includes HEAD, the index, refs, configuration,
and per-worktree metadata. Filesystem signals indicate that a view may be
stale. The Git comparison still reads current inputs before reuse of any
cached diff. Unchanged comparisons reuse per-file diff projections within
the current review line budget.

## Behaviour

- The message line shows `N files changed on disk.` with a **Refresh** button for
  a known number of distinct reported paths, up to 256. Duplicate notifications
  for a path share one entry. Directory changes, Git settings and overflow can
  make the count unknown, and the line then says `Files changed on disk.` The
  displayed generation stays in place until the user refreshes.
- Another branch, commit or index content shows `Git has another commit or other
staged changes.` with the same button. A new time stamp in the index, other
  branches, a fetch and other worktrees do not ask, because the review stays the
  same. The worktree list reads them again when it opens.
- Native watch paths are registered as a batch, and the inventory is checked again
  after registration. On macOS, filesystem event hints request a rate-limited
  metadata reconciliation of the reviewable source inventory, watched directory
  identities, and Git control metadata. A periodic check also detects disk changes
  if FSEvents delays or omits notifications. The minimum quiet sampling interval
  is one second and increases with the time spent scanning. A hint may request an
  earlier scan, after at least 100 ms or eight times the length of the last scan.
  This avoids treating older queued events as new edits and avoids traversing
  ignored build outputs. A reported loss of events still invalidates the watch.
  Scripted providers use the native events only.
- A start shows the changed files of the last run at once and says that it is
  checking them. Only a worktree that already has saved state keeps this list, as
  `changes.json` beside its database. The list is for the Git comparison of the
  live files with a base and holds at most the first 20,000 files. A missing or
  damaged list is ignored.
- A comparison starts only when the worktree is watched, so that no write is
  missed. With automatic backend selection and no `--directory`, the program
  starts the watch together with itself, while it reads the settings. A watch of
  another worktree than the chosen one is dropped.
- The first read of a Git worktree shows the list of changed files before it reads
  their contents, with the number of files and whether each one is new, deleted or
  changed. A few of them may turn out to be unchanged. A file that is chosen in
  the file list opens when the review is there. Nothing in this list can be
  accepted or sent.
- `r` or `:refresh` rereads the worktree against its pinned base. The
  existing view stays visible while the read runs. The latest request
  publishes its result for the selected worktree. The review viewport
  retains focus, cursor, screen row, folds and marks wherever their
  targets still match. A selection keeps its range when both endpoints
  and their side can be restored. An exact, unique content match can
  follow a moved file.
- A notification received after a scan starts keeps the stale indicator
  visible after the swap. A subsequent refresh can clear it if the read
  completes without another invalidation. Returning from the external
  editor follows the same refresh flow and rereads the active source.

## Failure paths

On watcher failure or loss of events the count becomes unknown. Refresh reattaches
a failed watcher. If the watcher cannot start, the message line says
`Changes on disk are not watched.` with a **Refresh** button. If macOS metadata reconciliation
cannot initialize, the native watcher remains available. Scan errors leave the
last rendered generation in place with a diagnostic. When a selection or cursor
target is ambiguous or missing, the view reports the fallback.
