---
id: SPC-0051
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0052, REQ-0056]
---

# Alpha candidate packaging

## Scope

The candidate matrix builds x86_64 and ARM64 archives for macOS, Linux
and Windows. Linux has separate glibc and static musl builds.
The [Alpha candidate workflow](../../.github/workflows/candidate.yml)
verifies each archive on a native runner, records the checksums in the
job summaries and exposes the archives as CI artifacts. It runs for pull
requests that change packaging, dependencies, the manual, themes, VCS or
language-server code, on manual dispatch, and as the build step of
[Candidate integrity](SPC-0053-candidate-integrity.md). The packaging
command keeps local copies for review.

## Boundary

The packaging command reads a committed Git revision and builds its locked
Rust source on the matching host. Cargo supplies the package version.
The archive records the revision, target triple and compiler version.
Linux CI uses pinned Rust images based on Debian 12 (Bookworm) for
glibc and Alpine for musl. It checks glibc binaries in native Ubuntu
22.04 containers. Local Linux builds use the host's compiler and C library.

## Behaviour

Run `mise run package-candidate OUTPUT_DIRECTORY` to build a
candidate from HEAD. Unix targets use `.tar.gz` with `bin/remeow`.
Windows targets use `.zip` with `bin/remeow.exe`. The archive contains the
maintained examples, agent assets, themes with their licenses, release notes, the
manual and the project record. `BUILD.txt` records the version, target, revision
and compiler. The archive also contains the
project's Apache License 2.0 text in `LICENSE` and any other root license
and notice files present in the selected source. Cargo metadata declares
`Apache-2.0`. The `third-party` directory records dependencies reported by the Cargo build,
including build tools, with the original notice files present in their
crate sources. Notice discovery skips source files with license-like names.
A crate can name its notice explicitly with Cargo's `license-file`.
For selected crates without a packaged notice, the archive includes
documents copied from pinned upstream revisions with their provenance.
Windows candidates include the BSL-1.0 license from the upstream revision
that published `clipboard-win` 5.5.0.
ReMeow builds the vendored Apache-2.0 Starlark interpreter without DAP.
The candidate includes its upstream license and the local provenance notice,
and checks that `debugserver-types` is absent from the compiled inventory.
Cargo registry publication is disabled while distribution uses this local
interpreter source. Candidate archives are built from the Git checkout.
The inventory includes the bundled SQLite source notice and identifies
crates with an outstanding notice review. The inventory records the
Apache-2.0 alternative for `fxhash` using its published source notice
and the full license text. Its `source_evidence` entries
preserve attribution materials for those crates alongside links to their
sources. The archive smoke checks that the materials are present and that
the outstanding reviews remain visible. Project distribution terms and
notice review are tracked in [#129](https://github.com/meowshed/remeow/issues/129).

The archive includes `Cargo.lock` and ships with a CycloneDX 1.5 inventory
and a checksum file covering both. The SBOM lists crates reported by the
build, including build tools, with registry checksums from the lock file.
It also records the bundled SQLite version and notice and the content digests
of agent assets and the executable. CI verifies the schema with CycloneDX CLI
and regenerates the inventory from the archived evidence to check correspondence.

From a directory containing a downloaded archive, inventory and checksum
file, run `sha256sum --check ARCHIVE.sha256`. Then use
`python3 tools/release-sbom.py verify ARCHIVE SBOM --revision SHA` from the
source checkout with Python 3.11 or newer. This checks the declared revision,
target, binary and asset digests against the inventory and the archive.

The packaging command checks the native binary architecture and Linux ABI,
verifies the checksum and unpacks the archive in a temporary directory.
It checks the binary version, packet schema,
helpers, plugin files and the unchanged project license. It also
verifies that a checkpoint diff shows a committed edit in a clean linked
Git worktree. Unix archives also verify executable helper permissions and
the OpenCode setup preview, and run the
[manual's first review](SPC-0059-user-documentation.md). Windows CI verifies
handle-relative file reads, junction handling and language-server paths. macOS
builds target macOS 11. The glibc compatibility
check requires the extracted binary to report its version and return its
packet schema with empty standard error on Ubuntu 22.04.

Windows release executables link the Visual C++ runtime statically. The
packager checks the PE imports with LLVM tools from the pinned Rust
toolchain. Install `llvm-tools-preview` for a local Windows candidate.

## Failure paths

An unsupported host, a version that is not an alpha, missing or mismatched project
licensing, a failed build or a failed smoke check stops packaging. Release
promotion uses a separate maintainer decision after CI and compatibility
review.
