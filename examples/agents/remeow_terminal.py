# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

"""Private mapping from native agent identities to live local Rex blocks."""

import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import tempfile

UUID = r"[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}"
LIMIT = 64 * 1024
MAX_REX_JSON = 4 * 1024 * 1024


def require(condition, message):
    if not condition:
        raise ValueError(message)


def private_directory(name, create=False):
    base = Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local/state")) / "remeow"
    for path in (base, base / name):
        if create:
            path.mkdir(mode=0o700, parents=True, exist_ok=True)
        info = path.lstat()
        require(stat.S_ISDIR(info.st_mode) and info.st_uid == os.getuid()
                and info.st_mode & (stat.S_IRWXG | stat.S_IRWXO) == 0,
                "ReMeow agent observations require a private state directory")
    return base / name


def read_record(path):
    info = path.lstat()
    require(stat.S_ISREG(info.st_mode) and info.st_uid == os.getuid()
            and info.st_mode & (stat.S_IRWXG | stat.S_IRWXO) == 0,
            "invalid private agent observation")
    with path.open("rb") as source:
        raw = source.read(LIMIT + 1)
    require(len(raw) <= LIMIT, "agent observation exceeds its size limit")
    value = json.loads(raw)
    require(isinstance(value, dict), "invalid agent observation")
    return value


def write_record(path, value):
    with tempfile.NamedTemporaryFile(dir=path.parent, mode="w", delete=False) as handle:
        temporary = Path(handle.name)
        json.dump(value, handle)
    try:
        temporary.replace(path)
    finally:
        temporary.unlink(missing_ok=True)


def identity(observation):
    return {key: observation[key] for key in ("version", "provider", "adapter", "instance", "workspace", "target")}


def rex_args(endpoint=None):
    command = ["rex", "--autostart=false"]
    if endpoint is not None:
        require(endpoint.startswith("unix:///"), "Rex focus requires a local Unix endpoint")
        command.extend(["-S", endpoint])
    return command


def rex_json(command, *args):
    result = subprocess.run([*command, *args], stdin=subprocess.DEVNULL, capture_output=True,
                            check=True, timeout=3)
    require(len(result.stdout) <= MAX_REX_JSON, "Rex observation exceeds its size limit")
    return json.loads(result.stdout)


def process_start(pid):
    require(type(pid) is int and pid > 0, "invalid Rex process ID")
    started = subprocess.run(["ps", "-o", "lstart=", "-p", str(pid)],
                             stdin=subprocess.DEVNULL, capture_output=True, check=True,
                             text=True, timeout=2).stdout.strip()
    require(started, "the agent terminal process has exited")
    return started


def live_terminal(record):
    block = record["block"]
    require(re.fullmatch("block:" + UUID, block), "invalid full Rex block ID")
    command = rex_args(record["server"])
    who = rex_json(command, "whoami", "--json")
    require(who["endpoint"] == record["server"] and who["instance_id"] == record["server_instance"],
            "the Rex server instance has changed")
    # Full block IDs follow a live pane when the user moves its window.
    current = rex_json(command, "block", "inspect", block, "--json")
    require(current["block"]["block_id"] == block, "the Rex block was replaced")
    session, window = current["session_id"], current["block"]["window_id"]
    require(re.fullmatch("session:" + UUID, session) and re.fullmatch("window:" + UUID, window),
            "invalid Rex session or window identity")
    child = rex_json(command, "block", "call", "-b", block, "process").get("child")
    require(child and child["pid"] == record["pid"] and child["user_id"] == os.getuid()
            and process_start(record["pid"]) == record["started"],
            "the original Rex agent process is no longer running")
    return command, session, window, block


def capture_terminal():
    block = os.environ.get("REX_BLOCK")
    if not block:
        return None
    try:
        who = rex_json(rex_args(), "whoami", "--json")
        require(re.fullmatch(UUID, who["instance_id"]), "invalid Rex server instance")
        record = {"server": who["endpoint"], "server_instance": who["instance_id"],
                  "block": block, "pid": os.getpid(), "started": process_start(os.getpid())}
        _, session, window, _ = live_terminal(record)
        record.update(session=session, window=window)
        return record
    except (OSError, KeyError, TypeError, ValueError, subprocess.SubprocessError) as error:
        print(f"ReMeow: unable to verify the current Rex agent terminal: {error}", file=sys.stderr)
        return None


def terminal_path(record, create=False):
    key = hashlib.sha256(json.dumps([record["server_instance"], record["block"]]).encode()).hexdigest()
    return private_directory("terminals", create) / (key + ".json")


def register_terminal(observation, record):
    if record is None:
        return
    try:
        live_terminal(record)
        write_record(terminal_path(record, True), {"identity": identity(observation), "terminal": record})
    except (OSError, KeyError, TypeError, ValueError, subprocess.SubprocessError):
        print("ReMeow: unable to save the verified Rex agent terminal", file=sys.stderr)


def invalidate_terminal(record):
    if record is None:
        return
    try:
        path = terminal_path(record)
        if read_record(path)["terminal"] == record:
            path.unlink()
    except (OSError, KeyError, TypeError, ValueError):
        pass


def inherited_terminal(name):
    try:
        value = json.loads(os.environ.get(name, "null"))
        return value if isinstance(value, dict) else None
    except ValueError:
        return None


def focus_terminal(observation):
    try:
        paths = private_directory("terminals").glob("*.json")
    except FileNotFoundError:
        paths = []
    matches = []
    for path in paths:
        try:
            saved = read_record(path)
            if saved["identity"] == identity(observation):
                matches.append(live_terminal(saved["terminal"]))
        except (OSError, KeyError, TypeError, ValueError, subprocess.SubprocessError):
            continue
    require(matches, "no verified live Rex terminal for this agent; reopen it in Rex")
    require(len(matches) == 1, "multiple live Rex terminals refer to this agent; close the duplicate")
    command, session, window, block = matches[0]
    subprocess.run([*command, "block", "focus", "-s", session, "-w", window, block],
                   stdin=subprocess.DEVNULL, capture_output=True, check=True, timeout=3)
