---
id: SPC-0019
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0032]
---

# New agent session

## Scope

From an existing review worktree, run `:new_agent`, or choose **Start an
agent…** in the agent window, **Start an agent…** on the
[start page](SPC-0038-workspace-dashboard.md) or in the main thread, or start one while sending a review. It uses the
open checkout and creates no worktree. The form lists the launch-capable
adapters, agents and models. Configuration defaults come first.

## Boundary

The picker uses the layered Starlark capability catalogue. Preview and
launch use the same validated lifecycle service as the
[headless commands](SPC-0018-agent-integration-lifecycle.md). A launch
request includes the selected worktree, adapter, agent and model. The
provider profile returns a concrete observation scoped to that worktree.

## Behaviour

One form has the agent, the model, the place and an optional task. It names the
agent that is replaced and says that the agent sets its own rights. Tab goes
through the rows. The arrows or Space change the agent and the model. Ctrl-s
starts from every row. Letters go to the task. In Git, **New worktree…** leads
to the form for a worktree with a task. Alt-`x` shows the exact command and
starts nothing.

Enter starts the agent. This one approval covers the launch and the connection.
ReMeow connects the returned session when the connection is still the one that the
form showed. Otherwise it shows the session and asks. Escape while it waits goes
on in the background, and the message line reports the result.

A written task is kept in the worktree store until the agent is connected. Then
the form that sends it opens with the text and everything else that would be sent.
Closing the start form keeps the task for the next time.

## Failure paths

A missing launcher or invalid provider choice gives an actionable status. A
failed launcher returns to the form with its choices and its task and preserves
the existing binding. The attempt still counts as uncertain, because the
launcher may have started something. The next `:new_agent` says so. Before
binding, ReMeow again verifies the previous active binding. If it changed while
the provider started, the newer binding is preserved until the reviewer decides.

## Interrupted launch recovery

Before invoking the selected external agent launcher, ReMeow retains a unique
pending attempt in the worktree store. An observed native target is retained
before displaying the binding confirmation. After restart, `:new_agent`
resumes the confirmation for that exact observed agent. An uncertain attempt
requires inspection of the terminal or binding an existing agent. The explicit
`:forget_launch confirm` command permits another launch after inspection; it
only removes the recovery record. Confirming a binding clears the attempt.
