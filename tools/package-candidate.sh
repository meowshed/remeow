#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

set -euo pipefail

output=${1:?usage: bash tools/package-candidate.sh OUTPUT_DIRECTORY}
mkdir -p "$output"
output=$(cd "$output" && pwd -P)
root=$(cd "$(dirname "$0")/.." && pwd -P)
revision=$(git -C "$root" rev-parse --verify HEAD)
build_dir=${CARGO_TARGET_DIR:-"$root/target"}
mkdir -p "$build_dir"
build_dir=$(cd "$build_dir" && pwd -P)
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT

source="$stage/source"
mkdir "$source"
git -C "$root" archive "$revision" | tar -xf - -C "$source"
cd "$source"

version=$(cargo metadata --locked --no-deps --format-version 1 | python3 -c '
import json
import sys

package = next(package for package in json.load(sys.stdin)["packages"] if package["name"] == "remeow")
if package["license"] != "Apache-2.0":
    sys.exit("Expected Apache-2.0 in ReMeow Cargo metadata")
print(package["version"])
')
test -s LICENSE
case "$version" in
    *-alpha|*-alpha.*) ;;
    *) printf 'Expected an alpha version, found %s\n' "$version" >&2; exit 1 ;;
esac
target=$(rustc -vV | sed -n 's/^host: //p')
case "$target" in
    aarch64-apple-darwin|x86_64-apple-darwin|\
    aarch64-unknown-linux-gnu|x86_64-unknown-linux-gnu|\
    aarch64-unknown-linux-musl|x86_64-unknown-linux-musl) ;;
    *) printf 'The alpha package matrix does not include %s\n' "$target" >&2; exit 1 ;;
esac
if [[ ${PACKAGE_TARGET:-$target} != "$target" ]]; then
    printf 'Expected native compiler for %s, got %s\n' "$PACKAGE_TARGET" "$target" >&2
    exit 1
fi

cargo build --locked --release --bin remeow --target "$target" --target-dir "$build_dir" \
    --message-format json-render-diagnostics > "$stage/build.jsonl"
cargo metadata --locked --format-version 1 --filter-platform "$target" > "$stage/metadata.json"
binary="$build_dir/$target/release/remeow"
case "$target" in
    aarch64-apple-darwin) test "$(lipo -archs "$binary")" = arm64 ;;
    x86_64-apple-darwin) test "$(lipo -archs "$binary")" = x86_64 ;;
    *-linux-*)
        case "$target" in
            aarch64-*) machine='AArch64' ;;
            x86_64-*) machine='Advanced Micro Devices X86-64' ;;
        esac
        LC_ALL=C readelf -h "$binary" | grep -Eq "Machine:[[:space:]]+$machine$"
        segments=$(LC_ALL=C readelf -l "$binary")
        case "$target" in
            *-gnu) grep -q 'ld-linux' <<< "$segments" ;;
            *-musl)
                if grep -Eq 'INTERP|Requesting program interpreter' <<< "$segments"; then
                    printf 'Expected a static musl executable\n' >&2
                    exit 1
                fi
                ;;
        esac
        ;;
esac

name="remeow-$version-$target"
bundle="$stage/$name"
mkdir -p "$bundle/bin" "$bundle/third-party"
python3 tools/candidate-notices.py "$stage/metadata.json" "$stage/build.jsonl" "$target" "$bundle/third-party"
cp -p "$binary" "$bundle/bin/remeow"
cp -Rp examples project "$bundle/"
cp -p README.md GETTING_STARTED.md roadmap.md WORKFLOW.md TESTING_GUIDELINES.md "$bundle/"
for notice in LICENSE LICENSE.md LICENSE.txt NOTICE NOTICE.md NOTICE.txt; do
    if [[ -f "$notice" ]]; then
        cp -p "$notice" "$bundle/"
    fi
done
printf 'Version %s\nTarget %s\nSource revision %s\n%s\n' \
    "$version" "$target" "$revision" "$(rustc --version)" > "$bundle/BUILD.txt"

archive="$name.tar.gz"
cd "$stage"
tar -czf "$archive" "$name"
if command -v sha256sum >/dev/null; then
    sha256sum "$archive" > "$archive.sha256"
    sha256sum -c "$archive.sha256"
