---
id: SPC-0025
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0014, REQ-0063, REQ-0066, REQ-0067, REQ-0068, REQ-0076, REQ-0084]
---

# Review projections and panes

## Scope

Review opens as a continuous unified stream. Press Leader `b` to see the same
comparison side by side. The selected path, hunk and source line survive
the switch. `:review_file_scope` restricts either projection to the current file.

## Boundary

One review generation supplies the source lines and review decisions. The paired
projection lays out adjoining old and new lines in two columns. Each cell keeps its
original source side and line number. The left column represents the comparison
baseline. The right column represents current disk content, or the later revision in
a historical comparison.

## Intra-line and structural evidence

Paired changed lines with sufficient shared meaningful tokens have their
changed original byte ranges on a stronger background in both projections, or
underlined where the terminal cannot show it. Added and removed lines have a
quiet background over the whole row and keep the colors of their syntax. The
sign and the line numbers have the color of the change. Without true color, or
when the terminal does not report its background to the terminal color theme,
the text without syntax has the color of the change instead.

The line of the cursor has a background over the whole row in Review, Whole
files and Context. Side by side it goes through both columns, also where one
has no line. A changed line keeps its color and gets a stronger one. `:cursor_line`
toggles the highlight, and `reading = {"cursor_line": False}` turns it off. A
terminal without a known background shows only the `›` mark, unless the
configuration sets the role `cursor_line`.

Use `:intraline` to toggle this overlay, or configure
`reading = {"intraline": False}`. The source text, line signs, line numbering,
caret, Flash, Visual selection, directives, patches and review marks retain
the canonical line comparison. Token alignment is text-based and works with
any supported text file. It is not a semantic correctness judgment.

The structural summary and current-file evidence panel report aligned and
unpaired/bounded line counts and whitespace-only pairs. Unique matching
removed and added blocks of at least three nonblank lines are shown with
both source locations. Ambiguous blocks stay visible as counts, without
inferring a relocation. Enter opens the indicated destination in the full
diff. Whitespace-only changes remain visible even in languages where
whitespace is significant.

Analysis is comparison-scoped and bounded to 4,096 pairs, two MiB of paired source,
4 KiB and 256 tokens per line pair, with a separate 4,096-run/two MiB block budget
and a 128-line, 16 KiB block limit. Oversized or uncertain pairs keep ordinary line
emphasis. The full diff is available regardless of evidence coverage or projection.

## Workbench presentation

The main screen uses flat panes with a title row and a single shared divider
on each visible split. The sidebar draws its right edge, Context its left
edge, and the Drawer its top edge. A full-width or zoomed pane has no outer
frame. The focused title is emphasized, and the message line identifies focus.
The content rectangle excludes only the title and any shared vertical edge;
rendering, pointer targets, caret viewport sizing and splitter resizing use
that geometry. Popup frame glyphs are configured independently in
[Starlark configuration](SPC-0003-starlark-configuration.md).

## Behaviour

In the split projection, move up and down by visual row. Use `gh` and
`gl` to select the historical or current column. Mouse clicks choose
a source cell. A drag across one column selects a range on that side.
The selected source side is used for directive capture, context and
the external editor destination.

- Leader `e` opens the file sidebar. It shows review status and available risk
  information, with a shortcut to the pinned sections. It has the changed files
  or all files of the workspace, and Leader `E` or a click on its title changes
  that. Leader `T` changes between a tree and a list of full paths. The list of
  changed files has the order of the review.
- Leader `V` changes between this worktree and all worktrees of the repository. Each
  one is a row with its name, branch and number of changed files. This worktree
  starts open and the others start closed. The changes of another worktree are those
  since its last commit. They are read when it is opened and about every ten seconds
  while it is on the screen, or less often when a read is slow. A row below it says
  that they are being read, could not be read, or that there are none. A plain
  folder has no other worktrees. Opening a file of another worktree makes that
  worktree the current one and keeps the list as it is.
- In a tree folders come first, and folders with nothing but one folder share a
  row. The tree of changed files starts open. The tree of all files starts
  closed, except for the way to the current file. `l`, Right, Enter or a click
  opens a folder, `h` or Left closes it or goes to the folder around it, `za`
  toggles it, and `zR` and `zm` open and close all.
