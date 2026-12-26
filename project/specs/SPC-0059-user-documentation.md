---
id: SPC-0059
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0053, REQ-0079]
---

# User manual and offline reference

## Scope

[The manual](../../docs/README.md) is the user-facing source for installation,
tutorials, tasks, configuration, concepts and recovery. The engineering
specifications remain the normative behaviour records. User procedures
identify expected results and capability limits.

The repository [README](../../README.md) is the introductory landing page
for the first local review, the agent handoff model, current capabilities
and release status. It links to the installation walkthrough, effective
keymap, configuration reference and offline manual rather than duplicating
the full reference. See [#267](https://github.com/meowshed/remeow/issues/267).

## Boundary

`mise run docs-reference` regenerates the CLI and default key references
and the versioned Unix man pages from the built binary, using an isolated
workspace and configuration. It includes each visible CLI command through
its own help metadata. The authored guides cover contextual modal keys,
configuration precedence, agent/host setup and the durable state model.

## Behaviour

Run `mise run build` followed by `mise run docs-reference` after changing a
public command or default binding. `mise run docs-check` checks the generated
files against the built binary, validates local manual links and supplied
configuration examples, and renders the man pages when a native man viewer
is available. With `mandoc` it also lints them. A stale file or a man page of a
command that no longer exists fails the check. Required CI runs this check after
the binary build.

Candidate archives contain the Markdown manual and man pages; Unix archives
include the `share/man/man1` installation layout. Windows archives include
the same readable Markdown and reference files. Archive smoke checks compare
the installed documentation with the metadata of the packaged executable,
validate its local links and config examples, and inspect man-page output
where the platform supplies `man`. The linked-worktree capture and diff
packaging smoke exercises the manual's core example path. Each Unix candidate
also runs the first-review PTY fixture against its unpacked executable. The
Windows archive runs the headless linked-worktree example and offline reference
checks.

## Failure paths

A mismatched reference, broken local documentation link, invalid supplied
configuration or missing installed page fails the build or candidate check.
Publish actual compatibility and human usability observations separately.
Independent participant sessions are tracked in [#240](https://github.com/meowshed/remeow/issues/240).
