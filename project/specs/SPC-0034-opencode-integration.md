---
id: SPC-0034
artifact: spec
status: live
revised: 2026-12-22
states: [REQ-0039]
---

# OpenCode integration

## Scope

Load [opencode-config.star](../../examples/adapters/opencode-config.star)
as a trusted ReMeow configuration. Choose the OpenCode agent and a model
in **New Agent** to create a session in the selected worktree. Discovery
can also select an existing session for binding. The preset targets the
OpenCode 2.5 CLI and was checked with 2.5.1.

## Boundary

Configure an explicit authenticated HTTP loopback endpoint for
`opencode serve`. The client uses `OPENCODE_PASSWORD` through the process
environment. The preset uses OpenCode's CLI to verify the server endpoint
and version, compare the exact session ID and canonical directory, and
scope discovery to the selected checkout. Saved target observations
include the endpoint and OpenCode project ID. The ReMeow store validates
the workspace identity independently.

OpenCode owns model selection, credentials and permissions. The preset
creates a session without entering a prompt. Choosing `default` uses
OpenCode's default selection. A configured `provider/model` or
`provider/model#variant` is applied to the new session. OpenCode
validates that selection. [OpenCode CLI](https://opencode.ai/docs/cli/)
· [OpenCode API](https://opencode.ai/docs/build/api)

## Behaviour

Start an authenticated server on loopback. Keep the receiver helper and
`remeow-receiver.sh` together, and add their directory to `PATH` or
configure the helper's absolute path. Set the same endpoint in the
Starlark preset and the OpenCode plugin. Install the plugin by adding its
local directory to the trusted OpenCode configuration. The optional
`receiver` selects the helper executable, and `reviewSession` defaults to
`default`.

```json
{
  "plugins": [{
    "package": "/absolute/path/to/examples/agents/opencode-plugin",
    "options": {
      "server": "http://127.0.0.1:4096",
      "receiver": "/absolute/path/to/examples/agents/remeow-opencode"
    }
  }]
}
```

Open the selected session in its own worktree with
`opencode --server http://127.0.0.1:4096 --session SESSION_ID`.
Run `/remeow` to give the agent the receiver commands for the current
OpenCode session. The agent uses normal shell permissions to list and
claim packets, read a saved comment cursor, reply, and acknowledge the
exact delivery. Only the reviewer resolves threads. The option
`--review-session` selects a named ReMeow session in the checkout.
[OpenCode local plugins](https://opencode.ai/docs/build/plugins/)
· [OpenCode server commands](https://opencode.ai/docs/build/plugins/server/#commands)

A manual receiver uses the same contract. Export the server password in
the shell it runs from. On a headless client, use `opencode run --format
json --session SESSION_ID` from the exact checkout for an explicit turn.
The receiver identifies its consumer by the OpenCode session ID across
turns.

```sh
remeow-opencode --server http://127.0.0.1:4096 --workspace "$PWD" receive "$SESSION_ID" list
remeow-opencode --server http://127.0.0.1:4096 --workspace "$PWD" receive "$SESSION_ID" comments list
```

Run `receive SESSION_ID activity` to record a short-lived sample. It uses
the session's pending permission list and the server's active-session
list. A permission request reports `needs_attention`, a running session
reports `working`, and an inactive session reports `idle`. A queued
delivery, an activity sample, and acknowledgement are separate events.

## Failure paths

An unavailable server, invalid authentication, unexpected endpoint or
version, missing session, mismatched directory, or changed binding
prevents pickup. A model selection error after creation prints the new
session ID for recovery through discovery. The preset offers explicit
pickup. It advertises activity only from a fresh sample and leaves focus
and wake to the user's terminal setup.
