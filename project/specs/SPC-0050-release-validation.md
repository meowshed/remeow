---
id: SPC-0050
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0020, REQ-0053, REQ-0078]
---

# Review workflow release validation

## Scope

The candidate release report identifies the exact revision, supported
platforms, agent clients, terminal hosts and VCS provider compatibility.
It records separate results for automated fixtures, installed client
probes and interactive tests using a model service. A local synthetic
model can verify client and receiver behavior with reproducible data.

## Boundary

Required CI runs the repository check script with deterministic fixtures.
Use temporary repositories, stores, terminals and local model endpoints.
Record tool versions and commands for native verification outside CI.
Keep account credentials and personal working directories out of test
data and reports.

## Behaviour

| Area                            | Verification                                                                                                                                                                                                                    |
| ------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Source and iteration endpoints  | Compare exact Git and Jujutsu revisions, Sapling historical bytes and filesystem checkpoints. Check a committed edit remains in the iteration delta, and compare a plain folder.                                                |
| Worktree scope and agent pickup | Bind a real client instance in one worktree and keep a second checkout isolated. Run two interactive review turns, commit fixture edits and verify General and code replies, explicit acknowledgement and saved unread cursors. |
| Permission and delivery         | Hold a queued item while the receiver is unavailable or needs attention. Check that uncertain notification, retries and restart preserve the exact recipient and require a receiver acknowledgement.                            |
| Review and recovery             | Review a rewritten Markdown section and explicitly reattach an ambiguous thread. Verify known edits to protected regions, strict reverse patch application and concurrent CLI or TUI writes through SQLite WAL.                 |
| Terminal and packaging          | Exercise resize, keyboard routing and mode restoration. Verify advertised native transports with exact targets. Build and install the locked package in a clean destination and verify its version and shipped adapters.        |
| Performance                     | Measure release-build time to the first diff frame, cursor p95, cached picker p95 and checkpoint capture time on the same corpus. Include both repeated and distinct historical Git blobs.                                      |

Run `bash tools/check.sh` and the opt-in release probe with
`cargo test --release --test pty release_probe -- --ignored --nocapture`.
The probe renders 50,000 diff lines and indexes 10,100 paths. Set
`REMEOW_RELEASE_PROBE_UNIQUE=1` for distinct baseline blobs. Set
`REMEOW_RELEASE_PROBE_SMALL=1` for the 100-line, 104-path corpus and
`REMEOW_RELEASE_PROBE_LOADED=1` for a second named reader, an active shared
daemon, a held fixture LSP request, repeated filesystem writes and superseded
grep queries. `REMEOW_RELEASE_PROBE_BINARY` measures an existing executable, such
as an unpacked candidate, in place of the test build. Keep the
hardware, corpus sizes, revision and complete timing results with the
release report. The initial evaluation targets cursor p95 under 50 ms
and cached picker p95 under 200 ms on the documented machine.

Run the [user journey acceptance corpus](SPC-0058-user-journey-validation.md)
for the candidate and record the evidence gaps explicitly.

Use the [first review walkthrough](../../GETTING_STARTED.md) with an
unpacked candidate. Verify setup, publication, inspection and recovery
in a disposable worktree before promoting the candidate.
Use the [alpha release notes](../../RELEASE_NOTES.md) for the GitHub
prerelease. Record the final validation revision and observed OpenCode,
terminal and Git versions in [#182](https://github.com/meowshed/remeow/issues/182).
Link the tagged verification run there once release signing completes.

Record the native verification result and source revision for each
candidate target. A local native archive smoke supplies platform evidence
while a hosted runner is waiting for capacity. Record the hosted job's
status alongside the local result.

## Failure paths

A failing required check prevents promotion of the candidate. A missing
or unverified provider or terminal capability narrows the declared
compatibility. Missing credentials and experimental provider presets
remain visible in the report. Record failed performance or recovery
checks in linked issues before accepting a release candidate.
