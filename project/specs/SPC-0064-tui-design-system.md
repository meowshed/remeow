---
id: SPC-0064
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0066, REQ-0075]
---

# TUI design system

This specification describes the shared parts that exist today. The accepted
design and the order of work are in
[#279](https://github.com/meowshed/remeow/issues/279). Each step adds its rules
here together with the code.

## Colors

Screens take every color from a role described in
[SPC-0003](SPC-0003-starlark-configuration.md). A color never carries meaning
alone: a sign, a word or a text attribute repeats it.

## Popups

`src/ui/popup.rs` draws the frame of every popup. New windows use it and do not
choose their own border, colors or position.

| Size   | Width | Use                                       |
| ------ | ----- | ----------------------------------------- |
| Small  | 62    | Forms, confirmations and short messages   |
| Medium | 86    | Lists, conversations, details and prompts |
| Large  | 120   | Pickers with a preview                    |

- A popup is centered. It fills the screen when its width plus four columns does not
  fit, or the screen has fewer than 20 rows. The hierarchy window keeps its own
  size, the start page takes the whole height, and key hints stay in the lower right
  corner. A window made of rows is at most 24 rows high.
- The title is at the top left and `[×]` at the top right, or `[x]` with ASCII
  glyphs. `[×]` is left out when the title needs the space.
- Text, background, border and title use the `float_*` roles.
- The current row starts with `›`, or `>` with ASCII glyphs, and uses the
  `selection` role.

## Buttons and place

`popup::buttons` puts buttons into the bottom border. The main one is first and
Escape is last. Its label says what Escape does. When they do not fit, the ones
between go first. `popup::place_at` puts a popup under the row it is about, or above
it, or in the center. The comment editor uses both. Every window made of rows is
drawn by `window::Window`, which adds the pointer, the clicks and the buttons.
Escape in a window that was opened from **Threads** returns to the same row there.

## Words

Windows, messages, commands, settings and the user documentation use one word for one thing:
change, comment, thread, worktree, layout, start page, pinned section, sent review and checkpoint.
A command has the word in its name, so `:comment` writes a comment and `:sent_reviews` lists
the sent reviews. The text output and `--help` of the headless CLI use the same words. JSON, stored data,
agent protocols and the names of subcommands and flags stay as they are.

## Screen reader mode

A window needs no code of its own for this mode when it uses the shared frame and buttons.
A window with columns, a preview or a count that changes reads `settings.screen_reader`.
[SPC-0057](SPC-0057-accessible-review.md) describes the mode.

## Leaving a popup

A click on `[×]` or outside the popup does the same as
Escape. In a filter, the first Escape can finish typing. Closing an editor keeps its draft and
says so. Only a draft that is open in an external editor asks first. Escape never answers a question about
starting a program: the language server question comes back in the next run.

## Keys

[Command ergonomics](SPC-0008-command-ergonomics.md) describes the two key sets
and the menu. A new action gets a key in the table in `src/config/keys.rs` or
no key at all. Every action is in All actions. Keys of windows that are not
redesigned yet are in the `WINDOWS` list, which only shrinks. `:` stays in the
classic set while these windows name commands instead of keys.

## Top line

The first line shows the project, the branch or folder of the worktree, and the
view: **Review** or **Whole files**. The view adds `side by side`, `one column` when
side by side does not fit, and `one file`. On the right are the accepted files, the
agent, **Needs you** with the number of worktrees that wait, and **Threads**.
Without an agent, **Connect agent** takes the place of the agent and **Threads**.
Each part is a button. When space is short, the project goes first, then the
progress, **Threads**, the view and the agent. **Needs you** goes together with the
agent.

The title of the code pane shows the file with its section on the left. On the right
it shows what the review compares, or whether the open file is part of the review.
The code starts directly below it. Another pane that fills a compact screen has
`[Esc back]` there.

## Message line

One line below the panes shows one message with at most one button. `!` presses
it. The first of these is shown:

1. A pending key sequence, or the answer to the last key. In the screen reader mode
   also the number of selected lines.
2. A refresh of the workspace that is still running.
3. The result of the last action. The next action clears it.
4. Failed deliveries, with **Check**, and then a configuration error, with
   **Reload**, and a failed refresh, with **Retry**.
5. New messages from the agent, with **Open**.
6. Files that changed on disk, with **Refresh**.
7. The state of the workspace, the diagnostic under the cursor and protected
   regions.

Items 4 and 5 come before a result when they are newer than it. Otherwise they
return when the result is cleared. Changed files join a result without a button,
because an agent at work changes files all the time. Work in progress ends with `…` and keeps its message.
Leader `m` lists earlier messages. A message that does not fit loses its end,
not its button. The mode and the focused pane use the space that is left.

## Action bar

The last line has buttons for the focused pane on the left, and **Send**, **Menu**
and **Help** on the right. Each button names its key. Send counts the comments that
were not sent yet. When space is short, the left buttons go first, from the right,
then Send, then Help. A button whose action does not apply is muted, and its key
says why. `src/app/message.rs` decides what both lines say, and `src/ui/bar.rs`
draws them.

## Terminal cursor

The terminal cursor is on the text position of a focused field, otherwise on
the current row, otherwise at the start of the popup. In the workbench it is on
the source caret or the current row of the focused pane. Screen readers and
braille displays can follow it. The drawn caret stays visible in addition.

## Verification

`src/app/tests.rs` opens shared windows at 50×16, 60×18, 79×24, 80×24 and
120×36 and checks the close control and the cursor. `src/ui/popup.rs` checks the
sizes.
