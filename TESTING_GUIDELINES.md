# Testing guidelines

## Required checks

Use `mise run verify-fast` for format and repository checks, `mise run verify`
for the local test gate, and `mise run verify-push` for the full check before
queueing. The required **CI** job runs the same tasks on the PR and merge-group
revisions. `mise run test` runs nextest and then the doctests. Each test keeps
its native entry points for subprocess and PTY coverage.

Use `mise run coverage` to reproduce the CI coverage job. It uses
`cargo-llvm-cov`, the pinned Rust toolchain with `llvm-tools-preview`
and the usual nextest CI profile. If the component is missing, install
it with `rustup component add llvm-tools-preview`. Mise also pins the `jj`
executable required by the Jujutsu coverage fixtures. Read the workspace
and critical boundary counts in the output or inspect
`target/coverage/llvm.json`. Keep subprocess and PTY tests in the
measurement so the report includes the binary used by reviewers and agents.

`bash tools/check.sh BASE` runs the original Cargo-based verification when
mise is unavailable. Pass a Git revision to include committed changes in the
whitespace check. `bash tools/check.sh --metadata-only BASE` verifies the
changes and project record without compiling Rust.

Run `actionlint` after changing a GitHub Actions workflow and `paw check`
after changing the project record when Meowpaw is installed.

## Evidence for product changes

| Change                                      | Evidence expected                                                                                                                           |
| ------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| App state, directives, packets, key routing | Deterministic unit tests for transitions, expiry, stale results and invalid input                                                           |
| CLI, store and transport                    | Integration fixtures with temporary storage and synthetic data, including restart, duplicate delivery, interrupted writes and recovery      |
| VCS and worktree behavior                   | Temporary repositories and backend conformance fixtures, including index isolation, base retention, conflicts and concurrent external edits |
| Terminal interaction                        | Render-buffer tests and PTY smoke tests for resize, focus, restoration, keyboard aliases and pointer behavior                               |
| LSP and Starlark                            | Mock protocol or fake capability tests, plus real compatibility runs before claiming tool or provider support                               |
| Risk heuristics and performance             | Versioned fixture corpus with expected evidence, plus recorded hardware, versions, input size and measurements for release claims           |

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
