# Receive a queued review from a CLI agent

Run the [wrapper](remeow-receiver.sh) in the bound Git worktree. Give it
the binding ID from `remeow agent status`, a provider target observation
and a stable consumer ID that survives the receiver's restart. The wrapper
uses the local `remeow` in PATH. Set `REMEOW_BINARY` to select another
binary and `REMEOW_SESSION` to select a named review session.

```sh
export REMEOW_BINDING=1
export REMEOW_OBSERVED=/path/to/observed-target.json
export REMEOW_CONSUMER=codex-review

bash /path/to/remeow-receiver.sh list
bash /path/to/remeow-receiver.sh claim "$delivery_id"
bash /path/to/remeow-receiver.sh ack "$delivery_id"
```

Invoke those commands from an agent instruction or an existing agent hook.
Claim returns the immutable packet. Persist the receiver's acceptance
before acknowledging so it can recover the same claim after a restart.
An identical acknowledgement is safe to repeat.

For a non-interactive Codex worker, use `codex exec` in that worktree.
The worker needs write access to its ReMeow state directory to claim and
acknowledge deliveries. [Codex non-interactive mode](https://learn.chatgpt.com/docs/non-interactive-mode)

## Claude Code hooks

[claude-hook.py](claude-hook.py) and [claude-settings.json](claude-settings.json)
are a scoped hook example for Claude Code. Put the hook and receiver wrapper
on the agent's `PATH`. Use an observation whose provider is `claude` and
set `REMEOW_CLAUDE_SESSION` to the exact Claude session UUID. Start Claude
with `--session-id "$REMEOW_CLAUDE_SESSION" --settings /path/to/claude-settings.json`.
The hook verifies that UUID and the worktree in every event. It reports
observed activity to `remeow agent activity` and adds a pickup hint on
prompt submission when the bound queue or saved comment cursor has new
work. The agent still claims, replies and acknowledges via the CLI.

A native permission notification reports `needs_attention` while fresh.
The hook sends no decision to the permission prompt. Its activity expires
when the provider sends no fresh events. The default CLI settings and
permission mode stay with Claude Code, and any project-specific tool
configuration stays in the agent's settings.
[Claude Code hook events](https://code.claude.com/docs/en/hooks)

## OpenCode

The [OpenCode preset](../adapters/opencode-config.star) opens native interactive sessions
and discovers existing sessions for binding. Keep the [receiver helper](remeow-opencode) next
to the existing receiver wrapper. Install the [OpenCode command
plugin](opencode-plugin/index.js) to make `/remeow` available in bound
sessions. Setup, explicit resume and verified activity are described in the
[OpenCode integration specification](../../project/specs/SPC-0034-opencode-integration.md).

## Codex CLI

The [Codex preset](../adapters/codex-config.star) configures thread
discovery and creation. Keep the [receiver helper](remeow-codex) next
to the existing receiver wrapper. Optionally install
[Codex hooks](codex-hooks.json) for interactive pickup and observed
activity. The [Codex integration specification](../../project/specs/SPC-0035-codex-integration.md)
covers setup and exact interactive resume.
