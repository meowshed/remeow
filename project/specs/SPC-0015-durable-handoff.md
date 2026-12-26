---
id: SPC-0015
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0010]
---

# Durable handoff

## Scope

The TUI and CLI use the same local publication service. A queued handoff
holds the approved packet, a file snapshot and the concrete agent binding.
The receiver reads and acknowledges the delivery through a headless CLI.

The [shared multiline composer](SPC-0056-multiline-composer.md) handles human-authored bodies.

## Boundary

Publication and acknowledgement are separate outcomes. Publication stores
the packet, binding, iteration and snapshot atomically. It also publishes
the selected directive messages and advances the previous-iteration pointer.
Acknowledgement records consumption of that exact delivery. A later
acknowledgement of an older item preserves the existing iteration pointer.

Accepted marks record human review decisions. The session handoff includes
selected directives and context pins. Preservation constraints use the
Protect action tracked in [#55](https://github.com/meowshed/remeow/issues/55).

## Behaviour

- Press `S` from Explore or Review. One form shows the recipient, every included
  comment, pinned section and reference, and what is left out. A message is
  optional when a comment or a pinned section is included. References alone are
  not enough. Tab goes through the rows and Space includes or leaves out a
  group. Enter or Ctrl-`s` sends. Without an agent, the window offers to start
  or connect one and then returns to the form.
- Every comment that is not done is included, also one that an earlier review
  had. A comment without a place and a pinned section whose file changed are listed
  as left out.
- The form sends only what it shows. It looks again when the worktree is
  refreshed and once more before sending. When the recipient, a comment, a
  pinned section or its source changed, it marks the change, and Enter first
  confirms that it was checked. Alt-`x` opens the exact text and the ID, and `y`
  copies it.
- Escape keeps a message that was not sent. The packet gets its snapshot ID
  during publication. With a
  configured lifecycle `review_wake_profile`, the TUI can request a
  notification for the recorded binding after publication. The form
  says when the agent has to be asked. Without a notification,
  the receipt says that the agent was not notified.
- When the form opens, ReMeow runs the wake profile once with the word `check`
  in place of the delivery ID. The helper of the agent succeeds when the session
  would notice a review, and otherwise fails with a reason and, where it can, the
  command that opens the session again. It leaves no signal and tells the agent
  nothing. The form shows the reason and does not wait for the answer. Sending
  stays possible.
- When the agent was not told about a sent review, the details of that review
  open at once, with **Retry**.
- Leader `h` or `:sent_reviews` lists the last 50 sent reviews, newest first. Each
  one was **Received**, is **Being read**, is **Waiting**, or was **Not
  delivered**. Whether the agent was told can also be **Unknown**. `v` compares
  with the files at the time of sending.
- Enter shows the reason, up to five comments and what can be done. While the
  review has not arrived, a second Enter opens the agent if it is connected, `r`
  tells it again about the same delivery, and `s` sends to another agent. `r`
  needs a connected agent and a wake profile. For a review that has arrived, or
  whose agent is not connected, the second Enter compares with the files at the
  time of sending. Telling again never creates a second review. Another agent
  gets a new review, after its form is confirmed. A review that waits for a
  session that is not connected says so.
- The message after sending names the agent and the result. A failure leads to
  this window.
- Headless publishers use `handoff preview --goal TEXT --json` followed by
  `handoff send --goal TEXT --approve TOKEN --json`. `--goal` is optional when a
  comment or a pinned section is included. `--task` marks a new task, and
  `--no-pins`, `--no-directives` and `--no-references` leave out a group. Use
  the same selection options for both commands. `handoff status --json` reports
  durable receipts. The existing `adapter` CLI previews and delivers imported
  packets separately from session publication.
- A receiver with fresh target evidence uses
  `handoff list --binding ID --observed TARGET`. It claims a specific delivery
  with `handoff claim DELIVERY --consumer NAME --json` and the same two options.
  The same consumer can resume an interrupted claim and gets the same packet
  with `replayed: true`. Another consumer gets a conflict. Acknowledge only
  after accepting the packet, using `handoff ack` with the same delivery,
  binding and consumer. Acknowledging again returns the same receipt. An
  acknowledged delivery cannot be claimed any more.
- The [receiver wrapper](../../examples/agents/remeow-receiver.sh) calls
  these commands without TUI state. It accepts a binding ID, a target
  observation path and a stable consumer through its environment.

## Failure paths

A different binding, changed review state or source mismatch requires a fresh
preview on the command line and another look in the form. The approval also
covers the capture scope and limits. A draft can be edited again after an error.
When the retention budget is full, the oldest reviews that have arrived, or that are
older than one that has, are forgotten. The last sent review stays.
A failed capture, or a retention budget that is full of protected snapshots,
stops the publication as a whole. Cancellation before publication leaves the
queue and snapshot history intact. Reusing an approved token for an existing
delivery returns its durable receipt.

An undelivered external notification leaves the queue available to the verified
receiver. Before invoking a configured native host wake, the worktree store
records a notification generation for the original delivery and binding. Host
completion records a requested or failed notification independently of
publication and acknowledgement. An unfinished notification is visible as an
uncertain outcome. A superseded notification completion cannot replace a newer
result. The [activity view](SPC-0039-live-worktree-status.md) reports pending
and failed notifications and exact delivery evidence. Replacement affects future
packets. The original recipient can resume and acknowledge its queued delivery
using matching target evidence. Restarting a receiver preserves its claims and
acknowledgements in the same store.
