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
