# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

load("multiplexers-config.star", "launch_profile", "multiplexer", "profiles")

# Set these to the exact local session and its socket.
socket = "/path/to/local/tmux/socket"
session = "$0"
settings = config(
    command_profiles = profiles("tmux") + [launch_profile("tmux", socket, session)],
    adapters = [multiplexer("tmux", agents = {
        "codex": {"provider": "codex", "models": ["gpt-5.3-codex"]},
        "claude": {"provider": "claude", "models": ["sonnet", "opus"]},
    })],
)
