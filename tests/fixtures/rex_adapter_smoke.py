#!/usr/bin/env python3
"""Exercise the Rex preset without entering terminal input in a user's session."""

import argparse
import json
from pathlib import Path
import subprocess
import tempfile
import time
import uuid


ROOT = Path(__file__).resolve().parents[2]


def run(*command, check=True):
    result = subprocess.run(command, cwd=ROOT, capture_output=True, timeout=15, check=False)
    if check and result.returncode:
        raise AssertionError(result.stderr.decode(errors="replace")[:1200])
    return result


def smoke(binary):
    default = ["rex", "--autostart=false"]
    who = json.loads(run(*default, "whoami", "--json").stdout)
    assert who["endpoint"].startswith("unix:///"), "use a local Rex server"
    rex = default + ["-S", who["endpoint"]]
    with tempfile.TemporaryDirectory(prefix="remeow-rex-") as temporary:
        root = Path(temporary)
        received = root / "stdin"
        created = json.loads(run(*rex, "new", "remeow-adapter-smoke", "--shell=none", "--json", "--",
                                 "/bin/sh", "-c", 'stty -icanon -echo min 1 time 0 && exec /bin/cat > "$1"',
                                 "receiver", str(received)).stdout)
        session = created["session_id"]
        window = created["initial_windows"][0]["window_id"]
        block = created["initial_windows"][0]["block_ids"][0]
        try:
            for _ in range(30):
                if received.exists():
                    break
                time.sleep(.1)
            assert received.exists(), "isolated receiver did not start"
            sibling = json.loads(run(*rex, "window", "new", "Neighbor", "-s", session, "--focus=true",
                                     "--shell=none", "--json", "--", "/bin/sleep", "45").stdout)
            meow = json.loads(run(*rex, "session", "inspect", session, "--json").stdout)
            assert meow["active_window_id"] == sibling["window_id"]
            run(str(ROOT / "examples/adapters/rex-focus.sh"), who["endpoint"], session, window, block)
            meow = json.loads(run(*rex, "session", "inspect", session, "--json").stdout)
            assert meow["active_window_id"] == window
            assert any(row["window_id"] == window and row["focused_block_id"] == block
                       for row in meow["windows"])
            packet = root / "packet.json"
            data = json.loads((ROOT / "examples/packets/task.json").read_text())
            data["content"].update(instruction="--REX_FIXTURE\nCafé β", pins=[], exclusions=[])
            packet.write_text(json.dumps(data))
            targets = root / "targets.json"
            target = {"id": "smoke", "kind": "rex", "fields": {
                "server": who["endpoint"], "session": session, "block": block,
            }}
            targets.write_text(json.dumps([target]))
            base = [binary, "--config", str(ROOT / "examples/adapters/config.star"), "adapter"]
            args = ["rex", "--packet", str(packet), "--targets", str(targets)]
            preview = json.loads(run(*base, "preview", *args).stdout)
            assert received.read_bytes() == b"", "preview sent input"
            receipt = json.loads(run(*base, "execute", *args, "--approve", preview["approval"]).stdout)
            assert receipt["failure"] is None and receipt["receipts"][0]["outcome"]["kind"] == "process_exited"
            expected = preview["steps"][0]["payload"].encode()
            for _ in range(30):
                if received.stat().st_size >= len(expected):
                    break
                time.sleep(.1)
            assert received.read_bytes() == expected
            target["fields"]["block"] = "block:" + str(uuid.uuid4())
            targets.write_text(json.dumps([target]))
            stale = json.loads(run(*base, "preview", *args).stdout)
            rejected = run(*base, "execute", *args, "--approve", stale["approval"], check=False)
            assert rejected.returncode and not json.loads(rejected.stdout)["receipts"]
            assert received.read_bytes() == expected, "missing block redirected input"
            print(f"Rex {who['rex_version']} API {who['api_revision']}: exact focus and {len(expected)} literal bytes")
        finally:
            run(*rex, "session", "kill", session)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("remeow", type=lambda value: str(Path(value).resolve(strict=True)))
    args = parser.parse_args()
    smoke(args.remeow)
