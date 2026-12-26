#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

set -euo pipefail
python=${PYTHON:-python3}
"$python" -c 'import sys; sys.exit(0 if sys.version_info >= (3, 11) else "Candidate packaging requires Python 3.11 or newer")'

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

version=$(cargo metadata --locked --no-deps --format-version 1 | "$python" -c '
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
    aarch64-unknown-linux-musl|x86_64-unknown-linux-musl|\
    aarch64-pc-windows-msvc|x86_64-pc-windows-msvc) ;;
    *) printf 'The alpha package matrix does not include %s\n' "$target" >&2; exit 1 ;;
esac
if [[ ${PACKAGE_TARGET:-$target} != "$target" ]]; then
    printf 'Expected native compiler for %s, got %s\n' "$PACKAGE_TARGET" "$target" >&2
    exit 1
fi
if [[ "$target" == *-windows-msvc ]]; then
    export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C target-feature=+crt-static"
fi

cargo build --locked --release --bin remeow --target "$target" --target-dir "$build_dir" \
    --message-format json-render-diagnostics > "$stage/build.jsonl"
cargo metadata --locked --format-version 1 --filter-platform "$target" > "$stage/metadata.json"
executable=remeow
extension=tar.gz
if [[ "$target" == *-windows-msvc ]]; then
    executable=remeow.exe
    extension=zip
fi
binary="$build_dir/$target/release/$executable"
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
    *-windows-msvc)
        sysroot=$(cygpath -u "$(rustc --print sysroot)")
        inspector="$sysroot/lib/rustlib/$target/bin/llvm-objdump.exe"
        if [[ ! -f "$inspector" ]]; then
            printf 'Install llvm-tools-preview to verify Windows runtime imports\n' >&2
            exit 1
        fi
        imports=$("$inspector" -p "$binary")
        if grep -Eiq 'DLL Name:[[:space:]]+(vcruntime|msvcp|api-ms-win-crt-|ucrtbase)' <<< "$imports"; then
            printf 'The executable imports a dynamic Visual C++ runtime\n' >&2
            exit 1
        fi
        "$python" - "$binary" "$target" <<'PYTHON'
from pathlib import Path
from struct import unpack
import sys

expected = {"aarch64-pc-windows-msvc": 0xAA64, "x86_64-pc-windows-msvc": 0x8664}
with Path(sys.argv[1]).open("rb") as executable:
    header = executable.read(64)
    assert header[:2] == b"MZ"
    executable.seek(unpack("<I", header[60:64])[0])
    assert executable.read(4) == b"PE\0\0"
    assert unpack("<H", executable.read(2))[0] == expected[sys.argv[2]]
PYTHON
        ;;
esac

