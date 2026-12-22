---
artifact: requirements
topic: architecture
revised: 2026-12-20
---

# Architecture requirements

## REQ-0001

- class: performance
- status: approved
- revised: 2026-12-20
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/runtime.rs, tests/shell.rs, tests/pty.rs]

Remeow MUST keep terminal input responsive while repository and integration workers are busy.

Verification and scope are specified in [#3](https://github.com/meowshed/remeow/issues/3).

## REQ-0020

- class: functional
- status: draft
- revised: 2026-12-20
- verification: evaluation
- imposed: Product brief and owner follow-up

Remeow MUST pass its published end-to-end integration, recovery, and supported-terminal verification before a v1 release.

Verification and scope are specified in [#21](https://github.com/meowshed/remeow/issues/21).

## REQ-0043

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Workspace dashboard product decision
- tests: [src/app/tests.rs, tests/pty.rs]

ReMeow MUST let reviewers configure workspace dashboard profiles and bounded
widgets in Starlark, open exact review destinations with registered commands,
and refresh the dashboard without blocking terminal input.

Verification and scope are specified in [#53](https://github.com/meowshed/remeow/issues/53)
and [SPC-0038](../specs/SPC-0038-workspace-dashboard.md).
