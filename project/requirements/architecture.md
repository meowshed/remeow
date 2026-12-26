---
artifact: requirements
topic: architecture
revised: 2026-12-26
---

# Architecture requirements

## REQ-0001

- class: performance
- status: approved
- revised: 2026-12-20
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/runtime.rs, tests/pty.rs]

Remeow MUST keep terminal input responsive while repository and integration workers are busy.

Verification and scope are specified in [#3](https://github.com/meowshed/remeow/issues/3).

## REQ-0020

- class: functional
- status: approved
- revised: 2026-12-23
- verification: evaluation
- imposed: Product brief and owner follow-up
- tests: [tests/adapters.rs, tests/agy.rs, tests/claude.rs, tests/codex.rs, tests/copilot.rs, tests/git_backend.rs, tests/jujutsu.rs, tests/opencode.rs, tests/pi.rs, tests/pty.rs, tests/runtime.rs, tests/sapling.rs, tests/store.rs, tests/workflows.rs]

Remeow MUST pass the documented integration, recovery and supported-terminal
gates for the release's declared compatibility. Each release report MUST
identify the commit, tool versions, tested platforms and known gaps.

Verification and scope are specified in [#21](https://github.com/meowshed/remeow/issues/21).

## REQ-0052

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- imposed: Alpha packaging decision
- tests: [tools/package-candidate.sh, tools/candidate-notices.py, .github/workflows/candidate.yml, src/vcs/git/worktree_windows.rs]

An alpha release candidate MUST bundle the native binary, maintained
integration files and product documentation from the same commit. Its
version and archive integrity MUST be verifiable before publication.
Cargo metadata MUST declare the approved `Apache-2.0` project license,
and the archive MUST contain the unchanged `LICENSE` from that commit.
Each archive MUST include the target-specific dependency inventory and
notice evidence available from the locked build.
The glibc Linux CI archives MUST pass executable startup and packet schema
checks on Ubuntu 22.04 on x86_64 and ARM64. Linux musl candidates MUST use
static linking. Windows candidates MUST link the Visual C++ runtime
statically. Each native candidate MUST pass a linked-worktree checkpoint
smoke test on its native architecture.

Verification and scope are specified in [#126](https://github.com/meowshed/remeow/issues/126)
[#136](https://github.com/meowshed/remeow/issues/136),
[#149](https://github.com/meowshed/remeow/issues/149),
[#151](https://github.com/meowshed/remeow/issues/151),
[#156](https://github.com/meowshed/remeow/issues/156) and
[#167](https://github.com/meowshed/remeow/issues/167).
The project license decision and dependency notice review are tracked in
[#129](https://github.com/meowshed/remeow/issues/129).

## REQ-0053

- class: functional
- status: approved
- revised: 2026-12-23
- verification: evaluation
- imposed: Alpha onboarding decision
- tests: [tests/setup.rs, tests/pty.rs]

Alpha installation instructions MUST describe a complete first local
review and recovery path with at least one native interactive agent.

Verification and scope are specified in [#127](https://github.com/meowshed/remeow/issues/127)
and [#182](https://github.com/meowshed/remeow/issues/182).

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

## REQ-0054

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- imposed: Repository tooling parity decision
- tests: [.github/workflows/ci.yml, tools/test-repository-checks.py, tools/check-contribution.py, tools/license-headers.py, mise.toml]

Repository checks MUST run through shared pinned local and CI entry points.
The required gate MUST verify the actual merge-group revision before a
queued squash reaches `main`. First-party sources MUST carry SPDX attribution.
Contributions MUST preserve verifiable provenance and follow the documented
squash message and author sign-off policy.

Verification and scope are specified in [#153](https://github.com/meowshed/remeow/issues/153).

## REQ-0055

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: Critical workflow coverage decision
- tests: [.github/workflows/ci.yml, tools/check-coverage.py, tools/test-repository-checks.py, mise.toml]

The repository MUST measure first-party Rust coverage through a pinned
entry point that includes unit, CLI integration and PTY tests. CI MUST
enforce line coverage for the workspace and critical product boundaries.
The report MUST expose line and function counts and branch counts when
available.

Verification and scope are specified in [#154](https://github.com/meowshed/remeow/issues/154) and [#191](https://github.com/meowshed/remeow/issues/191).

## REQ-0056

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- imposed: Candidate SBOM decision
- tests: [.github/workflows/candidate.yml, tools/package-candidate.sh, tools/release-sbom.py, tools/test-repository-checks.py]

Each candidate archive MUST have a valid CycloneDX SBOM for its exact
source revision, target, binary and agent assets. The inventory MUST come
from the locked build and preserve bundled library and notice evidence.
Candidate CI MUST verify the archive and inventory correspondence.

Verification and scope are specified in [#157](https://github.com/meowshed/remeow/issues/157).

## REQ-0057

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: Candidate integrity decision
- tests: [.github/workflows/release-integrity.yml, tools/signed-candidate.py, tools/verify-release.py, tools/promote-release.py, tools/test-repository-checks.py]

A candidate integrity dry run MUST attest the verified candidate archive
and CycloneDX inventory from protected `main`. A signing run MUST use a
protected release tag and require verified Developer ID notarization and
timestamped Authenticode signatures before attesting the final archives.
Verification MUST check the published checksums, signer workflow, source
ref and revision, and the exact SBOM predicate. Both modes retain the
outputs as workflow artifacts. A successful dry-run attestation MUST
run the consumer verification even though platform signing is skipped.
Publication MUST use the complete verified signed distribution from the
protected tag and check the hosted draft assets against the verified bytes.

Verification and scope are specified in [#158](https://github.com/meowshed/remeow/issues/158) and [#243](https://github.com/meowshed/remeow/issues/243)
and [#181](https://github.com/meowshed/remeow/issues/181).

## REQ-0061

- class: architectural
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: Owner follow-up
- tests: [src/daemon/mod.rs, src/app/watch/reconcile.rs, tests/daemon.rs, tests/pty.rs]

ReMeow MUST support independent reviewer clients connected to one user-local
service, with worktree-scoped observations, shared approved language servers,
client-specific request cancellation and independently restorable named views.

Verification and scope are specified in [#200](https://github.com/meowshed/remeow/issues/200).

## REQ-0066

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#227](https://github.com/meowshed/remeow/issues/227)
- tests: [src/ui/popup.rs, src/app/tests.rs, tests/config.rs, src/ui/review.rs, tests/shell.rs]

ReMeow MUST present the main workbench without enclosing pane frames and use
single internal dividers for visible splits. It MUST use rounded popup
borders by default and support layered theme configuration of popup glyphs.
Source geometry, caret movement, focus and pointer actions MUST use the same
layout. Invalid custom popup glyphs MUST be rejected.

Verification and scope are specified in
[#227](https://github.com/meowshed/remeow/issues/227).

## REQ-0078

- class: functional
- status: approved
- revised: 2026-12-24
- verification: evaluation
- imposed: Owner follow-up and UX research
- tests: [tests/pty.rs, tests/shell.rs, tests/runtime.rs, tests/store.rs, tests/setup.rs]

ReMeow MUST retain a repeatable user journey acceptance corpus and record
responsiveness under interactive background load. Release evidence MUST
distinguish scripted scenarios, native platform checks and independent
human usability observations.

Verification and scope are specified in [#222](https://github.com/meowshed/remeow/issues/222)
and [SPC-0058](../specs/SPC-0058-user-journey-validation.md).

## REQ-0079

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: Owner follow-up and UX research
- tests: [tools/user-reference.py, tools/package-candidate.sh, tools/test-repository-checks.py, tests/pty.rs, .github/workflows/ci.yml, .github/workflows/candidate.yml]

ReMeow MUST distribute a versioned offline user manual and man pages that
cover the primary review and agent workflows. CLI options and default key
references MUST match the built executable; candidate archives MUST include
and verify the documentation.

Verification and scope are specified in [#223](https://github.com/meowshed/remeow/issues/223)
and [#267](https://github.com/meowshed/remeow/issues/267) for the repository landing page.
