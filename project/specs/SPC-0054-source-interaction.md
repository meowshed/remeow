---
id: SPC-0054
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0058, REQ-0059, REQ-0060, REQ-0082]
---

# Source interaction

## Scope

Explore, Review and Context display a block caret at the focused source
position. Diff headings and folded rows retain a row pointer. The caret
uses grapheme boundaries and terminal display columns, including wide
characters and escaped control characters.

## Behaviour

This table lists the Vim key set. [Command
ergonomics](SPC-0008-command-ergonomics.md) describes the classic set, where Shift
with arrows, Home or End selects.

| Keys                                                         | Action                                                                                                          |
| ------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------- |
| `h/l`, `j/k`                                                 | Move by character or visible source row.                                                                        |
| `w/b/e`, `W/B/E`, `ge/gE`                                    | Move through words and whitespace-separated WORDs.                                                              |
| `0`, `^`, `$`, `N\|`                                         | Move to a line boundary or numbered column.                                                                     |
| `gg/G`, `H/M/L`, `Ctrl-f/b`, `Ctrl-d/u`, `{/}`               | Navigate the document or viewport.                                                                              |
| `f/F/t/T`, `;`, `,`                                          | Find or move beside a character, select a labelled farther match, repeat or reverse the motion.                 |
| `%`, `*/#`, `/`, `g /`, `n/N`                                | Match delimiters and search source text forward or backward.                                                    |
| `v/V/Ctrl-v` or `Ctrl-q`                                     | Enter character, line or rectangular Visual selection.                                                          |
| `o`, `y`, Escape                                             | Swap selection endpoints, copy the selected source to the terminal clipboard, or cancel.                        |
| `yy`                                                         | Copy the current line.                                                                                          |
| `s`                                                          | Search and jump within the focused code pane.                                                                   |
| `:flash_all`, `:flash_syntax`, `:flash_remote`               | Search across visible code panes, select enclosing syntax nodes, or select a remote target for a review action. |
| Leader `b`, Leader `e`, `:review_file_scope`, `:open_editor` | Change diff projection, file scope, sidebar visibility or open the editor.                                      |

A numeric prefix applies to repeatable motions and is at most 10,000. Vertical
motion preserves the preferred column when crossing a short line. Source navigation
and search results carry the byte coordinate. Historical sides retain separate
source locations. The external editor receives the one-based line and byte column.

The Flash overlay uses the label order `asdfghjklqwertyuiopzxcvbnm1234567890`. It
dims background source, highlights matches and paints target labels in a contrasting
style. Syntax mode previews enclosing Tree-sitter nodes, cycles them with `;` and
`,`, and selects the labelled node or the current preview with Enter. A search takes
128 bytes, and its labels leave out characters that could continue it. The labels of
`f/F/t/T` leave out `f` and `t`. Character motion looks at the visible lines of the
same source and selects the nearest requested match before exposing farther labels.
Escape or Enter dismisses the overlay. Character-motion repeat retains the searched
character and direction independently of source-local search.

Visual selections extend from their anchor through the same source document. A
motion into another file puts the cursor back at the anchor. Between a removed and
an added line of one file the selection takes whole rows of both sides. Copying
gives all of these rows in screen order, and a comment belongs to the current lines
among them. The selection highlight follows characters or display columns. Linewise
review directives and pins preserve the selected source-line range. In a selection
`iw` and `aw` select a word and optionally its adjacent whitespace, and the [syntax
objects](SPC-0027-source-syntax.md) `if`, `af`, `ih` and `ah` select a function or a
change. Copying a character or rectangular selection returns the selected text.
Terminals with OSC 52 clipboard support receive the copied text.

## Failure paths

If source changes while a temporary jump or exact selection is active, clear
its revision-specific addresses. Language-server responses retain their
source version and exact request position. A terminal without clipboard
support can ignore the clipboard escape sequence.
