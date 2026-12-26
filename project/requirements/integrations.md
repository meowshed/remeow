---
artifact: requirements
topic: integrations
revised: 2026-12-26
---

# Integrations requirements

## REQ-0003

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/config.rs, tests/pty.rs, src/config/mod.rs]

Remeow MUST load themes, keymaps, pointer settings, language-server definitions and integration configuration from a validated Starlark configuration.

Verification and scope are specified in [#5](https://github.com/meowshed/remeow/issues/5) and [#196](https://github.com/meowshed/remeow/issues/196).

## REQ-0004

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/packet.rs]

Remeow MUST make the selected review context available as a versioned machine-readable packet.

Verification and scope are specified in [#2](https://github.com/meowshed/remeow/issues/2).

## REQ-0009

- class: functional
- status: approved
- revised: 2026-12-21
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/adapters.rs]

Remeow MUST support a user-authored Starlark adapter that selects the recipient, formats the payload and produces a delivery plan for an authorized integration.

Verification and scope are specified in [#8](https://github.com/meowshed/remeow/issues/8).

## REQ-0010

- class: functional
- status: approved
- revised: 2026-12-21
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/store.rs, tests/pty.rs]

Remeow MUST make the same persisted handoff workflow available to the TUI and a headless client.

Verification and scope are specified in [#14](https://github.com/meowshed/remeow/issues/14).

## REQ-0019

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/adapters.rs, tests/store.rs, tests/fixtures/multiplexer_smoke.py, tests/fixtures/rex_adapter_smoke.py, tests/fixtures/claude_hook_smoke.py]

Remeow MUST report each transport outcome at the level of acknowledgement the receiver actually provides.

Verification and scope are specified in [#17](https://github.com/meowshed/remeow/issues/17).

## REQ-0025

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/store.rs, tests/pty.rs]

Remeow MUST persist an explicit agent instance binding for each worktree review session and preserve the original recipient of each staged delivery across replacement or disconnect.

The TUI MUST offer keyboard and pointer selection of configured discovery
adapters and observed agent instances before binding.

Verification and scope are specified in [#38](https://github.com/meowshed/remeow/issues/38) and [#269](https://github.com/meowshed/remeow/issues/269).

## REQ-0026

- class: functional
- status: approved
- revised: 2026-12-21
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/store.rs, tests/pty.rs]

Remeow MUST keep one persistent General thread per worktree and stable code threads for directives, with independent review decisions, source evidence, message publication and read positions.

Verification and scope are specified in [#37](https://github.com/meowshed/remeow/issues/37).

## REQ-0027

- class: functional
- status: approved
- revised: 2026-12-21
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/store.rs]

Remeow MUST expose a headless versioned agent CLI for worktree-scoped thread deltas, explicit reader checkpoints, and idempotent posts to General or source threads. A verified recipient MUST be
able to read one chat delivery independently of the cursor.

