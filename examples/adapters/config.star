settings = config(
    command_profiles = [
        command_profile(
            id = "rex-send",
            purpose = "delivery",
            target_kind = "rex",
            argv = [
                "rex", "--autostart=false", "-S", "{target.server}",
                "send", "-s", "{target.session}", "-b", "{target.block}",
            ],
            env_allow = ["HOME"],
        ),
    ],
    adapters = [
        adapter(id = "rex", module = "rex.star", profiles = ["rex-send"]),
        adapter(id = "local-file", module = "file.star"),
    ],
)
