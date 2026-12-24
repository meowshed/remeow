---
id: SPC-0012
artifact: spec
status: live
revised: 2026-12-24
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

`instance` must distinguish agent runs that reuse a terminal target. The
adapter supplies a fresh observation from the agent or host before each
verification. A match confirms identity against the saved record. Liveness
requires evidence from the adapter and the saved binding reports unknown
availability.

## Behaviour

- Leader `a` or `:agent_connect` opens the configured discovery adapter
  picker for the current worktree. Move with `j/k` or arrows and press Enter
  to preview the discovery command. Confirm execution and select a returned
  instance. The binding preview shows the exact worktree and instance.
  Enter or click **confirm binding** to save. Empty results explain how to
  return to the adapter picker. **Enter target file (advanced)** retains the
  explicit observation document flow, also available via `:agent_connect
TARGET_FILE`. The explicit document can identify any available worktree
  in the repository. Use Ctrl-`w` to open the worktree picker. In
  `:worktrees`, select a row and use Leader `a` or click **Connect agent to
  selected worktree** to constrain discovery or the explicit document to
  that worktree.
- Leader `g`, `:agent_status`, or the agent status button shows the active
  worktree's binding. Change it with the connect action. Disconnect with
  `:agent_disconnect`, the status dialog action or Alt-`x` from that
  dialog.
- `remeow agent connect TARGET_FILE` accepts a file or `-` for stdin.
  `remeow agent status` reads the saved binding. Integrations use
  `remeow agent verify BINDING --observed TARGET_FILE` to validate an
  observed identity and `remeow agent disconnect BINDING` to clear the
  active binding. `--session` selects a session and `--worktree` selects
  an existing worktree in the current repository. `--json` returns the
  versioned response with the binding or null and observed availability.
- Staging a bound packet records the binding generation in the same
  transaction as the packet and snapshot. Replacement changes the
  default for future packets. A retry or acknowledgement checks the
  generation and fresh observation of the original recipient.

## Failure paths

A mismatched worktree or instance fails verification. If the binding
changes while the preview is open, confirm fails and the next preview
shows the new binding. A stale binding ID cannot disconnect the
replacement or acknowledge a packet owned by it. The original delivery
can still be completed using matching evidence from the original agent.
