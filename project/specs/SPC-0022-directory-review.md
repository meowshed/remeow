---
id: SPC-0022
artifact: spec
status: live
revised: 2026-12-22
states: [REQ-0035]
---

# Plain-directory review

## Scope

Run `remeow --directory PATH`, or use `:open_folder PATH` from the TUI.
Leader `F` opens the path prompt. This explicitly selects filesystem
review, including for a folder inside a larger Git checkout. It opens
the canonical directory as the review root.

## Boundary

The directory owns its local review session and current source. State
lives outside the directory in the same private per-workspace storage as
Git review. A filesystem directory and a Git worktree have distinct
identities even when their paths coincide. The external Starlark
project overlay for a directory is keyed by its canonical path.

The filesystem scanner uses the bounded checkpoint traversal and
scope rules. It records symlinks as links and keeps their targets
outside the scan. Control paths and nested Git metadata are excluded.
The file picker lists regular files without following symlinks.

## Behaviour

Create a checkpoint with Leader `C` or `:checkpoint [NAME]`. Read
source in Explore or use Review to compare disk with the selected
checkpoint. While editing, the filesystem indicator and manual refresh
work independently of Git. The checkpoint picker shows retained
snapshots and the last handoff. Tab moves to another available endpoint
or opens the picker. On reopening a directory, the most recent retained
checkpoint is selected. Its history and context basket are available
for the same directory.

The same editor, thread, agent binding and durable handoff services
operate in an explicitly opened directory. Pass `--directory PATH` to
headless `agent`, `comments`, `handoff`, `state` and adapter commands.
The reference receiver wrapper accepts `REMEOW_DIRECTORY` for this
purpose. A normal handoff records a filesystem checkpoint under the
same directory identity. Use the standard `comments` cursor and
acknowledgement contract.

## Failure paths

Git revision selection, Git worktree actions and Git index operations
are unavailable in the directory view. To compare changes, create or
select a filesystem checkpoint. If the root becomes unavailable,
refresh reports the failure and `:open_folder` can reopen the root
or select a different workspace.
