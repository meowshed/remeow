#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

"""Translate scoped Claude Code hooks into ReMeow CLI observations."""

import json
import os
import shlex
from pathlib import Path
import subprocess
import sys
import time


MAX_EVENT = 128 * 1024
STATES = {
    "SessionStart": "idle",
    "UserPromptSubmit": "working",
    "PostToolUse": "working",
    "Stop": "idle",
    "SessionEnd": "offline",
}
NOTIFICATIONS = {"permission_prompt": "needs_attention", "idle_prompt": "idle"}


def main():
    payload = sys.stdin.buffer.read(MAX_EVENT + 1)
    if len(payload) > MAX_EVENT:
        return
    event = json.loads(payload)
    if not isinstance(event, dict) or event.get("session_id") != os.environ["REMEOW_CLAUDE_SESSION"]:
        return
    hook = event.get("hook_event_name")
    state = NOTIFICATIONS.get(event.get("notification_type")) if hook == "Notification" else STATES.get(hook)
    if state is None:
        return
    observed = Path(os.environ["REMEOW_OBSERVED"]).resolve(strict=True)
    target = json.loads(observed.read_text())
    cwd = Path(event["cwd"]).resolve(strict=True)
    if Path(target["workspace"]).resolve(strict=True) != cwd or target["provider"] != "claude":
        return
    binding = os.environ["REMEOW_BINDING"]
    session = os.environ.get("REMEOW_SESSION", "default")
    consumer = os.environ["REMEOW_CONSUMER"]
    executable = [os.environ.get("REMEOW_BINARY", "remeow")]
    if directory := os.environ.get("REMEOW_DIRECTORY"):
        executable += ["--directory", directory]
    receiver = ["--binding", binding, "--observed", str(observed)]

    def run(group, *args):
        result = subprocess.run(executable + [group, "--session", session, "--json", *args],
                                cwd=cwd, stdin=subprocess.DEVNULL, capture_output=True,
                                check=True, timeout=2)
        return json.loads(result.stdout)

    now = time.time_ns()
    run("agent", "activity", binding, "--observed", str(observed), "--state", state,
        "--sequence", str(now), "--observed-at", str(now // 1_000_000_000), "--ttl", "45")
    if hook != "UserPromptSubmit":
        return
    queue = run("handoff", "list", *receiver)["queue"]
    page = run("comments", *receiver, "list", "--consumer", consumer, "--limit", "1")
    if queue or page["events"]:
        prefix = shlex.join(["bash", str(Path(__file__).resolve().with_name("remeow-receiver.sh"))])
        print(json.dumps({"hookSpecificOutput": {
            "hookEventName": "UserPromptSubmit",
            "additionalContext": (
                f"ReMeow has pending feedback on this worktree. Use {prefix} list "
                f"and {prefix} comments list to read queued items and new thread events. "
                "Reply in the matching thread, and acknowledge or checkpoint only what you consumed."
            ),
        }}))


if __name__ == "__main__":
    try:
        main()
    except (OSError, KeyError, TypeError, ValueError, subprocess.SubprocessError):
        print("ReMeow hook could not obtain a scoped observation", file=sys.stderr)
