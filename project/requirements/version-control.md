---
artifact: requirements
topic: version-control
revised: 2026-12-21
---

# Version control requirements

## REQ-0022

- class: functional
- status: draft
- revised: 2026-12-20
- verification: behavioural
- imposed: Product owner request for multiple version control systems

Remeow MUST let the reviewer inspect live Jujutsu workspace changes without implicitly snapshotting the working copy into Jujutsu history.

Verification and scope are specified in [#24](https://github.com/meowshed/remeow/issues/24).

## REQ-0023

- class: functional
- status: draft
- revised: 2026-12-20
- verification: behavioural
- imposed: Product owner request for Starlark extensibility

Remeow MUST accept a user-authored Starlark version control backend through its documented provider contract without requiring an application rebuild.

Verification and scope are specified in [#25](https://github.com/meowshed/remeow/issues/25).

## REQ-0024

- class: functional
- status: draft
- revised: 2026-12-20
- verification: behavioural
- imposed: Product owner request for multiple version control systems

Remeow MUST support the local review and feedback loop for a Sapling workspace through a Starlark backend.

Verification and scope are specified in [#26](https://github.com/meowshed/remeow/issues/26).

## REQ-0028

- class: functional
- status: approved
- revised: 2026-12-21
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/store.rs, tests/pty.rs]

Remeow MUST compare retained filesystem checkpoints with observed worktree contents independently of Git revisions or staging, and record the capture scope with each checkpoint.

Verification and scope are specified in [#39](https://github.com/meowshed/remeow/issues/39).

## REQ-0035

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/pty.rs, tests/store.rs]

ReMeow MUST support explicitly opening a local directory as a persistent
filesystem review workspace with bounded checkpoints, source navigation,
context pins and the headless agent contract. Git operations MUST remain
scoped to Git worktrees.

Verification and scope are specified in [#42](https://github.com/meowshed/remeow/issues/42).
