# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

"""Regression checks for the scripts run before entering the merge queue."""

from contextlib import redirect_stdout
import hashlib
from io import StringIO
import json
from pathlib import Path
import runpy
import subprocess
import sys
import tarfile
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
import zipfile


TOOLS = Path(__file__).resolve().parent
HEADERS = runpy.run_path(TOOLS / "license-headers.py")
CONTRIBUTION = runpy.run_path(TOOLS / "check-contribution.py")
COVERAGE = runpy.run_path(TOOLS / "check-coverage.py")
SBOM = runpy.run_path(TOOLS / "release-sbom.py")
RELEASE = runpy.run_path(TOOLS / "verify-release.py")
SIGNING = runpy.run_path(TOOLS / "signed-candidate.py")
PROMOTION = runpy.run_path(TOOLS / "promote-release.py")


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
            self.assertEqual(COVERAGE["summarize"](sources), ["Workspace line coverage is below 84%"])
            self.assertEqual(COVERAGE["summarize"](sources, report_only=True), [])
            sources.pop("src/comments_cli.rs")
            self.assertEqual(
                COVERAGE["summarize"](sources, report_only=True),
                ["no exercised functions in src/comments_cli.rs"],
            )
class ReleaseSbom(unittest.TestCase):
    def test_inventory_matches_native_crates_bundled_libraries_and_assets(self):
        with TemporaryDirectory() as area:
            root = Path(area)
            target = "aarch64-pc-windows-msvc"
            revision = "a" * 40
            native_notice = "libsqlite3-sys/1.0/SQLITE-SOURCE-NOTICE.txt"
            crates = ["libsqlite3-sys", "windows-sys", "unix-only"]
            source = "registry+https://github.com/rust-lang/crates.io-index"
            inventory = {"target": target, "packages": [
                {"name": name, "version": "1.0", "source": source, "declared_license": "MIT",
                 "notice_files": [native_notice] if name == "libsqlite3-sys" else [],
                 "source_evidence": [], "bundled": [
                     {"name": "SQLite", "version": "3.53.0", "notice": native_notice},
                 ] if name == "libsqlite3-sys" else []}
                for name in crates[:2]
            ]}
            files = {
                "BUILD.txt": f"Version 0.1.0-alpha\nTarget {target}\nSource revision {revision}\n",
                "Cargo.lock": "".join(
                    f'[[package]]\nname = "{name}"\nversion = "1.0"\nsource = "{source}"\n'
                    f'checksum = "{"0" * 64}"\n' for name in crates
                ),
                "third-party/index.json": json.dumps(inventory),
                f"third-party/{native_notice}": "SQLite notice",
                "bin/remeow.exe": "executable fixture",
                "examples/agents/opencode-plugin/index.js": "plugin fixture",
                "README.md": "candidate documentation",
            }
            bundle = root / "candidate"
            for name, content in files.items():
                path = bundle / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content, encoding="utf-8")
            sidecar = root / "candidate.cdx.json"
            command = [sys.executable, TOOLS / "release-sbom.py"]
            subprocess.run([*command, "generate", bundle, sidecar], check=True, capture_output=True)
            expected = json.loads(sidecar.read_text(encoding="utf-8"))
            by_ref = {entry["bom-ref"]: entry for entry in expected["components"]}
            self.assertEqual(set(by_ref), {
                "pkg:cargo/libsqlite3-sys@1.0", "pkg:cargo/windows-sys@1.0", "pkg:generic/sqlite@3.53.0",
                "file:examples/agents/opencode-plugin/index.js",
            })
            self.assertEqual(by_ref["pkg:cargo/windows-sys@1.0"]["hashes"][0]["content"], "0" * 64)
            self.assertEqual(by_ref["pkg:cargo/windows-sys@1.0"]["properties"], [
                {"name": "remeow:notice-status", "value": "review"},
            ])
            tar_path = root / "candidate.tar.gz"
            with tarfile.open(tar_path, "w:gz") as archive:
                archive.add(bundle, arcname="candidate")
            zip_path = root / "candidate.zip"
            with zipfile.ZipFile(zip_path, "w") as archive:
                for name in files:
                    archive.write(bundle / name, f"candidate/{name}")
            for archive in [tar_path, zip_path]:
                self.assertEqual(SBOM["from_archive"](archive, revision), expected)
            failed = subprocess.run(
                [*command, "verify", zip_path, sidecar, "--revision", "b" * 40], capture_output=True,
            )
            self.assertIn(b"source revision does not match", failed.stderr)
            sidecar.unlink()
            missing = subprocess.run([*command, "verify", zip_path, sidecar], capture_output=True)
            self.assertNotEqual(missing.returncode, 0)
            sidecar.write_text(json.dumps(expected), encoding="utf-8")
            checksums = root / "candidate.zip.sha256"
            checksums.write_text("".join(
                f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n"
                for path in (zip_path, sidecar)
            ), encoding="utf-8")
            staging, output = root / "signing", root / "signed"
            SIGNING["prepare"](zip_path, sidecar, checksums, staging, revision)
            prepared = staging / "candidate"
            tag = "refs/tags/v0.1.0-alpha"
            with self.assertRaisesRegex(ValueError, "missing verified platform signing"):
                RELEASE["verify_tagged_signing"](sidecar, tag)

            def sign():
                SIGNING["package"](sidecar, prepared, output, "authenticode-timestamped", revision)

            with self.assertRaisesRegex(ValueError, "did not change the executable"):
                sign()
            (prepared / "bin/remeow.exe").write_bytes(b"signed executable fixture")
            (prepared / "README.md").write_text("unexpected edit", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "files other than the executable were changed"):
                sign()
            (prepared / "README.md").write_text(files["README.md"], encoding="utf-8")
            sign()
            signed_sbom = output / sidecar.name
            RELEASE["verify_checksums"](output / checksums.name, (output / zip_path.name, signed_sbom))
            RELEASE["verify_tagged_signing"](signed_sbom, tag)
            with self.assertRaisesRegex(ValueError, "candidate target"):
                RELEASE["verify_tagged_signing"](signed_sbom, tag, "x86_64-pc-windows-msvc")
            expected["components"].pop()
            sidecar.write_text(json.dumps(expected), encoding="utf-8")
            modified = subprocess.run([*command, "verify", zip_path, sidecar], capture_output=True)
            self.assertIn(b"SBOM does not match", modified.stderr)


