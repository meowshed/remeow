# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

settings = config(
    command_profiles = [
        command_profile(
            id = "local-clipboard",
            purpose = "delivery",
            target_kind = "clipboard",
            argv = ["pbcopy"],
        ),
    ],
    adapters = [
        adapter(id = "clipboard", module = "clipboard.star", profiles = ["local-clipboard"]),
    ],
)
