---
id: SPC-0036
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0041]
---

# Worktree navigation

## Scope

From Review or Explore, open the worktree picker with Leader `v`, `:worktrees` or
the clickable workspace header. Switch to the most recent available worktree other
than the current one with `:previous_worktree`. This command has no default key. A
plain directory has no picker.

## Boundary

The picker uses the linked worktrees that the active Git repository reports, or
the workspaces of a Jujutsu repository. Review state, agent identities and
conversation data remain scoped to their existing worktree stores.

## Behaviour

- Start the picker at the active worktree. It lists recently visited worktrees
  before the rest of the current worktree list. A row has the branch, the folder,
  the state and the known context, and the full path of the selected row stands
  under the list. The state is "here", "here, not committed", "locked" or "folder
  missing". Use `j` and `k` or the arrows to move, and Enter or a click to open.
- `/` or Tab goes to the filter, a fuzzy search by branch name or path, and
  Tab goes back to the list with the filter kept. In the filter every letter is
  text. Esc closes the window from both.
- In the list, `n` creates a worktree, `t` one with a task, `i` one from an issue,
  `u` connects an agent to the selected worktree, `s` sends a task there and `o`
  shows the linked issue of the current worktree. The buttons under the list do
  the same, and an action that is not available is not shown.
- `:worktree` accepts its original Git list number, an absolute path, or
  an unambiguous branch name. Filtering changes row order and keeps the
  original numeric targets. A worktree without its folder says so and does not open.
- On a switch, the reviewer returns to the selected worktree's pinned
  Git base or retained filesystem checkpoint, projected view, source
  position, pane focus and open thread where available. Significant source
  jump history and named marks belong to the same worktree and view bookmark. Agent bindings,
  linked issues and General threads load through the selected worktree's
  existing store.
- The active row shows the known task, bound agent and unread count when
  available. Visits to other worktrees can supply these fields as
  last-seen context. Switching and searching use the existing workspace
  list without scanning every inactive checkout.
- Up to 32 visited worktrees are retained by backend identity. On exit, one local
  SQLite record in the starting checkout's store saves the navigation history.
  Launching again from that checkout reopens the most recent matching worktree in
  the current worktree list. A comparison using the selector `HEAD`, or `@-` in
  Jujutsu, resolves that reference on a new launch. Other saved base selectors and
  checkpoints retain their earlier comparison. Plain folder launches use their
  existing review workflow.

## Failure paths

If the last worktree was removed, launch uses the starting checkout.
If a saved base revision or checkpoint disappeared, the worktree remains
available for Git review. A saved review line outside the current diff
returns to its file header when that file still exists. Unavailable source
reads use the ordinary Explore diagnostic. Reads superseded by another
worktree request cannot publish into the selected workspace.
