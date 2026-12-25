# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

helper = "remeow-claude"
models = ["default", "sonnet", "opus", "haiku"]
environment = [
    "HOME", "PATH", "TMPDIR", "CLAUDE_CONFIG_DIR", "REMEOW_CLAUDE_BINARY", "REMEOW_BINARY",
    "XDG_STATE_HOME", "XDG_CONFIG_HOME", "REX_BLOCK",
]
common = [helper, "--workspace", "{target.path}"]
# Launch in the Rex session containing ReMeow, or substitute another interactive terminal launcher.
terminal = [
    "rex", "--autostart=false", "run", "-c", "{target.path}", "--focus=false", "--shell=none",
    "--label", "Claude Code", "--env", "XDG_STATE_HOME", "--env", "XDG_CONFIG_HOME",
    "--env", "REMEOW_BINARY", "--",
]

settings = config(
    command_profiles = [
        command_profile(id = "claude-discover", purpose = "discover", target_kind = "workspace",
            argv = common + ["discover"], env_allow = environment),
        command_profile(id = "claude-launch", purpose = "launch", target_kind = "workspace",
            argv = common + ["launch", "--model", "{arg.model}", "--"] + terminal,
            env_allow = environment, parameters = {"model": "token"}),
        command_profile(id = "claude-focus", purpose = "focus", target_kind = "claude",
            argv = [helper, "--claude-home", "{target.home}", "focus", "{target.session}"], env_allow = environment),
        command_profile(id = "claude-wake", purpose = "wake", target_kind = "claude",
            argv = [helper, "--claude-home", "{target.home}", "wake", "{target.session}", "{arg.delivery}"],
            env_allow = environment, parameters = {"delivery": "token"}),
    ],
    adapters = [
        adapter(id = "claude", module = "claude.star", review_delivery = False,
            agents = {"claude": {"provider": "claude", "models": models}},
            lifecycle = {"discover": "discover", "launch": "launch", "profiles": ["claude-discover", "claude-launch"],
                "focus_profile": "claude-focus", "focus_from_binding": True,
                "chat_wake_profile": "claude-wake", "review_wake_profile": "claude-wake", "wake_from_binding": True}),
    ],
)
