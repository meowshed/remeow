---
id: SPC-0032
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0019]
---

# Local multiplexer presets

## Scope

Use local Rex, tmux, Zellij, file and clipboard destinations through
approved command profiles. Agent feedback and review traffic use the
persisted, versioned [headless receiver](SPC-0015-durable-handoff.md) and
[thread CLI](SPC-0014-comments-cli.md). The host profiles and Claude Code
hook are optional examples layered on those contracts.

## Boundary

The checked versions are Rex 1.0.1 with API revision 31, tmux 3.8a and
Zellij 0.46.1. The tmux and Zellij helper requires Python 3.9 or later.
The profile uses an explicit local socket, the bound worktree and exact
pane identifiers. A stable tmux process identity or a unique Zellij
terminal pane tag distinguishes a recipient from the currently focused pane.

## Behaviour

| Operation                              | Reported outcome                                    |
| -------------------------------------- | --------------------------------------------------- |
| Queue a review or chat message         | Durable publication for the selected binding        |
| Use the Open agent terminal action     | The native host reports the requested focus outcome |
| Run the approved compatibility paste   | The host processed an explicit paste request        |
| Export a file or copy to clipboard     | File creation or successful clipboard command       |
| Acknowledge a delivery through the CLI | The bound receiver acknowledged that delivery ID    |

Use the [local presets](../../examples/adapters/README.md) to generate an
observation and configure focus. tmux and Zellij compatibility paste requires
the selected receiver to advertise its readiness tag. tmux also checks the
pane's bracketed paste flag at dispatch. The literal payload has at most 64 KiB
and retains Unicode, leading dashes and line breaks. Other control characters
are rejected. Focus needs exactly one attached client. The compatibility
wrappers issue paste only. The receiver separately claims and acknowledges
queued work through the CLI.

The [Claude Code example](../../examples/agents/README.md#claude-code-hooks)
accepts events for an exact Claude session and worktree. It reports fresh
activity, including permission notifications, through `remeow agent activity`. A
report expires after 45 seconds. On prompt submission it exposes a short CLI
pickup hint if an unacknowledged review or new comment event exists. It
preserves the saved reader cursor until consumption and does not produce a
permission decision.

## Failure paths

Unsupported tool versions, missing panes, changed worktree identities,
remote programs and missing readiness evidence return an explicit failure.
The durable item remains available to its original recipient. A terminal
receipt alone does not acknowledge the review. When provider activity
expires, ReMeow displays unknown and can offer native terminal focus.
