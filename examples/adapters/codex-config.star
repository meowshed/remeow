# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

# Load from a trusted local configuration and keep the helper on PATH.
helper = "remeow-codex"
# Add your configured Codex model IDs here.
models = ["default"]
environment = [
    "HOME", "PATH", "TMPDIR", "CODEX_HOME", "CODEX_SQLITE_HOME",
    "REMEOW_CODEX_BINARY", "REMEOW_BINARY",
    "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME",
]
common = [helper, "--workspace", "{target.path}"]
# Select an existing local Rex session, or substitute another terminal launcher.
# The terminal receives the native Codex resume command as separate arguments.
terminal = [
    "rex", "--autostart=false", "-S", "/path/to/rex.sock",
    "run", "-s", "FULL_REX_SESSION_ID", "-c", "{target.path}",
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
    ],
    adapters = [
        adapter(
            id = "codex", module = "codex.star", review_delivery = False,
            agents = {"codex": {"provider": "codex", "models": models}},
            lifecycle = {
                "discover": "discover", "launch": "launch",
                "profiles": ["codex-discover", "codex-launch"],
            },
        ),
    ],
)
