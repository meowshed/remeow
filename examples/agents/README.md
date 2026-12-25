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

## Claude Code

The [Claude preset](../adapters/claude-config.star) discovers ordinary local
interactive Claude Code sessions and launches a selected model in your
terminal. Put `remeow-claude`, `remeow_terminal.py`, `remeow_wake.py` and
`remeow-receiver.sh` together on PATH and load `claude-config.star` with `claude.star`. The helper
requires Claude Code 2.1.356 or later in the 2.1 series. It supplies scoped
hooks when launching and leaves the CLI's settings and approval prompts
intact. Existing interactive sessions appear through native discovery.

From a bound agent session use `remeow review` or invoke the scoped receiver
explicitly, substituting the session UUID from ReMeow:

```sh
remeow-claude --workspace "$PWD" receive "$SESSION_ID" list
remeow-claude --workspace "$PWD" receive "$SESSION_ID" comments list
```

Use `:open_agent_terminal` to focus a verified live Rex terminal opened through the
preset. Complete any native onboarding or permission prompt in Claude. The
[Claude integration specification](../../project/specs/SPC-0062-claude-code-integration.md)
describes discovery, resume and hook behavior. Existing explicit-observation
integrations can still use the standalone [Claude hook example](claude-hook.py)
and [settings file](claude-settings.json).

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
to `remeow_terminal.py` and the existing receiver wrapper. Optionally install
[Codex hooks](codex-hooks.json) for interactive pickup and observed
activity. The [Codex integration specification](../../project/specs/SPC-0035-codex-integration.md)
covers setup and exact interactive resume.
