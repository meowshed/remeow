---
id: SPC-0048
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0050]
---

# Native GitHub Copilot CLI sessions

## Scope

The preset supports GitHub Copilot CLI 1.0 and opens the normal interactive
session with the selected model and an exact UUID. The launcher waits for the
native workspace record for 10 seconds before offering the session for binding.
Copilot CLI 1.0.129 supplies the reference record layout.

## Boundary

Keep the executable `examples/agents/remeow-copilot`, `copilot-plugin/`
and `remeow-receiver.sh` in the same directory. Load the
`examples/adapters/copilot-config.star` example and `copilot.star` from
a trusted config. Point the helper and terminal profiles at your
installation. Choose models already available to your Copilot CLI.

The example terminal command opens a background Rex tab. The helper loads
the local ReMeow plugin for this invocation. Copilot retains its
configuration, login, workspace trust and tool approval flow.

## Behaviour

Open New Agent to choose Copilot and approve launch. Bind the exact returned
session. Discovery checks the native session records for the selected worktree
and lists at most 20. Run `remeow-copilot --workspace "$PWD" open UUID` to
resume a discovered session with the plugin and the same consumer identity.

Use the `/remeow` skill inside that Copilot session to pull a review or
read new thread messages. The receiver verifies the native UUID, canonical
workspace, Copilot state location and saved ReMeow binding. It uses
idempotent replies and persists the cursor after explicit checkpointing.

## Failure paths

Missing session metadata, a different worktree and a replaced binding prevent
pickup. Pending messages remain queued until the correct client claims them. The
agent's tool and workspace permission prompts stay in its native terminal. The
preset has no activity reports, so activity stays unknown. It has no wake or
focus profile either. Queued work waits until the reviewer runs `/remeow`.
