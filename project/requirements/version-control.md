---
artifact: requirements
topic: version-control
revised: 2026-12-22
---

# Version control requirements

## REQ-0022

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Product owner request for multiple version control systems
- tests: [tests/jujutsu.rs, tests/pty.rs]

Remeow MUST let the reviewer inspect live Jujutsu workspace changes without implicitly snapshotting the working copy into Jujutsu history.

Verification and scope are specified in [#24](https://github.com/meowshed/remeow/issues/24).

## REQ-0023

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Product owner request for Starlark extensibility
- tests: [tests/scripted_vcs.rs]

Remeow MUST accept a user-authored Starlark version control backend through its documented provider contract without requiring an application rebuild.

Verification and scope are specified in [#25](https://github.com/meowshed/remeow/issues/25).

## REQ-0024

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Product owner request for multiple version control systems
- tests: [tests/sapling.rs, tests/scripted_vcs.rs]

Remeow MUST support the local review and feedback loop for a Sapling workspace through a Starlark backend.

Verification and scope are specified in [#26](https://github.com/meowshed/remeow/issues/26).

## REQ-0028

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/store.rs, tests/pty.rs]

Remeow MUST compare retained filesystem checkpoints with observed worktree contents independently of Git revisions or staging, and record the capture scope with each checkpoint.

Verification and scope are specified in [#39](https://github.com/meowshed/remeow/issues/39) and [#192](https://github.com/meowshed/remeow/issues/192).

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

## REQ-0041

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Owner follow-up
- tests: [src/app/tests.rs, tests/pty.rs]

ReMeow MUST let the reviewer search and switch linked Git worktrees and
return to the previous worktree in one action. It MUST restore the
comparison and review location for the selected worktree, and restore the
last active worktree when reopened from the same starting checkout.

Verification and scope are specified in [#51](https://github.com/meowshed/remeow/issues/51).

## REQ-0042

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Owner follow-up
- tests: [src/app/tests.rs, tests/pty.rs, tests/store.rs]

ReMeow MUST save and resume aggregate workspace sessions with independent
worktree membership, group layout and review context. It MUST preserve
worktree-local review data and agent bindings and allow the remaining
worktrees to open when a saved checkout is unavailable.

Verification and scope are specified in [#52](https://github.com/meowshed/remeow/issues/52).
