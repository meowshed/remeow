// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

import { readdirSync, rmSync, unlinkSync } from "node:fs"
import { join } from "node:path"
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent"

function quote(value: string) {
  return "'" + value.replaceAll("'", "'\\''") + "'"
}

export default function remeow(pi: ExtensionAPI) {
  const helper = process.env.REMEOW_PI_HELPER || "remeow-pi"
  let timer: ReturnType<typeof setInterval> | undefined
  let spool: string | undefined

  function pickup(ctx: ExtensionContext, intro: string, args = "") {
    const command = [helper, ...scope(ctx), "receive", ctx.sessionManager.getSessionId()].map(quote).join(" ")
    return [
      intro,
      command + " list",
      command + " comments list",
      "Use claim HANDOFF_ID and ack HANDOFF_ID for a review packet.",
      "For a chat message use comments delivery CHAT_ID and comments ack CHAT_ID.",
      "Reply using comments post with a stable request ID and the delivery ID.",
      "Checkpoint the comments cursor after processing the entire page.",
      "The reviewer resolves threads in ReMeow.",
      args,
    ].filter(Boolean).join("\n")
  }

  function take(path: string) {
    const found: string[] = []
    try {
      for (const name of readdirSync(path)) {
        if (!/^(handoff-[0-9a-f]{64}|chat-[1-9][0-9]{0,18})$/.test(name)) continue
        unlinkSync(join(path, name))
        found.push(name)
      }
    } catch {
      // The durable queue remains available if a signal cannot be read.
    }
    return found
  }

  // Start a turn for deliveries that ReMeow signals to this exact session.
  async function listen(ctx: ExtensionContext) {
    const result = await pi.exec(helper, [...scope(ctx), "listen", ctx.sessionManager.getSessionId(),
      String(process.pid)], { timeout: 5000 })
    if (result.code !== 0) return
    const path: string = JSON.parse(result.stdout).spool
    spool = path
    clearInterval(timer)
    timer = setInterval(() => {
      const found = take(path)
      if (found.length) {
        pi.sendUserMessage(pickup(ctx, `ReMeow delivery ${found.join(", ")} is waiting for you. Pick it up now and act on it.`),
          { deliverAs: "followUp" })
      }
    }, 500)
    timer.unref?.()
  }

  function silence() {
    clearInterval(timer)
    timer = undefined
    if (spool) rmSync(join(spool, "session.json"), { force: true })
    spool = undefined
  }

  function scope(ctx: ExtensionContext) {
    const flags = ["--workspace", ctx.sessionManager.getCwd(), "--review-session",
      process.env.REMEOW_PI_REVIEW_SESSION || "default"]
    if (process.env.REMEOW_PI_AGENT_DIR) flags.push("--agent-dir", process.env.REMEOW_PI_AGENT_DIR)
    if (process.env.REMEOW_PI_SESSION_DIR) flags.push("--session-dir", process.env.REMEOW_PI_SESSION_DIR)
    return flags
  }

  async function register(ctx: ExtensionContext) {
    const file = ctx.sessionManager.getSessionFile()
    if (!file) return false
    const result = await pi.exec(helper, [...scope(ctx), "register", "--",
      ctx.sessionManager.getSessionId(), file, ctx.sessionManager.getSessionName() || "Pi"],
      { timeout: 5000 })
    return result.code === 0
  }

  async function activity(ctx: ExtensionContext, state: string) {
    await pi.exec(helper, [...scope(ctx), "receive", ctx.sessionManager.getSessionId(), "activity", state],
      { timeout: 5000 })
  }

  pi.on("session_start", async (_event, ctx) => {
    if (await register(ctx)) {
      await listen(ctx)
      await activity(ctx, "idle")
    }
  })
  pi.on("agent_start", async (_event, ctx) => { await activity(ctx, "working") })
  pi.on("agent_end", async (_event, ctx) => { await activity(ctx, "idle") })
  pi.on("session_shutdown", async (_event, ctx) => {
    silence()
    if (await register(ctx)) await activity(ctx, "offline")
  })

  pi.registerCommand("remeow", {
    description: "Pick up reviews and new thread messages for the bound Pi session",
    handler: async (args, ctx) => {
      if (!ctx.isIdle()) {
        ctx.ui.notify("The Pi turn is still running. The review remains queued.", "info")
        return
      }
      if (!await register(ctx)) {
        ctx.ui.notify("ReMeow could not verify the current Pi session", "error")
        return
      }
      const prefix = [helper, ...scope(ctx), "receive", ctx.sessionManager.getSessionId()]
      const queue = await pi.exec(helper, [...prefix.slice(1), "list"], { timeout: 5000 })
      if (queue.code !== 0) {
        ctx.ui.notify("Bind this Pi session to its worktree in ReMeow before pickup", "warning")
        return
      }
      pi.sendUserMessage(pickup(ctx,
        "Read the ReMeow review queue and unread thread messages for this Pi session.", args))
    },
  })
}
