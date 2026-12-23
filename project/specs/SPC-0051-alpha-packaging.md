---
id: SPC-0051
artifact: spec
status: live
revised: 2026-12-23
states: [REQ-0052]
---

# Alpha candidate packaging

## Scope

The candidate matrix builds native Linux x86_64 and macOS ARM64 archives.
The [Alpha candidate workflow](../../.github/workflows/candidate.yml)
verifies both archives on the runners and records their checksums in
the job summaries. The packaging command keeps local copies for review.

## Boundary

The packaging command reads a committed Git revision and builds its locked
Rust source on the matching host. Cargo supplies the package version.
The archive records the revision, target triple and compiler version.

## Behaviour

Run `bash tools/package-candidate.sh OUTPUT_DIRECTORY` to build a
candidate from HEAD. The archive contains `bin/remeow`, the maintained
examples and agent assets, and the documentation. It also contains root
license and notice files present in the selected source. The
`third-party` directory records dependencies reported by the Cargo build,
including build tools, with the original notice files present in their
crate sources. Notice discovery skips source files with license-like names.
A crate can name its notice explicitly with Cargo's `license-file`.
For selected crates without a packaged notice, the archive includes
documents copied from pinned upstream revisions with their provenance.
The inventory includes the bundled SQLite source notice and identifies
crates with an outstanding notice review. Its `source_evidence` entries
preserve attribution materials for those crates alongside links to their
sources. The archive smoke checks that the materials are present and that
the outstanding reviews remain visible. Project distribution terms and
notice review are tracked in [#129](https://github.com/meowshed/remeow/issues/129).
The command provides a SHA-256 checksum beside the archive.

The packaging command verifies the checksum and unpacks the archive
in a temporary directory. It checks the binary version, packet schema,
helper modes and plugin files. It also verifies that a checkpoint diff
shows a committed edit in a clean fixture worktree. The GitHub workflow
runs the same command for both platform targets.

## Failure paths

An unsupported host, an unexpected version, a failed build or a failed
smoke check stops packaging. Release promotion uses a separate maintainer
decision after CI and compatibility review.
