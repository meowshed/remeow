---
artifact: requirements
topic: state
revised: 2026-12-20
---

# State requirements

## REQ-0005

- class: functional
- status: draft
- revised: 2026-12-20
- verification: behavioural
- imposed: Product brief and owner follow-up

Remeow MUST preserve the review session and outbound iteration snapshots across a process restart.

Verification and scope are specified in [#7](https://github.com/meowshed/remeow/issues/7).

## REQ-0012

- class: functional
- status: draft
- revised: 2026-12-20
- verification: behavioural
- imposed: Product brief and owner follow-up

Remeow MUST make each supported hunk rejection recoverable without silently overwriting unrelated file or index changes.

Verification and scope are specified in [#13](https://github.com/meowshed/remeow/issues/13).
