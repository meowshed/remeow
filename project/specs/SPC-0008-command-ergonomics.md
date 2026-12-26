---
id: SPC-0008
artifact: spec
status: live
revised: 2026-12-26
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

The key trie resolves sequences of one to eight strokes. Exact duplicate bindings
after Leader expansion are rejected. A short binding that is also a prefix is
accepted when `keymap(chord_timeout_ms = ...)` is configured. No deadline is needed
when a selection decides between the two, as with `a` and `a w` or `y` and `y y`.
The hint delay is independent of the short-binding deadline. Floor and ceiling for
the short-binding deadline are 1 and 5,000 milliseconds. The hint delay defaults to
300 milliseconds and can be set to zero.

## Behaviour

- There are two key sets. Vim is the default, and `keymap(keys = "classic")` or
  `--keys classic` selects the other one. The tables are in
  `src/config/keys.rs`, and `docs/keys.md` is generated from them. A test
  rejects a key with two actions in one set.
  - Both sets share arrows, Home, End, the page keys, Enter, Tab, Shift with
    arrows, the action letters and the menu. So arrows also work with Vim keys.
  - The Vim set keeps the meaning that a key has in Vim. Source is read-only, so
    letters that edit in Vim are free for actions such as `c`, `a`, `x` and `u`.
  - The classic set uses common Ctrl and function keys. Its letters only act and
    never move the cursor. Hints name its own keys, and the bar shows no modes, only
    `SELECTING` and `WRITING`. Both sets also show `COMMAND`, `ACTIONS`, `HIERARCHY`
    and `CONFIRM`.
- The keys of macOS, Linux and Windows work at the same time. ReMeow does not guess
  the system, because over SSH the keyboard belongs to another one. Ctrl or Alt
  (Option) with arrows moves by word, and Alt-b and Alt-f do the same for terminals
  that send them for Option. Most function keys have another key, a menu entry or a
  button. The size keys F8 and F9 and the backward search with Shift-F3 are
  otherwise only commands. Terminals keep Cmd for themselves. Ctrl-q selects a block
  in the Vim set because terminals on Windows paste with Ctrl-v.
- `bindings` in `keymap(...)` changes both sets. `vim` and `classic` change one
  set and win over `bindings` of the same layer. `None` removes a key. A higher
  layer wins over a lower one, whichever of the three fields it uses.
- The first start asks for the key set. The answer is stored in `keys` in the
  state directory and applies below the configuration and `--keys`, so either
  of these also removes the question. Esc uses the Vim set and asks again
  next time. `:use_keys NAME` changes the answer. If it cannot be stored, it
  applies until ReMeow exits and the message says so.
- In the Vim set Leader is a prefix like any other. Nothing opens until
  `hint_delay_ms` has passed. Then its keys are listed in the lower right
  corner. Leader Space jumps with labels, like `s`. A letter that Leader does
  not have says so and does not run its own action.
- In the classic set and in the screen reader mode Leader opens the menu at
  once. A key runs its action whether or not the menu is drawn yet. Arrows,
  Enter and a click work too. `:menu` and the **Menu** button open it in both
  sets. Bindings of the user that start with Leader are listed under
  **Your keys**. Accepting and sending are not in the menu.
- Enter on a source line lists the actions for that line and says why one is
  unavailable. On a file or change header it folds, and on a block of unchanged
  lines it shows or hides them.
- Shift with arrows, Home or End selects, and moving without Shift ends that
  selection. After `v`, `V` or Ctrl-v every motion extends the selection until
  Esc. A key without an action says so, also with Ctrl or Alt, in the message line, and
  a key whose action does not apply says why.
- Every active incomplete chord can open a continuation popup. This includes
  `g`, `z`, `[`, `]`, `Ctrl-w` and configured sequences at any depth.
  The popup is one column in the lower right corner. It lists the continuations
  available in the active pane or modal. A low screen gets more columns.
  Fast chords run before the popup delay. Repeated key events can repeat a
  direct action, while an active chord waits for a new key press. Escape
  cancels the chord. An invalid continuation may still act as an independent
  binding from the root of the trie. An ambiguous short binding runs at its
  configured deadline if a continuation has yet to select a longer one.
