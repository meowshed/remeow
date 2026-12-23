---
artifact: requirements
topic: state
revised: 2026-12-22
---

# State requirements

## REQ-0005

- class: functional
- status: approved
- revised: 2026-12-21
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/store.rs]

Remeow MUST restore the review session and its retained snapshots from locally retained data after restart.

Verification and scope are specified in [#7](https://github.com/meowshed/remeow/issues/7).
Concurrent CLI opens of a new worktree store are verified in
[`tests/store.rs`](../../tests/store.rs) for [#175](https://github.com/meowshed/remeow/issues/175).
The bundled runtime update and compatibility checks are tracked in
[#122](https://github.com/meowshed/remeow/issues/122).

## REQ-0012

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/pty.rs]

A supported hunk rejection MUST preserve unrelated file and index changes and retain recovery data for the rejected change.
Without a verified way to coordinate concurrent writes to the selected source,
ReMeow MUST keep Reject and Undo read-only for that source. It MUST offer a
reverse patch when the selected hunk maps to an exact edit against the base.

Verification and scope are specified in [#13](https://github.com/meowshed/remeow/issues/13).

## REQ-0044

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Live worktree status product decision
- tests: [tests/pty.rs, tests/store.rs]

ReMeow MUST show live filesystem observations, unread messages, delivery
indicators and evidence of agent activity for attached worktrees. It MUST
distinguish absent or expired evidence from an observed offline or
needs-attention state. Indicators MUST remain scoped to the observed
workspace and binding.

Verification and scope are specified in [#54](https://github.com/meowshed/remeow/issues/54).
