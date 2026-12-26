---
id: SPC-0035
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0040, REQ-0092]
---

# Codex CLI integration

## Scope

Load [codex-config.star](../../examples/adapters/codex-config.star) as
trusted ReMeow configuration. In **New Agent**, select Codex and a
configured model to open a normal interactive session in a new terminal
tab for the selected worktree. Use the binding picker to discover
existing Codex threads. This preset targets Codex CLI 0.174 and was
verified with 0.174.0.

## Boundary

The helper uses a short-lived local Codex App Server over stdio to read thread
metadata and save a named thread. It then invokes the configured terminal
launcher with the native `codex resume` entrypoint for that UUID. Launch leaves
the first model turn for the reviewer. Codex lists threads with history in
discovery, at most 20. The launch receipt shows the exact UUID of a newly named
empty thread.

A target records the canonical Codex home, exact thread UUID, and
worktree. The helper verifies an active, local root thread and its
saved working directory. ReMeow independently validates the checkout
and the current binding. The preset uses the configured Codex model
by default or passes the model selected in ReMeow to the interactive
resume. Codex retains the sandbox and approval settings of the local invocation.
[Codex App Server](https://learn.chatgpt.com/docs/app-server)

## Behaviour

Put [remeow-codex](../../examples/agents/remeow-codex) and
[remeow-receiver.sh](../../examples/agents/remeow-receiver.sh) in the same
directory with `remeow_terminal.py` and make the helper available on `PATH`. The scripts use
Python 3 and Bash. The preset opens a tab in the current Rex session.
Use an explicit local Rex endpoint and full session ID when launching from
outside Rex. A different launcher can accept the same executable and argument
vector.

To reopen a bound thread from the current terminal, use:

```sh
remeow-codex --workspace "$PWD" open "$THREAD_ID"
```

Merge the entries from
[codex-hooks.json](../../examples/agents/codex-hooks.json) into the appropriate
Codex hooks configuration and review them in Codex with `/hooks`.
[`remeow agents install codex`](SPC-0046-agent-setup.md) can write a separate
hooks file instead. The helper scopes its hooks to the thread and worktree
opened by the preset or the `open` entrypoint. Type `remeow review` in the
interactive session to request pickup instructions. Codex uses the normal shell
permissions to access the ReMeow state directory.

Session and turn hooks publish activity observations that expire after 30
seconds. A permission request reports `needs_attention` while Codex presents the
normal approval prompt. The reviewer decides on the request in Codex. A queued
item, activity report, and acknowledgement are separate events.
`:open_agent_terminal` focuses a verified live Rex tab opened through the
preset. The [native Rex registry](SPC-0063-native-rex-focus.md) persists
independently of the Codex thread identity. The focus helper rechecks the thread
and original terminal process. Codex hooks invalidate a previous terminal
observation when the native session changes or ends.
[Codex hooks](https://learn.chatgpt.com/docs/hooks)

The receiver can also be called directly from the interactive terminal.
The optional `--review-session` selects a named ReMeow session in the checkout.

```sh
remeow-codex --workspace "$PWD" receive "$THREAD_ID" list
remeow-codex --workspace "$PWD" receive "$THREAD_ID" comments list
```

Claim and acknowledge the exact delivery, post replies with stable
request IDs, and checkpoint the comments cursor after processing the
page. ReMeow uses the same thread UUID as the receiver identity across
restarts. The reviewer decides when to resolve a thread.

After a review or chat message is published, the preset runs `remeow-codex
wake THREAD DELIVERY`. The helper verifies the thread, worktree and active
binding, then uses `codex queue` to add a pickup message to that exact thread.
An open idle Codex session starts a turn with it. A busy session handles it
through Codex's queue, and a closed session keeps it until it is resumed.
The helper never types into the terminal, so it cannot answer a permission
prompt. The durable ReMeow delivery stays pending until acknowledgement. An
explicit retry queues another pickup message for the same delivery.

## Failure paths

A failed `codex queue` reports the notification as unavailable and leaves the
delivery pending.

An unavailable or archived thread, different Codex home, unexpected
checkout, or changed ReMeow binding prevents pickup. A failed launcher
reports the saved Codex UUID so the reviewer can reopen it. ReMeow
leaves a pending delivery in its queue. Expired or missing hook events leave
agent activity unknown. Use explicit pickup when the hooks are
unavailable.
