#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

metadata_only=false
if [[ ${1:-} == --metadata-only ]]; then
  metadata_only=true
  shift
fi

if [[ -n ${1:-} && ! $1 =~ ^0+$ ]]; then
  git -c core.fsmonitor=false diff --check "$1"...HEAD
fi
git -c core.fsmonitor=false diff --check
git -c core.fsmonitor=false diff --cached --check
bash -n .github/setup-labels.sh
bash -n tools/check.sh
python3 tools/check_project.py

if [[ $metadata_only == true ]]; then
  exit 0
fi

if [[ -f Cargo.toml ]]; then
  test -f rust-toolchain.toml && test -f Cargo.lock || {
    echo "The Rust workspace requires rust-toolchain.toml and Cargo.lock." >&2
    exit 1
  }
  cargo fmt --package remeow -- --check
  cargo clippy --locked --workspace --all-targets -- -D warnings
  cargo test --locked --workspace --all-targets
  cargo test --locked --workspace --doc
else
  echo "Rust checks are pending the root Cargo workspace."
fi
