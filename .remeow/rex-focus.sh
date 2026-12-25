#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

set -euo pipefail

identifier='[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}'
if [[ $# != 4 || $1 != unix:///* ||
      ! $2 =~ ^session:${identifier}$ || ! $3 =~ ^window:${identifier}$ ||
      ! $4 =~ ^block:${identifier}$ ]]; then
  printf '%s\n' 'Choose a local Rex Unix socket and full session, window and block IDs' >&2
  exit 2
fi
exec rex --autostart=false -S "$1" block focus -s "$2" -w "$3" "$4"
