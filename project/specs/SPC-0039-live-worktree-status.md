---
id: SPC-0039
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0044, REQ-0064]
---

# Live worktree status

## Scope

`:layout` shows unread replies, unacknowledged deliveries, failed handoffs,
observed agent activity and filesystem changes for attached worktrees.
Groups summarize unread replies and current attention requests. The
start page shows the same signals in **Worktrees**. Its **Needs you**
widget opens a worktree of the repository at what waits there, as described
below. For an open worktree of another project it opens Agent Status for an
active attention request, or else Threads for unread replies. Agent Status
offers the configured terminal focus command. `:open_agent_terminal` uses that
command directly for the current agent.

## Worktrees that need the reviewer

Leader `n`, `:needs_you` or a click on **Needs you** in the top line lists the
worktrees of the repository, whether they were opened before or not. Each row has
the worktree, its agent, its state, the unread replies and the open comments that
are not sent. A failed delivery comes first, then a reply, then an agent that asks
for something. Worktrees that wait for nothing follow with **Working**, **Idle**,
**Unknown** or **No agent**. The top line counts the worktrees that wait and says
nothing when there are none.

Move with `j/k` or arrows. Enter or a click opens the worktree and then the sent
reviews if one failed, the threads that wait, the agent window or the next unreviewed
file. ReMeow reads at most 40 worktrees, about every six seconds.

## Behaviour

- ReMeow samples local state on a background worker every two to three
  seconds when the worker is available. It keeps polling attached worktrees
  while the reviewer is in a different checkout.
- Unread replies and delivery counts come from the worktree store. The
  pending total includes published chat messages and review packets awaiting
  acknowledgement for the current binding. Failed handoffs and chat
  notifications count unacknowledged deliveries with a failed latest
  notification or applicable delivery attempt. A later successful
  notification or acknowledgement removes the failure from the active
  count. An interrupted native notification remains visible as an
  uncertain outcome.
- A filesystem monitor reports paths observed since it started or last
  confirmed a scan. The result can carry a count, last path and observation
  time. A file write establishes activity on disk. A successful repository
  refresh updates the review comparison and clears the active monitor's
  count when no changes arrived during the scan.
- Provider hooks can record a status with the command below. The state is
  `unknown`, `idle`, `working`, `needs_attention` or `offline`. The TTL is 1 to
  120 seconds and 10 by default. The optional `--detail` carries a short tool
  label or the reason for an attention request in at most 160 bytes.

  ```sh
  remeow agent activity BINDING --observed TARGET_FILE --state STATE \
    --sequence N --observed-at UNIX_SECONDS --ttl SECONDS
  ```

- The store verifies the exact binding. It rejects a report that is expired, from
  the future or older than the saved one. The same report again changes nothing,
  and a different report with the same sequence is an error. An expired report
  is labeled stale. An absent report is unknown. A disconnected or replaced
  binding loses the previous instance's status.

## Failure paths

A source that cannot be read retains its last inbox observation with a
stale label. Filesystem monitoring can report an unknown count or require
manual refresh. Silence leaves the agent status unknown when there is
no provider event. Permission prompts are handled in the agent terminal.

## Boundary

A custom widget may declare the `status` input documented under
[Start page](SPC-0038-workspace-dashboard.md). Its value is an
array of records for active and attached worktrees. A record includes
`path`, a byte-preserving `id`, a `files` observation and an `inbox`
observation. Each observation can be null. `files` has a `state` of `clean`,
`changed` or `unknown`, a `count` that is null when it is not known, `last_path`
and `observed_at`. The inbox carries unread,
pending, and failed counts, the binding ID, and the optional provider
report with source, expiry and freshness. `checks` has the latest cached
[check results](SPC-0040-revision-checks.md) or null. A refresh preserves the focused
widget row when its identity still matches.

## Active review progress and activity

The top line includes accepted files, and **Messages** also changes, out of
the complete comparison, even when accepted rows are folded or the view is filtered.
Where space is limited the comparison details and **Messages** show
full identities and counts. Pending reviewable files, unavailable files,
filtered files and hunks, open directives and stale anchors are distinct
counts. A changed accepted hunk returns to the pending count. Neither
acceptance nor filtering changes the Git index or resolves threads.

Leader `m` or `:messages` opens **Messages**. The progress figures
are also a pointer target. It lists complete comparison identity and
progress, filesystem observation and last path, binding and observed
activity, pending and failed deliveries, unread replies and the current
filesystem and language-server service state. Notification evidence includes
the exact delivery ID, result, detail and observation time for the latest 16
unacknowledged deliveries. `j/k` selects
a row, `Ctrl-d/u` scrolls its detail, Enter opens the indicated evidence or
recovery command, `x` or `Alt-z` acknowledges a selected saved notice, and Escape
returns to the original source. Opening the view does not acknowledge a
receiver delivery or a thread.

The TUI retains the most recent bounded notice per source in its local
workspace navigation state, with at most 256 bytes of text. A notice remains
accessible after another action clears the message line. Another notice from the
same source replaces it; acknowledging a saved notice removes it without
changing queue state. Bookmarks preserve these notices on a normal exit and
restart, independently for each named view. Binding-scoped notifications and
receipts are stored transactionally in the worktree database. A missing or stale
observation is explicitly labelled; filesystem activity alone never assigns an
agent permission or working state.

The message line shows one event that waits: a failed delivery first, then
settings that need a decision, a failed refresh, unread replies and changed
files. The result of the last action stays beside changed files. **Messages** and review
comparison details provide the full context of shorter status fields.
