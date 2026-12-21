---
id: SPC-0010
artifact: spec
status: live
revised: 2026-12-21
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

- The status bar shows `FS changed (+N files)` for a known number of
  distinct reported paths. Duplicate notifications for a path share one
  entry. Directory changes, Git metadata and overflow can make the count
  unknown. The displayed generation stays in place until the user refreshes.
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

On watcher failure or loss of events the count becomes unknown. Refresh
reattaches a failed watcher. If the watcher cannot start, the status
line reports that manual refresh is available. Scan errors leave the last
rendered generation in place with a diagnostic. When a selection or
cursor target is ambiguous or missing, the view reports the fallback.
