#!/usr/bin/env python3
"""Verify the scoped Claude Code hook against a disposable ReMeow queue."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import uuid


EXAMPLES = Path(__file__).resolve().parents[2] / "examples/agents"


def smoke(binary, claude):
    with tempfile.TemporaryDirectory(prefix="remeow-claude-") as temporary:
        outer = Path(temporary).resolve()
        root = outer / "repo"
        root.mkdir()
        session_id = str(uuid.uuid4())
        observation = root / "target.json"
        env = dict(os.environ, XDG_STATE_HOME=str(outer / "state"),
                   XDG_CONFIG_HOME=str(outer / "config"), CLAUDE_CONFIG_DIR=str(outer / "claude"),
                   REMEOW_BINARY=binary, REMEOW_OBSERVED=str(observation),
                   REMEOW_CLAUDE_SESSION=session_id, REMEOW_CONSUMER="claude-smoke",
                   DISABLE_AUTOUPDATER="1")
        env["PATH"] = str(EXAMPLES) + os.pathsep + env["PATH"]
        env.pop("CLAUDECODE", None)

        def run(*command, data=None, timeout=8):
            result = subprocess.run(command, cwd=root, env=env, input=data or b"",
                                    capture_output=True, timeout=timeout, check=False)
            if result.returncode:
                raise AssertionError(result.stderr.decode(errors="replace")[:1200]
                                     or result.stdout.decode(errors="replace")[:1200])
            return result.stdout

        run("git", "init", "-q", "--initial-branch=main")
        (root / "spec.md").write_text("# A disposable fixture\n")
        run("git", "add", "spec.md")
        run("git", "-c", "commit.gpgsign=false", "-c", "user.name=Fixture",
            "-c", "user.email=fixture@example.test", "commit", "-qm", "fixture")
        observation.write_text(json.dumps({
            "version": 1, "adapter": "smoke", "provider": "claude", "instance": session_id,
            "label": "Claude hook fixture", "workspace": str(root),
            "target": {"id": "fixture", "kind": "fixture", "fields": {"session": session_id}},
        }))
        binding = json.loads(run(binary, "agent", "--json", "connect", str(observation)))["binding"]["id"]
        env["REMEOW_BINDING"] = str(binding)
        preview = json.loads(run(binary, "handoff", "--json", "preview", "--goal", "Review the fixture"))
        run(binary, "handoff", "--json", "send", "--goal", "Review the fixture", "--approve", preview["approval"])

        def event(hook, **fields):
            return run(sys.executable, str(EXAMPLES / "claude-hook.py"), data=json.dumps({
                "session_id": session_id, "cwd": str(root), "hook_event_name": hook, **fields,
            }).encode())

        def state():
            return json.loads(run(binary, "agent", "--json", "status"))["activity"]

        assert not event("UserPromptSubmit", session_id=str(uuid.uuid4()))
        assert state() == "unknown", state()
        hint = json.loads(event("UserPromptSubmit"))["hookSpecificOutput"]
        assert hint["hookEventName"] == "UserPromptSubmit" and "pending feedback" in hint["additionalContext"]
        assert state() == "working", state()
        assert not event("Notification", notification_type="permission_prompt")
        assert state() == "needs_attention", state()
        assert not event("Stop")
        assert state() == "idle", state()
        queue = json.loads(run(binary, "handoff", "--json", "list", "--binding", str(binding),
                               "--observed", str(observation)))["queue"]
        assert len(queue) == 1 and queue[0]["acknowledged"] is False
        print("Claude hook fixture: exact session, queued hint, permission activity and preserved delivery")

        if claude:
            output = run(claude, "--print", "--output-format", "json", "--tools", "",
                         "--strict-mcp-config", "--no-session-persistence", "--session-id", session_id,
                         "--settings", str(EXAMPLES / "claude-settings.json"),
                         "Reply with PENDING if a hook reports pending ReMeow feedback. Otherwise reply MISSING.",
                         timeout=90)
            reply = json.loads(output)
            assert reply["result"].strip() == "PENDING", reply.get("result")
            print("Claude Code received the ReMeow queue hint through UserPromptSubmit")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("remeow", type=lambda value: str(Path(value).resolve(strict=True)))
    parser.add_argument("--claude", help="optional real Claude Code executable")
    args = parser.parse_args()
    smoke(args.remeow, args.claude)
