---
id: SPC-0037
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0042]
---

# Saved workspace sessions

## Scope

`:layout` opens the session tree. `:layouts` opens the saved sessions
picker, titled **Saved layouts**. The tree groups worktrees visited in the
current workspace session by project.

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
attach worktrees from several projects. The registry holds up to
64 sessions, and a session can track up to 32 attached worktrees.

The tree, saving and attaching need a Git or Jujutsu worktree. They are not
available in a plain folder or with a scripted backend.

## Behaviour

- Use `:save_layout "Release review"` to save a named workspace
  session. A new name saves a separate session that starts with the
  current layout. A name has 1 to 96 bytes and must not be in use. Use
  `:save_layout` to update the active saved session or create an unnamed one.
  Switching saved sessions and normal quit persist the active session.
- Use `:open_layout` to resume the last saved workspace session.
  Supply a name or an ID such as `#4` to open a particular session. The saved sessions
  picker lists recently used sessions first and opens the selected
  session with Enter or a click.
- The tree identifies the active worktree and shows branches and
  available cached task, agent and unread information. Inactive rows
  label cached values as last seen. Use `j` and `k` or the arrows to select a
  row, and `Ctrl-d` and `Ctrl-u` to move by five. Enter or a click toggles a
  project group or opens a checkout. Group expansion and the open tree are
  preserved across resume. At narrow widths the tree takes the full available
  width.
- Visiting or creating a worktree attaches it to the current session.
  Use `:layout_add PATH` within a saved session to attach and
  open another checkout. A relative path starts at the current worktree.
  Select an inactive row and press `x` or `d`, or click **Remove from
  layout**, to remove its membership.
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
removes the entry from this session. The worktree and its review data stay.

A name that is already used, a full registry and an unknown name or ID are
reported, and the current session stays. When a session holds 32 worktrees,
another one still opens but is not attached, and a message says so.
