#!/usr/bin/env python3
"""Local OpenCode CLI protocol fixture. No network or provider account."""

import json
import os
from pathlib import Path
import sys


def main():
    first = Path.cwd()
    root = first.parent
    args = sys.argv[1:]
    assert args[args.index("--server") + 1] == "http://127.0.0.1:4096"
    assert os.environ["OPENCODE_PASSWORD"] == "fixture-only"
    if args[0] == "--server":
        expected = ["--server", "http://127.0.0.1:4096", "--session", "ses_" + first.name]
        assert args == expected
        (root / f"opened-{first.name}").write_text(json.dumps(args))
        return 0
    assert args[0] == "api"
    operation = args[1]
    fault = (root / "fault").read_text().strip() if (root / "fault").exists() else ""

    def session(worktree):
        return {
            "id": "ses_" + worktree.name,
            "projectID": "fixture",
            "title": f"OpenCode {worktree.name}",
            "location": {"directory": str(worktree)},
        }

    if operation == "server.info":
        if fault == "offline":
            return 1
        print(json.dumps({"urls": ["http://127.0.0.1:4095" if fault == "server" else args[3]],
                          "version": "2.5.1"}))
        return 0
    if operation == "session.create":
        body = json.loads(args[args.index("--data") + 1])
        assert body["location"]["directory"] == str(first)
        data = session(first)
    elif operation == "session.switchModel":
        assert args[args.index("--param") + 1] == "sessionID=ses_" + first.name
        model = json.loads(args[args.index("--data") + 1])["model"]
        (root / "selected").write_text(json.dumps(model))
        return 0
    elif operation == "session.list":
        assert f"directory={first}" in args
        data = [session(first)]
    elif operation == "session.get":
        identity = args[args.index("--param") + 1].removeprefix("sessionID=ses_")
        if identity not in ("primary", "other") or fault == "unavailable":
            return 1
        data = session(root / identity)
        if fault == "malformed":
            data.pop("location")
    elif operation == "session.permission.list":
        assert args[args.index("--param") + 1] == "sessionID=ses_" + first.name
        data = [{"id": "fixture-permission"}] if fault == "permission" else []
    elif operation == "session.active":
        data = {"ses_" + first.name: {}} if fault == "working" else {}
    elif operation == "command.list":
        data = [{"name": "remeow"}]
    elif operation == "session.command":
        assert args[args.index("--param") + 1] == "sessionID=ses_" + first.name
        body = json.loads(args[args.index("--data") + 1])
        assert body["name"] == "remeow" and body["delivery"] == "queue"
        with (root / "wake-log").open("a") as log:
            log.write(body["text"] + "\n")
        return int(fault == "uncertain")
    else:
        raise AssertionError(operation)
    print(json.dumps({"data": data}))
    return 0


if __name__ == "__main__":
    sys.exit(main())
