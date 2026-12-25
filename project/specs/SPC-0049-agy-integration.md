---
id: SPC-0049
artifact: spec
status: live
revised: 2026-12-25
states: [REQ-0051, REQ-0092]
---

# Local Antigravity CLI conversations

## Scope

The preset launches ordinary local Antigravity CLI sessions in the 1.5
series starting at 1.5.22, where hooks provide the workspace and root
conversation identity. The native plugin was validated with 1.5.25.

## Boundary

Keep the executable `examples/agents/remeow-agy` and
`remeow-receiver.sh` and `remeow_terminal.py` together on your terminal PATH. Install the plugin
with `agy plugin install /path/to/agy-plugin`. Load
`examples/adapters/agy-config.star` and `agy.star` from a trusted ReMeow
config. Set the helper path, terminal host and models configured in agy.
The CLI retains its authentication and approval settings.

## Behaviour

New Agent launches a local Antigravity terminal. The ReMeow plugin's hook
records a verified conversation and its single workspace. The launcher
can return a conversation if the matching hook arrives while it waits.
The conversation appears in discovery when the agent reports its identity.
Run `remeow-agy --workspace "$PWD" open UUID` to resume a saved
conversation. The hook rejects a substitute conversation ID. Leader `T`
uses the [native Rex registry](SPC-0063-native-rex-focus.md) to focus the live
terminal observed by the launch hook. The native conversation identity stays
stable if its terminal is reopened.

Use `/remeow` in the native agent session after binding it. The skill
uses the scoped receiver prefix provided by the hook. The local CLI
claims deliveries, sends thread replies, acknowledges exact IDs and
advances the reader cursor after processing the page.

## Failure paths

A tab that waits for login or workspace trust may open before the hook
can identify its conversation. The launcher reports that the tab opened
and still needs a native identity. Complete the native setup, then
discover and bind the observed conversation. An unobserved, removed or foreign
conversation cannot consume a delivery. Activity remains unknown when
the preset cannot verify it.
