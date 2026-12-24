---
id: SPC-0011
artifact: spec
status: live
revised: 2026-12-24
states: [REQ-0008, REQ-0070]
---

# Review directives and acceptance

## Scope

The local review session keeps directives from source or diff selections and
the reviewer's acceptance decisions. The session lives in the worktree's
SQLite database.

## Boundary

A directive records a stable ID, kind, body, delivery version, lifecycle and
source location. A line anchor records the raw selected text, source side,
document fingerprint and neighboring line fingerprints. A confirmed manual
reattachment retains the original location and excerpt. Attachment state is
derived separately from the lifecycle.

Acceptance records reviewed content in the active worktree and comparison
base. Its identity includes the path and hunk fingerprint. Repeated hunks
also require matching positions in the same source versions. A refreshed
comparison can retire a mark that has changed or vanished. An unavailable
source defers that retirement.

## Behaviour

- Press `c` on a line, hunk or linewise selection in Explore or Review.
  `Alt-k` cycles Fix, Design, Question and Constraint. Enter saves the
  directive. Use the [shared composer](SPC-0056-multiline-composer.md) for
  multiline editing and external editor import. When the selection
  overlaps existing directives, choose one to edit or create a separate entry.
- Leader `c` or `:directives` opens the checklist, including directives on
  unchanged files. Use Enter to edit and `Alt-r` to resolve or reopen.
  `Alt-t` selects a directive for reattachment. Move to the desired source
  range and press `c`. Named commands can take an explicit directive ID,
  with argument completion. The checklist and anchor stay available after
  restart.
- Use `Alt-h` in the checklist or `:directive_thread ID` to open the
  directive's [thread](SPC-0013-review-threads.md).
- The source range can follow a unique exact excerpt after line shifts or a
  backend-identified rename. Multiple candidates require unique context
  evidence for automatic attachment. An open Fix labels its file or hunk
  and blocks acceptance of that affected region.
- Press `a` to accept a hunk. `A` previews file acceptance and skips
  hunks with unresolved Fix directives. Enter applies the preview.
  Accepted items fold. Use `Alt-a` or `:review_reopen` to reopen a
  selected review decision. Acceptance writes only local review state.

## Failure paths

If the target changed or matches ambiguously, the checklist marks it
Stale and shows its prior source evidence for explicit reattachment.
The reviewer controls resolution. A conflicting concurrent edit keeps
the durable revision, retains the draft and reports that the directive
needs refreshing.
When the accepted content changes, a refreshed view reopens that review
decision without assigning an author or changing files or the index.

Closing a modified directive draft requires an explicit discard decision. Escape from the confirmation returns to editing.
