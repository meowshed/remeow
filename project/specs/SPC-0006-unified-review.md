---
id: SPC-0006
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0006, REQ-0067, REQ-0068]
---

# Unified review stream

## Scope

When a Git worktree opens, the main pane presents a continuous unified
comparison from the selected base to the working tree. The [top line](SPC-0064-tui-design-system.md)
shows the workspace and the title of the pane shows the active path and the base. The default order is by path. The review
model has a priority slot for [#20](https://github.com/meowshed/remeow/issues/20).
The stream also has a [paired projection](SPC-0025-review-panes.md).

## Boundary

A repository read prepares one immutable generation of file, hunk and source
line identities away from the terminal loop. Hunk identities include the raw
old and new content, context and ranges. Added lines use the current side,
removed lines use the base side, and unchanged context has both line numbers.
The viewport has a separate row projection. It indexes file and hunk blocks
and formats only visible rows. Folding and filtering change that projection.

The diff uses a line histogram algorithm with three lines of nearby context.
It preserves line endings and distinguishes an unterminated final line.
The narrow gutter keeps the addition or deletion marker and one side's line
number. The wider gutter shows both numbers when applicable. Tabs expand for
display and control characters are escaped. Additions and deletions have
Starlark theme roles `diff_added` and `diff_removed`.

## Source viewport

Each source pane keeps a horizontal scroll position, with separate positions
for base and current review sides. Moving the caret within the configured
margin preserves the offset; explicit `zh` and `zl` scroll one cell. The
`‹` and `›` markers identify clipped source at either edge. `zw` toggles soft
wrap, `zn` toggles relative line numbers, `zz` recenters the logical row,
and `Ctrl-y` / `Ctrl-e` scroll the viewport vertically. The selected line
keeps its absolute number in relative mode. A wide message line shows the current
one-based line and terminal column; `reading.position` controls the indicator.

Wrapped display rows share the original source row identity. Their starting
terminal columns are calculated at grapheme boundaries with the same tab
and escaped-control cell widths used by caret and selection. Hit testing
uses the same continuation rows and coordinates as rendering. In paired
review the two sides wrap independently and shorter segments leave empty
space until the next logical row. Wrapper rows do not create additional
hunks or change stored review decisions. A long selected line remains
visible at the caret's segment. The default projection is unwrapped.

## Hidden source context

Omitted unchanged source between, before and after the original hunks has a
selectable gap row with a hidden-line count. `zo` reveals up to twenty more
lines from its neighboring changes, `zO` reveals the complete gap, `zc`
collapses it and `za` toggles its expansion. Leading and trailing ranges
are counted in the projection without allocating a row per hidden line.
Risk-filtered and collapsed files omit the gap rows until their regular
projection is visible again. Expanded context has both source coordinates
and supports source reading, caret movement, selection and annotations.
It is independent of the original hunk fingerprints, acceptance, staging
and reverse patches. `:review_source` opens the full selected endpoint in the
Context pane at the current source coordinate. An unchanged source revision
retains its expanded ranges on refresh; changed context falls back to the
file header when identity is uncertain. Binary and unavailable sources do
not create text gaps.

## Behaviour

| Keys                | Command                                                   | Action                                                                             |
| ------------------- | --------------------------------------------------------- | ---------------------------------------------------------------------------------- |
| `j` / `k`           | `:review_down` / `:review_up`                             | Move by a visible row                                                              |
| `Ctrl-d` / `Ctrl-u` | `:review_half_down` / `:review_half_up`                   | Move by half a viewport                                                            |
| `gg` / `G`          | `:review_first` / `:review_last`                          | Go to the first or last visible row                                                |
| `]c` / `[c`         | `:review_next_change` / `:review_previous_change`         | Jump between visible changes                                                       |
| `]u` / `[u`         | `:review_next_unreviewed` / `:review_previous_unreviewed` | Jump between unreviewed changes                                                    |
| All actions         | `:review_file_scope`                                      | Toggle between all files and the current file                                      |
| Leader `b`          | `:side_by_side`                                           | Toggle between unified and side-by-side                                            |
| `za`                | `:review_toggle_fold`                                     | Toggle the active file or hunk fold                                                |
| `zm` / `zR`         | `:review_fold_all` / `:review_unfold_all`                 | Collapse or expand the stream                                                      |
| `a` / `A`           | `:review_accept_change` / `:review_accept_file`           | Accept and hide the hunk or file                                                   |
| `x`                 | `:ask_revert`                                             | Write a [directive](SPC-0011-review-directives.md) that asks to revert the hunk    |
|                     | `:reject`                                                 | Show a [reverse patch](SPC-0023-reverse-patch.md) for the hunk                     |
| `u`                 | `:undo`                                                   | Take back the last accept, resolution, unpin or discarded draft                    |
|                     | `:undo_reject`                                            | Inspect recorded local recovery evidence                                           |
| `Alt-s`             | `:stage_accepted`                                         | Preview an [explicit Git stage](SPC-0026-accepted-staging.md) of the accepted hunk |

Pane zoom uses `Ctrl-w z`. The legacy alternative to `Ctrl-i` for jump-forward
is `Alt-i`. Jump history is added in the Explore work. Use `j/k` to scroll
the `?` help panel. The review commands share one dispatcher for the command
prompt and Starlark key bindings.

A collapsed file or a binary, mode, rename, index-only or unavailable entry
has a navigation target in the stream. Accepted hunks and files have a text
summary that can be unfolded. [Review decisions](SPC-0011-review-directives.md)
are persisted per worktree and comparison base.
Acceptance leaves the disk and index alone. An incomplete entry cannot be
accepted. Accepted changes are hidden until Leader `a` shows them.
A jump to one shows it until the next jump. A change that is accepted goes at
once, also when a jump had opened its file.
A changed or ambiguously matched hunk returns to unreviewed.

Refresh restores the exact source position when its side and document are
identifiable. Otherwise it checks the selected text and its neighboring lines
for a unique contextual match. A path can also follow an unambiguous backend
rename. Projection changes keep the logical selection, including while its
row is collapsed. Refresh preserves the selected row's position in the window
where space allows.

## Failure paths

When a source line or hunk disappears or has multiple equally good matches,
the message line reports the fallback to the nearest visible change or file.
When refresh fails, the current generation stays on screen and shows the
failure. Changing worktrees opens a separate review state.

Text diff input is bounded to 70,000 lines per side and 300,000 across all
materialized files in a generation. A path that exceeds the budget stays
selectable and gets a descriptive summary. Binary, sparse and other special
entries retain their backend status and show the available side metadata.
