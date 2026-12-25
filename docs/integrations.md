# Headless integration reference

## Worktree-scoped CLI

Use `remeow --workspace PATH COMMAND` for Git worktrees and `--directory PATH`
for the explicit filesystem mode. `--session` on agent-related commands
selects a review session in that workspace (default `default`). `--view`
selects the independent reviewer presentation bookmark of an interactive
client. The [generated CLI reference](cli.md) lists the available global
and nested command flags.

| Command group | Contract                                                                                                                                                                                                   |
| ------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `agent`       | Connect or inspect an exact target observation, verify the binding, report bounded activity, disconnect. The agent's native identity and workspace must match.                                             |
| `agents`      | List, install, diagnose or uninstall the ReMeow-owned native integration pieces. `--dry-run` previews supported changes; provider authentication remains with the CLI agent.                               |
| `comments`    | Read published General and code threads using `list`/`show`; obtain a source identity with `source`; post JSON or text from stdin; explicitly checkpoint consumed cursors and acknowledge chat deliveries. |
| `handoff`     | Preview a task/review packet, publish with the returned approval token, list and claim deliveries to the recorded binding, then acknowledge a consumed item.                                               |
| `state`       | Inspect review state, capture filesystem snapshots, compare or inspect included paths, manage pins and workflow references, inspect retained editor evidence and prune explicit state as documented.       |
| `packet`      | Print a supported JSON schema; `check` or `markdown` reads a file or stdin.                                                                                                                                |
| `adapter`     | Preview exact external delivery or host command, and execute with its approval token. Inspect configured lifecycle targets and models.                                                                     |
| `config`      | Validate settings, print effective redacted JSON, find private overlay path.                                                                                                                               |
| `vcs`         | Inspect a configured external backend's explicit read profiles and approve an exact inspected configuration.                                                                                               |
| `daemon`      | Start, inspect or stop the local shared service.                                                                                                                                                           |

Responses in `--json` mode are versioned documented envelopes; keep stdout
for machine output and stderr for diagnostics. Exit 0 means success, 1 means
operation failure, 2 means invalid CLI syntax, and the comments cursor
reset response returns 3. Treat each request's declared `version`, `result`,
and IDs as the contract. Advance a thread's cursor only after its messages
are processed successfully. `more` indicates additional pages. Persist
with `comments checkpoint` when using a named consumer. Reads do not mark
reviewer messages read or resolve a directive.

## Example receiver

From the agent's bound worktree, use the actual saved binding number,
provider observation file, and stable consumer identity supplied by its
native launcher. Example variables below represent that previously saved
identity.

```sh
remeow comments --binding "$binding" --observed "$observation" list --json
remeow comments --binding "$binding" --observed "$observation" show --thread 2 --json
printf '%s\n' 'The requested behavior is preserved.' |
    remeow comments --binding "$binding" --observed "$observation" \
      post --thread 2 --id review-round-2-reply --stdin --json
```

To open General, send structured JSON with `post --input -` and a target
of `{"kind":"general"}`. For source posts use the exact worktree-relative
path, inclusive source lines and `source_version` from `comments source`, or
an available immutable commit version. Reply IDs must be stable across
retries. The [comments specification](../project/specs/SPC-0014-comments-cli.md)
contains cursor examples and message schemas.

Use `handoff preview --goal TEXT --json` followed by
`handoff send --goal TEXT --approve TOKEN --json` with identical selection
options. A bound receiver uses `handoff list`, `claim` and `ack` with its
observation and consumer ID. See [the durable handoff contract](../project/specs/SPC-0015-durable-handoff.md)
for queue/iteration identity and replay behavior. Refer to the
[embedded workflow contract](../project/specs/SPC-0041-embedded-workflows.md)
for persisted references to specification and check evidence, and
[the bundled receiver](../examples/agents/remeow-receiver.sh) for an
executable integration example.

## Environment

