---
id: SPC-0020
artifact: spec
status: live
revised: 2026-12-25
states: [REQ-0033]
---

# External editor destinations

## Scope

Run `:open_editor` from Explore or Review. When an editor
adapter is configured, the source pane also exposes **Edit**. From
a historical position, ReMeow opens the current file itself and says that the line is from an older version.
Without an adapter, ReMeow uses `VISUAL`, `EDITOR` or vi.

The [shared multiline composer](SPC-0056-multiline-composer.md) handles human-authored bodies.

## Boundary

Configure an `editor` with a Starlark module, an optional entry point and
a list of allowed editor command profiles. The module exports
`api_version = 1` and defaults to `open_editor(location, context)`.
The verified `location` supplies the absolute worktree and file paths,
the repository-relative path, a one-based line and a one-based byte column.

The recipe returns `mode`, `profile`, `destination`, optional typed
`args`, an optional `timeout_ms` and an optional `wait_for_editor`.
The profile has purpose `editor` and target kind `source`.
It can use whole-argument placeholders `{target.worktree}`,
`{target.path}` and `{target.line}`. Set a parameter when a host needs a
formatted argument such as Neovim's `+42`. The usual Starlark trust and
configuration precedence apply.

## Behaviour

- `foreground` suspends the TUI and runs the editor with terminal input
  and output. ReMeow restores the terminal and refreshes the source on
  return. The existing editor-window observation setting can retain the
  before and after images.
- `detached` runs the host command asynchronously. Success reports launch
  acceptance and the named destination. File changes appear in the worktree
  change indicator and `r` refreshes the view. When the host command
  reliably waits for the editor to finish, set `wait_for_editor = True`
  to refresh on successful exit. The detached timeout bounds the host
  command.

The [Rex example](../../examples/editors/rex-config.star) opens Neovim
in a separate tab in the current Rex session. Start ReMeow from a Rex
terminal so the example can use its `REX_BLOCK` address, and ensure the
Neovim executable is available to Rex. The sample keeps the current tab
focused. Copy [its module](../../examples/editors/rex-editor.star) beside
the configuration or start with `remeow --config /path/to/rex-config.star`.

## Failure paths

An unreadable source, missing destination, invalid profile or failed
launcher reports an error in the current view. An editor plan whose
worktree was left while preparing cannot suspend the new view. An already
accepted detached launch remains associated with the source from which it
was requested. Detached acceptance alone never claims an editor completed
or assigns observed changes to it.
