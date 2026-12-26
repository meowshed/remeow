---
id: SPC-0043
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0022]
---

# Jujutsu review

## Scope

ReMeow opens native and colocated Jujutsu workspaces using `jj` from PATH.
The verified CLI is Jujutsu 0.48. The nearest repository root wins. At a
colocated root, the default is Jujutsu. Pass `--vcs git` or set
`REMEOW_VCS=git` to use the Git view. The two backends have independent
workspace identities and local review state.

## Boundary

Opening or refreshing leaves the Jujutsu working copy, operation history,
and backing Git refs untouched. Stage and worktree creation use the Git
backend. Reverse patch export and recovery evidence follow
[the shared safety boundary](SPC-0023-reverse-patch.md).

## Behaviour

The default base `@-` is the single parent of the recorded working-copy commit.
Use `:base REVSET` when the revision has multiple parents or when reviewing
another baseline. A revset must select one commit. ReMeow pins its immutable
commit ID. Base completions show the 32 latest revisions with commit and change
IDs.

The base comes from Jujutsu's commit tree. The right-hand side reads files
from disk, including untracked paths accepted by the ignore rules. Known
historical paths remain visible across renames and deletions. Conflicts,
symlinks, gitlinks, and unsupported or too large files remain visible with
their available metadata and content.

`:worktrees` lists existing Jujutsu workspaces by name. Review state and
navigation are scoped to each checkout. Filesystem checkpoints capture disk
contents and can be compared after an agent rewrites or commits changes. Use
`:compare` to return to the pinned base from a checkpoint. Explore, directives,
conversations, handoff and the reverse patch preview use the common commands.
Comparison of two past revisions needs Git.

## Failure paths

When the provider detects that the checkout has a stale working-copy commit, the
review shows a notice while comparing bytes that are present on disk. Use
`jj workspace update-stale` in a separate terminal if you intend to update the
checkout. Divergent operations, unsupported tree formats and missing tooling are
surfaced as provider errors, and so are more than 100,000 paths. A prior valid
view stays available when refresh fails.
