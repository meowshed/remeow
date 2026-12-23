# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

"""Generate and verify one CycloneDX inventory for a ReMeow candidate archive."""

import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import re
import tarfile
import tomllib
from urllib.parse import quote
import zipfile


def sha256(opener, path):
    with opener(path) as stream:
        return {"alg": "SHA-256", "content": hashlib.file_digest(stream, "sha256").hexdigest()}


def component(kind, name, version, purl=None):
    entry = {"type": kind, "bom-ref": purl or f"file:{name}", "name": name}
    if version:
        entry["version"] = version
    if purl:
        entry["purl"] = purl
    return entry


def property_value(name, value):
    return {"name": f"remeow:{name}", "value": value}


def purl(kind, name, version):
    return f"pkg:{kind}/{quote(name, safe='')}@{quote(version, safe='')}"


def document(names, opener, revision=None):
    with opener("BUILD.txt") as stream:
        build = stream.read().decode("utf-8").splitlines()
    version, target, recorded_revision = build[:3]
    version = version.removeprefix("Version ")
    target = target.removeprefix("Target ")
    recorded_revision = recorded_revision.removeprefix("Source revision ")
    if not re.fullmatch(r"(?:[0-9a-f]{40}|[0-9a-f]{64})", recorded_revision) or (revision and revision != recorded_revision):
        raise ValueError("candidate source revision does not match")
    with opener("third-party/index.json") as stream:
        inventory = json.load(stream)
    if inventory["target"] != target:
        raise ValueError("dependency inventory target does not match BUILD.txt")
    with opener("Cargo.lock") as stream:
        packages = tomllib.load(stream)["package"]
    locked = {(p["name"], p["version"], p.get("source")): p for p in packages}
    executable = "bin/remeow.exe" if target.endswith("-windows-msvc") else "bin/remeow"
    root = component("application", "remeow", version, purl("generic", "remeow", version))
    root.update({
        "hashes": [sha256(opener, executable)],
        "licenses": [{"license": {"id": "Apache-2.0"}}],
        "properties": [property_value("target", target), property_value("source-revision", recorded_revision)],
    })
    for line in build[3:]:
        if line.startswith("Signing "):
            root["properties"].append(property_value("platform-signing", line.removeprefix("Signing ")))

    components = []
    for package in inventory["packages"]:
        name, crate_version = package["name"], package["version"]
        identity = (name, crate_version, package["source"])
        if identity not in locked:
            raise ValueError(f"compiled dependency {name}@{crate_version} is absent from Cargo.lock")
        entry = component("library", name, crate_version, purl("cargo", name, crate_version))
        if checksum := locked[identity].get("checksum"):
            entry["hashes"] = [{"alg": "SHA-256", "content": checksum}]
        if expression := package["declared_license"]:
            entry["licenses"] = [{"expression": expression.replace("/", " OR ")}]
        notices = package["notice_files"]
        evidence = [source["path"] for source in package["source_evidence"]]
        if any(f"third-party/{path}" not in names for path in [*notices, *evidence]):
            raise ValueError(f"missing notice evidence for {name}@{crate_version}")
        entry["properties"] = [property_value("notice", path) for path in notices]
        entry["properties"] += [property_value("source-evidence", path) for path in evidence]
        if not notices:
            entry["properties"].append(property_value("notice-status", "review"))
        components.append(entry)
        if name == "libsqlite3-sys" and not package["bundled"]:
            raise ValueError("compiled SQLite inventory is missing")
        for library in package["bundled"]:
            bundled = component("library", library["name"], library["version"],
                                purl("generic", library["name"].lower(), library["version"]))
            if library["notice"] not in notices:
                raise ValueError(f"missing bundled notice for {library['name']}")
            bundled["properties"] = [property_value("notice", library["notice"]),
                                     property_value("bundled-by", entry["bom-ref"])]
            components.append(bundled)
    for name in sorted(name for name in names if name.startswith("examples/agents/")):
        entry = component("file", name, None)
        entry["hashes"] = [sha256(opener, name)]
        components.append(entry)
    refs = {entry["bom-ref"] for entry in components}
    if len(refs) != len(components):
        raise ValueError("duplicate CycloneDX component identity")
    if not refs or not any(ref.startswith("file:examples/agents/") for ref in refs):
        raise ValueError("missing candidate component inventory")

    return {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {
            "component": root,
            "tools": {"components": [{"type": "application", "name": "release-sbom.py"}]},
            "lifecycles": [{"phase": "build"}],
        },
        "components": sorted(components, key=lambda entry: entry["bom-ref"]),
    }


def archive_document(members, opener, revision):
    names = {}
    root = None
    for name in members:
        path = PurePosixPath(name)
        if path.is_absolute() or len(path.parts) < 2 or ".." in path.parts or "\\" in name:
            raise ValueError(f"invalid candidate archive member {name}")
        if root is None:
            root = path.parts[0]
        logical = PurePosixPath(*path.parts[1:]).as_posix()
        if path.parts[0] != root or logical in names:
            raise ValueError(f"invalid candidate archive member {name}")
        names[logical] = name
    return document(names, lambda path: opener(names[path]), revision)


def from_archive(path, revision):
    if path.name.endswith(".zip"):
        with zipfile.ZipFile(path) as archive:
            return archive_document((p.filename for p in archive.infolist() if not p.is_dir()), archive.open, revision)
    with tarfile.open(path, "r:gz") as archive:
        return archive_document((p.name for p in archive.getmembers() if p.isfile()), archive.extractfile, revision)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    generate = commands.add_parser("generate")
    generate.add_argument("bundle", type=Path)
    generate.add_argument("sbom", type=Path)
    verify = commands.add_parser("verify")
    verify.add_argument("archive", type=Path)
    verify.add_argument("sbom", type=Path)
    verify.add_argument("--revision")
    args = parser.parse_args()
    try:
        if args.command == "generate":
            names = {path.relative_to(args.bundle).as_posix() for path in args.bundle.rglob("*") if path.is_file()}
            bom = document(names, lambda path: (args.bundle / path).open("rb"))
            args.sbom.write_text(json.dumps(bom, indent=2, sort_keys=True) + "\n", encoding="utf-8")
        else:
            expected = from_archive(args.archive, args.revision)
            if json.loads(args.sbom.read_text(encoding="utf-8")) != expected:
                raise ValueError("SBOM does not match the candidate archive")
            bom = expected
    except (OSError, ValueError, KeyError, TypeError, tarfile.TarError, zipfile.BadZipFile) as error:
        parser.exit(1, f"SBOM: {error}\n")
    print(f"{args.sbom.name}: {len(bom['components'])} components")


if __name__ == "__main__":
    main()
