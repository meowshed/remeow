---
id: SPC-0026
artifact: spec
status: live
revised: 2026-12-22
states: [REQ-0013]
---

# Stage an accepted hunk

## Scope

On an accepted text hunk, use `Alt-s` or `:stage_accepted`. The
dialog shows the exact index-to-result patch and whether that file
already has staged changes. `s` stages the preview. Enter and Esc cancel, so
Git never changes by accident.
Accept records a local review decision and hides the hunk. The command then
takes the hunk that was accepted last. With the accepted changes shown, it takes
the one at the cursor.

## Boundary

The Git backend stages one regular tracked text hunk when its accepted
edit has an exact counterpart in the index-to-working comparison.
ReMeow derives the result by replacing that span in the observed index
blob. It preserves content outside the selected span and leaves the
working copy untouched.

## Behaviour

ReMeow verifies the saved acceptance, current source, HEAD and observed
index entry before submitting the preview. It uses Git apply on the
index with a binary patch bound to the exact preimage blob. Git
checks the blob and file type while holding the native index lock. The
preview displays the equivalent textual patch. An independent
executable-bit update survives staging. If an external process edits the file during the
operation, worktree contents remain on disk and the index contains the
reviewed bytes shown in the preview. [Git apply](https://git-scm.com/docs/git-apply)

## Failure paths

Empty or missing index entries, conflicts, sparse entries, symlinks,
mode differences, transformations such as `core.autocrlf`, and
overlapping changes with no exact index hunk require a different
staging path. A changed index, source, HEAD or review decision between
preview and confirmation requires a new preview. A refusal leaves the
review decision available. Backends without an index omit staging.
