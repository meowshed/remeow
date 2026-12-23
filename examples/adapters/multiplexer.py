#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

"""Observe, focus, or explicitly paste into a verified local multiplexer pane."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import time
import uuid


MAX_PASTE = 64 * 1024
VERSIONS = {"tmux": "3.8a", "zellij": "0.46.1"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def socket_info(path, kind):
    entry = path.lstat()
    require(entry.st_uid == os.getuid() and kind(entry.st_mode),
            "choose an explicit local socket owned by this user")
    return entry.st_dev, entry.st_ino


def token(value, pattern, label):
    require(re.fullmatch(pattern, value) is not None, f"invalid {label}")
    return value


class Host:
    def __init__(self, args):
        self.args = args
        require(Path(args.socket).is_absolute() and Path(args.workspace).is_absolute(),
                "provide an absolute local socket and worktree path")
        self.socket = Path(args.socket).resolve(strict=True)
        self.workspace = Path(args.workspace).resolve(strict=True)
        self.env = os.environ.copy()
        for name in ("TMUX", "TMUX_PANE", "ZELLIJ", "ZELLIJ_SESSION_NAME", "ZELLIJ_PANE_ID"):
            self.env.pop(name, None)
        self.binary = args.binary or args.host
        self.env["NO_COLOR"] = "1"
        if args.host == "tmux":
            self.mode = stat.S_ISSOCK
            token(args.session, r"\$[0-9]+", "tmux session ID")
            if args.action != "launch":
                token(args.pane or "", r"%[0-9]+", "tmux pane ID")
            self.command = ["-N", "-S", str(self.socket)]
            version = self.run("-V").strip().removeprefix("tmux ")
        else:
            self.mode = stat.S_ISDIR
            token(args.session, r"[A-Za-z0-9_][A-Za-z0-9_.-]{0,63}", "local Zellij session name")
            if args.action != "launch":
                token(args.pane or "", r"terminal_[0-9]+", "Zellij terminal pane ID")
                require(args.tag is not None, "Zellij requires a unique ReMeow pane tag")
            self.env["ZELLIJ_SOCKET_DIR"] = str(self.socket)
            self.command = ["--session", args.session, "action"]
            version = self.run("--version").strip().removeprefix("zellij ")
        require(version == VERSIONS[args.host], f"unsupported {args.host} version {version!r}")
        self.version = version
        self.socket_identity = socket_info(self.socket, self.mode)
        if args.tag is not None:
            token(args.tag, r"remeow-[a-f0-9]{32}", "ReMeow pane tag")

    def run(self, *args, data=None):
        result = subprocess.run([self.binary, *args], input=data or b"", capture_output=True,
                                env=self.env, cwd=self.workspace, timeout=4, check=False)
        if result.returncode:
            message = result.stderr.decode(errors="replace").strip()[:512]
            raise ValueError(message or f"{self.args.host} exited with status {result.returncode}")
        return result.stdout.decode()

    def action(self, *args, data=None):
        require(socket_info(self.socket, self.mode) == self.socket_identity,
                "multiplexer socket changed, observe the pane again")
        return self.run(*self.command, *args, data=data)

    def require_zellij_session(self):
        sessions = self.run("list-sessions", "--short", "--no-formatting").splitlines()
        require(sessions.count(self.args.session) == 1, "Zellij session is unavailable")

    def launch(self):
        args = self.args
        require(args.provider in ("codex", "claude") or args.agent,
                "choose Codex, Claude Code or an explicit compatible executable")
        agent = args.agent or args.provider
        token(args.model or "", r"[A-Za-z0-9][A-Za-z0-9_./:-]{0,255}", "model ID")
        require(not agent.startswith("-") and not any(ord(ch) < 32 for ch in agent),
                "invalid agent executable")
        argv = [agent, "--model", args.model]
        if args.host == "tmux":
            reported = self.action("display-message", "-p", "-t", args.session, "#{session_id} #{version}")
            require(reported.strip() == f"{args.session} {self.version}", "tmux session or server changed")
            pane = self.action("new-window", "-d", "-P", "-F", "#{pane_id}", "-t", args.session + ":",
                               "-c", str(self.workspace), *argv).strip()
            args.pane = token(pane, r"%[0-9]+", "launched tmux pane ID")
        else:
            self.require_zellij_session()
            if args.tag is None:
                args.tag = "remeow-" + uuid.uuid4().hex
            pane = self.run("--session", args.session, "run", "--no-focus", "--cwd", str(self.workspace),
                            "--name", args.tag, "--", *argv).strip()
            args.pane = token(pane, r"terminal_[0-9]+", "launched Zellij pane ID")
        deadline = time.monotonic() + 2
        while time.monotonic() < deadline:
            try:
                return self.pane()[0]
            except (OSError, ValueError):
                time.sleep(.06)
        raise ValueError(f"launch created {args.pane} but identity could not be verified. Inspect it before retrying")

    def pane(self):
        if self.args.host == "tmux":
            keys = ("session_id", "pane_id", "window_id", "pane_pid", "pid", "start_time",
                    "pane_current_path", "pane_current_command", "pane_title", "pane_dead",
                    "bracket_paste_flag", "pane_in_mode", "pane_input_off", "session_attached", "version")
            template = "\t".join("#{" + key + "}" for key in keys)
            rows = self.action("list-panes", "-s", "-t", self.args.session, "-F", template)
            matches = [line.split("\t") for line in rows.splitlines()
                       if line.startswith(self.args.session + "\t" + self.args.pane + "\t")]
            require(len(matches) == 1 and len(matches[0]) == len(keys), "tmux pane is unavailable")
            details = dict(zip(keys, matches[0]))
            require(details["version"] == self.version and details["pane_dead"] == "0",
                    "tmux server version or pane liveness changed")
            require(details["pane_current_command"] not in ("ssh", "mosh", "mosh-client"),
                    "remote processes are unavailable")
            token(details["window_id"], r"@[0-9]+", "tmux window ID")
            for field in ("pane_pid", "pid", "start_time"):
                token(details[field], r"[0-9]+", field)
            material = [details[key] for key in ("window_id", "pane_pid", "pid", "start_time")]
            current = details["pane_current_path"]
        else:
            self.require_zellij_session()
            rows = json.loads(self.action("list-panes", "--all", "--json"))
            matches = [row for row in rows if row.get("is_plugin") is False
                       and str(row.get("id")) == self.args.pane.removeprefix("terminal_")]
            require(len(matches) == 1, "Zellij terminal pane is unavailable")
            details = matches[0]
            require(details.get("exited") is False and details.get("is_held") is False
                    and not details.get("nested_session_name"), "pane is unavailable or remote")
            app = details.get("terminal_command")
            require(isinstance(app, str) and app and details.get("pane_command"),
                    "start the agent as an explicit Zellij pane command")
            for command in (app, details["pane_command"]):
                require(Path(command.split()[0]).name not in ("ssh", "mosh", "mosh-client"),
                        "remote processes are unavailable")
            require(details.get("title") in (self.args.tag, self.args.tag + ":ready"),
                    "Zellij pane tag changed, observe the intended pane again")
            material = [self.args.tag, app]
            current = details.get("pane_cwd")
        require(isinstance(current, str) and Path(current).resolve(strict=True) == self.workspace,
                "pane is outside the selected worktree")
        parts = [self.args.host, self.version, self.socket_identity, self.args.session,
                 self.args.pane, str(self.workspace), *material]
        identity = hashlib.sha256(json.dumps(parts).encode()).hexdigest()
        return identity, details

    def focus(self, details):
        if self.args.host == "tmux":
            require(details["session_attached"].isdigit() and int(details["session_attached"]) == 1,
                    "attach one client to the bound tmux session first")
            self.action("select-window", "-t", f"{self.args.session}:{details['window_id']}", ";",
                        "select-pane", "-t", self.args.pane)
            visible = self.action("display-message", "-p", "-t", self.args.session, "#{pane_id}")
            require(visible.strip() == self.args.pane, "tmux has not confirmed focus on the selected pane")
        else:
            def client():
                rows = [line.split(maxsplit=2) for line in self.action("list-clients").splitlines()[1:]]
                require(len(rows) == 1 and len(rows[0]) >= 2,
                        "attach one client to the bound Zellij session first")
                return rows[0][:2]

            client_id, focused = client()
            if focused == self.args.pane:
                return
            self.action("focus-pane-id", self.args.pane)
            deadline = time.monotonic() + 1
            while time.monotonic() < deadline:
                current, focused = client()
                require(current == client_id, "Zellij client changed during focus")
                if focused == self.args.pane:
                    return
                time.sleep(.04)
            raise ValueError(f"Zellij still reports {focused} focused. Select the bound client and retry")

    def paste(self, details):
        tag = self.args.tag
        require(tag is not None, "paste requires a receiver-owned readiness tag")
        data = sys.stdin.buffer.read(MAX_PASTE + 1)
        require(0 < len(data) <= MAX_PASTE, "paste requires 1 to 65536 bytes")
        body = data.decode()
        require(not any((ord(char) < 32 and char not in "\n\t") or 127 <= ord(char) <= 159
                        for char in body), "paste contains terminal control characters")
        if self.args.host == "tmux":
            require(details["pane_title"] == tag + ":ready" and details["bracket_paste_flag"] == "1"
                    and details["pane_in_mode"] == "0" and details["pane_input_off"] == "0",
                    "tmux receiver readiness is unverified")
            buffer = "remeow-" + uuid.uuid4().hex
            conditions = [f"#{{==:#{{pane_title}},{tag}:ready}}", "#{==:#{bracket_paste_flag},1}",
                          "#{==:#{pane_in_mode},0}", "#{==:#{pane_input_off},0}",
                          f"#{{==:#{{pane_pid}},{details['pane_pid']}}}"]
            check = conditions[0]
            for condition in conditions[1:]:
                check = f"#{{&&:{check},{condition}}}"
            try:
                output = self.action("load-buffer", "-b", buffer, "-", ";", "if-shell", "-F", "-t",
                                     self.args.pane, check,
                                     f"paste-buffer -dprS -b {buffer} -t {self.args.pane} ; display-message -p remeow-paste-requested",
                                     f"delete-buffer -b {buffer}", data=data)
                require(output.strip() == "remeow-paste-requested", "tmux receiver readiness changed")
            except (OSError, ValueError, subprocess.SubprocessError):
                try:
                    self.action("delete-buffer", "-b", buffer)
                except (OSError, ValueError, subprocess.SubprocessError):
                    pass
                raise
        else:
            identity, current = self.pane()
            require(identity == self.args.identity and current.get("title") == tag + ":ready",
                    "Zellij receiver readiness is unverified")
            self.action("paste", "--pane-id", self.args.pane, "--", body)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host", choices=VERSIONS)
    parser.add_argument("action", choices=("observe", "focus", "paste", "launch"))
    parser.add_argument("--socket", required=True, help="tmux socket or Zellij local socket directory")
    parser.add_argument("--session", required=True)
    parser.add_argument("--pane")
    parser.add_argument("--workspace", required=True)
    parser.add_argument("--binary", help="multiplexer executable")
    parser.add_argument("--tag", help="unique tag from the cooperating receiver")
    parser.add_argument("--identity", help="identity printed by observe")
    parser.add_argument("--provider", default="cli")
    parser.add_argument("--agent", help="compatible agent executable for launch")
    parser.add_argument("--model", help="model ID for launch")
    parser.add_argument("--observation-file", type=Path, help="default TUI location for this observation")
    parser.add_argument("--label")
    args = parser.parse_args()
    if args.tag == "none":
        args.tag = None
    try:
        host = Host(args)
        if args.action == "launch":
            identity = host.launch()
            details = None
        else:
            identity, details = host.pane()
        if args.action in ("observe", "launch"):
            fields = dict(socket=str(host.socket), session=args.session, pane=args.pane,
                          workspace=str(host.workspace), identity=identity, tag=args.tag or "none")
            if args.observation_file is not None:
                fields["observation_file"] = str(args.observation_file.resolve())
            observation = dict(version=1, adapter=args.host, provider=args.provider,
                               instance=identity, label=args.label or f"{args.host} {args.pane}",
                               workspace=str(host.workspace),
                               target=dict(id=identity[:16], kind=args.host, fields=fields))
            print(json.dumps(observation, ensure_ascii=False))
        else:
            require(args.identity == identity, "pane identity changed, observe and approve it again")
            if args.action == "focus":
                host.focus(details)
                print("Focus requested for the verified pane")
            else:
                host.paste(details)
                print("Paste requested for the verified receiver. Acknowledgement is separate")
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        parser.exit(1, f"{parser.prog}: {error}\n")


if __name__ == "__main__":
    main()
