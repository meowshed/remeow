# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

"""Preserve upstream notice evidence for dependencies reported by a Cargo build."""

import json
from pathlib import Path
import re
import shutil
import sys


NOTICE_NAME = re.compile(
    r"^(?:licen[cs]es?|notices?|copying|copyright|unlicense)(?:$|[-_. ])",
    re.IGNORECASE,
)
SOURCE_SUFFIXES = {".c", ".cc", ".cpp", ".h", ".js", ".py", ".rs", ".sh", ".star", ".ts"}


def dependency_ids(build_log):
    with build_log.open(encoding="utf-8") as entries:
        return {
            entry["package_id"]
            for entry in map(json.loads, entries)
            if entry["reason"] == "compiler-artifact"
        }


def notice_paths(package, root):
    documents = set()
    for path in root.rglob("*"):
        relative = path.relative_to(root)
        if (
            path.is_file()
            and path.suffix.casefold() not in SOURCE_SUFFIXES
            and any(NOTICE_NAME.match(part) for part in relative.parts)
        ):
            documents.add(relative)
    if package["license_file"]:
        documents.add(Path(package["license_file"]))
    return sorted(documents)


def write_inventory(metadata_path, build_log, target, destination):
    metadata = json.loads(metadata_path.read_text(encoding="utf-8"))
    packages = {package["id"]: package for package in metadata["packages"]}
    dependencies = dependency_ids(build_log) - set(metadata["workspace_members"])
    source_directory = Path(__file__).with_name("notice-sources")
    supplemental = json.loads((source_directory / "index.json").read_text(encoding="utf-8"))
    records = []
    for identity in sorted(dependencies):
        package = packages[identity]
        root = Path(package["manifest_path"]).parent
        directory = Path(package["name"], package["version"])
        notices = []
        for relative in notice_paths(package, root):
            source = (root / relative).resolve(strict=True)
            source_path = source.relative_to(root.resolve(strict=True))
            target_path = directory / source_path
            output = destination / target_path
            output.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, output)
            notices.append(target_path.as_posix())
        upstream = []
        source_evidence = []
        bundled = []
        if not notices:
            key = f'{package["name"]}@{package["version"]}'
            for entry in supplemental.get(key, ()):
                name = entry["document"]
                target_path = directory / name
                output = destination / target_path
                output.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(source_directory / name, output)
                provenance = {"path": target_path.as_posix(), "source": entry["source"]}
                if entry.get("evidence_only", False):
                    source_evidence.append(provenance)
                else:
                    notices.append(target_path.as_posix())
                    upstream.append(provenance)
        if package["name"] == "libsqlite3-sys":
            # SQLite itself is bundled separately from the Rust wrapper's notice.
            header = (root / "sqlite3/sqlite3.h").read_text(encoding="utf-8")
            opening = header.split("*/", 1)[0] + "*/\n"
            if "disclaims copyright" not in opening:
                raise ValueError("review the bundled SQLite header notice")
            target_path = directory / "SQLITE-SOURCE-NOTICE.txt"
            (destination / target_path).write_text(opening, encoding="utf-8")
            notices.append(target_path.as_posix())
            sqlite_version = re.search(r'^#define SQLITE_VERSION\s+"([^"\n]+)"', header, re.MULTILINE)
            if not sqlite_version:
                raise ValueError("could not read the bundled SQLite version")
            bundled.append({"name": "SQLite", "version": sqlite_version[1], "notice": target_path.as_posix()})
        records.append({
            "name": package["name"],
            "version": package["version"],
            "source": package["source"],
            "repository": package["repository"],
            "declared_license": package["license"],
            "notice_files": notices,
            "upstream_notices": upstream,
            "source_evidence": source_evidence,
            "bundled": bundled,
        })

    if not records:
        raise ValueError("Cargo produced no dependency artifacts")
    index = {
        "target": target,
        "packages": sorted(records, key=lambda record: (record["name"], record["version"])),
    }
    (destination / "index.json").write_text(json.dumps(index, indent=2) + "\n", encoding="utf-8")
    (destination / "README.txt").write_text(
        "Cargo reports the compiled dependencies for this candidate target.\n"
        "The inventory includes tools used during compilation.\n"
        "The index identifies supplemental documents from pinned upstream sources.\n"
        "source_evidence lists records for attribution review.\n"
        "An empty notice_files list identifies a package with an outstanding notice review.\n"
        "Project terms and the final notice review are tracked at\n"
        "https://github.com/meowshed/remeow/issues/129\n",
        encoding="utf-8",
    )


if __name__ == "__main__":
    metadata, build, platform, output = sys.argv[1:]
    write_inventory(Path(metadata), Path(build), platform, Path(output))
