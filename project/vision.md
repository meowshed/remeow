---
id: vision
artifact: vision
status: live
revised: 2026-12-20
---

# Remeow

Remeow is a local, Vim-like workbench for directing and reviewing changes made
with coding agents. Its command-line interface, review packets and Starlark
adapters let people bring the same workflow to their own tools. The terminal UI
provides a human workspace for reading code, deciding which changes to keep,
and communicating what to do next.

## Who it is for

- Developers who split their time between a terminal, an editor and one or
  more coding agents, and want to review the local worktree before pushing.
- People who operate agents in Rex, tmux, zellij or their own tooling and want
  to route review feedback using the destinations and formats they already use.
- Developers who want to inspect a codebase before assigning work and carry
  their selected code and design directives into the review of the result.

## Quality goals

1. **Easy to embed.** A custom adapter can format a review packet, select a
   recipient and plan delivery using Starlark. The headless CLI supports the
   same contracts as the TUI. Starlark configures themes, keys and language
   servers and lets users extend the supported version control backends.
2. **Continuous human review.** Start by reading the repository and pinning
   context. Return to the same session to triage the resulting diff, leave
   actionable directives and compare the following iteration.
3. **Trustworthy working-tree operations.** Keep review acceptance distinct
   from staging where the version control system offers it. Keep the same
   review workflow across systems and show each system's actual comparison
   endpoint and available operations. Preserve recovery data and surface
   conflicts and delivery uncertainty.
4. **Discoverable terminal interaction.** Keep the logical position through
   view and pane changes. Use a configurable Leader key and show available
   continuations. Let pointer users focus, scroll and select directly through
   the same actions. Show the evidence and limits of syntax, diagnostics and
   reference counts.

An early demonstration is an entire round trip with a user-authored adapter:
review local edits, send a precise follow-up to a chosen receiver, inspect the
response in a second iteration, and recover the same session after restart.

## What it will not do

The v1 boundary is the local, pre-push review loop. Source edits go through the
user's editor. Branch management, rebases, cherry-picks and stash workflows
belong in dedicated VCS tools. Hosted pull-request operations, agent orchestration, and
arbitrary window trees are outside the product scope.

## Risks

An agent and a human can write the same working tree concurrently. Inexact
anchor matching can move a directive to unrelated code. Language-server coverage
varies by repository and never establishes the full impact of a change.
Send adapters can deliver context to unexpected places without clear target
selection and preview. The initial validation focuses on those failure modes
and on how easily someone can integrate a new receiver.

[Initial product and technical research](https://github.com/meowshed/remeow/issues/1)
