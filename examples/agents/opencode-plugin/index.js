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
          const instructions = [
            "Read the ReMeow queue and new thread events for this session.",
            "Run these commands through your normal shell tool. Stop if the binding does not match.",
            "When the invocation names a delivery, handle only that delivery.",
            prefix + " list",
            prefix + " comments list",
            "Claim an exact delivery with the same prefix followed by claim DELIVERY_ID.",
            "Use comments post with a stable request ID to reply in the corresponding thread.",
            "After processing, use ack DELIVERY_ID and comments checkpoint --cursor CURSOR.",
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
