# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

helper = "remeow-pi"
models = ["default"]
environment = [
    "HOME", "PATH", "TMPDIR", "PI_CODING_AGENT_DIR", "PI_CODING_AGENT_SESSION_DIR",
    "REMEOW_PI_BINARY", "REMEOW_BINARY", "XDG_STATE_HOME", "XDG_CONFIG_HOME",
]
common = [helper, "--workspace", "{target.path}"]
terminal = [
    "rex", "--autostart=false", "-S", "/path/to/rex.sock", "run", "-s", "FULL_REX_SESSION_ID",
    "-c", "{target.path}", "--focus=false", "--shell=none", "--label", "Pi",
    "--env", "XDG_STATE_HOME", "--env", "XDG_CONFIG_HOME", "--env", "REMEOW_PI_BINARY",
    "--env", "REMEOW_BINARY", "--",
]

settings = config(
    command_profiles = [
        command_profile(id = "pi-discover", purpose = "discover", target_kind = "workspace",
            argv = common + ["discover"], env_allow = environment),
        command_profile(id = "pi-launch", purpose = "launch", target_kind = "workspace",
            argv = common + ["launch", "--model", "{arg.model}", "--"] + terminal,
            env_allow = environment, parameters = {"model": "token"}),
        command_profile(id = "pi-wake", purpose = "wake", target_kind = "pi",
            argv = [helper, "--agent-dir", "{target.agent_dir}", "--session-dir", "{target.session_dir}",
                "wake", "{target.session}", "{arg.delivery}"],
            env_allow = environment, parameters = {"delivery": "token"}),
    ],
    adapters = [
        adapter(id = "pi", module = "pi.star", review_delivery = False,
            agents = {"pi": {"provider": "pi", "models": models}},
            lifecycle = {"discover": "discover", "launch": "launch", "profiles": ["pi-discover", "pi-launch"],
                "chat_wake_profile": "pi-wake", "review_wake_profile": "pi-wake", "wake_from_binding": True}),
    ],
)
