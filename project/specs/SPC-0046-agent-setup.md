---
id: SPC-0046
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0048]
---

# Agent integration setup

## Scope

Use `remeow agents` to install and inspect the ReMeow pieces of Codex CLI
0.174 and OpenCode 2.5. Both presets use the agent's native interactive
session and the same [receiver contract](SPC-0015-durable-handoff.md).
Provider authentication and terminal launch use the existing
[Codex](SPC-0035-codex-integration.md) and
[OpenCode](SPC-0034-opencode-integration.md) setup.

## Boundary

Installation and uninstallation require an explicit `--scope user` or
`--scope project`. List and doctor use the user scope by default. The user scope
is `CODEX_HOME` or `~/.codex` for Codex, and `$XDG_CONFIG_HOME/opencode` or
`~/.config/opencode` for OpenCode. Project setup uses the selected checkout's
`.codex` or `.opencode` directory. The launch adapter can use the installed
helper's absolute path from the command output.

Each preset has a local ownership record with fingerprints of its files. Repeat
installs update only owned, unchanged files. The installer uses a lock and
records pending steps before changes, then publishes each file atomically. Dry
runs and diagnostics leave configuration files untouched. Codex hook trust
remains a decision in the native `/hooks` interface. The installer never edits
an existing configuration file of the user.

| Preset   | Managed files                                                                                                         |
| -------- | --------------------------------------------------------------------------------------------------------------------- |
| Codex    | `hooks.json` and `remeow-codex`, `remeow-receiver.sh`, `remeow_terminal.py` in `remeow/`                              |
| OpenCode | `remeow-opencode`, `remeow-receiver.sh` in `remeow/` and `index.js`, `pickup.js`, `package.json` in `plugins/remeow/` |

The record is `.remeow-installation.json` and the lock is
`.remeow-installation.lock`. Both stay after uninstallation.

## Behaviour

```sh
remeow agents list --json
remeow agents install opencode --scope project --server http://127.0.0.1:4096 --dry-run
remeow agents install opencode --scope project --server http://127.0.0.1:4096
remeow agents doctor opencode --scope project --json
remeow agents uninstall opencode --scope project
```

OpenCode discovers the managed plugin directory and exposes `/remeow`. The
plugin and receiver use the same local server endpoint. It must be HTTP on
`127.0.0.1` or `[::1]`, and the default is `http://127.0.0.1:4096`. Codex
receives a standalone `hooks.json` where no unmanaged file occupies that
pathname. Doctor checks the installed files, provider version, Python and Bash
and shows an existing ReMeow binding if one is available. Use the existing
provider commands to establish native authentication and trust.

Use `--json` for one versioned result. Exit status 0 indicates a successful
operation or preview. Exit status 1 reports a conflict, incomplete
diagnostic or other failure. Malformed command syntax exits with status 2.

## Failure paths

An existing user-owned file at a managed destination is reported as a conflict,
and the installation then changes nothing. A symbolic link or a managed file
above 512 KiB is an error. For an existing Codex hooks document use the manual
merge steps in [the Codex setup](SPC-0035-codex-integration.md). Uninstall
preserves edited managed files, and removes unchanged owned material. With an
edited file the result is a conflict with exit status 1. After interruption,
`install` goes on, also with other settings or after an upgrade, and `uninstall`
removes what was written. A file is recognized by its hash from before or from the
interrupted plan. Doctor
reports missing binaries and unsupported versions without launching a model
turn.
