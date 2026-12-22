#!/usr/bin/env python3
"""Exercise the local multiplexer preset in a private two-pane session."""

import argparse
import errno
import fcntl
import json
import os
from pathlib import Path
import pty
import select
import struct
import subprocess
import sys
import tempfile
import termios
import threading
import time
import uuid


HELPER = Path(__file__).resolve().parents[2] / "examples/adapters/multiplexer.py"
PASTE = "--FIRST\nCafé β\n".encode()
BRACKETED = b"\x1b[200~" + PASTE + b"\x1b[201~"
RECEIVER = '''import os, sys, tty
from pathlib import Path
out, title = sys.argv[1:]
tty.setraw(0)
os.write(1, ("\\x1b]2;" + title + "\\x07").encode())
if title.endswith(":ready"):
    os.write(1, b"\\x1b[?2004h")
Path(out).touch()
with open(out, "ab", buffering=0) as f:
    while True:
        f.write(os.read(0, 4096))
'''


def until(predicate, terminal=None, timeout=8):
    start = time.monotonic()
    observed = bytearray()
    answered = False
    while time.monotonic() - start < timeout:
        value = predicate()
        if value:
            return value
        if terminal is None:
            time.sleep(.04)
        elif select.select([terminal], [], [], .08)[0]:
            try:
                output = os.read(terminal, 32768)
            except OSError as error:
                if error.errno == errno.EIO:
                    break
                raise
            observed.extend(output)
            if not answered and b"\x1b[c" in observed:
                os.write(terminal, b"\x1b[?1;2c")
                answered = True
    raise AssertionError("the private terminal did not reach the expected state: "
                         + repr(observed[-1800:]))


def attach(argv, cwd, env):
    pid, terminal = pty.fork()
    if pid == 0:
        fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 100, 0, 0))
        os.chdir(cwd)
        os.execve(argv[0], argv, env)
    return pid, terminal


