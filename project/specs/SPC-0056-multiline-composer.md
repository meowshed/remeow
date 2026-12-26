---
id: SPC-0056
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0070]
---

# Multiline composer

## Scope

Source directives, General and code-thread replies, Review and Explore handoff
goals, the task goal field and the task for a new agent use the same text editing
state. The composer operates on human-authored UTF-8 text with a 16 KiB limit. The
source viewport retains its position while the composer is open.

## Boundary

The caller supplies the body and its publication scope. Editor state
preserves byte offsets at grapheme boundaries, a selected range, and a
bounded undo history. Visual wrapping scrolls to the caret. The review
source and Git index remain untouched during editing.

Retained bodies are stored in the worktree's SQLite database. The scope identifies
the thread, directive version or original capture, handoff intent, worktree form or
agent start. The stored body includes the relevant kind, goal options, and task form
fields. Updates compare the previously retained body so a concurrent reviewer cannot
overwrite it silently. Publishing or saving a body removes its matching retained
copy after the durable operation succeeds.

## Behaviour

| Key                    | Action                                             |
| ---------------------- | -------------------------------------------------- |
| Left / Right           | Move by grapheme                                   |
| Ctrl-Left / Ctrl-Right | Move by word boundary                              |
| Up / Down              | Move by logical line                               |
| Home / End             | Move to line start or end                          |
| Ctrl-Home / Ctrl-End   | Move to document start or end                      |
| Shift + movement       | Select text                                        |
| Ctrl-a                 | Select entire body                                 |
| Backspace / Delete     | Delete selection or adjacent grapheme              |
| Ctrl-z                 | Undo last edit, up to 32                           |
| Ctrl-u                 | Clear body                                         |
| Ctrl-j / Alt-Enter     | Insert newline                                     |
| Shift-Enter            | Insert newline, if the terminal sends it           |
| Ctrl-e                 | Open private draft document in configured editor   |
| Ctrl-r                 | Import saved external draft text                   |
| Enter / Ctrl-s         | Save directive, send reply or review, preview task |
| Esc                    | Keep the draft                                     |

Bracketed paste inserts at the caret and replaces a selected range. CRLF and CR
normalize to LF. Tabs stay and other control characters are omitted. A paste that
goes over the limit is cut at a whole grapheme. The original format and suffix
remain intact. A foreground editor imports saved text when it exits successfully. A
detached editor provides explicit Ctrl-r import when the file is saved.

Esc in a dirty composer keeps the body locally and closes it. Reopening its matching
scope restores the retained body. Closing an emptied composer discards the retained
body. A draft that is still open in an external editor asks first. A directive also
keeps its source evidence, so that its lines can be marked. A clean process exit
keeps dirty composer text. Before saving, sending or previewing a dirty body, ReMeow
retains its recovery copy. The handoff still requires the separate approval step. A
newly created worktree stores its unsent task goal in the destination's local draft
store.

## Failure paths

An external launch failure preserves the original body. An unchanged file leaves its
text intact. Import rejects a document that is not UTF-8, is over the limit or has
control characters. A changed local draft requires returning to its original body
before import. An outstanding external draft must be imported or explicitly
discarded before publication or retention. ReMeow does not quit before that. A
failed operation retains its composer body and scope for retry. A concurrent
retained-body update reports the conflict and keeps the active editor available.
