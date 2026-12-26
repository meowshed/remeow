---
id: SPC-0047
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0049]
---

# Native Pi sessions

## Scope

The Pi 1.8 preset opens an ordinary interactive terminal using the selected
model and a full native session UUID. The launcher waits for the extension's
session observation for 10 seconds and returns it for the user to bind.
Discovery lists observations in the current worktree, at most 20. Restart Pi
with the same UUID to continue that conversation and retain its unread cursor.

## Boundary

1. Keep the executable `examples/agents/remeow-pi`, the file
   `remeow-pi-extension.ts`, `remeow_terminal.py`, `remeow_wake.py` and
   `remeow-receiver.sh` in the same directory.
2. Copy `examples/adapters/pi-config.star` and `pi.star` into a trusted
   ReMeow config directory. Set `helper` to the helper's absolute path,
   select your available Pi models and configure the terminal launcher.
   The Rex example opens a background tab in a chosen session.
3. Use New Agent to pick Pi and a model. Review the launch and bind the
   returned session. To resume an observed session from a terminal, run
   `remeow-pi --workspace "$PWD" open UUID`. Supply the same native Pi
   directories for discovery, launch and resume if you use custom paths.

## Behaviour

`/remeow` in the Pi TUI checks the current binding and starts a turn that
can claim queued reviews, read unread messages, reply and acknowledge
through the local CLI. The user can retry after enabling any permissions
Pi needs. The shared receiver uses stable request IDs for replay and only
advances the reader cursor after an explicit checkpoint. The reviewer
resolves directives.

After a review or chat message is published, the preset runs `remeow-pi wake`.
The extension receives the private signal for its exact session and starts a
turn, or queues a follow-up message while Pi is working. A session that has
exited or was opened without the extension reports an unavailable notification.

The extension records the exact native session under the private ReMeow state
directory. The receiver verifies the saved file header, Pi settings locations,
canonical workspace and active ReMeow binding. Pi creates its transcript after
the first model turn. A freshly observed but unwritten session has a
registration window of 120 seconds.

## Failure paths

A missing transcript for a recorded, persisted session makes the target
unavailable.

Lifecycle hooks report idle, working and offline. A report expires after 30
seconds. A missing signal yields unknown status. Native permission prompts
remain in the agent terminal. Pickup in a busy session leaves the queue
available for an idle turn. ReMeow sends no terminal keystrokes as part of this
preset.
