# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

"""Prepare a verified candidate for OS signing and package the signed result."""

import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import runpy
import shutil
import tarfile
import zipfile


TOOLS = Path(__file__).resolve().parent
SBOM = runpy.run_path(TOOLS / "release-sbom.py")
INTEGRITY = runpy.run_path(TOOLS / "verify-release.py")


def archive_members(names):
    for name in names:
        path = PurePosixPath(name)
        if path.is_absolute() or ".." in path.parts or ":" in name or "\\" in name:
            raise ValueError(f"unsafe archive member {name}")
        yield name


def file_digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def file_checksums(bundle):
    return {path.relative_to(bundle).as_posix(): file_digest(path)
            for path in bundle.rglob("*") if path.is_file()}


def prepare(archive, sbom, checksums, staging, revision):
    INTEGRITY["verify_checksums"](checksums, (archive, sbom))
    expected = json.loads(sbom.read_text(encoding="utf-8"))
    if expected != SBOM["from_archive"](archive, revision):
        raise ValueError("original candidate inventory does not match the archive")
    staging.mkdir(parents=True, exist_ok=False)
    if archive.name.endswith(".zip"):
        with zipfile.ZipFile(archive) as source:
            source.extractall(staging, archive_members(source.namelist()))
    else:
        with tarfile.open(archive, "r:gz") as source:
            members = source.getmembers()
            if any(not (entry.isdir() or entry.isfile()) for entry in members):
                raise ValueError("candidate archive contains special entries")
            selected = set(archive_members(entry.name for entry in members))
            source.extractall(staging, (entry for entry in members if entry.name in selected), filter="data")
    bundles = list(staging.iterdir())
    if len(bundles) != 1 or not bundles[0].is_dir():
        raise ValueError("expected one candidate directory in the archive")
    (staging / "original-files.json").write_text(json.dumps(file_checksums(bundles[0])), encoding="utf-8")


def package(original_sbom, bundle, output, signing, revision):
    original = json.loads(original_sbom.read_text(encoding="utf-8"))
    names = file_checksums(bundle)
    before_files = json.loads((bundle.parent / "original-files.json").read_text(encoding="utf-8"))
    signed = SBOM["document"](names, lambda path: (bundle / path).open("rb"), revision)
    before = original["metadata"]["component"]
    after = signed["metadata"]["component"]
    if before["hashes"] == after["hashes"]:
        raise ValueError("platform signing did not change the executable")
    before["hashes"] = after["hashes"]
    if original != signed:
        raise ValueError("signed candidate contains changes beyond the executable")
    target = next(item["value"] for item in after["properties"] if item["name"] == "remeow:target")
    if INTEGRITY["NATIVE_SIGNING"].get(target) != signing:
        raise ValueError("platform signing status does not match candidate target")
    binary = "bin/remeow.exe" if target.endswith("-windows-msvc") else "bin/remeow"
    before_files[binary] = names[binary]
    if before_files != names:
        raise ValueError("candidate files other than the executable were changed during signing")
    with (bundle / "BUILD.txt").open("a", encoding="utf-8") as build:
        build.write(f"Signing {signing}\n")
    signed = SBOM["document"](names, lambda path: (bundle / path).open("rb"), revision)
    output.mkdir(parents=True, exist_ok=True)
    kind = "zip" if target.endswith("-windows-msvc") else "gztar"
    archive = Path(shutil.make_archive(str(output / bundle.name), kind, bundle.parent, bundle.name))
    sidecar = output / f"{bundle.name}.cdx.json"
    sidecar.write_text(json.dumps(signed, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    if SBOM["from_archive"](archive, revision) != signed:
        raise ValueError("signed archive does not match its inventory")
    checksums = [f"{file_digest(path)}  {path.name}\n" for path in (archive, sidecar)]
    Path(f"{archive}.sha256").write_text("".join(checksums), encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    unpack = commands.add_parser("prepare")
    for name in ("archive", "sbom", "checksums", "staging"):
        unpack.add_argument(name, type=Path)
    unpack.add_argument("--revision", required=True)
    pack = commands.add_parser("package")
    for name in ("original_sbom", "bundle", "output"):
        pack.add_argument(name, type=Path)
    pack.add_argument("--signing", required=True, choices=set(INTEGRITY["NATIVE_SIGNING"].values()))
    pack.add_argument("--revision", required=True)
    args = parser.parse_args()
    try:
        if args.command == "prepare":
            prepare(args.archive, args.sbom, args.checksums, args.staging, args.revision)
        else:
            package(args.original_sbom, args.bundle, args.output, args.signing, args.revision)
    except (OSError, ValueError, KeyError, TypeError, shutil.Error, tarfile.TarError, zipfile.BadZipFile) as error:
        parser.exit(1, f"candidate signing: {error}\n")


if __name__ == "__main__":
    main()
