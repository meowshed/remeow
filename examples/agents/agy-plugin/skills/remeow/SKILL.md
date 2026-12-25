---
name: remeow
description: Pick up queued local reviews and unread thread messages for the exact bound Antigravity conversation.
---

Use the exact ReMeow receiver prefix supplied by the session hook, including
the workspace and conversation UUID. If the hook did not provide a prefix,
ask the reviewer to check the plugin and bind the local conversation.

Append `list` and `comments list` to the prefix. For a review packet,
use `claim HANDOFF_ID`, then `ack HANDOFF_ID` after processing it. For
a chat message, use `comments delivery CHAT_ID` and `comments ack CHAT_ID`.

Reply with `comments post --input -` and a stable JSON request ID.
Include the thread and delivery IDs. Save the reader position with
`comments checkpoint --cursor CURSOR` after processing the entire page.
After each pickup, start the `wait` command supplied by the session hook once
as a background task, then end your turn. When it finishes with a delivery ID,
pick up that delivery and start it again. If it finishes without output, do
not restart it.

The user resolves directives from ReMeow. Follow the native approval
prompts for the tools needed for the review.
