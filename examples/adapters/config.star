# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

settings = config(
    command_profiles = [
        command_profile(
            id = "rex-focus",
            purpose = "focus",
            target_kind = "rex",
            argv = [
                "rex-focus.sh", "{target.server}", "{target.session}",
                "{target.window}", "{target.block}",
            ],
            env_allow = ["HOME", "PATH"],
        ),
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
        adapter(
            id = "rex",
            module = "rex.star",
            profiles = ["rex-send"],
            lifecycle = {"focus_profile": "rex-focus"},
        ),
        adapter(id = "local-file", module = "file.star"),
    ],
)
