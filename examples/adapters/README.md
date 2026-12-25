# Local multiplexer presets

Use the worktree queue and [CLI receiver](../agents/README.md) for normal
agent traffic. Terminal focus, paste and receiver acknowledgement are
separate operations. Terminal focus is available from the worktree
conversation through `:open_agent_terminal`.

## tmux and Zellij

The [configuration](multiplexers-config.star) registers the two host
profiles. Put [multiplexer.py](multiplexer.py) on your `PATH` or set
`helper` to its absolute path. Use your existing agent settings for the
model and tool access. These presets verify tmux 3.8a and Zellij 0.46.1.
The helper needs Python 3.9 or later and runs on Unix.

Generate an observation in the worktree. Give tmux its local server socket
and exact numeric session and pane IDs (`$N` and `%N`). In Zellij use
an explicit socket directory, full session name and `terminal_N`. Give a
Zellij pane a unique title of the form `remeow-` followed by 32 lowercase
hex digits. For example, use `zellij run --cwd "$PWD" --name "$tag" -- codex`
inside that session. An existing explicit-command pane can be named before
observation. Use a single attached client for terminal focus. Zellij routes
CLI focus to its last interactive client. If the host cannot confirm the
move, select the bound client and retry.

```sh
multiplexer.py tmux observe --socket /path/to/local/socket \
  --session '$0' --pane '%2' --workspace "$PWD" --provider codex \
  --observation-file /path/to/local/target.json > /path/to/local/target.json
remeow agent connect /path/to/local/target.json
```

Keep the observation outside the repository. Passing `--observation-file`
lets `:open_agent_terminal` use it directly. The focus helper rechecks pane identity,
worktree, host version and current client before requesting focus. A
restarted tmux server, recycled pane or stale Zellij title requires a new
observation. The [tmux launch configuration](tmux-launch-config.star)
reuses the transport preset and supplies a socket, session and agent/model
catalogue. It runs the chosen agent in a new host pane and returns its
observation for binding. Use the same functions with `"zellij"` or supply
your own commands through [agent lifecycle profiles](../../project/specs/SPC-0018-agent-integration-lifecycle.md).
The [Rex editor profile](../editors/rex-config.star) shows the separate
editor configuration.

## Native provider sessions in Rex

The Claude Code, Codex and AGY presets launch into the current Rex session.
Keep `remeow_terminal.py` alongside the native provider helpers. The native
session and recorded Rex process are verified again when `:open_agent_terminal` focuses
its tab. Moving or reopening the terminal preserves the provider binding.
See [native Rex terminal identity](../../project/specs/SPC-0063-native-rex-focus.md).
For the disposable live focus smoke test run:

```sh
python3 tests/fixtures/rex_native_smoke.py
```

## Explicit compatibility export

Use `remeow adapter preview` and `remeow adapter execute` with a target
list containing the `target` object from the observation. The tmux and
Zellij presets paste only into a cooperating receiver that is explicitly
waiting for a payload. That receiver displays its unique tag with a
`:ready` suffix. The tmux server additionally checks bracketed paste mode,
process identity and pane availability before delivering the literal buffer.
Both helpers preserve newlines and Unicode, reject terminal control bytes,
and leave submission to the receiver. Zellij's native paste command takes
its payload as an argument. Use the queue for private review data and for
agent sessions that are busy, awaiting permission, or of unknown readiness.

The [Rex and file examples](config.star) can be configured independently.
The Rex example uses an explicit Unix server and full session/block IDs.
For terminal focus, put [rex-focus.sh](rex-focus.sh) on PATH and include the
full window ID in the target fields. The [Rex adapter](rex.star) exposes
the simple compatibility export independently of agent traffic.
A clipboard profile can use `pbcopy` on macOS and the fixed `clipboard`
recipient kind. The [clipboard example](clipboard-config.star) receives
only the explicitly previewed payload. A clipboard targets document contains
`[{"id":"clipboard","kind":"clipboard","fields":{"scope":"local"}}]`.

## Repeat the host smoke tests

```sh
python3 tests/fixtures/multiplexer_smoke.py tmux /path/to/tmux
python3 tests/fixtures/multiplexer_smoke.py zellij /path/to/zellij
python3 tests/fixtures/rex_adapter_smoke.py /path/to/remeow
python3 tests/fixtures/claude_hook_smoke.py /path/to/remeow
```

Each test starts its own local server or session and two fixture panes.
It checks literal bytes in the selected pane, rejects a stale or unready
recipient, confirms native focus and verifies the model argument in a
newly launched fixture pane. The fixture readers are
plain programs using bracketed paste.

- [tmux manual](https://github.com/tmux/tmux/blob/3.8a/tmux.1)
- [Zellij CLI actions](https://zellij.dev/documentation/cli-actions.html)
- [Zellij session socket rules](https://zellij.dev/documentation/faq.html)
