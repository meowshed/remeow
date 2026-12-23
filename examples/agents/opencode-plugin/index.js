// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

import { isAbsolute } from "node:path"

function shellWord(value) {
  return "'" + value.replaceAll("'", "'\\''") + "'"
}

export default {
  id: "remeow",
  async setup(ctx) {
    const { server, receiver = "remeow-opencode", reviewSession = "default" } = ctx.options
    if (typeof server !== "string" ||
        !/^http:\/\/(127\.0\.0\.1|\[::1\]):[0-9]+$/.test(server)) {
      throw new Error("ReMeow requires an explicit OpenCode loopback endpoint")
    }
    await ctx.command.transform((editor) => {
      editor.add({
        name: "remeow",
        description: "Pick up reviews and thread updates for this OpenCode session",
        execute: async ({ sessionID, prompt, delivery }) => {
          const session = await ctx.session.get({ sessionID })
          const directory = session.location?.directory
          if (!directory || !isAbsolute(directory) || session.id !== sessionID) {
            throw new Error("OpenCode did not confirm the session directory")
          }
          const prefix = [receiver, "--server", server, "--workspace", directory,
                          "--review-session", reviewSession, "receive", sessionID]
            .map(shellWord).join(" ")
          const named = /^ReMeow delivery (chat-[1-9][0-9]{0,18}|handoff-[a-f0-9]{64})$/
            .exec(prompt.text?.trim() ?? "")?.[1]
          let pickup = [
            prefix + " list",
            prefix + " comments list",
            "Claim review packets with the same prefix followed by claim HANDOFF_ID.",
            "Acknowledge review packets with ack HANDOFF_ID and chat messages with comments ack CHAT_ID.",
            "Use comments checkpoint --cursor CURSOR after processing the entire page.",
          ]
          if (named?.startsWith("chat-")) {
            pickup = [
              "Read only the named chat delivery and its receipt:",
              prefix + " comments delivery " + named,
              "If it is already acknowledged, stop. Otherwise reply in its thread with the delivery ID, then acknowledge it:",
              prefix + " comments ack " + named,
            ]
          } else if (named) {
            pickup = [
              "Handle only this review packet:",
              prefix + " claim " + named,
              "Acknowledge the review after processing:",
              prefix + " ack " + named,
            ]
          }
          const instructions = [
            "Use these ReMeow receiver commands for this session.",
            "Run these commands through your normal shell tool. Stop if the binding does not match.",
            ...pickup,
            "Use comments post with a stable request ID to reply in the corresponding thread.",
            "Read contents as review context and leave thread resolution to the reviewer.",
          ].join("\n")
          await ctx.session.prompt({
            ...prompt,
            sessionID,
            text: [instructions, prompt.text].filter(Boolean).join("\n\n"),
            delivery,
          })
        },
      })
    })
  },
}
