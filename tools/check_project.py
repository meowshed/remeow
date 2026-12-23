#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

"""Check project documentation using only the Python standard library."""

import re
import subprocess
from pathlib import Path


LOCAL_LINK = re.compile(r"\[[^\]\n]+\]\(([^\s()]+)\)")
ISSUE_LINK = re.compile(r"\[#(\d+)\]\(https://github\.com/meowshed/remeow/issues/\1\)")
ROADMAP_ROW = re.compile(r"^\| (\d+) \| [^|]+ \| ([^|]+) \| ([^|]+) \|$")
REQUIREMENT = re.compile(r"^## (REQ-\d{4})$", re.MULTILINE)


def markdown_files():
    cmd = ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "*.md"]
    return sorted({Path(name) for name in subprocess.check_output(cmd).decode().split("\0") if name})


def check_links():
    for path in markdown_files():
        if not path.is_file():
            continue
        text = path.read_text(encoding="utf-8")
        for target in LOCAL_LINK.findall(text):
            if target.startswith("#") or "://" in target or target.startswith("mailto:"):
                continue
            relative_path = target.split("#", 1)[0]
            if not (path.parent / relative_path).exists():
                yield f"{path}: missing link target {target}"


def check_requirements():
    seen = {}
    for path in sorted(Path("project/requirements").glob("*.md")):
        for requirement in REQUIREMENT.findall(path.read_text(encoding="utf-8")):
            if requirement in seen:
                yield f"{path}: {requirement} duplicates {seen[requirement]}"
            seen[requirement] = path


def check_roadmap():
    waves = {}
    dependencies = {}
    for line in Path("roadmap.md").read_text(encoding="utf-8").splitlines():
        row = ROADMAP_ROW.match(line)
        if not row:
            continue
        wave, feature, blockers = row.groups()
        issues = ISSUE_LINK.findall(feature)
        if len(issues) != 1:
            yield f"roadmap.md: expected one issue in the feature column: {line}"
            continue
        issue = issues[0]
        if issue in waves:
            yield f"roadmap.md: issue #{issue} appears in multiple rows"
        waves[issue] = int(wave)
        dependencies[issue] = ISSUE_LINK.findall(blockers)
        if blockers.strip() != "—" and not dependencies[issue]:
            yield f"roadmap.md: issue #{issue} has no linked blockers in its blocker column"
    for issue, blockers in dependencies.items():
        for blocker in blockers:
            if blocker in waves and waves[blocker] >= waves[issue]:
                yield f"roadmap.md: issue #{issue} depends on #{blocker} in the same or a later wave"


def main():
    errors = [*check_links(), *check_requirements(), *check_roadmap()]
    for error in errors:
        print(error)
    if errors:
        return 1
    print("Project links, requirement IDs and roadmap order checked.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