Verification and scope are specified in [#36](https://github.com/meowshed/remeow/issues/36).
Exact chat pickup is tracked in [#139](https://github.com/meowshed/remeow/issues/139).

## REQ-0029

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/store.rs, tests/pty.rs]

ReMeow MUST let the reviewer send and read messages in a worktree's General
and code threads from the TUI. A message MUST retain its assigned recipient
and delivery acknowledgement independently of iteration checkpoints. Agent
activity MUST reflect fresh observations for the active binding. A failed
notification MUST preserve the queued message and its original recipient.

Conversation actions MUST be reachable from the keyboard with visible
selection and access to message history.

Verification and scope are specified in [#44](https://github.com/meowshed/remeow/issues/44).
Exact chat pickup is tracked in [#139](https://github.com/meowshed/remeow/issues/139) and [#270](https://github.com/meowshed/remeow/issues/270).

## REQ-0030

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/config.rs, tests/pty.rs]

ReMeow MUST load global settings, trusted checked-in project settings and
user-owned project settings outside the repository in a deterministic order.
Linked Git worktrees MUST share the external project settings while retaining
the explicit trust boundary for checked-in scripts.

Verification and scope are specified in [#40](https://github.com/meowshed/remeow/issues/40) and [#196](https://github.com/meowshed/remeow/issues/196).

## REQ-0031

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/adapters.rs, tests/config.rs, tests/pty.rs]

ReMeow MUST expose configured agent and model capabilities, route approved
discovery and launch through typed Starlark plans, and verify any returned
agent instance against its requested worktree. Optional host wake MUST
use the exact queued delivery and its active binding.

Verification and scope are specified in [#41](https://github.com/meowshed/remeow/issues/41).

## REQ-0032

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [src/app/tests.rs, tests/pty.rs]

ReMeow MUST let the reviewer select a configured agent and model and approve its
launch in the current worktree. This approval also covers binding the returned
instance to the session. ReMeow MUST ask for confirmation when the binding changed
since the approval or the instance comes from an earlier launch. A failed launch
MUST preserve the existing binding.

Verification and scope are specified in [#43](https://github.com/meowshed/remeow/issues/43).

## REQ-0033

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/pty.rs]

ReMeow MUST let a Starlark adapter open a verified source position in a
configured foreground or detached editor destination. A detached launch
MUST keep the TUI usable and report the host's actual outcome.

Verification and scope are specified in [#47](https://github.com/meowshed/remeow/issues/47).

## REQ-0034

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [src/app/tests.rs, tests/git_backend.rs, tests/pty.rs]

ReMeow MUST let the reviewer approve a new Git worktree and send a structured
task in the chosen worktree, using its own binding and checkpoint. A later
launch or handoff failure MUST leave the created checkout recoverable.

Verification and scope are specified in [#46](https://github.com/meowshed/remeow/issues/46)
and [#162](https://github.com/meowshed/remeow/issues/162).

## REQ-0038

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/pty.rs]

ReMeow MUST let the reviewer create a Git worktree manually or from a
chosen tracker issue. The manual path MUST work without tracker access.
Issue lookup MUST be read-only and initially support GitHub Issues.
ReMeow MUST persist the issue link per worktree, offer its available
checkout when selected again, and preserve the saved link if refresh
fails. Sharing issue context with an agent MUST use a separate user action.

Verification and scope are specified in [#48](https://github.com/meowshed/remeow/issues/48).

## REQ-0039

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- imposed: Owner follow-up
- tests: [tests/opencode.rs, tests/pty.rs]

The OpenCode preset MUST discover existing sessions in the selected
worktree and open a native interactive session there with the selected
OpenCode model. Pickup MUST verify the server, OpenCode session and
worktree against the active ReMeow binding.
The receiver MUST reuse the durable handoff and comments CLI, including
cursor checkpoints and idempotent acknowledgement. The opt-in notification
MUST address the exact bound session and preserve pending permissions.
A notification MUST leave consumption to the receiver and provide the
commands for the notified delivery type.

Verification and scope are specified in [#85](https://github.com/meowshed/remeow/issues/85)
and [#96](https://github.com/meowshed/remeow/issues/96). Credential handling
for the Rex launch profile is tracked in [#132](https://github.com/meowshed/remeow/issues/132).
Notification is specified in [#128](https://github.com/meowshed/remeow/issues/128).
Exact chat pickup is tracked in [#139](https://github.com/meowshed/remeow/issues/139).

## REQ-0040

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Owner follow-up
- tests: [tests/codex.rs]

The Codex CLI preset MUST open a normal interactive Codex session in the
selected worktree with the selected model and discover existing local
threads for binding. Pickup MUST verify the
Codex home, exact thread UUID, and worktree against the active ReMeow
binding. The receiver MUST reuse the durable handoff and comments CLI.
A permission request MUST leave the native Codex decision to the user.

Verification and scope are specified in [#86](https://github.com/meowshed/remeow/issues/86).

## REQ-0045

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Review CI evidence product decision
- tests: [src/checks.rs, tests/pty.rs]

ReMeow MUST show CI results with the exact commit or retained checkpoint
each provider has identified. Results with unknown coverage MUST be
distinguishable from results that verify an identified input. Evidence
for another revision or workspace MUST remain scoped to that input.

Verification and scope are specified in [#49](https://github.com/meowshed/remeow/issues/49).

## REQ-0046

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Embedded review workflow product decision
- tests: [tests/workflows.rs, tests/pty.rs, tests/packet.rs]

ReMeow MUST expose versioned headless operations for explicit workspaces,
review sessions, checkpoints, review handoffs and comment cursors. The same
review state MUST support typed workflow references with their source and
version. References MUST preserve a check's reported input and outcome.

Verification and scope are specified in [#50](https://github.com/meowshed/remeow/issues/50).

## REQ-0048

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: [#58](https://github.com/meowshed/remeow/issues/58)
- tests: [tests/setup.rs]

ReMeow MUST let the operator preview, install, diagnose, and uninstall the
managed parts of a supported local agent integration in an explicit user or
project scope. Setup MUST preserve user-owned files and identify edited
managed files. Interrupted operations MUST remain recoverable.

## REQ-0049

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Pi CLI integration product decision
- tests: [tests/pi.rs]

The Pi preset MUST open and resume ordinary interactive sessions while
using the selected native model settings. Pickup MUST verify the exact
native session and worktree before using the shared handoff and comments CLI.
Activity MUST come from observable Pi lifecycle events and expire when stale.

Verification and scope are specified in [#88](https://github.com/meowshed/remeow/issues/88).

## REQ-0050

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: GitHub Copilot CLI integration product decision
- tests: [tests/copilot.rs]

The Copilot CLI preset MUST launch a normal interactive session using the
selected model and verify its native session UUID and current worktree.
Review pickup MUST use the same local handoff and comments CLI and
preserve the user's native Copilot configuration and permission decisions.

Verification and scope are specified in [#87](https://github.com/meowshed/remeow/issues/87).

## REQ-0051

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Google Antigravity CLI integration product decision
- tests: [tests/agy.rs]

The Antigravity CLI preset MUST start an ordinary local interactive
conversation. Pickup MUST use the exact native root conversation and
workspace reported by its hook and verify the active ReMeow binding.
Unavailable native identity MUST leave delivery queued for later pickup.

Verification and scope are specified in [#89](https://github.com/meowshed/remeow/issues/89).

## REQ-0091

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- imposed: [#272](https://github.com/meowshed/remeow/issues/272)
- tests: [tests/claude.rs]

ReMeow MUST discover exact local interactive Claude Code sessions in the
selected worktree and launch ordinary interactive sessions with the selected
model. Scoped hooks and the receiver MUST verify the native session UUID,
configuration home, worktree and active binding. Native permission decisions
and existing agent settings MUST remain with Claude Code. An unobserved
session MUST leave feedback queued.

## REQ-0092

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- imposed: [#273](https://github.com/meowshed/remeow/issues/273)
- tests: [tests/claude.rs, tests/codex.rs, tests/agy.rs, tests/pty.rs, tests/fixtures/rex_native_smoke.py]

The native Claude Code, Codex and Antigravity presets MUST retain the
verified local Rex terminal identity independently of native agent identity.
Opening an agent terminal MUST revalidate the exact binding, server instance,
block and original agent process. A moved live block MUST remain focusable;
a stale or ambiguous terminal MUST be rejected. Focus MUST leave input,
permission decisions and queued deliveries unchanged.

## REQ-0093

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- imposed: [#286](https://github.com/meowshed/remeow/issues/286)
- tests: [tests/config.rs, tests/pty.rs, src/adapter/profile.rs]

ReMeow MUST let the user remember trust for a checked-in project configuration
across invocations and linked worktrees. Trust MUST be stored outside the
repository and apply only to the exact reviewed files. Changed files MUST NOT
be applied or run until the user reviews them.