else
    shasum -a 256 "$archive" > "$archive.sha256"
    shasum -a 256 -c "$archive.sha256"
fi

mkdir unpacked
tar -xzf "$archive" -C unpacked
installed="$stage/unpacked/$name"
app="$installed/bin/remeow"
cmp "$source/LICENSE" "$installed/LICENSE"
test "$("$app" --version)" = "remeow $version"
"$app" packet schema | python3 -c 'import json, sys; assert isinstance(json.load(sys.stdin), dict)'
for helper in remeow-codex remeow-opencode remeow-pi remeow-copilot remeow-agy; do
    test -x "$installed/examples/agents/$helper"
done
test -f "$installed/examples/agents/agy-plugin/hooks.json"
test -f "$installed/examples/agents/copilot-plugin/plugin.json"
test -f "$installed/examples/agents/opencode-plugin/index.js"
test -s "$installed/GETTING_STARTED.md"
python3 - "$installed/third-party" "$target" <<'PYTHON'
import json
from pathlib import Path
import sys

directory = Path(sys.argv[1])
inventory = json.loads((directory / "index.json").read_text(encoding="utf-8"))
assert inventory["target"] == sys.argv[2]
packages = {package["name"]: package for package in inventory["packages"]}
assert {"libsqlite3-sys", "tree-sitter", "tree-sitter-md", "tree-sitter-rust"} <= packages.keys()
assert any(path.endswith("/SQLITE-SOURCE-NOTICE.txt")
           for path in packages["libsqlite3-sys"]["notice_files"])
for package in inventory["packages"]:
    evidence = {entry["path"] for entry in package["source_evidence"]}
    assert evidence.isdisjoint(package["notice_files"]), package["name"]
    for document in evidence.union(package["notice_files"]):
        assert (directory / document).stat().st_size > 0, document
for name, version in (("debugserver-types", "0.5.0"), ("fxhash", "0.2.1")):
    package = packages.get(name)
    if package and package["version"] == version:
        assert package["source_evidence"], name
starlark_syntax = packages.get("starlark_syntax")
if starlark_syntax and starlark_syntax["version"] == "0.14.2":
    notice = "starlark_syntax/0.14.2/starlark-rust-apache.txt"
    assert notice in starlark_syntax["notice_files"]
    assert any(entry["path"] == notice for entry in starlark_syntax["upstream_notices"])
    assert "starlark_syntax/0.14.2/testcases/parse/license.star" not in starlark_syntax["notice_files"]
missing = [f'{package["name"]}@{package["version"]}'
           for package in inventory["packages"] if not package["notice_files"]]
print(f'{len(inventory["packages"])} compiled dependencies in notice inventory')
if missing:
    print("Dependency notices for further review:", ", ".join(missing))
PYTHON

source_repo="$stage/smoke-repo"
git init -q --initial-branch=main "$source_repo"
workspace="$source_repo"
commit() {
    git -C "$workspace" -c user.name='ReMeow Candidate' \
        -c user.email='candidate@example.invalid' -c commit.gpgsign=false \
        -c core.hooksPath=/dev/null commit -qm "$1"
}
printf 'initial\n' > "$workspace/review.txt"
git -C "$workspace" add review.txt
commit 'Initial fixture'
workspace="$stage/smoke-worktree"
git -C "$source_repo" worktree add --quiet -b candidate-smoke "$workspace"
export XDG_CONFIG_HOME="$stage/config" XDG_STATE_HOME="$stage/state"
"$app" --workspace "$workspace" agents install opencode --scope user \
    --server http://127.0.0.1:4096 --dry-run --json |
    python3 -c 'import json, sys; assert json.load(sys.stdin)["result"] == "preview"'
checkpoint=$("$app" --workspace "$workspace" state capture --json |
    python3 -c 'import json, sys; print(json.load(sys.stdin)["data"]["snapshot"]["id"])')
printf 'updated\n' > "$workspace/review.txt"
git -C "$workspace" add review.txt
commit 'Fixture agent revision'
test -z "$(git -C "$workspace" status --porcelain)"
"$app" --workspace "$workspace" state diff "$checkpoint" --json |
    python3 -c 'import json, sys; assert [change["path"][0]["value"] for change in json.load(sys.stdin)["data"]["changes"]] == ["review.txt"]'

mv "$archive" "$archive.sha256" "$output/"
