---
id: SPC-0008
artifact: spec
status: live
revised: 2026-12-25
states: [REQ-0021, REQ-0065]
---

# TUI commands, completion and input

## Scope

The terminal shell uses named commands for the command prompt, key bindings,
help, chord hints and pointer actions. Context determines which commands
are available. The picker, symbol search and live grep supply their own
actions and pointer targets in their feature issues.

## Boundary

The command registry defines stable names, descriptions and argument kinds.
The command prompt and Starlark key bindings parse the same invocation text.
Use single or double quotes for an argument with spaces. Backslash escapes
the next character outside single quotes. Command arguments for pointer
actions use the same types and check availability before dispatch.

The key trie resolves sequences of one to eight strokes. Exact duplicate
bindings after Leader expansion are rejected. A short binding that is also
a prefix is accepted when `keymap(chord_timeout_ms = ...)` is configured.
The hint delay is independent of the short-binding deadline. Floor and ceiling
for the short-binding deadline are 1 and 5,000 milliseconds. The hint delay
defaults to 300 milliseconds and can be set to zero.

## Behaviour

- `keymap(keys = "classic")` or `"vim"` selects the key set, and `--keys`
  overrides it. Classic is the default. Both sets share the arrows, Enter,
  Tab, the action letters and the menu. The tables are in
  `src/config/keys.rs`, and `docs/keys.md` is generated from them. A test
  rejects a key with two actions in one set.
- Leader opens the menu at once. A key runs its action whether or not the menu
  is drawn yet. Arrows, Enter and a click work too. Bindings of the user that
  start with Leader are listed under **Your keys**. Accepting and sending are
  not in the menu.
- Enter on a source line lists the actions for that line and says why one is
  unavailable. On a file or change header it folds, and on hidden lines it
  shows them.
- In the classic set, Shift with arrows selects and moving without Shift ends
  that selection. A letter without an action says so in the message line, and
  a key whose action does not apply says why.
- Every active incomplete chord can open a continuation popup. This includes
  `g`, `z`, `[`, `]`, `Ctrl-w` and configured sequences at any depth.
  The popup lists the continuations available in the active pane or modal.
  Fast chords run before the popup delay. Repeated key events can repeat a
  direct action, while an active chord waits for a new key press. Escape
  cancels the chord. An invalid continuation may still act as an independent
  binding from the root of the trie. An ambiguous short binding runs at its
  configured deadline if a continuation has yet to select a longer one.
- `:` edits text at the cursor with UTF-8-safe boundaries. Tab and Shift-Tab
  complete and cycle command names or argument values. Completion replaces
  the active token and retains the rest of the line. Escape dismisses the
  suggestions before it closes the prompt. Enter validates and dispatches
  the complete invocation. `:base` suggests HEAD and Git refs from the open
  worktree, including during a refresh. Git resolves the submitted revision.
  `:worktree` suggests available worktree numbers and
  paths, quoting paths with spaces. Changing the workspace or its observed
  generation clears cached suggestions.
- `?` opens the contextual action palette. `:help QUERY` searches names, labels and bindings.
  F1 also opens the palette. `/` edits its query; `j/k`, arrow keys and
  Ctrl-n/p select actions. Enter executes the selected invocation or opens
  the command prompt for required arguments. Search includes unavailable
  relevant actions and explains missing capabilities. The displayed keys
  reflect the effective mapping. Esc finishes query editing, then restores
  the originating interaction, including a suspended command prompt.
  Empty workspace views offer actionable file, comparison, mode and agent
  shortcuts, and the [action bar](SPC-0064-tui-design-system.md) shows the actions of
  the focused pane. Set `keymap(context_hints = False)` to suppress both. Send,
  Menu and Help stay.
  Unsaved directive, goal, conversation and worktree drafts require an
  explicit discard decision. Esc from a handoff preview returns to its draft.
  The message line identifies the active interaction and the comparison side
  when space permits. The default Leader is Space.
  `Ctrl-w z` zooms
  the focused pane in the Vim set. Jump-forward retains enhanced `Ctrl-i` and
  has the `g B` alternative for terminals that encode Tab or
  lose the Alt modifier.
- Popups with several commands expose their available actions through
  `:popup_actions` (F2 by default). In an action list, `j/k` and arrows
  move the marked selection and Enter invokes the exact same command as a
  click. Static agent status opens with an action selected. In the worktree
  picker, Tab moves between the worktree list and its contextual actions for
  the selected worktree. Esc returns from the action list to the popup.
  The action list scrolls to the selected row even if a footer action was
  hidden in the ordinary view. Actions unavailable in the current context
  are excluded from selection. Existing editing and picker commands remain
  active in their ordinary mode.
- A click focuses a pane or selects a visible review row. Click a file's
  or hunk's fold glyph to toggle its fold. Drag inside the diff to select
  source lines within one file and on one comparison side. The wheel
  scrolls the review viewport under the pointer and preserves pane focus.
  The current cursor stays selected while it remains visible. Dragging a
  divider adjusts a pane within its size bounds. A worktree row and a
  visible executable chord hint use the same command as keyboard input.
- `:mouse_toggle` switches terminal mouse capture for the current run.
  Use `--no-mouse` to start with native terminal selection. Starlark
  settings control the default capture and wheel step. The popup uses
  the existing text, status and modal border theme roles.

A new action from the workbench clears the result of the previous one from
the message line. The agent
indicator and the corresponding saved receipts remain accessible.
The active dialog reports its own results.

## Failure paths

An unavailable or malformed command keeps the prompt open with a diagnostic.
A workspace, comparison, layout or keymap change clears the active prefix
as applicable. A refresh of the current comparison preserves the prefix and
the continuation checks availability against the updated view. A stale hit
from a resized or regenerated viewport cannot
invoke an action until a new frame publishes its hit map. No review operation
can be selected from a deleted or hidden rendered row. Narrow terminals
retain the prefix in the message line and clip the popup to the available
area. Requested semantic panes remain reachable through their focus and
open commands even when a split cannot fit. The responsive layout and
minimum usable size are specified in [review panes](SPC-0025-review-panes.md).
The palette validates the action again in its originating context before dispatch.
