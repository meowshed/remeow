---
name: remeow
description: Pick up explicitly queued local reviews and unread thread messages from the bound ReMeow worktree.
disable-model-invocation: true
---

Use the helper that the ReMeow launcher exported for this native session.
Run `"$REMEOW_COPILOT_HELPER" receive list` and
`"$REMEOW_COPILOT_HELPER" receive comments list`. If they report a missing
or different binding, ask the reviewer to bind this exact Copilot session.

For a review packet, use `receive claim HANDOFF_ID`, then
`receive ack HANDOFF_ID` after processing it. For a chat message,
use `receive comments delivery CHAT_ID` and `receive comments ack CHAT_ID`.

Reply with `"$REMEOW_COPILOT_HELPER" receive comments post --input -`
and provide an idempotent JSON request on stdin with the thread and
delivery IDs. Advance the reader with `receive comments checkpoint
--cursor CURSOR` after processing the entire page. The user resolves
directives in ReMeow. Use native permission prompts for tool access.
