#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

"""Synthetic ordinary Claude Code CLI exposing the native session list and hooks."""

import json
import os
from pathlib import Path
import subprocess
import sys

args = sys.argv[1:]
home = Path(os.environ["CLAUDE_CONFIG_DIR"])
active = home / "fixture-active.json"
if args == ["--version"]:
    print("2.1.356 (Claude Code)")
elif args[:2] == ["agents", "--json"]:
    assert args[2:] == ["--cwd", os.getcwd()]
    print(active.read_text() if active.exists() else "[]")
else:
    assert "--print" not in args and "--dangerously-skip-permissions" not in args
    if "--resume" in args:
        identity = Path(args[args.index("--resume") + 1]).stem
    else:
        identity = args[args.index("--session-id") + 1]
    assert os.environ["REMEOW_CLAUDE_SESSION"] == identity
    assert os.environ["REMEOW_CLAUDE_WORKSPACE"] == os.getcwd()
    settings = json.loads(args[args.index("--settings") + 1])
    assert "--append-system-prompt" in args
    assert "receive " + identity in args[args.index("--append-system-prompt") + 1]
    transcript = home / "projects" / "workspace" / (identity + ".jsonl")
    transcript.parent.mkdir(parents=True, exist_ok=True)
    transcript.write_text("{}\n")
    if "--model" in args:
        (home / "model").write_text(args[args.index("--model") + 1])
    event = {"session_id": identity, "cwd": os.getcwd(), "transcript_path": str(transcript),
             "hook_event_name": "SessionStart"}
    import shlex
    subprocess.run(shlex.split(settings["hooks"]["SessionStart"][0]["hooks"][0]["command"]),
                   input=json.dumps(event), text=True, check=True)
