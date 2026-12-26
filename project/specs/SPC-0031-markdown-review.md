---
id: SPC-0031
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0037, REQ-0074]
---

# Markdown review

## Scope

Read and review repository Markdown, including specifications, plans and
ADRs, in Explore, Review and Context. Each displayed row corresponds to
one source line. Directives, pins, diffs, editor positions and iteration
checkpoints use the original source.

## Boundary

The outline follows ATX and Setext headings at document level. A section
extends to the next heading at the same or a higher level. Every
character is shown as it is in the file. Heading markers, list markers, task
boxes, quotes, tables and code fences get a theme color and are never replaced.

## Behaviour

| Action                                                      | Key or command                           |
| ----------------------------------------------------------- | ---------------------------------------- |
| Open the outline                                            | `:outline`                               |
| Visit the previous or next heading                          | `[m` or `]m`                             |
| Fold the section under the cursor in Explore                | `za`                                     |
| Pin the entire current section in Explore or live Context   | `:pin_section`                           |
| Preview acceptance of changes in the current Review section | `:accept_section`                        |
| Follow a reference on the current line                      | `gd` for the main pane, `gD` for Context |

`[m`, `]m`, `za`, `gd` and `gD` belong to the Vim set. The classic set follows a
reference with F12 and has `:heading_previous` and `:heading_next`.

Use `c` to annotate a source line or selection, and `:open_editor` to open the
source in the external editor. Open a spec beside a code diff with
`:context_file PATH`. Use `S` to preview and publish the task or review,
then `:compare` to inspect the filesystem changes since that handoff.

**Accept this section?** lists the covered changes before writing review marks.
A hunk is eligible when its changed lines are wholly inside the section
on their respective sides. Opposite sides are associated by an
unambiguous matching heading hierarchy. The preview counts boundary
crossings and skips hunks with open fixes. Acceptance uses the same
review marks and invalidation as ordinary hunk acceptance.

An inline link can reference a relative source path, a worktree-root path, a
heading fragment, a line such as `#L7`, a range such as `#L7-L9` or a unique
parsed Rust symbol such as `src/lib.rs#symbol=run`. An inline code span such as
`src/lib.rs:7` also supplies a line reference. A link has either a line after a
colon or a fragment, not both. The main pane selects the range and records the
jump. Context shows its starting line, preserving the main pane. When several
links occupy a line, `gd` and `gD` follow the parsed source range under the
caret. An ambiguous overlapping range opens a picker. A caret outside every link
displays a navigation hint. Heading fragments support lowercase names such as
`#error-handling` and duplicate suffixes such as `#error-handling-1`, a subset
of [GitHub section
links](https://docs.github.com/en/get-started/writing-on-github/getting-started-with-writing-and-formatting-on-github/basic-writing-and-formatting-syntax#section-links).

## Failure paths

Unsupported syntax stays readable as raw text. Links resolve only to
tracked or nonignored local source. A web address is refused with a message.
Remeow reads links in up to 1024 inline regions and keeps up to 512 per file.
Historical links can jump within
the exact historical document. Open the current document for
cross-file links. Ambiguous symbols and stale live sources report why
navigation failed.

When a directive cannot attach confidently, its saved text and
discussion stay in the checklist. Open the directive thread with
`:comment_history ID` or `Alt-h`. Compare the saved selection with
ranked candidates, including exact text, text between unique saved
boundaries and matching headings. Tab cycles the candidates. Press
`Alt-t` to confirm a candidate in current source. ReMeow validates the
previewed bytes and directive version before retaining that range as
the new confirmed anchor. The original source and the thread ID remain
available. Use manual range selection when no candidate fits.
