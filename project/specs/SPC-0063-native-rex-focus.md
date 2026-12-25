---
id: SPC-0063
artifact: spec
status: live
revised: 2026-12-25
states: [REQ-0092]
---

# Native agent Rex terminal identity

## Boundary

Native Claude Code, Codex and Antigravity observations retain their provider
identity independently of a terminal. Their trusted focus profiles declare
`focus_from_binding = True` and receive the exact native fields of the current
binding as the expected identity. The helper independently verifies the
provider observation and the live terminal. Other adapters continue to use
their explicit observation document. Existing handoff and comment identities
are unchanged when an agent opens a new terminal.

## Behaviour

A native helper launched inside a local Rex block obtains the full block,
session and window IDs through Rex's CLI. It records the local Unix endpoint,
Rex server instance, original child PID and process start time. The shared
`remeow_terminal.py` helper writes an atomic private observation under
`$XDG_STATE_HOME/remeow/terminals` (default `~/.local/state/remeow/terminals`).
The observation includes the native provider, workspace, instance and target
fields. AGY links the terminal to the native root conversation reported by
its hook. A new native registration replaces the observation for the same
block. The Claude and Codex session hooks invalidate an observation when their
known session ends or is replaced. AGY reports the observed root conversation
on startup. The live process check also rejects an exited agent. Terminal focus revalidates the native identity, server
instance and original child process, then focuses the full block using its
current session and window from Rex. This allows moving a live block between
windows or sessions without changing the saved agent binding.

Leader `T` in the workbench or conversation invokes the configured focus
profile. Focus performs only the Rex block focus action; it has no terminal
input, submission or permission behavior. The native receiver retains the
same pull queue. Codex is notified through its own thread queue, as described
in [the Codex integration](SPC-0035-codex-integration.md), without terminal
input. The current Claude and AGY presets have no verified way to wake an
arbitrary interactive terminal without possible permission-prompt
interference. The local queue and explicit native pickup
remain available. Native agent hooks can signal pending feedback on the next
user prompt.

## Failure paths

Missing registrations, unavailable servers, recycled processes, ambiguous
live terminals and unavailable provider identity fail focus with an actionable
diagnostic. The binding and queue remain intact. A terminal opened outside
Rex can still consume feedback and has no Rex focus observation. Reopen through
the configured launcher to register a Rex terminal. An old observation does
not authorize input to a different process or automatic wake.
