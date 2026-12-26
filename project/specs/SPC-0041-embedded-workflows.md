---
id: SPC-0041
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0046]
---

# Embedded review workflows

## Scope

Scripts can compose the same local checkpoints, thread cursors and durable
handoffs used in the terminal. An external workflow owns its task selection
and approval stages. ReMeow validates the review state and shows it in the
current worktree. The interactive TUI displays the default review session.
Headless operations also accept named review sessions.

## Boundary

Use `--workspace PATH` to select a Git worktree explicitly, or
`--directory PATH` for a plain directory. Relative command paths are resolved
from the worktree selected with `--workspace`, and from the current directory
with `--directory`. Use `--session ID` with state, agent, handoff and
comments commands. For the interactive session use `default`.

`state --json` emits one JSON object with `version`, `workspace`,
`session_id`, `result`, and `data`. Checkpoint diffs report native
components for each changed path and identify the starting snapshot.
An absent earlier checkpoint produces a successful response with a null
`snapshot_id` and an empty change list. A missing explicit snapshot is an
error. Errors exit with status 1 and a diagnostic on stderr. With `--json`,
`handoff` and `comments` also print an error object on stdout. A comment cursor
that must be reset exits with status 3. Invalid command
syntax exits with status 2. Successful operations exit with status 0.

A reference contains a `kind`, stable `id`, `label`, and an HTTPS `url`
or repository-relative packet `path`. Kinds are `requirement`,
`specification`, `task`, `check`, and `artifact`. A `version` and a short
`note` are optional. When a reference has both, the path opens. The JSON input
has at most 32 KiB, and a session holds up to 48 references. A check reference
must identify its checked input as a Git commit, checkpoint, or unknown. It can
include an outcome of `passed`, `failed`, `pending`, or `unknown`. A commit
needs its full ID. Commit and checkpoint IDs must exist in the selected
workspace or review session.

## Behaviour

Start with a checkpoint and a goal. To include a spec revision or task
record, put its reference in the same session before opening the preview.
For example, after a workflow approves a specification, add it with the
following commands.

```sh
remeow --workspace "$workspace" state --session default capture --json
remeow --workspace "$workspace" state --session default references put spec.json --json
remeow --workspace "$workspace" handoff --session default preview --task --goal "$goal" --json
```

`spec.json` can contain a document path or an upstream source link.

```json
{
  "kind": "specification",
  "id": "SPC-0042",
  "label": "Date parsing contract",
  "version": "2",
  "path": [{ "encoding": "utf8", "value": "design.md" }]
}
```

Use a `task` reference and its source URL for an issue-driven workflow.
An ad hoc task can go straight to preview with a goal. The same
`handoff send --approve TOKEN` publishes the previewed packet for the
currently bound agent. The existing [handoff contract](SPC-0015-durable-handoff.md)
covers claim and acknowledgement. Retrying the same approved operation
returns its original receipt. Use [comment cursors](SPC-0014-comments-cli.md)
and caller message IDs when a workflow restarts.

`state references put FILE` reads standard input when `FILE` is `-`.
`state references list` shows the saved references, and
`state references remove KIND ID` removes one. The session must be saved first,
for example with `capture`.

`:references` opens the current session's saved references. Press Enter to
follow the selected path or open its source link. Source paths that carry
a checked input open after ReMeow verifies the file against the specified
commit or checkpoint. Press `r` to reload changes made by another process.
Use `Alt-e` in the handoff draft to toggle inclusion, or
`--no-references` in the headless preview and send commands. Packets with
references use schema version 3. Older packet schemas remain readable.
Use `remeow packet schema --version 3` to inspect the extended format.

## Failure paths

Putting the same kind and ID again replaces that reference in its session.
An identical retry leaves its state version intact. A concurrent change
is retried against the latest state up to three times, and then the command
fails and asks for a retry. Invalid input leaves the saved references as they
were. A changed reference invalidates a
prepared approval. When a saved version or local path is unavailable,
ReMeow reports why the source could not open and preserves the review
position. References to old inputs keep their original provenance after
subsequent commits or handoffs.