name="remeow-$version-$target"
bundle="$stage/$name"
mkdir -p "$bundle/bin" "$bundle/third-party"
"$python" tools/candidate-notices.py "$stage/metadata.json" "$stage/build.jsonl" "$target" "$bundle/third-party"
cp -p "$binary" "$bundle/bin/$executable"
cp -Rp examples project docs themes "$bundle/"
mkdir -p "$bundle/share/man/man1"
cp -p docs/man/man1/*.1 "$bundle/share/man/man1/"
cp -p Cargo.lock README.md GETTING_STARTED.md RELEASE_NOTES.md roadmap.md WORKFLOW.md TESTING_GUIDELINES.md "$bundle/"
for notice in LICENSE LICENSE.md LICENSE.txt NOTICE NOTICE.md NOTICE.txt; do
    if [[ -f "$notice" ]]; then
        cp -p "$notice" "$bundle/"
    fi
done
printf 'Version %s\nTarget %s\nSource revision %s\n%s\n' \
    "$version" "$target" "$revision" "$(rustc --version)" > "$bundle/BUILD.txt"

archive="$name.$extension"
sbom="$name.cdx.json"
"$python" tools/release-sbom.py generate "$bundle" "$stage/$sbom"
cd "$stage"
case "$extension" in
    zip) "$python" -m zipfile -c "$archive" "$name" ;;
    tar.gz) COPYFILE_DISABLE=1 tar -czf "$archive" "$name" ;;
esac
if command -v sha256sum >/dev/null; then
    sha256sum "$archive" "$sbom" > "$archive.sha256"
    sha256sum -c "$archive.sha256"
else
    shasum -a 256 "$archive" "$sbom" > "$archive.sha256"
    shasum -a 256 -c "$archive.sha256"
fi
"$python" "$source/tools/release-sbom.py" verify "$archive" "$sbom" --revision "$revision"

mkdir unpacked
case "$extension" in
    zip) "$python" -m zipfile -e "$archive" unpacked ;;
    tar.gz) tar -xzf "$archive" -C unpacked ;;
esac
installed="$stage/unpacked/$name"
app="$installed/bin/$executable"
cmp "$source/LICENSE" "$installed/LICENSE"
if [[ -f "$source/NOTICE" ]]; then
    cmp "$source/NOTICE" "$installed/NOTICE"
fi
test "$("$app" --version)" = "remeow $version"
"$app" packet schema | "$python" -c 'import json, sys; assert isinstance(json.load(sys.stdin), dict)'
for helper in remeow-codex remeow-opencode remeow-pi remeow-copilot remeow-agy remeow-claude; do
    if [[ "$extension" == zip ]]; then
        test -f "$installed/examples/agents/$helper"
    else
        test -x "$installed/examples/agents/$helper"
    fi
done
test -f "$installed/examples/agents/agy-plugin/hooks.json"
test -f "$installed/examples/agents/copilot-plugin/plugin.json"
test -f "$installed/examples/agents/opencode-plugin/index.js"
cmp "$source/themes/catalog.star" "$installed/themes/catalog.star"
for notice in "$source/themes/licenses/"*.txt; do
    cmp "$notice" "$installed/themes/licenses/$(basename "$notice")"
done
test -s "$installed/GETTING_STARTED.md"
test -s "$installed/RELEASE_NOTES.md"
"$python" "$source/tools/user-reference.py" "$app" --check --output "$installed/docs"
for page in "$installed/docs/man/man1/"*.1; do
    cmp "$page" "$installed/share/man/man1/$(basename "$page")"
done
if [[ "$extension" != zip ]] && command -v man >/dev/null; then
    MANPAGER=cat PAGER=cat man -M "$installed/share/man" remeow > "$stage/man-smoke.txt"
    test -s "$stage/man-smoke.txt"
fi
"$python" - "$installed/third-party" "$target" <<'PYTHON'
import json
from pathlib import Path
import sys

directory = Path(sys.argv[1])
inventory = json.loads((directory / "index.json").read_text(encoding="utf-8"))
assert inventory["target"] == sys.argv[2]
packages = {package["name"]: package for package in inventory["packages"]}
assert {"libsqlite3-sys", "tree-sitter", "tree-sitter-kotlin-ng", "tree-sitter-md", "tree-sitter-rust"} <= packages.keys()
assert any(path.endswith("/SQLITE-SOURCE-NOTICE.txt")
           for path in packages["libsqlite3-sys"]["notice_files"])
for package in inventory["packages"]:
    evidence = {entry["path"] for entry in package["source_evidence"]}
    assert evidence.isdisjoint(package["notice_files"]), package["name"]
    for document in evidence.union(package["notice_files"]):
        assert (directory / document).stat().st_size > 0, document
assert "debugserver-types" not in packages, "the Starlark DAP dependency must stay out of candidates"
starlark = packages["starlark"]
starlark_notices = set(starlark["notice_files"])
assert {f"starlark/{starlark['version']}/{name}" for name in ("LICENSE", "NOTICE")} <= starlark_notices
clipboard = packages.get("clipboard-win")
if clipboard and clipboard["version"] == "5.5.0":
    notice = "clipboard-win/5.5.0/clipboard-win-boost.txt"
    assert notice in clipboard["notice_files"]
    assert any(entry["path"] == notice for entry in clipboard["upstream_notices"])
fxhash = packages.get("fxhash")
if fxhash and fxhash["version"] == "0.2.1":
    assert fxhash["source_evidence"], "fxhash"
    assert {"fxhash/0.2.1/fxhash-source-notice.txt", "fxhash/0.2.1/rust-project-apache.txt"} <= set(fxhash["notice_files"])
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
if [[ "$extension" != zip ]]; then
    "$app" --workspace "$workspace" agents install opencode --scope user \
        --server http://127.0.0.1:4096 --dry-run --json |
        "$python" -c 'import json, sys; assert json.load(sys.stdin)["result"] == "preview"'
fi
checkpoint=$("$app" --workspace "$workspace" state capture --json |
    "$python" -c 'import json, sys; print(json.load(sys.stdin)["data"]["snapshot"]["id"])')
printf 'updated\n' > "$workspace/review.txt"
git -C "$workspace" add review.txt
commit 'Fixture agent revision'
test -z "$(git -C "$workspace" status --porcelain)"
"$app" --workspace "$workspace" state diff "$checkpoint" --json |
    "$python" -c 'import json, sys; assert [change["path"][0]["value"] for change in json.load(sys.stdin)["data"]["changes"]] == ["review.txt"]'

if [[ "$extension" != zip ]]; then
    (
        cd "$source"
        REMEOW_MANUAL_BINARY="$app" cargo test --locked --release --test pty \
            --target "$target" --target-dir "$build_dir" \
            user_manual_first_review_walkthrough -- --nocapture
    )
fi
mv "$archive" "$archive.sha256" "$sbom" "$output/"
