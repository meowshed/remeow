# Development workflow

## From research to implementation

1. Capture the investigation in a **Research** issue. State the question, scope,
   method, and sources. Put findings in the issue and large tables or measurements
   in comments. Link the decisions and defects that follow.
2. Record agreed obligations as `REQ-NNNN` entries under `project/requirements/`.
   Give each obligation its own ID and a way to verify it.
3. Use a **Feature** issue for the design and its implementation. It holds the
   architecture decision, alternatives, costs, consequences, conditions for revisiting
   the choice, observable acceptance criteria, and implementation plan. Use **Bug**
   for defects with a reproduction. Link research and dependencies by issue number.
4. Implement the Feature on a branch and keep its issue open through implementation.
   Add or update the live specification in
   `project/specs/` and record the tests that verify each implemented requirement
   in the same pull request. Open the PR with the reason for the change, what it
   delivers, and the checks run. Use `Closes #N` when merging completes the issue.
5. Review the change against the issue, requirements, and specification. Run
   the checks in [the testing guidelines](TESTING_GUIDELINES.md). Squash merge
   after review and the required **CI** job passes in the merge queue.

## Issues and roadmap

Use plain titles and GitHub issue references such as `#N`. Set the roadmap wave
when scheduling the issue and list blocking issues in its metadata. Link the
requirements it addresses or violates where known. [The roadmap](roadmap.md)
records execution order for scheduled issues.

Apply one label from each axis.

| Axis     | Labels                                                                                                                             |
| -------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| Type     | `type:feature`, `type:research`, `type:bug`                                                                                        |
| Area     | `area:project`, `area:tooling`, `area:vcs`, `area:review`, `area:explore`, `area:integration`, `area:config`, `area:state`         |
| Scope    | `scope:single-area`, `scope:cross-cutting`                                                                                         |
| Priority | `priority:critical`, `priority:high`, `priority:medium`, `priority:low`                                                            |
| Track    | `track:discovery`, `track:foundation`, `track:core-loop`, `track:semantic`, `track:ecosystem`, `track:hardening`, `track:deferred` |

For cross-cutting work, select the primary area and use `scope:cross-cutting`.
Synchronize labels with `bash .github/setup-labels.sh`.

## Verification

Use the [contributor setup](CONTRIBUTING.md) to install the pinned mise
tools. Run `mise run verify-fast` while iterating, `mise run verify` before
committing, and `mise run verify-push` before pushing or queueing.

The aggregate GitHub **CI** check runs on PRs and merge groups. Use Merge
Queue for signed squash merges into `main`. Verify the landed commit and its
checks. See the [repository verification specification](project/specs/SPC-0052-repository-gates.md).

## Commits

Use signed Conventional Commits with a scope, an imperative subject of at most
72 characters including the PR suffix, and a `Refs: #N` trailer. Add
`Closes #N` before the trailer when the change meets the issue's criteria.
GitHub uses the PR subject and its short body as the squash message. Put
long verification results in a PR comment or linked check output.

Authors certify their own contributions under the
[Developer Certificate of Origin](https://developercertificate.org/) by
adding a `Signed-off-by` trailer using their approved Git identity.
This is separate from the cryptographic commit signature.

## Source attribution

First-party executable and configuration sources carry these tags in the
appropriate comment syntax. Preserve dates and existing notices.

```rust
// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0
```

Run `mise run add-license-headers` after adding source files. Review any
existing attribution or conflicting license flagged by the tool. Keep
third-party evidence and byte-sensitive fixtures unchanged. Run
`mise run check-license-headers` to verify the source tree.
