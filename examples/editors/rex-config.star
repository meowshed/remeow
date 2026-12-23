# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

settings = config(
    command_profiles = [
        command_profile(
            id = "rex-editor-tab",
            purpose = "editor",
            target_kind = "source",
            parameters = {"position": "token"},
            argv = [
                "rex", "--autostart=false", "window", "new", "Editor",
                "--focus=false", "--shell=none", "-c", "{target.worktree}",
                "--", "nvim", "{arg.position}", "{target.path}",
            ],
            env_allow = ["HOME", "REX_BLOCK", "PATH"],
        ),
    ],
    editor = editor(module = "rex-editor.star", profiles = ["rex-editor-tab"]),
)
