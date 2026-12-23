# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

def sapling_read(name, arguments, parameters = {}, allow_no_match = False):
    return command_profile(
        id = "sapling-" + name,
        purpose = "vcs_read",
        target_kind = "vcs",
        argv = ["sl", "--noninteractive", "--config", "blackbox.enable=false", "--config", "extensions.blackbox=!"] + arguments,
        env_set = {"HGPLAIN": "1", "SL_CONFIG_PATH": "/dev/null", "HGRCPATH": "/dev/null"},
        parameters = parameters,
        allow_no_match = allow_no_match,
    )

settings = config(
    command_profiles = [
        sapling_read("probe", ["version", "--quiet"]),
        sapling_read("parents", ["parents", "-Tjson"]),
        sapling_read("revision", ["log", "-r", "{arg.revset}", "-l", "2", "-Tjson"], {"revset": "text"}),
        sapling_read("inventory", ["status", "-A", "--copies", "-Tjson"]),
        sapling_read("comparison", ["status", "--modified", "--added", "--removed", "--deleted", "--unknown", "--ignored", "--copies", "--rev", "{arg.revision}", "-Tjson"], {"revision": "token"}),
        sapling_read("file-info", ["files", "--verbose", "-r", "{arg.revision}", "-Tjson", "--", "{arg.path}"], {"revision": "token", "path": "text"}, True),
        sapling_read("file", ["cat", "-r", "{arg.revision}", "--", "{arg.path}"], {"revision": "token", "path": "text"}),
    ],
    backends = [
        backend(
            id = "sapling",
            marker = ".sl",
            module = "sapling.star",
            profiles = ["sapling-probe", "sapling-parents", "sapling-revision", "sapling-inventory", "sapling-comparison", "sapling-file-info", "sapling-file"],
            auto_discover = True,
            absent_metadata = ["config", "sparse", "sparse-temporary-includes", "eden", "merge/state", "merge/state2"],
        ),
    ],
)
