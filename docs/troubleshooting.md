# Troubleshoot and recover

## No source or wrong comparison

Use `remeow --workspace /absolute/path` or `remeow --directory PATH` for a
plain directory. Check the sticky header and `:comparison` for the active
base and target. `:compare_live` returns from historical Review. `r` refreshes
working source after an outside change. A checkpoint compare shows net disk
changes even when Git is clean. Use `Space d` to select the intended snapshot.

## Agent has not received the review

Open `:messages` or `Space h`. A pending queue item belongs to the original
recipient. Check that it is the connected agent, the exact workspace and native agent session.
Use the configured `/remeow` pickup command if automatic notification is
unavailable, or `:open_agent_terminal` to focus the agent's terminal and respond to its
permission prompt. Use the same delivery ID for retry. An interrupted launch
may require inspecting the actual terminal before `:forget_launch confirm`.
An unavailable status signal leaves state unknown.

## Source reference is stale

A thread stays near its code when the agent rewrites the lines, and shows the
earlier text. If the place is wrong, select the right lines and use
`:thread_move`. If a picker or jump reports stale content,
search again or explicitly create a new mark. Preserve review decisions only
for source you have actually inspected.

## Language server or daemon is unavailable

Check server executable, workspace opt-in and filetype, then run `:lsp_start`
from supported source, or `:lsp_restart` when the server hangs. Review the launch preview and error output. Plain
source reading, grep and whole-word occurrence navigation work without LSP.
Document symbol search uses Rust or Markdown syntax when available, and
workspace symbol search falls back to literal repository search. Use
`remeow daemon status` to see
subscriptions and shared servers. `remeow daemon start` keeps a manually
started daemon running. `remeow daemon stop` stops shared services for all
clients on the same state directory; reopen or refresh to reconnect.

## Terminal appearance or keyboard problem

Use `?` for available action keys. `--no-mouse` leaves terminal selection
under terminal control. Choose ASCII glyphs, a high-contrast palette, or
`NO_COLOR=1 remeow` to work without color. `Alt-i` is the forward jump alias
where Ctrl-i cannot be distinguished from Tab. Maximize a focused pane if
your terminal is narrow. If a visual artifact cannot render, open it using
its external-viewer action. For text-only review evidence use:

```sh
remeow state review --json
```

The JSON view includes evidence, open and unread threads but does not advance
your read state. Exit status 1 reports an operation failure, 2 reports CLI
syntax, and cursor-reset commands may return 3. See the
[CLI contract](../project/specs/SPC-0014-comments-cli.md).

## Configuration errors and state locations

`remeow config check` prints source diagnostics; `remeow config show` reports
the effective redacted settings. `remeow config project-path` outputs the
private project overlay path. The default global config is
`${XDG_CONFIG_HOME:-$HOME/.config}/remeow/config.star` on Unix. State lives
in `${XDG_STATE_HOME:-$HOME/.local/state}/remeow` on Unix or under
`LOCALAPPDATA` on Windows when `XDG_STATE_HOME` is unset. Back up the entire
private state directory after stopping active ReMeow processes if you need
to retain snapshots, threads, and saved sessions. Avoid editing database files
while clients run.

## Uninstall

Close active reviewers and stop the daemon. If you installed agent pieces,
inspect `remeow agents list` and `remeow agents uninstall --help` for the
supported removal operation and scope. Preview a removal before changing
agent configuration. Existing agent login, model and unrelated hooks are
owned by that agent. For `cargo install`, run `cargo uninstall remeow`.
For an extracted archive, remove its PATH entries and the unpacked release
directory. Keep or separately remove the private user configuration and
state only when you have decided whether to retain your review history.
