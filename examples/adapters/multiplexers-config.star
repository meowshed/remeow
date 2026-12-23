# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

# Start with trusted local configuration. Set the helper to its absolute path
# or put multiplexer.py on PATH. Provider configuration stays with the agent.
helper = "multiplexer.py"

def profiles(host, executable = helper):
    start = [executable, host]
    destination = [
        "--socket", "{target.socket}",
        "--session", "{target.session}",
        "--pane", "{target.pane}",
        "--workspace", "{target.workspace}",
        "--identity", "{target.identity}",
        "--tag", "{target.tag}",
    ]
    return [
        command_profile(
            id = host + "-focus",
            purpose = "focus",
            target_kind = host,
            argv = start + ["focus"] + destination,
            env_allow = ["HOME", "PATH", "XDG_CACHE_HOME", "XDG_CONFIG_HOME"],
        ),
        command_profile(
            id = host + "-paste",
            purpose = "delivery",
            target_kind = host,
            argv = start + ["paste"] + destination,
            env_allow = ["HOME", "PATH", "XDG_CACHE_HOME", "XDG_CONFIG_HOME"],
        ),
    ]

def launch_profile(host, socket, session, executable = helper):
    return command_profile(
        id = host + "-launch",
        purpose = "launch",
        target_kind = "workspace",
        parameters = {"agent": "token", "model": "token"},
        argv = [
            executable, host, "launch",
            "--socket", socket,
            "--session", session,
            "--workspace", "{target.path}",
            "--provider", "{arg.agent}",
            "--model", "{arg.model}",
        ],
        env_allow = ["HOME", "PATH", "XDG_CACHE_HOME", "XDG_CONFIG_HOME"],
    )

def multiplexer(host, agents = {}):
    lifecycle = {"focus_profile": host + "-focus"}
    if agents:
        lifecycle["launch"] = "launch_" + host
        lifecycle["profiles"] = [host + "-launch"]
    return adapter(
        id = host,
        module = "multiplexer.star",
        entry = "prepare_" + host,
        profiles = [host + "-paste"],
        agents = agents,
        lifecycle = lifecycle,
    )

settings = config(
    command_profiles = profiles("tmux") + profiles("zellij"),
    adapters = [multiplexer("tmux"), multiplexer("zellij")],
)
