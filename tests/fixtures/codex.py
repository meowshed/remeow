#!/usr/bin/env python3
"""Local Codex CLI and metadata protocol fixture."""

import json
import os
from pathlib import Path
import sys


IDS = {"primary": "00000000-0000-4000-8000-000000000001",
       "other": "00000000-0000-4000-8000-000000000002"}


def main():
    cwd = Path.cwd()
    root = cwd.parent
    home = Path(os.environ["CODEX_HOME"])
    args = sys.argv[1:]
    if args == ["--version"]:
        print("codex-cli 0.174.0")
        return
    if args[0] == "resume":
        assert args[-2] == "--"
        assert args[-1] == os.environ["REMEOW_CODEX_THREAD"] == IDS[cwd.name]
        assert str(cwd) == os.environ["REMEOW_CODEX_WORKSPACE"]
        (root / "interactive").write_text(json.dumps(args))
        return
    if args[0] == "queue":
        assert args[1] == "--thread" and args[3] == "--message" and len(args) == 5
        if (root / "fault").exists():
            sys.exit(1)
        with (root / "wake-log").open("a") as log:
            log.write(json.dumps({"thread": args[2], "message": args[4], "home": str(home)}) + "\n")
        return
    assert args == ["app-server", "--listen", "stdio://"]
    started = None
    store = home / "sessions"
    store.mkdir(exist_ok=True)
    for line in sys.stdin:
        request = json.loads(line)
        method = request["method"]
        if method == "initialized":
            continue
        params = request["params"]
        reply = {"id": request["id"]}
        fault = (root / "fault").read_text().strip() if (root / "fault").exists() else ""
        if method == "initialize":
            assert params["clientInfo"]["name"] == "remeow"
            result = {"codexHome": str(home)}
        elif method == "thread/start":
            assert params["cwd"] == str(cwd)
            assert params["ephemeral"] is False
            assert set(params) <= {"cwd", "ephemeral", "model"}
            identity = IDS[cwd.name]
            model = params.get("model", "default")
            started = {"id": identity, "sessionId": identity, "ephemeral": False, "cwd": str(cwd),
                       "path": str(store / f"{identity}.json"), "environments": None}
            (root / "model").write_text(model)
            result = {"thread": started, "model": model}
        elif method == "thread/name/set":
            assert started["id"] == params["threadId"]
            started["name"] = params["name"]
            Path(started["path"]).write_text(json.dumps(started))
            result = {}
        elif method == "thread/list":
            assert params["cwd"] == str(cwd)
            path = store / f"{IDS[cwd.name]}.json"
            result = {"data": [json.loads(path.read_text())] if path.exists() else []}
        elif method == "thread/read":
            path = store / f"{params['threadId']}.json"
            if fault == "unavailable" or not path.exists():
                print(json.dumps({**reply, "error": {"code": -32600}}), flush=True)
                continue
            thread = json.loads(path.read_text())
            if fault == "malformed":
                thread["cwd"] = "relative"
            result = {"thread": thread}
        else:
            raise AssertionError(method)
        print(json.dumps({**reply, "result": result}), flush=True)


if __name__ == "__main__":
    main()
