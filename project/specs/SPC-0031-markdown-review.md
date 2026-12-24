---
id: SPC-0031
artifact: spec
status: live
revised: 2026-12-22
states: [REQ-0037]
---

# Markdown review

## Scope

Read and review repository Markdown, including specifications, plans and
ADRs, in Explore, Review and Context. Each displayed row corresponds to
one source line. Directives, pins, diffs, editor positions and iteration
checkpoints use the original source.

## Boundary

The outline follows ATX and Setext headings at document level. A section
extends to the next heading at the same or a higher level. Display edits
cover heading markers, task boxes, table separators and code fences.
Raw and formatted views preserve line breaks and source numbering.

## Behaviour

| Action                                                      | Key or command                           |
| ----------------------------------------------------------- | ---------------------------------------- |
| Open the outline                                            | Leader `o` or `:outline`                 |
| Visit the previous or next heading                          | `[m` or `]m`                             |
| Toggle raw Markdown                                         | Leader `M` or `:markdown_raw`            |
| Fold the section under the cursor in Explore                | `za`                                     |
| Pin the entire current section in Explore or live Context   | `:pin_section`                           |
| Preview acceptance of changes in the current Review section | Leader `A` or `:accept_section`          |
| Follow a reference on the current line                      | `gd` for the main pane, `gD` for Context |

Use `c` to annotate a source line or selection, and `Leader E` to open the
source in the external editor. Open a spec beside a code diff with
`:context_file PATH`. Use `S` to preview and publish the task or review,
then `Tab` to inspect the filesystem changes since that handoff.

Section acceptance lists the covered hunks before writing review marks.
A hunk is eligible when its changed lines are wholly inside the section
on their respective sides. Opposite sides are associated by an
unambiguous matching heading hierarchy. The preview counts boundary
crossings and skips hunks with open fixes. Acceptance uses the same
review marks and invalidation as ordinary hunk acceptance.

An inline link can reference a relative source path, a worktree-root
path, a heading fragment, a line such as `#L7`, a range such as `#L7-L9`
or a unique parsed Rust symbol such as `src/lib.rs#symbol=run`.
An inline code span such as `src/lib.rs:7` also supplies a line reference.
The main pane selects the range and records the jump. Context shows its
starting line, preserving the main pane. When a line has several links,
the picker lets the reviewer choose one. Heading fragments support
lowercase names such as `#error-handling` and duplicate suffixes such as
`#error-handling-1`, a subset of
[GitHub section links](https://docs.github.com/en/get-started/writing-on-github/getting-started-with-writing-and-formatting-on-github/basic-writing-and-formatting-syntax#section-links).

## Failure paths

Unsupported syntax stays readable as raw text. Links resolve only to
tracked or nonignored local source. Historical links can jump within
the exact historical document. Open the current document for
cross-file links. Ambiguous symbols and stale live sources report why
navigation failed.

When a directive cannot attach confidently, its saved text and
discussion stay in the checklist. Open the directive thread with
`:directive_thread ID` or `Alt-h`. Compare the saved selection with
ranked candidates, including exact text, text between unique saved
boundaries and matching headings. Tab cycles the candidates. Press
`Alt-t` to confirm a candidate in current source. ReMeow validates the
previewed bytes and directive version before retaining that range as
the new confirmed anchor. The original source and the thread ID remain
available. Use manual range selection when no candidate fits.
