---
id: SPC-0064
artifact: spec
status: live
revised: 2026-12-25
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

- A popup is centered. It fills the screen when its width plus four columns
  does not fit, or the screen has fewer than 20 rows. The hierarchy window
  keeps its own size, the dashboard fills the screen without a frame, and key
  hints stay in the lower right corner.
- The title is at the top left and `[×]` at the top right, or `[x]` with ASCII
  glyphs. `[×]` is left out when the title needs the space.
- Text, background, border and title use the `float_*` roles.
- The current row starts with `›`, or `>` with ASCII glyphs, and uses the
  `selection` role.

## Leaving a popup

With mouse capture, a click on `[×]` or outside the popup does the same as
Escape. In a filter, the first Escape can finish typing. A draft with text asks
before it is discarded. The language server question has no `[×]` and ignores
clicks outside, because Escape there records a refusal.

## Terminal cursor

The terminal cursor is on the text position of a focused field, otherwise on
the current row, otherwise at the start of the popup. In the workbench it is on
the source caret or the current row of the focused pane. Screen readers and
braille displays can follow it. The drawn caret stays visible in addition.

## Verification

`src/app/tests.rs` opens shared windows at 50×16, 60×18, 79×24, 80×24 and
120×36 and checks the close control and the cursor. `src/ui/popup.rs` checks the
sizes.
