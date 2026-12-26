---
id: SPC-0023
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0012]
---

# Reverse patch preview

## Scope

Run `:reject`, or press Enter and `r`, on a line of a regular text hunk in Review.
The preview shows the path, baseline and the reverse patch. In a Git or Jujutsu
workspace it targets the pinned repository base. The iteration lens requires an
exact match to a single hunk in the pinned-base comparison. In a plain directory
the selected checkpoint serves as the baseline.

## Boundary

All current workspaces use the read-only path. ReMeow requires a verified
coordination mechanism covering external writers before writing a
reversed hunk or restoring a recorded write. Previewing a patch and
looking up recovery evidence leave the source and Git index untouched.

## Behaviour

ReMeow checks observed source bytes against the displayed revision before building
the patch. It then verifies the observation again. The patch preserves raw line
endings, paths, and an unterminated final line. A new text file produces a
deletion patch. A removed text file produces a creation patch with its regular or
executable mode. A changed mode of an edited file is not part of the patch.

Use `:reject_patch PATH` to export the current preview to a new file. Relative
paths are resolved from the workspace root. Export rechecks the source
observation, including its permissions. A destination that already exists is
preserved. Closing the window keeps the preview for export. Refresh or change
comparison to discard it.

Run `:undo_reject` to see the local mutation journal with its before and after
checkpoint IDs and the recorded outcome: done, not done, not finished or needs
you. Preview and export create no recovery entries.

## Failure paths

If the source changed, refresh and select the hunk again. If the iteration hunk
has a different extent or source text from the pinned-base hunk, open the
repository base comparison to select the intended change. Renames, conflicts,
symlinks, binary and summary-only changes and files over 1 MiB are outside the
text patch path. The window then says **This change cannot be reversed** with the
reason. These commands are unavailable in historical review.
