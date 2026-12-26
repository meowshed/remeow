---
id: SPC-0024
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0036]
---

# Protected regions

## Scope

Use `:protect` to preserve current source in a worktree or plain directory. In
Review, the default range spans changed current lines in the selected hunk. A
Visual selection supplies a precise range. Explore uses the selected current lines
or the line under the cursor. A hunk that only removes lines needs a Visual
selection. Accept continues to record which diff content the reviewer has checked.

## Boundary

A protection belongs to the local workspace session and retains the original line
range, text and nearby context. It remains meaningful after a commit or a new
handoff. The watcher flags possible activity. A refresh uses an observed file to
check the text and find any current range. Protection describes what ReMeow
observed on disk. Attribution requires separate evidence about the writer. A
session holds at most 64 protections. A protected file is UTF-8 text of at most 1
MiB.

## Behaviour

`:protections` opens **Protected code**, with observed changes first. Enter shows
the protected text and what stands there now. `o` shows the code and `x` stops
protecting it. `:protection_source` does the same as `o`, and `Ctrl-x` the same as
`x`. The command prompt accepts an ID in `:protection ID`, `:unprotect ID` and
`:restore_region ID`.

A uniquely attached verified region is included in the handoff's
[protection instructions](SPC-0004-review-packet.md). Stale or unreadable
regions appear as omissions. The handoff sends the location and source
identity. The saved excerpt remains available in the evidence view.
Publication verifies that included source
matches the captured handoff checkpoint.

`r` or `Ctrl-r` in the details previews a restore patch for a uniquely bounded changed region.
Use `:reject_patch PATH` to export the preview. The restoration basis is
the saved protected text. Ordinary Reject uses its comparison base.
Both share the [read-only patch path](SPC-0023-reverse-patch.md).

## Failure paths

A range that is protected already is refused, and so is source that changed since
it was read. `:protect` and `:restore_region` are unavailable in historical
review.

When the original text survives but its location is unclear, the region
requires inspection. When the original text has disappeared and no unique
replacement range can be located, the evidence view keeps the saved text
for manual recovery. A removal of the protected path is reported with
its saved source. Unavailable observations do not produce a confirmed
change. The current backends offer export for an exact restoration patch.
