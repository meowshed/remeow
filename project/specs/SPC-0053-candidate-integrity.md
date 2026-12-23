---
id: SPC-0053
artifact: spec
status: live
revised: 2026-12-23
states: [REQ-0057]
---

# Candidate integrity and signing

## Scope

The manually dispatched [Candidate integrity](../../.github/workflows/release-integrity.yml)
workflow verifies provenance and SBOM attestations for the native candidate
matrix. The `dry-run` mode exercises this on protected `main`. The `sign`
mode also signs and verifies platform executables for a protected release
tag. Both modes retain their outputs as CI artifacts.

## Boundary

Protected `main` supplies the source revision and build instructions.
A signing run requires the tag version to match Cargo metadata and
the tagged commit to be reachable from `main`.
The shared candidate workflow builds and validates the archives and their
inventories. Only the attestation job receives attestation write permissions.
The Windows signer receives a separate OIDC token for the restricted Azure
identity. GitHub-hosted runners produce the signed statements.

## Behaviour

The workflow records SLSA build provenance for each archive and SBOM and
binds the CycloneDX predicate to the exact archive. The candidate workflow
validates the CycloneDX schema before the attestation step passes the same
inventory as the `https://cyclonedx.org/bom` predicate. From the trusted
source checkout, verify a candidate with Python 3.11 or newer and an
authenticated GitHub CLI.

```sh
python3 tools/verify-release.py ARCHIVE SBOM ARCHIVE.sha256 \
  --ref refs/heads/main --revision COMMIT_SHA
```

The command checks SHA-256, reconstructs the SBOM from the archive and
requires attestations by the designated workflow from the supplied source
ref and revision. It compares the verified signed CycloneDX predicate
with the supplied SBOM and rejects statements from self-hosted runners.

The repository ruleset protects `v*` tags from updates and deletions. The
signing environments accept `v*` tags and require maintainer approval.

| Environment               | Secrets and variables                                                                                                                                                                          |
| ------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `release-signing-macos`   | Secrets `APPLE_CERTIFICATE_P12`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_TEAM_ID`, `APPLE_ID`, `APPLE_APP_PASSWORD`                                                                               |
| `release-signing-windows` | Secrets `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, `AZURE_SUBSCRIPTION_ID`. Variables `ARTIFACT_SIGNING_ENDPOINT`, `ARTIFACT_SIGNING_ACCOUNT`, `ARTIFACT_SIGNING_PROFILE`, `WINDOWS_SIGNER_SUBJECT` |

The Windows identity federates with `repo:meowshed/remeow:environment:release-signing-windows`.
The macOS signer verifies the Developer ID and team and waits for Apple
notarization. The Windows signer requires a valid Authenticode signature,
the approved subject and a timestamp on both architectures. Repacking the
signed executables verifies the other package contents, regenerates the SBOM
and checksums, and records the platform verification in the attested inventory.
Use the protected tag ref with the same verification command to verify a
signed candidate.

## Failure paths

Missing files, checksum mismatches, mismatched source identity and missing
or inconsistent attestations fail verification. An unprotected ref fails
before building. A signing run also fails on missing credentials, a missing
signature, an unexpected signer, or a failed notarization. Tagged verification
requires the platform signing record for macOS and Windows.

Release promotion is a separate maintainer decision. Distribution depends on the
attribution review in [#129](https://github.com/meowshed/remeow/issues/129).
