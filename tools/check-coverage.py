# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

"""Summarize and validate first-party coverage from cargo-llvm-cov."""

import argparse
import json
from pathlib import Path


BOUNDARIES = {
    "Workspace": ("src/",),
    "Durable state": ("src/store/",),
    "Checkpoints and VCS": ("src/vcs/", "src/state_cli.rs"),
    "Agent delivery": (
        "src/agent.rs", "src/agent_cli.rs", "src/comments_cli.rs", "src/handoff.rs",
        "src/handoff_cli.rs", "src/app/binding.rs", "src/app/conversations.rs",
        "src/app/handoff.rs", "src/app/launch.rs",
    ),
    "Configuration and adapters": ("src/config/", "src/adapter/"),
    "Review and directive anchors": ("src/review/", "src/app/directives/"),
    "Terminal lifecycle": ("src/ui/terminal.rs",),
}

# The CLI subcommands and the PTY exercise these files in the installed binary,
# so a unit-only run cannot satisfy the coverage gate.
ENTRY_POINTS = (
    "src/main.rs", "src/state_cli.rs", "src/comments_cli.rs", "src/ui/terminal.rs",
)

LINE_FLOORS = {
    "Workspace": 83,
    "Durable state": 88,
    "Checkpoints and VCS": 81,
    "Agent delivery": 76,
    "Configuration and adapters": 88,
    "Review and directive anchors": 83,
    "Terminal lifecycle": 85,
}


def get_sources(report):
    """Return repository-relative source names keyed by their LLVM summaries."""
    root = Path(report["cargo_llvm_cov"]["manifest_path"]).parent
    sources = {}
    for unit in report["data"]:
        for file in unit["files"]:
            filename = Path(file["filename"])
            if not filename.is_absolute():
                filename = root / filename
            if not filename.is_relative_to(root / "src") or filename.suffix != ".rs":
                continue
            name = filename.relative_to(root).as_posix()
            if name in sources:
                raise ValueError(f"duplicate coverage summary for {name}")
            sources[name] = file["summary"]
    if not sources:
        raise ValueError("coverage report contains no workspace Rust sources")
    return sources


def totals(summaries, metric):
    count = 0
    covered = 0
    for summary in summaries:
        if metric in summary:
            count += summary[metric]["count"]
            covered += summary[metric]["covered"]
    return covered, count


def cell(covered, count):
    if not count:
        return "—"
    return f"{covered / count:.2%} ({covered}/{count})"


def summarize(sources, *, report_only=False):
    problems = []
    print("| Boundary | Lines | Functions | Branches |")
    print("| --- | ---: | ---: | ---: |")
    for boundary, patterns in BOUNDARIES.items():
        selected = [
            summary for path, summary in sources.items()
            if any(path.startswith(pattern) if pattern.endswith("/") else path == pattern
                   for pattern in patterns)
        ]
        lines = totals(selected, "lines")
        metrics = (lines, totals(selected, "functions"), totals(selected, "branches"))
        print(f"| {boundary} | " + " | ".join(cell(*metric) for metric in metrics) + " |")
        if not lines[1]:
            problems.append(f"missing instrumented code for {boundary}")
        elif not report_only and boundary in LINE_FLOORS:
            floor = LINE_FLOORS[boundary]
            if lines[0] * 100 < floor * lines[1]:
                problems.append(f"{boundary} line coverage is below {floor}%")
    for path in ENTRY_POINTS:
        if not totals([sources.get(path, {})], "functions")[0]:
            problems.append(f"no exercised functions in {path}")
    return problems


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("report", type=Path)
    parser.add_argument("--report-only", action="store_true", help="compare a baseline without line floors")
    args = parser.parse_args()
    try:
        problems = summarize(
            get_sources(json.loads(args.report.read_text(encoding="utf-8"))),
            report_only=args.report_only,
        )
    except (OSError, ValueError, KeyError, TypeError) as error:
        parser.exit(1, f"coverage: {error}\n")
    for problem in problems:
        print(f"Coverage error: {problem}")
    return int(bool(problems))


if __name__ == "__main__":
    raise SystemExit(main())