- `+`, `~` and `-` mark added, changed and deleted files, and `!` and `✓` those that
  need a fix or are accepted. Before the first review is ready the list shows the
  changed files that were found, and a chosen file opens when it is ready. Among all
  files, folders with changes have the color of a change. An unchanged file opens in
  Whole files.
- `Ctrl-w v` opens the current source location in the Context pane.
  `:context_file PATH` opens another file there without moving the main
  cursor. The pane retains the source as observed when it opened.
- `Ctrl-w s` opens the drawer with open directives and their locations. Enter opens
  the selected location. An unavailable historical location can be inspected through
  directive history. After a search was sent to Quickfix the drawer shows its
  results instead.
- `Ctrl-h/j/k/l` and `Ctrl-w` with `h/j/k/l` or an arrow go to the open pane on that
  side of the focused one. In a side by side review the base and current columns
  count as panes. Tab and Shift-Tab, or `Ctrl-w w` and `Ctrl-w W`, go to the next
  and the previous open pane. The order is main, context, drawer, sidebar.
  `Ctrl-w z` zooms the focused pane, and going to another one ends the zoom.
- The dividers between panes and between the columns of a side by side review can be
  dragged. `Ctrl-w >` and `Ctrl-w <` make the focused pane or the column of the
  cursor wider and narrower, `Ctrl-w +` and `Ctrl-w -` change the height, and
  `Ctrl-w =` resets all sizes. With classic keys F8 and Shift-F8 change the width,
  F9 and Shift-F9 the height, and Ctrl-F8 resets all sizes. `:pane_taller` and
  `:panes_reset` work in both sets. One step is four cells of width or two rows of
  height. The main pane grows at the cost of the pane beside it. A side pane has 12
  cells to half of the screen, the main pane at least 32, a column at least 16, and
  the drawer at least three rows. Before a size is chosen the sidebar takes a
  quarter of the width, at most 26 cells, the context pane a third, and the drawer a
  third of the height, at most eight rows. The columns keep their proportion when
  the terminal changes its size. `q` or Esc returns from a focused auxiliary pane.
- The sidebar marks the file of the main pane and follows it. When the sidebar
  gets the focus, the selection starts there. Leader `e` goes to the open
  sidebar, and from the sidebar it closes it.
- The wheel scrolls the pane under the pointer and leaves the focus and the
  review position alone.
- `]f` and `[f` go to the next or previous file with pending review. They follow the
  active file order and risk filter, skip accepted files, and keep the single-file
  presentation when it is active. The file header is the destination even when the
  file is folded. At a boundary the cursor stays in place and the message line says
  that there is no further unreviewed file. The previous location is kept for
  jump-back.
- `:comparison` with its section **Paths and IDs** shows the exact workspace path, backend,
  baseline revision or checkpoint, and current working-copy revision. The
  detail wraps at the terminal width and scrolls with `j/k`. The comparison
  in the title of the pane is also a pointer target for these details.

## Failure paths

Side-by-side requires at least 72 cells in the main content area. If a resize or an
auxiliary pane reduces that space, the top line shows `Review, one column`. ReMeow
remembers the requested projection and restores it when enough space returns. The
shared pane layout reserves at least 32 cells for the main pane when side panels fit
beside it. Side splits require 80 columns, and the drawer split requires 14 rows. At
smaller sizes a requested auxiliary pane remains reachable by its usual focus or
open command. If the focused pane cannot fit alongside the main pane it fills the
available body. Esc closes that pane, or a focus command switches to another
requested pane; widening restores the split without changing the focused source or
selected row. Manual zoom is independent of compact layout. A resize preserves the
requested projection and auxiliary panes, as well as an open dialog and its draft.
Rendering, viewport heights and pointer targets use the same pane geometry.

Paths that cannot fit are abbreviated from the left. Compact comparison
titles prioritize the short revision or checkpoint identity; the full
endpoint and workspace remain available in comparison details. Pickers
reserve space for actions, conversation views prioritize reading and reply,
and the handoff recipient and packet scroll while the confirmation remains
visible. A dialog with excess static rows shows an omission indicator and
its final instruction. Hidden rows have no pointer targets.

Below 20 columns or 8 rows, the shell displays a resize message and
suspends input actions and paste until the terminal is large enough.
Ctrl-c exits at once. The requested panes, focus and open dialog stay intact
through the temporary size limit.
