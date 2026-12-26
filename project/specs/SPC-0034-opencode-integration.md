---
id: SPC-0034
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0039]
---

# OpenCode integration

## Scope

Load [opencode-config.star](../../examples/adapters/opencode-config.star)
as a trusted ReMeow configuration. Choose the OpenCode agent and a model
in **New Agent** to open the native OpenCode TUI in the configured
terminal for the selected worktree. Discovery can also select an
existing session for binding. The preset targets the
OpenCode 2.5 CLI and was checked with 2.5.1.

## Boundary

Configure an explicit authenticated HTTP loopback endpoint for
`opencode serve`. The client obtains its password from the process
environment or an absolute path in `REMEOW_OPENCODE_PASSWORD_FILE`.
The preset uses OpenCode's CLI to verify the server endpoint
and version, compare the exact session ID and canonical directory, and
scope discovery to the selected checkout. Saved target observations
include the endpoint and OpenCode project ID. The ReMeow store validates
the workspace identity independently.

OpenCode owns model selection, credentials and permissions. The preset
creates a session and opens it with the native `opencode --server URL
--session SESSION_ID` invocation. The reviewer enters the first prompt.
Choosing `default` uses
OpenCode's default selection. A configured `provider/model` or
`provider/model#variant` is applied to the new session. OpenCode
validates that selection. [OpenCode CLI](https://opencode.ai/docs/cli/)
· [OpenCode API](https://opencode.ai/docs/build/api)

## Behaviour

Start an authenticated server on loopback. Keep the receiver helper and
`remeow-receiver.sh` together, and add their directory to `PATH` or configure
the helper's absolute path. Set the same endpoint in the Starlark preset and the
OpenCode plugin. Set the Rex socket and session in the terminal command or
replace it with a launcher that accepts an executable and its argument vector.
For the default Rex preset, set `REMEOW_OPENCODE_PASSWORD_FILE` to the absolute
path of a user-owned file with mode 0600 containing the server password on one
line. A symbolic link, a file that others can read or one above 4096 bytes is
refused. The Rex config stores the reference. The helper loads the password into
the environment of the native OpenCode process. Install the plugin by adding its
local directory to the trusted OpenCode configuration. The optional `receiver`
selects the helper executable, and `reviewSession` defaults to `default`.

```json
{
  "plugins": [
    {
      "package": "/absolute/path/to/examples/agents/opencode-plugin",
      "options": {
        "server": "http://127.0.0.1:4096",
        "receiver": "/absolute/path/to/examples/agents/remeow-opencode"
      }
    }
  ]
}
```

The launcher opens the selected session in its own worktree. To reopen
that session in the current terminal, use `remeow-opencode --server
http://127.0.0.1:4096 --workspace "$PWD" open SESSION_ID`.
Run `/remeow` to give the agent the receiver commands for the current
OpenCode session. The agent uses normal shell permissions to list and
claim packets, read a saved comment cursor, reply, and acknowledge the
exact delivery. Only the reviewer resolves threads. The option
`--review-session` selects a named ReMeow session in the checkout.
[OpenCode local plugins](https://opencode.ai/docs/build/plugins/)
· [OpenCode server commands](https://opencode.ai/docs/build/plugins/server/#commands)

A manual receiver uses the same contract from the terminal. Export the
server password in the shell it runs from. The receiver identifies its
consumer by the OpenCode session ID across turns.

```sh
remeow-opencode --server http://127.0.0.1:4096 --workspace "$PWD" receive "$SESSION_ID" list
remeow-opencode --server http://127.0.0.1:4096 --workspace "$PWD" receive "$SESSION_ID" comments list
```

Run `receive SESSION_ID activity` to record a short-lived sample. It uses the
session's pending permission list and the server's active-session list. A
permission request reports `needs_attention`, a running session reports
`working`, and an inactive session reports `idle`. A sample expires after 30
seconds. Discovery lists at most 20 sessions. A queued delivery, an activity
sample, and acknowledgement are separate events.

## Native pickup notification

Set `notify = True` in the trusted Starlark preset to enable notification
after queuing a review or message from the workbench. Reconnect any bound
session that predates persisted observations. The preset stores the exact
observation in the user's ReMeow state directory. The receiver verifies
the endpoint, worktree and active binding before addressing the registered
`remeow` command to that session with the delivery ID. OpenCode queues the
command if the session becomes busy after the readiness check. The command
handles only the named delivery. The receiver uses `claim` and `ack` for
a review packet and `comments delivery` and `comments ack` for a chat ID.
Neither path advances the shared comments cursor. When handling a page
during manual pickup, the receiver checkpoints after processing the page.

Notification requires an idle session and no outstanding permission request.
A failed readiness check leaves the item eligible for retry. Once a command
submission starts, repeating it cannot start another turn for the same
delivery. Use the native `/remeow` command to recover a pending item after
an uncertain response. The TUI distinguishes sending the notification from
acknowledgement by the agent. Manual pickup remains available with either
configuration.

## Failure paths

An unavailable server, invalid authentication, unexpected endpoint or
version, missing session, mismatched directory, or changed binding
prevents pickup. A model selection error or launcher failure after
creation prints the new session ID for recovery through discovery. The preset advertises activity only from a fresh sample.
Focus remains configurable through the user's terminal setup.
