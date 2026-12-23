# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

"""Verify ReMeow distribution checksums, source identity and GitHub attestations."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys


PROVENANCE_TYPE = "https://slsa.dev/provenance/v1"
CYCLONEDX_TYPE = "https://cyclonedx.org/bom"
NATIVE_SIGNING = {
    "x86_64-apple-darwin": "developer-id-notarized",
    "aarch64-apple-darwin": "developer-id-notarized",
    "x86_64-pc-windows-msvc": "authenticode-timestamped",
    "aarch64-pc-windows-msvc": "authenticode-timestamped",
}


def verify_checksums(manifest, artifacts):
    digests = {}
    for line in manifest.read_text(encoding="utf-8").splitlines():
        match = re.fullmatch(r"([0-9a-f]{64}) [ *]([a-zA-Z0-9._-]+)", line)
        if not match or match[2] in digests:
            raise ValueError("invalid or duplicate checksum line")
        digests[match[2]] = match[1]
    for artifact in artifacts:
        with artifact.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        if digests.get(artifact.name) != digest:
            raise ValueError(f"missing or mismatched checksum for {artifact.name}")


def verified_statements(artifact, predicate, repo, ref, revision):
    workflow = f"{repo}/.github/workflows/release-integrity.yml"
    result = subprocess.run([
        "gh", "attestation", "verify", str(artifact.resolve()), "--repo", repo,
        "--signer-workflow", workflow, "--source-ref", ref, "--source-digest", revision,
        "--deny-self-hosted-runners", "--predicate-type", predicate, "--format", "json",
    ], check=True, stdout=subprocess.PIPE)
    statements = [entry["verificationResult"]["statement"] for entry in json.loads(result.stdout)]
    if not statements:
        raise ValueError(f"no verified {predicate} attestation for {artifact.name}")
    return statements


def verify_attestations(archive, sbom, repo, ref, revision):
    for artifact in (archive, sbom):
        verified_statements(artifact, PROVENANCE_TYPE, repo, ref, revision)
    expected = json.loads(sbom.read_text(encoding="utf-8"))
    statements = verified_statements(archive, CYCLONEDX_TYPE, repo, ref, revision)
    if not any(statement.get("predicate") == expected for statement in statements):
        raise ValueError("the verified CycloneDX predicate does not match the supplied SBOM")


def verify_tagged_signing(sbom, ref, expected_target=None):
    tagged = ref.startswith("refs/tags/")
    if not tagged and expected_target is None:
        return
    application = json.loads(sbom.read_text(encoding="utf-8"))["metadata"]["component"]
    if tagged and ref != f"refs/tags/v{application['version']}":
        raise ValueError("candidate version does not match the release tag")
    metadata = {p["name"]: p["value"] for p in application["properties"]}
    target = metadata["remeow:target"]
    if expected_target is not None and target != expected_target:
        raise ValueError(f"candidate target {target} does not match {expected_target}")
    expected = NATIVE_SIGNING.get(target)
    if tagged and expected and metadata.get("remeow:platform-signing") != expected:
        raise ValueError(f"missing verified platform signing for {target}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("sbom", type=Path)
    parser.add_argument("checksums", type=Path)
    parser.add_argument("--repo", default="meowshed/remeow")
    parser.add_argument("--ref", required=True, help="expected Git ref, such as a release tag")
    parser.add_argument("--revision", required=True, help="expected full source commit ID")
    parser.add_argument("--target", help="expected native target triple")
    args = parser.parse_args()
    try:
        if args.archive.resolve() == args.sbom.resolve():
            raise ValueError("supply the archive and its separate SBOM")
        verify_checksums(args.checksums, (args.archive, args.sbom))
        subprocess.run([
            sys.executable, Path(__file__).with_name("release-sbom.py"), "verify",
            str(args.archive), str(args.sbom), "--revision", args.revision,
        ], check=True)
        verify_tagged_signing(args.sbom, args.ref, args.target)
        verify_attestations(args.archive, args.sbom, args.repo, args.ref, args.revision)
    except (OSError, ValueError, KeyError, TypeError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"release verification: {error}\n")
    print(f"Verified checksums, provenance and CycloneDX attestation for {args.archive.name}")


if __name__ == "__main__":
    main()