class ReleasePromotion(unittest.TestCase):
    tag = "v0.1.0-alpha"
    revision = "a" * 40
    repo = "meowshed/remeow"

    def test_requires_exact_distribution_and_checks_each_native_target(self):
        with TemporaryDirectory() as area:
            root = Path(area)
            for target in PROMOTION["TARGETS"]:
                stem = f"remeow-0.1.0-alpha-{target}"
                extension = "zip" if "windows" in target else "tar.gz"
                for suffix in (extension, "cdx.json", f"{extension}.sha256"):
                    (root / f"{stem}.{suffix}").touch()
            with patch.object(subprocess, "run") as verify:
                expected = PROMOTION["verify_distribution"](root, self.repo, self.tag, self.revision)
                self.assertEqual(len(expected), 24)
                self.assertEqual([call.args[0][-1] for call in verify.call_args_list],
                                 list(PROMOTION["TARGETS"]))
                (root / "another.zip").touch()
                with self.assertRaisesRegex(ValueError, "unexpected distribution contents"):
                    PROMOTION["verify_distribution"](root, self.repo, self.tag, self.revision)
                self.assertEqual(verify.call_count, 8)

    def test_retries_a_draft_and_rejects_modified_assets_before_publication(self):
        promote = PROMOTION["promote"]
        remote_assets = {}
        remote_release = None
        calls = []

        def find_release(_repo, _tag):
            if remote_release is None:
                return None
            return {**remote_release, "assets": [{"name": name} for name in remote_assets]}

        def github(*arguments):
            nonlocal remote_release
            operation = arguments[1]
            calls.append(operation)
            if operation == "create":
                remote_release = {"draft": True, "prerelease": True}
            elif operation == "upload":
                for name in arguments[3:arguments.index("--repo")]:
                    path = Path(name)
                    remote_assets[path.name] = path.read_bytes()
            elif operation == "download":
                output = Path(arguments[arguments.index("--dir") + 1])
                for name, content in remote_assets.items():
                    (output / name).write_bytes(content)
            elif operation == "edit":
                remote_release["draft"] = False
            else:
                self.fail(f"unexpected GitHub operation {operation}")

        with TemporaryDirectory() as area, patch.dict(promote.__globals__, {
            "verify_tag": lambda *_: None,
            "verify_distribution": lambda *_: {"archive.zip", "archive.cdx.json"},
            "find_release": find_release,
            "gh": github,
        }), redirect_stdout(StringIO()):
            root = Path(area)
            archive = root / "archive.zip"
            sbom = root / "archive.cdx.json"
            archive.write_bytes(b"checked archive")
            sbom.write_bytes(b"checked inventory")

            def go(mode):
                promote(mode, root, self.repo, self.tag, self.revision, root / "notes.md")

            go("stage")
            self.assertEqual(calls, ["create", "upload", "download"])
            remote_assets.pop(sbom.name)
            with self.assertRaisesRegex(ValueError, "unexpected hosted assets"):
                go("publish")
            go("stage")
            self.assertEqual(calls[-3:], ["download", "upload", "download"])
            remote_assets[archive.name] = b"unexpected archive"
            with self.assertRaisesRegex(ValueError, "hosted asset bytes differ"):
                go("publish")
            self.assertNotIn("edit", calls)

            remote_assets[archive.name] = archive.read_bytes()
            go("publish")
            self.assertEqual(calls[-3:], ["download", "edit", "download"])
            with self.assertRaisesRegex(ValueError, "unpublished prerelease draft"):
                go("stage")

    def test_requires_the_remote_tag_to_resolve_to_the_selected_commit(self):
        verify_tag = PROMOTION["verify_tag"]
        objects = [{"object": {"type": "tag", "sha": "b" * 40}},
                   {"object": {"type": "commit", "sha": self.revision}}]
        with patch.dict(verify_tag.__globals__, {"api": lambda *_: objects.pop(0)}):
            verify_tag(self.repo, self.tag, self.revision)
        with patch.dict(verify_tag.__globals__, {"api": lambda *_: {
            "object": {"type": "commit", "sha": "c" * 40},
        }}), self.assertRaisesRegex(ValueError, "remote tag"):
            verify_tag(self.repo, self.tag, self.revision)


