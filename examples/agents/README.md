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
