# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

"""Regression checks for the scripts run before entering the merge queue."""

from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
import runpy
import subprocess
from tempfile import TemporaryDirectory
import unittest


TOOLS = Path(__file__).resolve().parent
HEADERS = runpy.run_path(TOOLS / "license-headers.py")
CONTRIBUTION = runpy.run_path(TOOLS / "check-contribution.py")
COVERAGE = runpy.run_path(TOOLS / "check-coverage.py")


class LicenseHeaders(unittest.TestCase):
    def test_inserts_after_shebang_without_changing_newlines(self):
        path = Path("examples/agents/remeow-codex")
        original = b"#!/usr/bin/env python3\r\nprint(1)\r\n"
        marker = b"2026 Test contributors"
        updated = HEADERS["header_change"](path, original, b"#", marker)
        self.assertEqual(
            updated,
            b"#!/usr/bin/env python3\r\n"
            b"# SPDX-FileCopyrightText: 2026 Test contributors\r\n"
            b"# SPDX-License-Identifier: Apache-2.0\r\n\r\n"
            b"print(1)\r\n",
        )
        self.assertEqual(HEADERS["header_change"](path, updated, b"#"), updated)

    def test_preserves_existing_attribution_and_fixture_paths(self):
        with self.assertRaisesRegex(ValueError, "attribution"):
            HEADERS["header_change"](
                Path("src/lib.rs"), b"// Copyright Acme\n", b"//", b"2026 Test",
            )
        with self.assertRaisesRegex(ValueError, "needs review"):
            HEADERS["header_change"](
                Path("src/lib.rs"), b"// SPDX-License-Identifier: MIT\n", b"//",
            )
        path_for = HEADERS["comment_for"]
        self.assertIsNone(path_for(Path("tests/fixtures/provider.py")))
        self.assertIsNone(path_for(Path("tools/notice-sources/fixture.star")))
        self.assertEqual(path_for(Path("tests/runtime.rs")), b"//")
        self.assertEqual(path_for(Path("src/store/schema.sql")), b"--")


class Coverage(unittest.TestCase):
    def test_sums_line_counts_instead_of_averaging_files(self):
        reports = [
            {"lines": {"count": 100, "covered": 100}},
            {"lines": {"count": 20, "covered": 0}},
        ]
        self.assertEqual(COVERAGE["totals"](reports, "lines"), (100, 120))

    def test_requires_executed_cli_and_pty_entry_points(self):
        report = {"lines": {"count": 20, "covered": 20},
                  "functions": {"count": 1, "covered": 1}}
        sources = {path: report for path in COVERAGE["ENTRY_POINTS"]}
        for paths in COVERAGE["BOUNDARIES"].values():
            path = paths[0]
            sources.setdefault(path + "fixture.rs" if path.endswith("/") else path, report)
        with redirect_stdout(StringIO()):
            self.assertEqual(COVERAGE["summarize"](sources), [])
            sources["src/main.rs"] = {**report, "lines": {"count": 100, "covered": 0}}
            self.assertEqual(COVERAGE["summarize"](sources), ["Workspace line coverage is below 83%"])
            self.assertEqual(COVERAGE["summarize"](sources, report_only=True), [])
            sources.pop("src/comments_cli.rs")
            self.assertEqual(
                COVERAGE["summarize"](sources, report_only=True),
                ["no exercised functions in src/comments_cli.rs"],
            )


class Contribution(unittest.TestCase):
    def test_squash_metadata_links_closed_issues(self):
        title = "fix(review): preserve the cursor"
        self.assertEqual(
            CONTRIBUTION["check_message"](
                title, "Keep source position across refresh.\n\nCloses #1\nRefs: #1", 2,
            ),
            [],
        )
        self.assertTrue(CONTRIBUTION["check_message"](title, "Fix it.\nCloses #1\nRefs: #2", 3))
        self.assertTrue(CONTRIBUTION["check_message"]("Unscoped", "Fix it.\nRefs: #1", 2))

    def test_the_author_must_sign_off_each_commit(self):
        with TemporaryDirectory() as repo:
            def git(*args):
                return subprocess.check_output(
                    [
                        "git", "-c", "user.name=Test Contributor",
                        "-c", "user.email=contributor@example.invalid",
                        "-c", "commit.gpgsign=false",
                        "-c", "core.hooksPath=/dev/null", *args,
                    ],
                    cwd=repo, text=True,
                ).strip()

            git("init", "--quiet")
            git("commit", "--quiet", "--allow-empty", "-m", "base")
            base = git("rev-parse", "HEAD")
            git("commit", "--quiet", "--allow-empty", "--signoff", "-m", "signed")
            signed = git("rev-parse", "HEAD")
            self.assertEqual(CONTRIBUTION["check_signoffs"](base, signed, cwd=repo), [])
            git("commit", "--quiet", "--allow-empty", "-m", "unsigned")
            head = git("rev-parse", "HEAD")
            problems = CONTRIBUTION["check_signoffs"](base, head, cwd=repo)
            self.assertEqual(len(problems), 1)
            self.assertIn(head[:12], problems[0])

    def test_bot_exception_applies_only_to_cargo_dependencies(self):
        dependency_file = CONTRIBUTION["DEPENDENCY_FILE"]
        self.assertIsNotNone(dependency_file.fullmatch("Cargo.lock"))
        self.assertIsNotNone(dependency_file.fullmatch("Cargo.toml"))
        self.assertIsNone(dependency_file.fullmatch(".github/workflows/ci.yml"))
        self.assertIsNone(dependency_file.fullmatch("src/main.rs"))


if __name__ == "__main__":
    unittest.main()