- `:` edits text at the cursor with UTF-8-safe boundaries. Tab and Shift-Tab
  complete and cycle command names or argument values. Completion replaces the
  active token and retains the rest of the line. The prompt takes 4,096 bytes and
  has at most 64 suggestions. Escape dismisses the suggestions before it closes the
  prompt. Enter validates and dispatches the complete invocation. `:base` suggests
  HEAD and Git refs from the open worktree, including during a refresh. Git resolves
  the submitted revision. `:worktree` suggests the numbers, branches and paths of
  available worktrees, quoting paths with spaces. Commands that take a comment, a
  protected region, a file or a checkpoint suggest those. Changing the workspace or
  its observed generation clears cached suggestions.
- `?` opens the contextual action palette. `:help QUERY` searches names, labels and
  bindings. F1 also opens the palette. `/` or typing edits its query. Arrow keys and
  Ctrl-n/p select actions, and Page Up and Page Down move by five. While the query
  is not edited, `j/k` also select, and `q` or `?` closes the palette. Enter
  executes the selected invocation or opens the command prompt for required
  arguments. Common words such as revert or comment also find an action, after
  matches in its name. Search includes unavailable relevant actions and explains
  missing capabilities. The displayed keys reflect the effective mapping. Esc
  finishes query editing, then restores the originating interaction, including a
  suspended command prompt. Empty workspace views offer actionable file, comparison,
  mode and agent shortcuts, and the [action bar](SPC-0064-tui-design-system.md)
  shows the actions of the focused pane. Set `keymap(context_hints = False)` to
  suppress both. Send, Menu and Help stay. Closing a directive, goal, conversation
  or worktree draft keeps it. Esc from a handoff preview returns to its draft. The
  message line identifies the active interaction and the comparison side when space
  permits. The default Leader is Space. `Ctrl-w z` zooms the focused pane in the Vim
  set. Jump-forward retains enhanced `Ctrl-i` and has the `g B` alternative for
  terminals that send Tab for it.
- Popups show their actions with keys in the bottom border, as the
  [design system](SPC-0064-tui-design-system.md) describes. A click on a button does the same as its key.
- A click focuses a pane or selects a visible review row. Click a file's or hunk's
  fold glyph to toggle its fold. Drag inside the diff to select source within one
  file. In the unified view a drag between removed and added lines takes whole rows
  of both sides. The mouse with Shift is left to the terminal. The wheel scrolls the
  review viewport under the pointer and preserves pane focus. The current cursor
  stays selected while it remains visible. Dragging a divider adjusts a pane within
  its size bounds. A worktree row and a visible executable chord hint use the same
  command as keyboard input.
- The mouse is captured by default. Leader `o` or `:mouse_toggle` switches capture
  for the current run, so the terminal can select text. Use `--no-mouse` to start
  with native terminal selection. Starlark settings control the default capture and
  wheel step. Popups use the `float_*` theme roles.

A new action from the workbench clears the result of the previous one from the
message line. The agent indicator and the corresponding saved receipts remain
accessible. The active dialog reports its own results.

## Failure paths

A malformed command keeps the prompt open with a diagnostic. A command that does not
apply here closes it, and the message line gives the reason, such as "Only in the
review" or "There are no changes". A prompt that was opened from a window stays open
and shows the reason itself. A workspace, comparison, layout or keymap change clears
the active prefix as applicable. A refresh of the current comparison preserves the
prefix and the continuation checks availability against the updated view. A resize
or the loss of terminal focus also clears the prefix and the suggestions. A stale
hit from a resized or regenerated viewport cannot invoke an action until a new frame
publishes its hit map. No review operation can be selected from a deleted or hidden
rendered row. Narrow terminals retain the prefix in the message line and clip the
popup to the available area. Requested semantic panes remain reachable through their
focus and open commands even when a split cannot fit. The responsive layout and
minimum usable size are specified in [review panes](SPC-0025-review-panes.md). The
palette validates the action again in its originating context before dispatch.
