# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

helper = "remeow-copilot"
models = ["default"]
environment = [
    "HOME", "PATH", "TMPDIR", "COPILOT_HOME", "REMEOW_COPILOT_BINARY", "REMEOW_BINARY",
    "XDG_STATE_HOME", "XDG_CONFIG_HOME",
]
common = [helper, "--workspace", "{target.path}"]
terminal = [
    "rex", "--autostart=false", "-S", "/path/to/rex.sock", "run", "-s", "FULL_REX_SESSION_ID",
    "-c", "{target.path}", "--focus=false", "--shell=none", "--label", "Copilot",
    "--env", "COPILOT_HOME", "--env", "REMEOW_COPILOT_BINARY", "--env", "REMEOW_BINARY",
    "--env", "XDG_STATE_HOME", "--env", "XDG_CONFIG_HOME", "--",
]

settings = config(
    command_profiles = [
        command_profile(id = "copilot-discover", purpose = "discover", target_kind = "workspace",
            argv = common + ["discover"], env_allow = environment),
        command_profile(id = "copilot-launch", purpose = "launch", target_kind = "workspace",
            argv = common + ["launch", "--model", "{arg.model}", "--"] + terminal,
            env_allow = environment, parameters = {"model": "token"}),
    ],
    adapters = [
        adapter(id = "copilot", module = "copilot.star", review_delivery = False,
            agents = {"copilot": {"provider": "copilot", "models": models}},
            lifecycle = {"discover": "discover", "launch": "launch", "profiles": ["copilot-discover", "copilot-launch"]}),
    ],
)
