---
id: SPC-0016
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0028]
---

# Review filesystem checkpoints

## Scope

Review compares disk contents with a named checkpoint or with the snapshot
recorded when a handoff entered the local queue. The Git base is a separate
selectable endpoint. A checkpoint comparison reports net changes observed
within its file inventory, including edits from anyone sharing the worktree.

## Boundary

Checkpoints store their ID, label, capture time, path scope, ignore rules,
and file and inventory limits. Git control paths are excluded. Nested Git
worktrees appear as opaque entries. Directory scans use file descriptors
and preserve symlinks as links. Capture verifies a consistent observation
before committing it.

Starlark storage settings accept worktree-relative paths:

```python
settings = config(storage = storage(
    include = ["local/design-draft.md"],
    exclude = ["build", "artifacts"],
    observe_editor = True,
))
```

An include can admit an otherwise ignored path, including a file in an
ignored directory. Explicit excludes take precedence. At capture, the
walker reads `.gitignore` files along the visible path hierarchy. The
checkpoint retains those rules and reapplies them when reading the current
endpoint. Git's index and branch history have no role in the inventory.

The scope accepts up to 256 included and 256 excluded paths. One `.gitignore`
file has a 64 KiB limit, and all of them together have a 1 MiB limit. The limits
for files and content are in [SPC-0005](SPC-0005-session-state.md).

## Behaviour

- `:compare` switches between Git and the last review. With a saved manual
  checkpoint and no review, it uses the most recent checkpoint. With neither, it
  opens **Compare with**. From two revisions it returns to the worktree. Leader
  `d` or `:compare_against` opens **Compare with**: the last commit, my last
  review, every retained checkpoint, a commit, two revisions or the place where
  a branch began. The row that is in use says "now". `n` creates a checkpoint. A
  sent review also opens its checkpoint.
- My last review is the one that was sent last, whether the agent confirmed it
  or not.
- `:comparison` opens **Comparison**: what is compared, the worktree and how
  much is reviewed. `i` opens the paths and IDs, and Enter leads to **Compare
  with**.
- `:checkpoint [NAME]` captures a manual checkpoint. Without a name it is
  "Manual checkpoint". A name has at most 128 bytes. An approved review saves a
  checkpoint named "Finished review". The CLI accepts
  `state capture --name NAME`, `state diff ID` and `state scope ID`. The scope
  command lists the configured paths and sampled entry exclusions.
- Checkpoint review shows its name, age, included and excluded counts and
  unavailable content. It preserves current-side positions when available
  across both comparisons. A unique byte-identical delete and addition can
  appear as a rename. Refresh reads disk again using the same scope.
- Enable `observe_editor` for a foreground editor. `:open_editor` can retain the
  target file's before and after images. `state editor-windows` shows the two
  snapshot IDs for each recorded window. A window without a change is not
  recorded. The images preserve all changes observed in that window. Editor
  images stay outside workspace checkpoint selection and capture history,
  including after retention removes the paired image. State status identifies
  editor images, using `editor_image: true` in JSON. Explicit comparison of an
  editor image reads only its recorded file. The handoff baseline keeps its
  identity.

## Failure paths

A capture scans the files up to three times. If active writes prevent a
consistent scan, it fails and saves nothing, the existing comparison stays
visible, and a refresh diagnostic explains the failure. Capture rejects a
checkpoint with unavailable in-scope source. Comparison reports unavailable
entries separately and preserves the last known source evidence. A review
snapshot without recorded policy uses the current capture settings.
