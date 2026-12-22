---
id: SPC-0037
artifact: spec
status: live
revised: 2026-12-22
states: [REQ-0042]
---

# Saved workspace sessions

## Scope

Leader `m` or `:workspace_tree` opens the session tree. Leader `J` or
`:workspace_sessions` opens the saved sessions picker. The tree groups
worktrees visited in the current workspace session by Git project.

## Boundary

A saved session has a stable local ID, an optional name, an active
checkout and independent membership and layout. Its manifest also
holds the [navigation bookmarks](SPC-0036-worktree-navigation.md) for
its worktrees. It references their existing TUI review session. The
review decisions, linked tasks, messages and bindings remain in the
worktree stores. Resuming a workspace session opens an existing review
workspace and displays the saved agent binding when available.

The SQLite registry is in the starting checkout's local ReMeow store.
Open ReMeow from that checkout to find the registry again. A session can
attach Git worktrees from several projects. The registry holds up to
64 sessions, and a session can track up to 32 attached worktrees.

## Behaviour

- Use `:save_workspace "Release review"` to save a named workspace
  session. A new name saves a separate session that starts with the
  current layout. Use `:save_workspace` to update the active saved
  session or create an unnamed one. Switching saved sessions and
  normal quit persist the active session.
- Use `:resume_workspace` to resume the last saved workspace session.
  Supply a name or ID to open a particular session. The saved sessions
  picker lists recently used sessions first and opens the selected
  session with Enter or a click.
- The tree identifies the active worktree and shows branches and
  available cached task, agent and unread information. Inactive rows
  label cached values as last seen. Use `j` and `k` to select a row.
  Enter or a click toggles a project group or opens a checkout. Group
  expansion and the open tree are preserved across resume. At narrow
  widths the tree takes the full available width.
- Visiting or creating a worktree attaches it to the current session.
  Use `:workspace_attach PATH` within a saved session to attach and
  open another Git checkout. Select an inactive row and press `d` or
  click the detach action to remove its membership.
- Resume observes the active checkout and restores its review state.
  Other checkouts are listed using saved details, with a lightweight
  path check for unavailable entries. Their source and comparison data
  are loaded on demand.

## Failure paths

When a selected checkout is missing, resume tries an available attached
checkout in recent order. Missing members stay visible in the tree. If
Git moved the worktree and kept its identity, attach its new path to
relink the member. If every saved checkout is unavailable, the tree
opens for repair while the existing review stays available. Detaching
removes the entry from this session.
