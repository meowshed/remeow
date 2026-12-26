---
id: SPC-0012
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0025]
---

# Agent binding

## Scope

A review session can connect a specific running CLI agent. The binding is
private local worktree state shared by the TUI and CLI. An external
integration can supply the observed identity of an existing instance.

## Boundary

A version 1 target document describes the canonical worktree root and the
identity fields an adapter will check again before transport or inbound
operations. For example:

```json
{
  "version": 1,
  "adapter": "local-tmux",
  "provider": "tmux",
  "instance": "local-agent-launch-7",
  "label": "Agent in pane 2",
  "workspace": "/projects/task-tree",
  "target": {
    "id": "pane-2",
    "kind": "pane",
    "fields": {
      "server": "/tmp/tmux/example",
      "pane": "%2"
    }
  }
}
```

`instance` must distinguish agent runs that reuse a terminal target. The adapter
supplies a fresh observation from the agent or host before each verification. A
match confirms identity against the saved record. Liveness requires evidence
from the adapter and the saved binding reports unknown availability. A document
has at most 72 KiB, `instance` at most 512 bytes and `label` at most 128 bytes.

## Behaviour

- `:agent_connect` lists the adapters that can look for running agents. Move
  with `j/k` or arrows. Enter looks for the sessions of the current worktree,
  and Enter on a session connects it. The list says which agent is replaced.
  Empty results lead back to the adapters. **Read a target file… (advanced)**
  retains the explicit observation document flow, also available via
  `:agent_connect TARGET_FILE`, and asks before connecting. The explicit
  document can identify any available worktree in the repository. Use Ctrl-`w`
  to open the worktree picker. In `:worktrees`, select a row and press `u` or
  click **Connect agent** to constrain discovery or the explicit document to
  that worktree.
- Leader `g` or `:agent_status` opens the agent window. It says what the agent
  does and offers to open it (`o`), start one (`n`), use a running one (`u`) and
  disconnect (`d`), with its folder and session below.
- `remeow agent connect TARGET_FILE` accepts a file or `-` for stdin.
  `remeow agent status` reads the saved binding. Integrations use
  `remeow agent verify BINDING --observed TARGET_FILE` to validate an observed
  identity and `remeow agent disconnect BINDING` to clear the active binding.
  `--session` selects a session and `--worktree` selects an existing worktree in
  the current repository. `--json` returns the versioned response with the
  binding or null and observed availability. `connect` creates the review
  session when it does not exist. Connecting the instance that is already
  connected keeps its binding ID.
- Staging a bound packet records the binding generation in the same
  transaction as the packet and snapshot. Replacement changes the
  default for future packets. A retry or acknowledgement checks the
  generation and fresh observation of the original recipient.

## Failure paths

A mismatched worktree or instance fails verification. If the binding
changes before a session is connected, connecting fails and the list shows the
new binding when it is opened again. A stale binding ID cannot disconnect the
replacement or acknowledge a packet owned by it. The original delivery
can still be completed using matching evidence from the original agent.
