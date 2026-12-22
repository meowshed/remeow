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
