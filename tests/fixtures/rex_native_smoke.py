#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

"""Verify native terminal registration and focus in disposable real Rex windows."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "examples/agents"))
from remeow_terminal import capture_terminal, register_terminal, focus_terminal


def run(*command):
    return json.loads(subprocess.check_output(command, timeout=10))


def main():
    if len(sys.argv) > 1:
        workspace = Path(sys.argv[1])
        observation = json.loads((workspace / "observation.json").read_text())
        record = capture_terminal()
        assert record, "Rex did not report this native child process"
        register_terminal(observation, record)
        (workspace / "ready").write_text(json.dumps(record))
        time.sleep(60)
        return
    rex = ["rex", "--autostart=false"]
    who = run(*rex, "whoami", "--json")
    assert who["endpoint"].startswith("unix:///")
    rex += ["-S", who["endpoint"]]
    with tempfile.TemporaryDirectory(prefix="remeow-rex-native-") as temp:
        root = Path(temp).resolve()
        state = root / "state"
        os.environ["XDG_STATE_HOME"] = str(state)
        observation = {"version": 1, "adapter": "fixture", "provider": "fixture", "instance": "native-id",
                       "workspace": str(root), "target": {"id": "native-id", "kind": "fixture", "fields": {"thread": "native-id"}}}
        (root / "observation.json").write_text(json.dumps(observation))
        created = run(*rex, "new", "remeow-native-smoke", "-c", str(root), "--shell=none", "--json",
                      "--env", "XDG_STATE_HOME=" + str(state), "--", sys.executable, str(Path(__file__).resolve()), str(root))
        session = created["session_id"]
        block = created["initial_windows"][0]["block_ids"][0]
        window = created["initial_windows"][0]["window_id"]
        try:
            for _ in range(50):
                if (root / "ready").exists():
                    break
                time.sleep(.1)
            if not (root / "ready").exists():
                output = subprocess.run([*rex, "capture", "-b", block, "--trim"], capture_output=True, text=True)
                raise AssertionError("native Rex registry fixture did not start: " + output.stdout[-2000:] + output.stderr[-500:])
            sibling = run(*rex, "window", "new", "Fixture neighbor", "-s", session, "--focus=true",
                          "--shell=none", "--json", "--", "/bin/sleep", "45")
            assert run(*rex, "session", "inspect", session, "--json")["active_window_id"] == sibling["window_id"]
            focus_terminal(observation)
            actual = run(*rex, "session", "inspect", session, "--json")
            assert actual["active_window_id"] == window
            assert any(row["window_id"] == window and row["focused_block_id"] == block for row in actual["windows"])
        finally:
            subprocess.run([*rex, "session", "kill", session], check=True, capture_output=True)
        try:
            focus_terminal(observation)
        except ValueError:
            print(f"Rex {who['rex_version']}: verified native-process focus, rejected exited pane")
        else:
            raise AssertionError("focused a stale terminal")


if __name__ == "__main__":
    main()