| Variable                                                                                                          | Meaning                                                                                                                               |
| ----------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| `XDG_CONFIG_HOME`, `HOME`                                                                                         | Absolute configuration base; HOME supplies the `.config` fallback.                                                                    |
| `XDG_STATE_HOME`, `HOME`, `LOCALAPPDATA`                                                                          | Absolute state base, with HOME `.local/state` on Unix or LOCALAPPDATA on Windows. The app adds `remeow`.                              |
| `REMEOW_VCS`                                                                                                      | Default backend selector, overridden with `--vcs`.                                                                                    |
| `TERM`, `COLORTERM`, `NO_COLOR`                                                                                   | Automatic terminal palette and color capability selection.                                                                            |
| `VISUAL`, `EDITOR`                                                                                                | Default external editor command, in that order.                                                                                       |
| `PATH`                                                                                                            | Locate executable, agent, editor, Git, and language-server commands.                                                                  |
| `REMEOW_BINARY`                                                                                                   | Receiver/helper override for the ReMeow executable.                                                                                   |
| `REMEOW_BINDING`, `REMEOW_OBSERVED`, `REMEOW_CONSUMER`                                                            | Verified saved binding ID, provider observation file, and stable consumer identity for the bundled receiver.                          |
| `REMEOW_SESSION`, `REMEOW_DIRECTORY`                                                                              | Receiver review session and optional explicit directory workspace.                                                                    |
| `REMEOW_CODEX_BINARY`, `REMEOW_OPENCODE_BINARY`, `REMEOW_PI_BINARY`, `REMEOW_COPILOT_BINARY`, `REMEOW_AGY_BINARY` | Override the native executable path or name in the corresponding helper.                                                              |
| `CODEX_HOME`, `CODEX_SQLITE_HOME`, `COPILOT_HOME`                                                                 | Native client configuration/storage directory overrides.                                                                              |
| `OPENCODE_USERNAME`, `OPENCODE_PASSWORD`, `REMEOW_OPENCODE_PASSWORD_FILE`                                         | OpenCode's loopback authentication. ReMeow helper reads the private password file; supply the matching server credential to OpenCode. |
| `REMEOW_PI_AGENT_DIR`, `REMEOW_PI_SESSION_DIR`                                                                    | Pi's explicit native storage paths used for matching session identity.                                                                |
| `CLAUDE_CONFIG_DIR`, `REMEOW_CLAUDE_BINARY`                                                                       | Native Claude configuration directory and executable overrides.                                                                       |
| `REMEOW_CLAUDE_SESSION`                                                                                           | Exact native Claude session ID established by the scoped launcher or hook example.                                                    |

The native launch helpers also set the following integration-owned arguments
in the launched agent environment. They come from the verified launch and
provider observation; changing them independently can invalidate pickup.

- Claude Code: `REMEOW_CLAUDE_REVIEW_SESSION`, `REMEOW_CLAUDE_SESSION`, `REMEOW_CLAUDE_WORKSPACE`.
- Codex: `REMEOW_CODEX_REVIEW_SESSION`, `REMEOW_CODEX_THREAD`, `REMEOW_CODEX_WORKSPACE`.
- Pi: `REMEOW_PI_HELPER`, `REMEOW_PI_REVIEW_SESSION`.
- Copilot: `REMEOW_COPILOT_HELPER`, `REMEOW_COPILOT_REVIEW_SESSION`,
  `REMEOW_COPILOT_SESSION`, `REMEOW_COPILOT_WORKSPACE`.
- Antigravity: `REMEOW_AGY_EXPECTED`, `REMEOW_AGY_LAUNCH`,
  `REMEOW_AGY_REVIEW_SESSION`, `REMEOW_AGY_WORKSPACE`.

The example profiles forward selected `XDG_CACHE_HOME` and `XDG_DATA_HOME`
values to the native agent or terminal host, together with the configuration
and state base as required. Custom environment allowances are part of the
profile preview. The [agent helper manual](../examples/agents/README.md)
and [host presets](../examples/adapters/README.md) give the native arguments.

The native Claude Code, Codex and AGY Rex profiles also retain a private
terminal observation. `:open_agent_terminal` focuses the verified live block associated
with the binding. A failed focus leaves queued feedback available to the
provider's receiver. See the [native Rex focus contract](../project/specs/SPC-0063-native-rex-focus.md).
