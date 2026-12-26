---
id: SPC-0045
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0024]
---

# Sapling review

## Scope

The [Sapling config](../../examples/vcs/sapling-config.star) loads the [provider
module](../../examples/vcs/sapling.star) for a native `.sl` checkout. The
[compatibility tests](../../tests/sapling.rs) use the `sl` on PATH or in
`REMEOW_TEST_SAPLING`, and do nothing without one. Copy both files into your
config directory or load the example with `--config`. From the checkout inspect
and approve the named profiles with `remeow vcs doctor sapling`.

## Boundary

ReMeow uses the [Starlark provider contract](SPC-0044-starlark-vcs.md).
The preset uses Sapling metadata and reads current source from disk.
The read profiles preserve repository history, the parent and tracked
file decisions. Sapling may refresh its own treestate and store indexes
during reads. The preset disables Blackbox activity logging. It applies
to native local checkouts with standard Sapling settings.

## Behaviour

Open the checkout with `--vcs sapling` or use auto detection after setup. The
default base is the checked-out parent, or the empty revision for an unborn
repository. Choose a commit with `:base REVSET`. The chosen revision must identify
one immutable commit. A clean merge with multiple parents requires an explicit
revision. Sapling may classify added files as modified in that state. ReMeow uses
the requested revision to distinguish those changes. `:compare` switches between
the pinned Sapling base and a retained filesystem checkpoint, and
`:compare_against` lists them.

Sapling status distinguishes changed, scheduled additions and removals,
missing tracked paths, unknown paths and ignored files. Unique copies
whose old paths are removed appear as moves. Copies within the checkout
keep their source and destination in the review header. Large historical
files and unsupported types appear as unavailable. Read source, add
directives and send a durable handoff through the usual ReMeow commands.

## Failure paths

The preset reports local Sapling config, sparse and Eden checkouts, and
merge state outside its supported read profile. A revision expression
matching multiple commits requires a more specific base. Use Sapling to
resolve merge conflicts before reviewing the result.
Filesystem Review remains available for a checkout outside the preset's
scope. Stage and worktree creation use the Git backend.
