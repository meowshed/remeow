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
The Linux CI job uses a pinned Rust image based on Debian 12 (Bookworm)
and checks the resulting binary in an Ubuntu 22.04 x86_64 container.
Local Linux builds use the host's compiler and C library.

## Behaviour

Run `bash tools/package-candidate.sh OUTPUT_DIRECTORY` to build a
candidate from HEAD. The archive contains `bin/remeow`, the maintained
examples and agent assets, and the documentation. It also contains the
project's Apache License 2.0 text in `LICENSE` and any other root license
and notice files present in the selected source. Cargo metadata declares
`Apache-2.0`. The `third-party` directory records dependencies reported by the Cargo build,
including build tools, with the original notice files present in their
crate sources. Notice discovery skips source files with license-like names.
A crate can name its notice explicitly with Cargo's `license-file`.
For selected crates without a packaged notice, the archive includes
documents copied from pinned upstream revisions with their provenance.
The inventory includes the bundled SQLite source notice and identifies
crates with an outstanding notice review. The inventory records the
Apache-2.0 alternative for `fxhash` using its published source notice
and the full license text. Its `source_evidence` entries
preserve attribution materials for those crates alongside links to their
sources. The archive smoke checks that the materials are present and that
the outstanding reviews remain visible. Project distribution terms and
notice review are tracked in [#129](https://github.com/meowshed/remeow/issues/129).
The command provides a SHA-256 checksum beside the archive.

The packaging command verifies the checksum and unpacks the archive
in a temporary directory. It checks the binary version, packet schema,
helper modes, plugin files and the unchanged project license. It also
verifies that a checkpoint diff shows a committed edit in a clean fixture
worktree. The GitHub workflow
runs the same command for both platform targets. The Linux compatibility
check requires the extracted binary to report its version and return its
packet schema with empty standard error on Ubuntu 22.04.

## Failure paths

An unsupported host, an unexpected version, missing or mismatched project
licensing, a failed build or a failed smoke check stops packaging. Release
promotion uses a separate maintainer decision after CI and compatibility
review.
