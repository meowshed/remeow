---
id: SPC-0062
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0091, REQ-0092]
---

# Claude Code interactive sessions

## Scope

The [Claude preset](../../examples/adapters/claude-config.star) uses the native
Claude Code 2.1 agent list and needs 2.1.356 or a later 2.1 version. The helper
uses `claude agents --json --cwd WORKTREE` and selects interactive sessions with
an exact canonical working directory and session UUID. Sessions opened by ReMeow
can also be found through their private hook observations and resumed when the
original native transcript remains available. Discovery returns only session
identities and labels, at most 20. It does not expose conversation history.

## Behaviour

Put `remeow-claude`, `remeow_terminal.py`, `remeow_wake.py` and
`remeow-receiver.sh` together on PATH. Load `claude-config.star` and `claude.star` from trusted configuration.
The preset starts the native interactive CLI in an ordinary terminal using
an explicit session UUID. Its scoped `--settings` supplies hooks and
`--append-system-prompt` supplies the exact local receiver instruction.
Model `default` leaves provider model selection to Claude. Other configured
model IDs are passed as separate CLI arguments. Authentication, tools and
permission settings remain in Claude's native configuration.

The helper verifies the native configuration home (`CLAUDE_CONFIG_DIR`, or
`~/.claude`), worktree and UUID. Each hook event records the absolute native
transcript path under the configuration home's project storage. All scoped hook
events validate the expected UUID and workspace before updating the bound
session. The hook reports activity and native permission prompts, and supplies
pickup instructions on prompt submission when feedback is pending or the prompt
is `remeow review`. An activity report expires after 45 seconds. It returns no
permission decision. The durable receiver verifies the active binding and uses
the existing handoff and comments CLI, for example:

```sh
remeow-claude --workspace "$PWD" receive "$SESSION_ID" list
remeow-claude --workspace "$PWD" receive "$SESSION_ID" comments list
```

After a review or chat message is published, the preset runs `remeow-claude
wake UUID DELIVERY`. It verifies the binding and leaves a private signal for
the exact session. A background `asyncRewake` hook supplied at launch waits
for that signal and starts a turn with pickup instructions, including when the
session is idle. One hook waits per session and later hook events start the
next wait. It ends with the native process or when the session changes. The
signal contains only the delivery ID, and ReMeow sends no terminal input.

A stopped session observed by the preset can reopen via `remeow-claude
--workspace "$PWD" open UUID` using its exact native transcript. An already
running session can be connected through discovery and must not be duplicated
by the resume helper. A verified Rex launch or resume can be focused through
`:open_agent_terminal`. See [the terminal registry](SPC-0063-native-rex-focus.md).

## Failure paths

A session opened without the ReMeow helper has no background hook. Its wake
reports that the session must be reopened and prints the exact `remeow-claude`
command for it, and the delivery stays queued. `wake UUID check` asks this without
a delivery. The send form does so when it opens.

Native onboarding, workspace trust or login may delay the first observed
session. After 5 seconds the launch returns a recovery diagnostic with its UUID,
and the native prompt remains in its terminal. Complete native setup and
discover the session. No delivery is consumed before binding. Foreign worktrees,
configuration homes and replaced bindings fail observation or pickup. If a
session is changed through native navigation, its scoped hooks stop using the
previous ReMeow session identity. An unavailable terminal leaves delivery in the
queue.

[Claude Code CLI reference](https://code.claude.com/docs/en/cli-reference)
[Claude Code hook events](https://code.claude.com/docs/en/hooks)
