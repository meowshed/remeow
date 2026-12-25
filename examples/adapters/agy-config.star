# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

helper = "remeow-agy"
models = ["default"]
environment = [
    "HOME", "PATH", "TMPDIR", "REX_BLOCK", "REMEOW_AGY_BINARY", "REMEOW_BINARY",
    "XDG_STATE_HOME", "XDG_CONFIG_HOME",
]
common = [helper, "--workspace", "{target.path}"]
terminal = [
    "rex", "--autostart=false", "run",
    "-c", "{target.path}", "--focus=false", "--shell=none", "--label", "Antigravity",
    "--env", "REMEOW_AGY_BINARY", "--env", "REMEOW_BINARY",
    "--env", "XDG_STATE_HOME", "--env", "XDG_CONFIG_HOME", "--",
]

settings = config(
    command_profiles = [
        command_profile(id = "agy-discover", purpose = "discover", target_kind = "workspace",
            argv = common + ["discover"], env_allow = environment),
        command_profile(id = "agy-launch", purpose = "launch", target_kind = "workspace",
            argv = common + ["launch", "--model", "{arg.model}", "--"] + terminal,
            env_allow = environment, parameters = {"model": "token"}),
        command_profile(id = "agy-focus", purpose = "focus", target_kind = "agy",
            argv = [helper, "focus", "{target.conversation}", "--transcript", "{target.transcript}"], env_allow = environment),
        command_profile(id = "agy-wake", purpose = "wake", target_kind = "agy",
            argv = [helper, "wake", "{target.conversation}", "{arg.delivery}"],
            env_allow = environment, parameters = {"delivery": "token"}),
    ],
    adapters = [
        adapter(id = "agy", module = "agy.star", review_delivery = False,
            agents = {"agy": {"provider": "agy", "models": models}},
            lifecycle = {"discover": "discover", "launch": "launch", "profiles": ["agy-discover", "agy-launch"],
                "focus_profile": "agy-focus", "focus_from_binding": True,
                "chat_wake_profile": "agy-wake", "review_wake_profile": "agy-wake", "wake_from_binding": True}),
    ],
)