class ReleaseIntegrity(unittest.TestCase):
    def test_consumer_runs_on_successful_attestation_with_skipped_signing_ancestors(self):
        workflow = (TOOLS.parent / ".github/workflows/release-integrity.yml").read_text(encoding="utf-8")
        verify_job = workflow.split("\n  verify:\n", 1)[1]
        self.assertIn("    needs: attest\n", verify_job)
        self.assertIn("    if: ${{ !cancelled() && needs.attest.result == 'success' }}\n", verify_job)

    def test_requires_checksums_for_exact_archive_and_sbom_bytes(self):
        with TemporaryDirectory() as area:
            root = Path(area)
            archive, sbom = root / "candidate.tar.gz", root / "candidate.cdx.json"
            archive.write_bytes(b"archive")
            sbom.write_bytes(b"inventory")
            manifest = root / "candidate.tar.gz.sha256"
            manifest.write_text("".join(
                f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n"
                for path in (archive, sbom)
            ), encoding="utf-8")
            RELEASE["verify_checksums"](manifest, (archive, sbom))
            sbom.write_bytes(b"modified inventory")
            with self.assertRaisesRegex(ValueError, "mismatched checksum.*cdx.json"):
                RELEASE["verify_checksums"](manifest, (archive, sbom))
            manifest.write_text(manifest.read_text(encoding="utf-8") * 2, encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "duplicate checksum"):
                RELEASE["verify_checksums"](manifest, (archive, sbom))

    def test_binds_provenance_and_sbom_to_the_workflow_ref_and_revision(self):
        with TemporaryDirectory() as area:
            archive, sbom = Path(area) / "candidate.tar.gz", Path(area) / "candidate.cdx.json"
            expected = {"bomFormat": "CycloneDX", "components": []}
            sbom.write_text(json.dumps(expected), encoding="utf-8")
            repo = "meowshed/remeow"
            ref, revision = "refs/heads/main", "b" * 40

            def result(predicate):
                contents = [{"verificationResult": {"statement": {"predicate": predicate}}}]
                return subprocess.CompletedProcess([], 0, stdout=json.dumps(contents).encode())

            with patch.object(subprocess, "run", side_effect=[result({}), result({}), result(expected)]) as gh:
                RELEASE["verify_attestations"](archive, sbom, repo, ref, revision)
            commands = [call.args[0] for call in gh.call_args_list]
            for command, path, predicate in zip(commands, (archive, sbom, archive),
                    (RELEASE["PROVENANCE_TYPE"], RELEASE["PROVENANCE_TYPE"], RELEASE["CYCLONEDX_TYPE"])):
                self.assertEqual(command[:4], ["gh", "attestation", "verify", str(path.resolve())])
                self.assertIn(f"{repo}/.github/workflows/release-integrity.yml", command)
                self.assertEqual(command[command.index("--source-ref") + 1], ref)
                self.assertEqual(command[command.index("--source-digest") + 1], revision)
                self.assertEqual(command[command.index("--predicate-type") + 1], predicate)
                self.assertIn("--deny-self-hosted-runners", command)
            with patch.object(subprocess, "run", side_effect=[result({}), result({}), result({})]):
                with self.assertRaisesRegex(ValueError, "predicate does not match"):
                    RELEASE["verify_attestations"](archive, sbom, repo, ref, revision)


class UserReference(unittest.TestCase):
    def test_windows_invocation_uses_portable_synopsis(self):
        reference = runpy.run_path(TOOLS / "user-reference.py")
        normalize = reference["normalize_help"]
        self.assertEqual(normalize("Usage: remeow.exe comments post [OPTIONS]\r\n\r\nOptions:  \r\n"),
                         "Usage: remeow comments post [OPTIONS]\n\nOptions:")
        self.assertEqual(normalize("Usage: remeow [OPTIONS]"), "Usage: remeow [OPTIONS]")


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
