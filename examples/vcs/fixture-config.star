settings = config(
    command_profiles = [
        command_profile(
            id = "fixture-vcs",
            purpose = "vcs_read",
            target_kind = "vcs",
            argv = ["fixture-vcs", "{arg.operation}", "{arg.first}", "{arg.second}"],
            parameters = {"operation": "token", "first": "text", "second": "text"},
        ),
    ],
    backends = [
        backend(id = "fixture", marker = ".fixture", module = "fixture.star", profiles = ["fixture-vcs"], auto_discover = True),
    ],
)
