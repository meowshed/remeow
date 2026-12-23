# Use a trusted OpenCode server listening on loopback.
server = "http://127.0.0.1:4096"
helper = "remeow-opencode"
# Add your configured OpenCode provider/model IDs here.
models = ["default"]
environment = [
    "HOME", "PATH", "TMPDIR", "OPENCODE_PASSWORD", "OPENCODE_USERNAME",
    "REMEOW_OPENCODE_PASSWORD_FILE", "REMEOW_OPENCODE_BINARY", "REMEOW_BINARY",
    "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME",
]
common = [helper, "--server", server, "--workspace", "{target.path}"]
# Select an existing local Rex session, or substitute another terminal launcher.
terminal = [
    "rex", "--autostart=false", "-S", "/path/to/rex.sock",
    "run", "-s", "FULL_REX_SESSION_ID", "-c", "{target.path}",
    "--focus=false", "--shell=none", "--label", "OpenCode",
    "--env", "REMEOW_OPENCODE_PASSWORD_FILE", "--env", "OPENCODE_USERNAME",
    "--env", "REMEOW_OPENCODE_BINARY", "--env", "REMEOW_BINARY",
    "--env", "XDG_STATE_HOME", "--env", "XDG_CONFIG_HOME",
    "--",
]

settings = config(
    command_profiles = [
        command_profile(
            id = "opencode-discover", purpose = "discover", target_kind = "workspace",
            argv = common + ["discover"], env_allow = environment,
        ),
        command_profile(
            id = "opencode-launch", purpose = "launch", target_kind = "workspace",
            argv = common + ["launch", "--model", "{arg.model}", "--"] + terminal, env_allow = environment,
            parameters = {"model": "token"},
        ),
    ],
    adapters = [
        adapter(
            id = "opencode", module = "opencode.star", review_delivery = False,
            agents = {"opencode": {"provider": "opencode", "models": models}},
            lifecycle = {
                "discover": "discover", "launch": "launch",
                "profiles": ["opencode-discover", "opencode-launch"],
            },
        ),
    ],
)
