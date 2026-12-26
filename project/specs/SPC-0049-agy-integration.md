---
id: SPC-0049
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0051, REQ-0092]
---

# Local Antigravity CLI conversations

## Scope

The preset launches ordinary local Antigravity CLI sessions in the 1.5
series starting at 1.5.22, where hooks provide the workspace and root
conversation identity. The native plugin was validated with 1.5.25.

## Boundary

Keep the executable `examples/agents/remeow-agy` and
`remeow-receiver.sh`, `remeow_terminal.py` and `remeow_wake.py` together on your terminal PATH. Install the plugin
with `agy plugin install /path/to/agy-plugin`. Load
`examples/adapters/agy-config.star` and `agy.star` from a trusted ReMeow
config. Set the helper path, terminal host and models configured in agy.
The CLI retains its authentication and approval settings.

## Behaviour

New Agent launches a local Antigravity terminal. The ReMeow plugin's hook
records a verified conversation and its single workspace. The launcher can
return a conversation if the matching hook arrives within 4 seconds. The
conversation appears in discovery when the agent reports its identity. Discovery
lists at most 20. A conversation without a transcript stays valid for 120
seconds. Run `remeow-agy --workspace "$PWD" open UUID` to resume a saved
conversation. The hook rejects a substitute conversation ID.
`:open_agent_terminal` uses the
[native Rex registry](SPC-0063-native-rex-focus.md) to focus the live terminal
observed by the launch hook. The native conversation identity stays stable if
its terminal is reopened.

After publication the preset runs `remeow-agy wake`. The `Stop` hook continues a
working conversation with the delivery before it becomes idle. Antigravity hooks
cannot start an idle turn. The skill therefore asks the agent to leave
`remeow-agy wait` running as a native background task after each pickup, and its
completion starts the next turn. The wake is reported as requested only when a
hook or waiting task takes the signal within 3 seconds. Otherwise the status
says that the agent was not reached, and the signal remains for the next `Stop`
hook. Run `/remeow` once after binding to start the first wait.

Use `/remeow` in the native agent session after binding it. The skill
uses the scoped receiver prefix provided by the hook. The local CLI
claims deliveries, sends thread replies, acknowledges exact IDs and
advances the reader cursor after processing the page.

## Failure paths

A tab that waits for login or workspace trust may open before the hook can
identify its conversation. The launcher reports that the tab opened and still
needs a native identity. Complete the native setup, then discover and bind the
observed conversation. An unobserved, removed or foreign conversation cannot
consume a delivery. The preset does not report activity, so activity stays
unknown.
