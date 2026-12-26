---
id: SPC-0021
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0034]
---

# Worktree task workflow

## Scope

From the worktree picker, choose **New** (`n`), **New with a task** (`t`) or
**Send a task** (`s`), which goes to the selected worktree. The corresponding
commands are `:new_worktree [BRANCH]`, `:new_task_worktree [BRANCH]`, and
`:send_agent_task [WORKTREE]`. `:new_worktree` opens worktree creation.
`:send_agent_task` or the button in General starts a task in the current worktree.
A worktree argument can be an available worktree's number, absolute path or
unambiguous branch name. Creation needs Git. A task can also start in a Jujutsu
workspace or a plain directory. Choose **New from an issue** (`i`) for the
separate [tracker workflow](SPC-0033-worktree-issues.md).

The [shared multiline composer](SPC-0056-multiline-composer.md) handles human-authored bodies.

## Boundary

**New worktree** shows the branch, the folder and where it starts from. Set
`agent_defaults.worktree_base`, `worktree_prefix` and an absolute
`worktree_directory` in Starlark to change the defaults. The base normally starts
at HEAD and the folder is beside the current worktree. The branch is `task-` with
the first number that no branch and no folder has. The folder has the name of the
branch, with `-` for `/`. Tab changes the selected field, Ctrl-u clears it and
Enter opens **Create this worktree?** In the task text Alt-Enter adds a line and
Ctrl-e opens an editor. The confirmation resolves the base to a commit and shows
the canonical destination. It leaves the checkout and branch untouched until
confirmed.

## Behaviour

ReMeow creates the linked checkout with native Git and opens the verified
worktree. The Git base is the checked-out commit. Existing source index
entries stay in the source worktree. A new task uses the destination's
settings and review session. A combined task carries the chosen goal and the
source pinned sections. Sending to an already-open worktree also reads
the pinned sections of the worktree it came from. Preview verifies each carried pin against the
destination's source. Changed or unavailable pins appear as omissions.
The source review keeps its own directives and thread history.

When the destination has a bound agent, the task opens the structured
handoff preview flow. Otherwise the agent picker opens. Confirm the
[agent launch and binding](SPC-0019-agent-launch-picker.md) or attach a
running agent and reopen `send_agent_task`. The final handoff preview shows
the destination and concrete recipient before publication.
The destination records its own checkpoint and durable task receipt.

## Failure paths

An existing path, branch or worktree registration prevents creation. Git validates
literal branch names before approval. Reserved names and branch shorthand are
rejected. Esc before approval returns to editing or cancels the operation.
Creation that has started cannot be cancelled. A missing parent folder, a folder
inside the Git data directory and a repository without a commit are refused.
Closing a modified draft keeps it. If agent launch or handoff fails, the checkout
stays available in `:worktrees` and the current TUI keeps the unsent goal and
carried pins available for retry. A task published successfully uses the normal
outbox receipt and acknowledgement. Retrying agent selection or delivery does not
recreate the checkout.
