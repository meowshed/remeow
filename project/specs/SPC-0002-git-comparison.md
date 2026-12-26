---
id: SPC-0002
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0002, REQ-0072]
---

# Git worktrees and comparisons

## Scope

Remeow discovers native Git worktrees, chooses an immutable baseline, and models
the baseline, observed HEAD, index, and live filesystem independently. The
installed Git executable supplies repository metadata and historical objects. Raw
working-copy content is available on Unix and Windows.

## Boundary

The VCS interface exposes backend-scoped workspace and revision identities,
workspace enumeration, base resolution, historical file lookup, comparison,
and provenance capabilities. For Git the canonical per-worktree Git directory
is the workspace identity. Object IDs have the repository's native Git object
format. The content reader does not follow working-copy symlinks or traverse
nested repositories.

## Behaviour

- The default base is HEAD's commit at selection time, or an explicitly
  labeled empty tree for an unborn HEAD. `:base REV` resolves a new base.
  `r` or `:refresh` keeps the selected base and reads the current state again.
- `:worktrees` lists existing Git worktrees. Move with `j/k` and press Enter to
  open an available worktree. `:worktree N` selects by number. Switching opens a
  separate view with its own HEAD base and leaves both worktrees as they were. The
  row of the active worktree says "here", or "here, not committed" when it has
  changes. Other worktrees are not scanned for changes.
- A comparison reports baseline, index, and current versions of changed paths,
  including staged differences when the working file equals the base.
  Staged provenance compares the observed HEAD tree with the index. Working
  provenance compares actual bytes and mode with the index. Git attributes
  filters, external diffs and text conversion are outside raw comparison
  semantics.
- On Unix a comparison does not open a file that cannot differ. The file has the
  inode, size and both times that Git recorded in the index, both times are older
  than the index, the size is that of the blob, the mode is the same, and the
  base, HEAD and index name the same object. Files with a `filter` or
  `working-tree-encoding` attribute and entries with a special index flag are
  always read. ReMeow makes this check itself, because Git may run a filter for
  it. On Windows every file is read.
- A refresh takes the contents of a changed file from the comparison before it
  when the base and index name the same objects and the file has the same inode,
  mode, size and times. Both times must be at least two seconds older than the
  comparison that read it, so that a coarse clock cannot hide a write. This check
  does not depend on the watcher. Other files are read by up to four readers at
  once. Each reader asks Git for the objects of 32 files together and then reads
  the answers, up to 8 MiB in advance. Worktrees, references, recent commits and
  the list of files are read at the same time as the comparison.
- Nonignored new paths are marked untracked. Ignored paths are reported
  separately. Unique byte-identical additions and deletions are paired as
  renames. Conflict stages, sparse paths, symlinks, gitlinks, mode changes and
  binary files have typed representations. Gitlinks retain stored IDs without
  traversing submodule worktrees.
- Discovery, enumeration and comparison run in a background read lane and use
  read-only Git plumbing without optional index locks. Git path records use NUL
  delimiters. Terminal presentation escapes controls and non-UTF-8 bytes.
- A comparison can reuse bytes of historical regular and executable files
  that share a Git object ID. The cache belongs to one object reader and
  holds at most 4,096 blobs or 16 MiB of payload. Each file retains its own
  mode and is compared with the bytes read from disk.

## Historical review

**Compare with** (Leader `d` or `:compare_against`) has **A commit…**, **Two
revisions…** and **Where a branch began…** for Git. `:compare_commit` opens a
search in the newest 100 commits of all references. Tab changes the parent of a
merge commit. Text that matches no commit in the list is tried as a revision.
`:compare_commit REV [PARENT]` resolves an explicit commit and one-based parent
number. A root commit compares with the empty tree. `:compare_range BASE TARGET`
compares the two resolved trees; `:compare_merge_base BASE TARGET` requires one
unique common ancestor. Without arguments the range commands open a form with
**From** and **To**, and Tab changes the field. All historical comparisons retain
immutable object IDs across refresh, omit index and working copy content, and show
both endpoints in the header.

`:compare` or `:compare_live` restores the previous disk or checkpoint comparison,
including review projection, logical position and panel context. Historical source
can be expanded in the context pane and searched in diff scope. Historical target
directives carry the `revision` side, an immutable revision ID and a source
digest, independently of the live session baseline. Their anchors remain valid
after returning to live review when the exact original object is available. They
appear on source lines only in the matching revision. Accept, stage, reject, ask
to revert, protect, restore, pin, new checkpoints and task handoff are disabled in
historical review. `:open_editor` opens the current file in ReMeow and says that
the line is from an older version. The live thread history remains available for
discussion.

## Failure paths

The active comparison stays visible if a requested base or worktree cannot be
opened. A newer request supersedes a pending comparison. Unreadable, obstructed or
unstable paths record their unavailable state. A missing revision, a parent number
that the commit does not have, and a pair of revisions with no common ancestor or
with several of them report an error. The file reader retains up to one MiB per
file and the comparison retains up to 96 MiB of file contents. Large files carry
size and incomplete provenance when exact bytes are outside the capture. A
comparison that would exceed the total budget reports an error.
