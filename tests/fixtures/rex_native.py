#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

"""Local Rex/process metadata fixture. No implementation of terminal input."""

import json
import os
from pathlib import Path
import sys

path = Path(os.environ["XDG_STATE_HOME"]) / "rex-native.json"
data = json.loads(path.read_text())
args = sys.argv[1:]
if Path(sys.argv[0]).name == "ps":
    assert args[:3] == ["-o", "lstart=", "-p"]
    print(data["started"])
    sys.exit(0)
assert args.pop(0) == "--autostart=false"
if args[:1] == ["-S"]:
    assert args[1] == data["server"]
    args = args[2:]
if args == ["whoami", "--json"]:
    print(json.dumps({"endpoint": data["server"], "instance_id": data["instance"]}))
elif args == ["block", "inspect", data["block"], "--json"]:
    print(json.dumps({"session_id": data["session"], "block": {"block_id": data["block"], "window_id": data["window"]}}))
elif args == ["block", "call", "-b", data["block"], "process"]:
    if data["pid"] is None:
        data["pid"] = os.getppid()
        path.write_text(json.dumps(data))
    pid = data["pid"] + 1 if data.get("stale") else data["pid"]
    print(json.dumps({"child": {"pid": pid, "user_id": os.getuid()}}))
elif args == ["block", "focus", "-s", data["session"], "-w", data["window"], data["block"]]:
    assert not data.get("stale")
    with path.with_name("focus.log").open("a") as output:
        output.write(json.dumps(args) + "\n")
else:
    raise AssertionError("Unexpected Rex operation")
