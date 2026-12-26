---
id: SPC-0017
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0029, REQ-0069, REQ-0092]
---

# Worktree conversations

## Scope

Leader `t`, `:threads` and **Threads** in the top line open one list of
comments, drafts and conversations. The **Main thread** is always first. Then
come threads with new messages, drafts, open threads and threads that are done.
A row has the state in one word, the place and the comment. The words are
**New**, **Draft**, **Open** and **Done**. A comment that was not sent begins
with "Not sent". The row below shows the newest message or a reply that was not
sent. A comment that was sent also says what became of it: **Code changed**,
**Answered**, both, or **No change yet**. "Code changed" means that the
commented lines are no longer there as they were. The first line counts **All**,
**Needs you**, **Open** and **Done**, and Tab goes through them.

| Key   | In the list                                                |
| ----- | ---------------------------------------------------------- |
| Enter | Open the thread, or edit a draft or a comment not sent yet |
| `c`   | Comment on the line at the cursor                          |
| `d`   | Done, or open again                                        |
| `o`   | Show the code                                              |
| `x`   | Discard a draft                                            |
| `u`   | Undo                                                       |
| Esc   | Close                                                      |

A thread opens with its messages, so scrolling never types. `c` replies, `d` and
`o` work as in the list, and Tab shows more actions. Esc returns to the same row
of the list, or to the code when the thread was opened directly with
`:thread general` or `:thread ID`. Closing a reply that was not sent keeps it.
Clearing the text discards it, and `u` brings it back. The main thread has no
code and stays open, so `d` and `o` only say so there. A thread shows its latest
128 messages. Each worktree has its own main thread and review history.

Press `c` in a conversation to compose, Ctrl-j to insert a newline and
Enter to queue the message. The sender sees the active recipient before
sending. The new message and publication commit together for the exact
binding. A plain message leaves review marks, the Git index and the last
iteration checkpoint intact. `S` opens the separate review handoff preview.
[Thread artifacts](SPC-0042-thread-artifacts.md) provide screenshots and
reports with optional checkpoint provenance. Replies appear while the TUI is open. The human read position and agent
cursors are independent.

## Source-local conversations

Explore, Review and Context show `○` for an open thread, `●` for unread
messages and `✓` for a resolved thread. The markers follow the verified
source side and range. Press `gc` at the caret to choose among overlapping
threads or create a directive. Enter opens the conversation. `]t` / `[t`
visit open code threads and `]T` / `[T` visit unread code threads; traversal
reveals folded source. The main thread remains available through Leader `t`.
With threads of one line, Tab shows all threads.

`K` shows the selected thread's original excerpt and candidate locations.
Enter inspects a current-source candidate, and `:thread_move ID` captures
the selected source range for explicit confirmation. `d` in a code
thread marks it done or opens it again. Alt-t reattaches to the source caret.
The named commands `:thread_source ID`, `:thread_place ID`,
`:thread_done ID` and `:thread_move ID` also accept the stable ID.
Original evidence and message history remain available after reattachment.

The [shared multiline composer](SPC-0056-multiline-composer.md) handles human-authored bodies.

## Boundary

The existing versioned [comments CLI](SPC-0014-comments-cli.md) publishes
messages with stable `chat-ID` delivery references. A receiver can read with
`comments list --consumer ID`, load an individual thread with `comments show`,
and checkpoint the saved cursor only after consuming the page. With an
exact notification it reads `comments delivery chat-ID`, which returns one
message and receipt independently of that cursor. It acknowledges
an exact message with `comments ack chat-ID` and can correlate a reply with
`comments post --thread ID --id REPLY --stdin --delivery-id chat-ID`. The same
reply field can reference a review packet. The reference
[receiver wrapper](../../examples/agents/remeow-receiver.sh) supports these
commands. The agent's shell runs in the bound worktree.

A provider hook may submit an explicit final response as UTF-8 through
`comments import-reply --delivery-id ID --event-id TURN --input -`. It
appears in General as **Imported reply**. The store verifies the active
binding and accepts one import per event. If a structured response already
exists for that delivery, the event is recorded without adding a fallback
message. A replay returns the earlier result for the same event and body.
Resolving a directive remains a human action.

## Behaviour

Empty conversations open with the first available action selected. Move
with `j/k` or arrows and press Enter to activate the selected action.
Tab switches between selecting actions and scrolling the message history.
The focused row has a `>` marker and the action list scrolls to keep it
visible. Mouse activation and contextual shortcuts use the same commands.
After sending a message, history receives focus so the new message is visible.

Queue publication, a requested wake and acknowledgement are separate. A
configured lifecycle `chat_wake_profile` requests a notification after
publication. The request uses the active binding's saved observation. The
message stays visible across restart. The receiver can reclaim it by reading its
thread or replaying a known cursor. `:retry_message chat-ID` checks the original
receipt and can invoke a configured wake profile. In the thread, `r` does the
same for a message that was not received. Retries reuse the same delivery ID and
recipient. A replacement binding cannot pick up another instance's queued
message.

A provider may report `idle`, `working`, `needs_attention`, `offline` or
`unknown` with
`agent activity BINDING --observed TARGET_FILE --state STATE --sequence N --observed-at UNIX_SECONDS --ttl SECONDS`.
Observations are scoped to the active instance. Sequences increase with
observation time. The TTL is 1 to 120 seconds, and the optional `--detail` has 1
to 160 bytes. A report that is late, out of order or in the future is refused.
The same report can be repeated. Expired or absent evidence displays `unknown`.
File changes appear in the filesystem status independently.

`:open_agent_terminal`, the conversation and Agent Status provide the **Open agent
terminal** action. `:open_agent_terminal TARGET_FILE` accepts an explicit
provider observation path. The default comes from the bound target's
`observation_file` field. For a provider lifecycle with `focus_from_binding`
and an explicit focus profile, the action can use the bound provider identity
as the expected identity for the profile's live verification. Otherwise the
operation reads the provider observation and verifies the active worktree and instance before invoking the typed command
profile. The profile uses the observed host address and the provider wrapper
should reject a missing or recycled host target.

Configure `<adapter>-focus` with purpose `focus`, and optionally
`<adapter>-wake` with purpose `wake`. Both require the target kind and at
least one `{target.FIELD}` argument. The wake profile declares a `delivery`
token and receives `{arg.delivery}`. Profiles get the worktree as their
directory and receive arguments as separate values. Configure a wrapper that
uses a native focus or receiver operation for the host. Permission prompts
stay in the host terminal.

```python
settings = config(command_profiles = [
    command_profile(
        id = "team-focus",
        purpose = "focus",
        target_kind = "pane",
        argv = ["/path/to/focus-agent", "{target.pane}"],
    ),
    command_profile(
        id = "team-wake",
        purpose = "wake",
        target_kind = "pane",
        parameters = {"delivery": "token"},
        argv = ["/path/to/wake-agent", "{target.pane}", "{arg.delivery}"],
    ),
])
```

## Failure paths

Disconnected or stale recipients leave their existing deliveries pending.
A bad profile or failed wake reports its error and the recorded delivery stays
available to the original receiver.

Native chat notification attempts, including an explicit retry, record their
latest generation, observation time and outcome in the same worktree store.
The [activity view](SPC-0039-live-worktree-status.md) exposes failed or
uncertain notifications until receipt acknowledgement or a subsequent
successful notification. Notification success does not acknowledge a message.
