# Testing guidelines

## Required checks

Run `bash tools/check.sh` from the repository root before opening or updating
a pull request. Pass a Git revision, such as `bash tools/check.sh main`, to
include committed changes since that revision. The same script runs in GitHub
Actions as **Repository checks** for pull requests and pushes to `main`.

The script checks whitespace, shell syntax, local Markdown links, requirement
IDs, and roadmap dependency order. Run `actionlint` after changing a GitHub
Actions workflow and `paw check` after changing the project record when
Meowpaw is installed.

Once the root Rust workspace exists, the required job also checks Rust
formatting, runs Clippy with warnings denied, and runs workspace tests and
doctests with the committed lockfile. The first Rust change adds
`rust-toolchain.toml` and `Cargo.lock`. Run the same script locally with the
Rust toolchain and the `rustfmt` and `clippy` components installed.

## Evidence for product changes

| Change | Evidence expected |
| --- | --- |
| App state, directives, packets, key routing | Deterministic unit tests for transitions, expiry, stale results and invalid input |
| CLI, store and transport | Integration fixtures with temporary storage and synthetic data, including restart, duplicate delivery, interrupted writes and recovery |
| VCS and worktree behavior | Temporary repositories and backend conformance fixtures, including index isolation, base retention, conflicts and concurrent external edits |
| Terminal interaction | Render-buffer tests and PTY smoke tests for resize, focus, restoration, keyboard aliases and pointer behavior |
| LSP and Starlark | Mock protocol or fake capability tests, plus real compatibility runs before claiming tool or provider support |
| Risk heuristics and performance | Versioned fixture corpus with expected evidence, plus recorded hardware, versions, input size and measurements for release claims |

Add a regression test when existing tests would miss a bug. Exercise feature
acceptance criteria through normal entry points. Use temporary workspaces and
explicit synchronization in concurrency tests. Keep the required job free of
agent credentials, user repositories and live integrations. Record live
transport or VCS smoke results and terminal matrix results in the PR or release
issue, including the tools and versions tested.

List the checks run, results and any relevant checks skipped in the PR.
Link implemented requirements to test files in the same PR as the live
specification. Keep the required GitHub check green before merging and rerun
it after changes to the branch or its base.
