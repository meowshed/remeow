---
id: SPC-0052
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0054, REQ-0055]
---

# Repository verification gates

## Scope

ReMeow uses the repository checks in [#153](https://github.com/meowshed/remeow/issues/153) for contributions and changes to `main`. Candidate packaging uses its own [platform workflow](SPC-0051-alpha-packaging.md).

## Boundary

Local verification reads the checkout and its Git index. The GitHub CI
workflow evaluates the PR, merge-group or pushed revision selected by the
event. The repository ruleset controls which verified revision can land.

## Behaviour

### Local verification

`rust-toolchain.toml` pins Rust and its components. [mise](../../mise.toml) pins the tools for tests, workflow checks, Markdown and dependency audits. `mise run verify-fast` checks the project record, workflow syntax, workspace formatting, SPDX, documentation format and the repository scripts. `mise run gate` adds Clippy and the Rust documentation. `mise run verify` adds Clippy, nextest and doctests. `mise run verify-push` also builds the binary and documentation, checks the [manual](SPC-0059-user-documentation.md) against the binary and audits the locked dependency graph.

`mise run hooks` installs an optional staged hook for formatting and SPDX, and `mise run unhooks` removes it. The hook reads index contents so a partially staged file is checked as it will be committed. `tools/check.sh` remains a Cargo-based check for an existing checkout and provides the shared metadata step.

### GitHub verification

PRs check the scoped squash subject and issue trailers. Contributor authors sign off on their own work. The bot exception applies solely to GitHub-verified Dependabot updates to Cargo manifests or the lockfile. A separate workflow can prepare squash metadata for those PRs using the trusted default branch code.

The aggregate `CI` check requires successful formats, tooling, Rust, coverage and dependency jobs. It runs on PRs, merge groups, pushes to `main`, manual dispatch and the nightly schedule. A push can reuse a successful merge-group run only when the checkout has the exact same SHA. Each other revision receives the full gate.

The Rust job does not install `jj`, so the Jujutsu fixtures pass there without running. They run in the coverage job.

The active `main` ruleset requires the `CI` check and the merge queue. It
permits signed, linear squash merges, dismisses stale approvals and
requires resolved review conversations. The queue checks all entries in
each group, builds up to four entries and merges one PR at a time.
GitHub takes the squash subject and body from the PR.

### Critical workflow coverage

`mise run coverage` instruments the normal nextest CI profile using LLVM
tools for the pinned Rust toolchain. The `jj` executable is pinned so the
Jujutsu fixtures run in local and CI measurements. Coverage includes child processes
started by the CLI and PTY fixtures. The report counts first-party Rust
under `src/` and shows covered and instrumented lines and functions for
the workspace, state, checkpoints and VCS, delivery, adapters and config,
review anchors, and terminal lifecycle. The stable toolchain does not
produce branch counts. `target/coverage/llvm.json` holds the raw report.
GitHub retains a copy for seven days and shows the same table as the local
task in the job summary. The workspace line floor is 84%, durable state is
89%, checkpoints and VCS are 82%, agent delivery is 78%, configuration and
adapters are 88%, review anchors are 83%, and terminal lifecycle is 85%. PTY fixtures
without explicit workspace or state paths use temporary defaults.

## Failure paths

Required jobs that fail, are cancelled or unexpectedly skip prevent the
aggregate check from passing. The `REMEOW_REQUIRE_DCO` repository variable
enables the per-author sign-off gate. A missing sign-off fails contribution
verification when enforcement is enabled, and is a warning otherwise.

Missing profile data for critical boundaries and unexercised CLI or
terminal entry points fail coverage verification, as does falling below
any configured line floor. Floors and baseline evidence are tracked in
[#154](https://github.com/meowshed/remeow/issues/154) and
[#191](https://github.com/meowshed/remeow/issues/191).
