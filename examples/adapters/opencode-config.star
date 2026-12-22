# Use a trusted OpenCode server listening on loopback.
server = "http://127.0.0.1:4096"
helper = "remeow-opencode"
# Add your configured OpenCode provider/model IDs here.
models = ["default"]
environment = [
    "HOME", "PATH", "OPENCODE_PASSWORD", "OPENCODE_USERNAME",
    "REMEOW_OPENCODE_BINARY",
    "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME",
]
common = [helper, "--server", server, "--workspace", "{target.path}"]

settings = config(
    command_profiles = [
        command_profile(
            id = "opencode-discover", purpose = "discover", target_kind = "workspace",
            argv = common + ["discover"], env_allow = environment,
        ),
        command_profile(
            id = "opencode-launch", purpose = "launch", target_kind = "workspace",
            argv = common + ["launch", "--model", "{arg.model}"], env_allow = environment,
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