def smoke(host, binary):
    with tempfile.TemporaryDirectory(prefix="rhost-", dir="/tmp") as temporary:
        root = Path(temporary).resolve()
        env = os.environ.copy()
        for name in ("TMUX", "TMUX_PANE", "ZELLIJ", "ZELLIJ_PANE_ID", "ZELLIJ_SESSION_NAME",
                     "ZELLIJ_CONFIG_DIR", "ZELLIJ_CONFIG_FILE"):
            env.pop(name, None)
        env.update(TERM="xterm-256color", SHELL="/bin/sh",
                   ZELLIJ_SOCKET_DIR=str(root / "s"), XDG_CACHE_HOME=str(root / "cache"),
                   XDG_CONFIG_HOME=str(root / "cfg"), XDG_DATA_HOME=str(root / "data"))
        reader = root / "reader.py"
        reader.write_text(RECEIVER)
        receiver = root / "receiver.bin"
        neighbor = root / "neighbor.bin"
        tag = "remeow-" + uuid.uuid4().hex
        neighbor_tag = "remeow-" + uuid.uuid4().hex
        socket = root / "s"
        pid = terminal = None

        def run(*args, check=True, data=None):
            result = subprocess.run([binary, *args], cwd=root, env=env, input=data or b"",
                                    capture_output=True, timeout=6, check=False)
            if check and result.returncode:
                raise AssertionError(result.stderr.decode(errors="replace"))
            return result

        try:
            if host == "tmux":
                session, pane = run("-S", str(socket), "-f", "/dev/null", "new-session", "-d", "-P",
                                    "-F", "#{session_id} #{pane_id}", "-s", "remeow-fixture",
                                    sys.executable, str(reader), str(receiver), tag + ":ready").stdout.decode().split()
                other_pane = run("-S", str(socket), "new-window", "-P", "-F", "#{pane_id}",
                                 "-t", session + ":", sys.executable, str(reader), str(neighbor),
                                 neighbor_tag).stdout.decode().strip()
                pid, terminal = attach([binary, "-S", str(socket), "attach", "-t", session], root, env)
                until(lambda: run("-S", str(socket), "list-clients", "-F", "#{client_pid}").stdout,
                      terminal)
            else:
                session = "remeow-fixture"
                config = root / "zellij.kdl"
                config.write_text("show_startup_tips false\nshow_release_notes false\nshow_setup_screen false\n")
                pid, terminal = attach([binary, "--config", str(config), "--session", session], root, env)
                until(lambda: b"terminal_" in run("-s", session, "action", "list-clients",
                                                     check=False).stdout, terminal)
                # Zellij routes CLI focus to the last client that typed a key.
                # Give the fixture shell unsent text before creating either receiver.
                marker = b"UNSUBMITTED_FIXTURE_TEXT"
                os.write(terminal, marker)
                typed = bytearray()
                def shell_received():
                    if select.select([terminal], [], [], .08)[0]:
                        typed.extend(os.read(terminal, 32768))
                    return marker in typed
                until(shell_received)

                def launch(out, title):
                    pane_id = run("-s", session, "run", "--cwd", str(root), "--name", title,
                                  "--", sys.executable, str(reader), str(out), title).stdout.decode().strip()
                    assert pane_id.startswith("terminal_"), pane_id
                    until(out.exists, terminal)
                    return pane_id
                pane, other_pane = launch(receiver, tag + ":ready"), launch(neighbor, neighbor_tag)
            try:
                until(lambda: receiver.exists() and neighbor.exists(), terminal)
            except AssertionError:
                if host == "zellij":
                    panes = run("-s", session, "action", "list-panes", "--all", "--json", check=False)
                    if panes.returncode == 0:
                        print([(pane.get("title"), pane.get("pane_command"), pane.get("pane_cwd"))
                               for pane in json.loads(panes.stdout)], file=sys.stderr)
                raise

            def helper(action, target=pane, marker=tag, identity=None, data=None, check=True,
                       address=socket, executable=binary):
                args = [sys.executable, str(HELPER), host, action, "--socket", str(address),
                        "--session", session, "--pane", target, "--workspace", str(root),
                        "--tag", marker, "--binary", executable]
                if identity is not None:
                    args += ["--identity", identity]
                result = subprocess.run(args, cwd=root, env=env, input=data or b"",
                                        capture_output=True, timeout=15, check=False)
                if check and result.returncode:
                    raise AssertionError(result.stderr.decode(errors="replace"))
                return result

            observed = json.loads(helper("observe").stdout)
            remote = helper("observe", address="ssh://host.invalid", check=False)
            assert remote.returncode and b"absolute local" in remote.stderr
            unsupported = root / "unsupported-host"
            unsupported.write_text(f"#!/bin/sh\nprintf '%s\\n' '{host} 0.1'\n")
            unsupported.chmod(0o700)
            old = helper("observe", executable=str(unsupported), check=False)
            assert old.returncode and b"unsupported" in old.stderr
            wrong = helper("paste", identity="invalid", data=PASTE, check=False)
            assert wrong.returncode and b"identity changed" in wrong.stderr
            wrong = helper("paste", identity=observed["instance"], data=b"\x1b[201~", check=False)
            assert wrong.returncode and b"control characters" in wrong.stderr
            other = json.loads(helper("observe", other_pane, neighbor_tag).stdout)
            blocked = helper("paste", other_pane, neighbor_tag, other["instance"], PASTE, False)
            assert blocked.returncode and b"readiness" in blocked.stderr
            helper("paste", identity=observed["instance"], data=PASTE)
            until(lambda: receiver.stat().st_size >= len(BRACKETED), terminal)
            assert receiver.read_bytes() == BRACKETED, receiver.read_bytes()
            assert neighbor.read_bytes() == b""
            stop = threading.Event()
            def drain():
                while not stop.is_set():
                    if select.select([terminal], [], [], .08)[0]:
                        try:
                            os.read(terminal, 32768)
                        except OSError:
                            return
            drain_thread = threading.Thread(target=drain)
            drain_thread.start()
            try:
                helper("focus", identity=observed["instance"])
            except AssertionError:
                if host == "zellij":
                    rows = json.loads(run("-s", session, "action", "list-panes", "--all", "--json").stdout)
                    print([[(k, row.get(k)) for k in ("id", "is_focused", "is_suppressed", "is_selectable", "tab_id")]
                           for row in rows if not row.get("is_plugin")], file=sys.stderr)
                raise
            finally:
                stop.set()
                drain_thread.join()
            if host == "tmux":
                visible = run("-S", str(socket), "display-message", "-p", "-t", session,
                              "#{pane_id}").stdout.decode().strip()
                assert visible == pane, visible
            agent = root / "fixture-agent"
            agent.write_text(f"#!{sys.executable}\nfrom pathlib import Path\nimport sys, time\n"
                             "Path('launched-model').write_text(' '.join(sys.argv[1:]))\ntime.sleep(30)\n")
            agent.chmod(0o700)
            launcher = subprocess.run([sys.executable, str(HELPER), host, "launch", "--socket", str(socket),
                                       "--session", session, "--workspace", str(root), "--provider", "codex",
                                       "--agent", str(agent), "--model", "fixture-model", "--binary", binary],
                                      cwd=root, env=env, capture_output=True, timeout=15, check=False)
            assert launcher.returncode == 0, launcher.stderr.decode(errors="replace")
            launched = json.loads(launcher.stdout)
            assert launched["target"]["fields"]["pane"] not in (pane, other_pane)
            assert launched["workspace"] == str(root)
            launched_model = root / "launched-model"
            until(launched_model.exists, terminal)
            assert launched_model.read_text() == "--model fixture-model"
            print(f"{host}: exact focus, literal paste and model launch. Stale and unready targets rejected")
        finally:
            if host == "tmux" and socket.exists():
                run("-S", str(socket), "kill-server", check=False)
            elif host == "zellij":
                run("kill-session", "remeow-fixture", check=False)
            if terminal is not None:
                os.close(terminal)
            if pid is not None:
                os.waitpid(pid, 0)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host", choices=("tmux", "zellij"))
    parser.add_argument("binary", type=lambda value: str(Path(value).resolve(strict=True)))
    args = parser.parse_args()
    smoke(args.host, args.binary)
