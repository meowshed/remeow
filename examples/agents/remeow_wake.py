# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

"""Private wake signals picked up inside an exact native agent session.

A signal names a queued ReMeow delivery and carries no review content. The
durable ReMeow queue stays authoritative when a signal is lost or repeated.
"""

import fcntl
import hashlib
import json
import os
import re
import shlex
import subprocess
import time

from remeow_terminal import private_directory, process_start, read_record, require, write_record

DELIVERY = re.compile(r"handoff-[0-9a-f]{64}|chat-[1-9][0-9]{0,18}")
CHECK = "check"  # Asks whether the session listens and leaves no signal.
POLL = .5


def spool(observation, create=False):
    key = hashlib.sha256(json.dumps(
        [observation[name] for name in ("provider", "instance", "workspace")]).encode()).hexdigest()
    path = private_directory("wakes", create) / key
    if create:
        path.mkdir(mode=0o700, exist_ok=True)
    return path


def listen(observation, pid):
    """Record the native agent process that will pick up signals."""
    path = spool(observation, True) / "session.json"
    record = {"pid": pid, "started": process_start(pid)}
    try:
        if read_record(path) == record:
            return
    except (OSError, ValueError):
        pass
    write_record(path, record)


def silence(observation):
    """Stop pickup after the native process leaves this session."""
    try:
        (spool(observation) / "session.json").unlink()
    except OSError:
        pass


def listening(observation):
    try:
        record = read_record(spool(observation) / "session.json")
        return process_start(record["pid"]) == record["started"]
    except (OSError, KeyError, ValueError, subprocess.SubprocessError):
        return False


def take(observation):
    """Consume and return the pending delivery IDs."""
    try:
        paths = sorted(spool(observation).iterdir())
    except OSError:
        return []
    found = []
    for path in paths:
        if DELIVERY.fullmatch(path.name):
            try:
                path.unlink()
                found.append(path.name)
            except FileNotFoundError:
                continue
    return found


def signal(observation, delivery, reopen, consumed_within=None):
    """Request pickup. With consumed_within, require evidence that a waiter took it."""
    require(delivery == CHECK or DELIVERY.fullmatch(delivery), "provide an exact ReMeow delivery ID")
    require(listening(observation), "this session was not opened through ReMeow or has exited. "
            "Close it and run: " + shlex.join(map(str, reopen)))
    if delivery == CHECK:
        return
    path = spool(observation) / delivery
    path.touch(mode=0o600)
    if consumed_within is None:
        return
    deadline = time.monotonic() + consumed_within
    while path.exists():
        require(time.monotonic() < deadline,
                "the agent is busy or not waiting; it checks again when its current turn ends")
        time.sleep(.1)


def wait(observation):
    """Block until a signal arrives. Return nothing if another waiter or no session exists."""
    if not listening(observation):
        return []
    with (spool(observation) / "waiter.lock").open("a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return []
        record = read_record(spool(observation) / "session.json")
        while True:
            try:
                if read_record(spool(observation) / "session.json") != record:
                    return []
                os.kill(record["pid"], 0)
            except (OSError, ValueError):
                return []
            if found := take(observation):
                return found
            time.sleep(POLL)


def announcement(deliveries):
    return "ReMeow delivery " + ", ".join(deliveries) + " is waiting for you. Pick it up now and act on it. "
