# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

# Load from a trusted local configuration and keep the helper on PATH.
helper = "remeow-codex"
# Add your configured Codex model IDs here.
models = ["default"]
environment = [
    "HOME", "PATH", "TMPDIR", "REX_BLOCK", "CODEX_HOME", "CODEX_SQLITE_HOME",
    "REMEOW_CODEX_BINARY", "REMEOW_BINARY",
    "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME",
]
common = [helper, "--workspace", "{target.path}"]
# Use the Rex session containing ReMeow, or substitute another terminal launcher.
# The terminal receives the native Codex resume command as separate arguments.
terminal = [
    "rex", "--autostart=false", "run", "-c", "{target.path}",
    "--focus=false", "--shell=none", "--label", "Codex",
    "--env", "XDG_STATE_HOME", "--env", "XDG_CONFIG_HOME",
    "--env", "CODEX_SQLITE_HOME", "--env", "REMEOW_BINARY", "--",
]

settings = config(
    command_profiles = [
        command_profile(
            id = "codex-discover", purpose = "discover", target_kind = "workspace",
            argv = common + ["discover"], env_allow = environment,
        ),
        command_profile(
            id = "codex-launch", purpose = "launch", target_kind = "workspace",
            argv = common + ["launch", "--model", "{arg.model}", "--"] + terminal,
            env_allow = environment,
            parameters = {"model": "token"},
        ),
        command_profile(id = "codex-focus", purpose = "focus", target_kind = "codex",
            argv = [helper, "--codex-home", "{target.home}", "focus", "{target.thread}"], env_allow = environment),
        # Queue a pickup message in the exact bound Codex thread after publication.
        command_profile(id = "codex-wake", purpose = "wake", target_kind = "codex",
            argv = [helper, "--codex-home", "{target.home}", "wake", "{target.thread}", "{arg.delivery}"],
            env_allow = environment, parameters = {"delivery": "token"}),
    ],
    adapters = [
        adapter(
            id = "codex", module = "codex.star", review_delivery = False,
            agents = {"codex": {"provider": "codex", "models": models}},
            lifecycle = {
                "discover": "discover", "launch": "launch",
                "profiles": ["codex-discover", "codex-launch"],
                "focus_profile": "codex-focus", "focus_from_binding": True,
                "chat_wake_profile": "codex-wake", "review_wake_profile": "codex-wake",
                "wake_from_binding": True,
            },
        ),
    ],
)
