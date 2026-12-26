---
id: SPC-0018
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0031, REQ-0092]
---

# Agent integration lifecycle

## Scope

ReMeow lists configured adapters, their agents, selectable models and host
operations. `remeow adapter list` returns the catalogue as JSON. `:agent_setup`
shows the catalogue in the TUI. Without agents it names the settings file, the
examples to copy and the commands that follow. A provider with an
existing observation document can always use `remeow agent connect`.

A Starlark adapter can plan discovery and launch. The headless commands
`remeow adapter discover [ADAPTER]` and
`remeow adapter launch [ADAPTER] [--agent ID] [--model ID]` preview a typed
operation. Re-run the same command with `--approve TOKEN` to execute it. Launch
returns the observation for the created instance. In the TUI the
[start form](SPC-0019-agent-launch-picker.md) selects the agent and connects it.

## Boundary

The module exports `api_version = 1`. Its discovery and launch entry
points each receive a request and context. The request includes
`version`, `operation`, `adapter`, `agent` and `model`. The context
contains the canonical `worktree` path. Each entry point returns
`{"profile": ID, "args": {...}, "timeout_ms": MILLISECONDS}`.
`args` defaults to an empty mapping and the timeout to five seconds.

The command profile must be allowlisted by the lifecycle declaration. Purpose
`discover` authorizes discovery and purpose `launch` authorizes launch. Both use
a `workspace` target with the host's concrete `{target.path}` value. The preview
binds the module and its imports, worktree identity, operation, selected
agent/model and resolved profile. Discovery writes an array of versioned
observation documents to stdout. Launch writes a single document. The output has
at most 64 KiB and discovery returns at most 64 observations. ReMeow validates
the adapter, declared provider and canonical worktree before returning
observations.

The existing [review packet adapter](SPC-0007-delivery-adapters.md)
retains its own entry point, profiles and recipient preview. Set
`review_delivery = False` for lifecycle-only adapters.

## Behaviour

Declare agents per adapter. Omit a model list when the provider owns model
selection. An adapter has at most 32 agents and an agent at most 64 models.
Agent/model overrides are checked against the selected adapter. If a launch has
one agent, selecting the adapter is sufficient. The configuration layers can set
`agent_defaults` for the preferred adapter, agent, model, worktree base, branch
prefix and worktree directory. Explicit launch arguments take precedence. The
worktree defaults are available to the
[worktree creation flow](SPC-0021-worktree-task-workflow.md).

```python
settings = config(
    agent_defaults = {"adapter": "local", "agent": "console", "model": "fast"},
    command_profiles = [
        command_profile(
            id = "launch-console",
            purpose = "launch",
            target_kind = "workspace",
            parameters = {"model": "token"},
            argv = ["/path/to/launch-console", "{target.path}", "{arg.model}"],
        ),
    ],
    adapters = [
        adapter(
            id = "local",
            module = "local.star",
            review_delivery = False,
            agents = {"console": {"provider": "pi", "models": ["fast"]}},
            lifecycle = {"launch": "launch", "profiles": ["launch-console"]},
        ),
    ],
)
```

```python
api_version = 1

def launch(request, context):
    return {"profile": "launch-console", "args": {"model": request["model"]}}
```

A configured lifecycle may name `focus_profile`, `chat_wake_profile` and
`review_wake_profile`. Without a `focus_profile` the profile `<adapter>-focus`
is used, and without a `chat_wake_profile` the profile `<adapter>-wake` is used
for chat messages. Set `focus_from_binding = True` with an explicit
`focus_profile` when the trusted profile independently verifies native identity
and terminal liveness from the bound provider fields. In that case an explicit
focus action can pass the stored identity as the expected target without an
external observation document. This authorizes focus only. Set
`wake_from_binding = True` with a wake profile when the trusted profile
independently verifies the native identity and binding, then notifies through
the provider's own message queue. The TUI can then request a wake using the
stored identity and the exact pending delivery. Other wakes require a fresh
observation document. The
[native Rex focus registry](SPC-0063-native-rex-focus.md) implements this
contract for native agent presets. The wake profiles declare a `delivery` token
and use the bound target fields. Run
`remeow adapter wake DELIVERY --binding ID --observed TARGET_FILE` to signal
pickup of a queued chat message or review packet. The selected profile receives
the original ID. The command checks the current binding, worktree and delivery
before invoking the profile. The receiver still reads and acknowledges the
delivery through the versioned CLI. Conversation Retry uses the configured chat
profile when available. When the send form opens, ReMeow runs the review wake
profile once with `check` in place of the delivery ID. An error is shown as
**The agent will not notice this.** and sending stays possible. A focus or wake
that uses the binding has 15 seconds, and one that uses an observation document
has five.

## Failure paths

Missing discovery reports that the adapter requires an explicit target.
Unsupported model selection and unknown configured agent or model IDs
report input errors. A changed plan requires a fresh preview. An
unrecognized or mismatched observation yields no verified recipient.
Hosts should verify whether a launch with an uncertain result created
an instance before submitting another launch. A failed wake leaves the
existing delivery in its queue with its original recipient.
