---
id: SPC-0014
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0027]
---

# Comments CLI

## Scope

A bound agent reads, replies, asks about existing source and reports to
General through the local CLI. Run the commands in the agent's Git worktree
with its saved binding ID and a fresh provider target document.

## Boundary

Each event carries its stable sequence, thread ID, state, source metadata
when available, and either a message with an author or a thread update.
Reviewer drafts are private. Publication and cursor state belong to the
workspace, review session, agent binding and selected query. Reading or
posting leaves the reviewer's read position and resolution decision intact.

## Behaviour

```sh
remeow comments --binding 1 --observed agent.json list --json
remeow comments --binding 1 --observed agent.json show --thread 2 --json
remeow comments --binding 1 --observed agent.json show --thread 2 --after "$cursor" --json
remeow comments --binding 1 --observed agent.json checkpoint --thread 2 --consumer reviewer --cursor "$cursor" --json
```

Each page returns `next_cursor` and `more`. Replay a cursor until the page has
been processed successfully, then use its successor. `--consumer` resumes a
saved checkpoint and `--latest` returns the current cursor for a reader that
already received context during handoff. A separate checkpoint command saves
progress. Agent restarts and repeated reads leave cursor positions stable. A
saved checkpoint never moves back. The optional `--session` defaults to
`default`.

`--limit` sets the page size from 1 to 64 events. The default is 32. `--after`
and `--latest` exclude each other. `--thread` takes a thread ID or `general`.

Use `comments delivery chat-ID --json` to read a specific conversation message
and its acknowledgement receipt. It addresses the original binding and works
even after the reader cursor passed the message. `comments ack chat-ID` records
consumption. Both operations preserve the cursor. They also work after another
agent replaced the binding, with the target document of the original agent. All
other operations need the active binding. Review packets use the separate
handoff commands. `comments import-reply` is in
[SPC-0017](SPC-0017-worktree-conversations.md).

Post structured JSON from stdin with `post --input -`. For example:

```sh
remeow comments --binding 1 --observed agent.json post --input - --json <<'JSON'
{"id":"turn-3-question","target":{"kind":"general"},"body":"Should this rule apply to imports too?"}
JSON
printf '%s\n' 'The rule is preserved.' |
  remeow comments --binding 1 --observed agent.json post --thread 2 --id turn-3-reply --stdin --json
```

The target may be `general`, `thread` with a numeric `thread`, `directive` with
a stable `directive` ID, or `code` with a repository-relative `path`, one-based
inclusive `start` and optional `end`, and `source_version`. Use
`comments source PATH` under the same binding to obtain a working-file version.
Use `git:<full commit ID>` to refer to source in a known commit. Code posts
capture the original excerpt even when it lies outside the diff. Optional
`reply_to` references the published parent message. Supply `delivery_id` with a
packet or chat ID assigned to the same binding. Keep the request ID and input
stable on retries.

## Failure paths

Versioned JSON command responses use `version: 1` and a `result` field. Protocol
failures emit an error response in JSON mode and diagnostics on stderr. Exit
status 1 and `comments_error` report a failure such as invalid input, changed
source or an unavailable binding. The CLI parser reports invocation syntax
errors with status 2. Status 3 and `cursor_reset` indicate an incompatible
cursor. Bootstrap without the saved cursor or with `--latest` when earlier state
was already delivered. Input from a file or stdin has a 128 KiB limit, and a
message body has a 16 KiB limit.

An identical post retry returns the saved message and thread IDs. Reusing the
same request ID with different content fails. Simultaneous retries commit
one message. A Git source version remains usable while that revision can
be read. For a changed working-file version, capture the new version before
opening a comment. A replay uses the same request ID and input.
