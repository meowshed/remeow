# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

"""Stage or publish a ReMeow alpha from its verified signed distribution."""

import argparse
import filecmp
import json
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory


TARGETS = (
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-unknown-linux-musl",
    "aarch64-unknown-linux-musl",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
    "aarch64-pc-windows-msvc",
)


def gh(*arguments, capture=False):
    return subprocess.run(
        ["gh", *arguments], check=True, stdout=subprocess.PIPE if capture else None,
    ).stdout


def api(endpoint, *options):
    return json.loads(gh("api", *options, endpoint, capture=True))


def verify_tag(repo, tag, revision):
    target = api(f"repos/{repo}/git/ref/tags/{tag}")["object"]
    if target["type"] == "tag":
        target = api(f"repos/{repo}/git/tags/{target['sha']}")["object"]
    if target["type"] != "commit" or target["sha"] != revision:
        raise ValueError(f"remote tag {tag} must identify commit {revision}")


def verify_distribution(directory, repo, tag, revision):
    triplets = []
    for target in TARGETS:
        stem = f"remeow-{tag[1:]}-{target}"
        extension = "zip" if target.endswith("-windows-msvc") else "tar.gz"
        archive = f"{stem}.{extension}"
        triplets.append((archive, f"{stem}.cdx.json", f"{archive}.sha256"))
    expected = {name for triplet in triplets for name in triplet}
    observed = {path.name for path in directory.iterdir()}
    if observed != expected:
        raise ValueError(f"unexpected distribution contents (missing {sorted(expected - observed)}, "
                         f"extra {sorted(observed - expected)})")
    if any((directory / name).is_symlink() or not (directory / name).is_file() for name in expected):
        raise ValueError("distribution assets must be regular files")
    for target, triplet in zip(TARGETS, triplets):
        subprocess.run([
            sys.executable, Path(__file__).with_name("verify-release.py"),
            *(str(directory / name) for name in triplet),
            "--repo", repo, "--ref", f"refs/tags/{tag}", "--revision", revision, "--target", target,
        ], check=True)
    return expected


def find_release(repo, tag):
    pages = api(f"repos/{repo}/releases?per_page=100", "--paginate", "--slurp")
    matches = [release for page in pages for release in page if release["tag_name"] == tag]
    if len(matches) > 1:
        raise ValueError(f"more than one release refers to {tag}")
    return matches[0] if matches else None


def verify_hosted_assets(release, directory, expected, repo, tag, *, complete):
    names = [asset["name"] for asset in release["assets"]]
    present = set(names)
    if len(names) != len(present) or present - expected or (complete and present != expected):
        raise ValueError(f"unexpected hosted assets for {tag} (missing {sorted(expected - present)}, "
                         f"extra {sorted(present - expected)})")
    if not present:
        return present
    with TemporaryDirectory() as download:
        gh("release", "download", tag, "--repo", repo, "--dir", download, "--pattern", "*")
        downloaded = Path(download)
        if {path.name for path in downloaded.iterdir()} != present:
            raise ValueError("the downloaded asset set changed during verification")
        for name in sorted(present):
            if not filecmp.cmp(directory / name, downloaded / name, shallow=False):
                raise ValueError(f"hosted asset bytes differ for {name}")
    return present


def require_draft(release, tag):
    if release is None or not release["draft"] or not release["prerelease"]:
        raise ValueError(f"{tag} must have an unpublished prerelease draft")


def promote(mode, directory, repo, tag, revision, notes):
    verify_tag(repo, tag, revision)
    expected = verify_distribution(directory, repo, tag, revision)
    release = find_release(repo, tag)
    if mode == "stage" and release is None:
        gh("release", "create", tag, "--repo", repo, "--draft", "--prerelease", "--latest=false",
           "--verify-tag", "--title", f"ReMeow {tag[1:]}", "--notes-file", str(notes))
        release = find_release(repo, tag)
    require_draft(release, tag)
    present = verify_hosted_assets(release, directory, expected, repo, tag, complete=mode == "publish")
    if mode == "stage":
        if missing := sorted(expected - present):
            gh("release", "upload", tag, *(str(directory / name) for name in missing), "--repo", repo)
            release = find_release(repo, tag)
            require_draft(release, tag)
            verify_hosted_assets(release, directory, expected, repo, tag, complete=True)
        print(f"Verified draft {tag} with {len(expected)} assets")
        return

    gh("release", "edit", tag, "--repo", repo, "--verify-tag", "--draft=false", "--prerelease",
       "--latest=false")
    release = find_release(repo, tag)
    if release is None or release["draft"] or not release["prerelease"]:
        raise ValueError(f"could not confirm publication of {tag} as a prerelease")
    verify_hosted_assets(release, directory, expected, repo, tag, complete=True)
    print(f"Verified public prerelease {tag} with {len(expected)} assets")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("stage", "publish"))
    parser.add_argument("directory", type=Path, help="unpacked verified-distribution artifact")
    parser.add_argument("--repo", default="meowshed/remeow")
    parser.add_argument("--tag", required=True, help="existing alpha release tag")
    parser.add_argument("--revision", required=True, help="exact source commit SHA")
    parser.add_argument("--notes", type=Path, help="release notes used to create the draft")
    args = parser.parse_args()
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+-alpha(?:\.[0-9]+)?", args.tag):
        parser.error("--tag must be an alpha version of the form v0.1.0-alpha")
    if not re.fullmatch(r"[0-9a-f]{40}", args.revision):
        parser.error("--revision must be a full lowercase commit SHA")
    if not re.fullmatch(r"[\w.-]+/[\w.-]+", args.repo, re.ASCII):
        parser.error("--repo must be a GitHub owner/repository")
    try:
        if args.mode == "stage" and (args.notes is None or not args.notes.read_text(encoding="utf-8").strip()):
            raise ValueError("--notes must supply a nonempty UTF-8 release note when staging")
        promote(args.mode, args.directory.resolve(), args.repo, args.tag, args.revision,
                args.notes.resolve() if args.notes else None)
    except (OSError, ValueError, KeyError, TypeError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"release promotion: {error}\n")


if __name__ == "__main__":
    main()
