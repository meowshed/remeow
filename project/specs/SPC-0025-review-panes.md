---
id: SPC-0025
artifact: spec
status: live
revised: 2026-12-22
states: [REQ-0014]
---

# Review projections and panes

## Scope

Review opens as a continuous unified stream. Press `Leader d v` to see the same
comparison side by side. The selected path, hunk and source line survive
the switch. `Leader d f` restricts either projection to the current file.

## Boundary

One review generation supplies the source lines and review decisions.
The paired projection lays out adjoining old and new lines in two
columns. Each cell keeps its original source side and line number.
The left column represents the comparison baseline. The right column
represents current disk content.

## Behaviour

In the split projection, move up and down by visual row. Use `gh` and
`gl` to select the historical or current column. Mouse clicks choose
a source cell. A drag across one column selects a range on that side.
The selected source side is used for directive capture, context and
the external editor destination.

- `Leader e` opens the file sidebar in review order. It shows review status
  and available risk information, with a shortcut to the context basket.
- `Ctrl-w v` opens the current source location in the Context pane.
  `:context_file PATH` opens another file there without moving the main
  cursor. The pane retains the source as observed when it opened.
- `Ctrl-w s` opens the drawer with open directives and their locations.
  Enter opens the selected location. An unavailable historical location
  can be inspected through directive history.
- `Ctrl-w h/j/k/l` or `Ctrl-h/j/k/l` focus the visible sidebar, drawer,
  main pane and Context pane. `Ctrl-w z` zooms the focused pane.
  `q` or Esc returns from a focused auxiliary pane.

## Failure paths

Side-by-side requires at least 72 cells in the main content area.
If a resize or an auxiliary pane reduces that space, the header shows
`Unified (narrow)`. ReMeow remembers the requested projection and
restores it when enough space returns. If a pane collapses on resize,
focus moves to Main. Focus returns to the restored pane unless the user
explicitly focuses another region.
