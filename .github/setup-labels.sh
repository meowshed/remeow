#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

set -euo pipefail

repo=meowshed/remeow

while IFS='|' read -r name color description; do
  gh label create "$name" --repo "$repo" --color "$color" --description "$description" --force
done <<'LABELS'
type:feature|006b75|Design and implementation tracked in one issue
type:research|5319e7|Investigation and supporting evidence
type:bug|d73a4a|Verified defect
area:project|1d76db|Product direction, requirements, and project record
area:tooling|0e8a16|Repository tooling, automation, and verification
area:vcs|1d76db|Version control backends, working copies, and guarded mutations
area:review|0052cc|Review projections, triage, and risk signals
area:explore|0e8a16|Read-only navigation, search, and semantic context
area:integration|5319e7|Agent handoff, CLI contracts, and adapters
area:config|7f52ff|Starlark configuration, themes, and extension host
area:state|006b75|Session storage, snapshots, and recovery
scope:single-area|ededed|Work contained within one area
scope:cross-cutting|c5def5|Work spanning multiple areas
priority:critical|b60205|Urgent blocker
priority:high|d93f0b|High-impact work
priority:medium|fbca04|Standard planned work
priority:low|0e8a16|Lower-impact work
track:discovery|7057ff|Research and product discovery
track:foundation|006b75|Project and implementation groundwork
track:core-loop|0052cc|End-to-end Explore, Review, and Steer
track:semantic|0e8a16|Syntax, language servers, and risk evidence
track:ecosystem|5319e7|Interoperability and integration coverage
track:hardening|bf8700|Compatibility, performance, and release validation
track:deferred|6e7781|Work intentionally deferred
LABELS
