---
name: remeow
description: Pick up explicitly queued local reviews and unread thread messages from the bound ReMeow worktree.
disable-model-invocation: true
---

Use the helper that the ReMeow launcher exported for this native session.
Run `"$REMEOW_COPILOT_HELPER" receive list` and
`"$REMEOW_COPILOT_HELPER" receive comments list`. If they report a missing
or different binding, ask the reviewer to bind this exact Copilot session.

Claim only the chosen delivery with
`"$REMEOW_COPILOT_HELPER" receive claim DELIVERY_ID`.
Read the packet and follow the reviewer's instructions. Reply with
`"$REMEOW_COPILOT_HELPER" receive comments post --input -` and provide an
idempotent JSON request on stdin. Use the thread ID and delivery ID from
the packet, or the General target for a general reply.

After processing the request, use the same helper with `receive ack
DELIVERY_ID` and advance the reader with `receive comments checkpoint
--cursor CURSOR`. The user resolves directives from ReMeow. Use native
permission prompts for any tool access required by the task.
