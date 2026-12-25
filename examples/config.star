# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

settings = config(
    version = 1,
    theme = theme(
        nerd_fonts = False,
        border_style = "rounded",
        colors = {
            "text": "reset",
            "muted": "gray",
            "accent": ["#82C8FF", "cyan"],
            "float_border": link("accent"),
            "selection": mix("background", "accent", 30, fallback = "reverse"),
        },
    ),
    keymap = keymap(
        leader = "Space",
        hint_delay_ms = 250,
        bindings = {"<Leader> r": "reload_config"},
    ),
    mouse_capture = False,
    mouse_scroll_lines = 3,
    storage = storage(file_bytes = 8 * 1024 * 1024, retained_snapshots = 64),
    language_servers = [
        language_server(
            id = "rust-analyzer",
            argv = ["rust-analyzer"],
            filetypes = ["rust"],
            globs = ["**/*.rs"],
            root_markers = ["Cargo.toml", ".git"],
            priority = 10,
            initialization_options = {"checkOnSave": True},
            settings = {"cargo": {"allFeatures": True}},
            env_allow = ["PATH"],
            workspace_opt_in = [],
        ),
    ],
    # Configuration registers this example. See adapters/config.star to run it.
    adapters = [
        adapter(id = "review", module = "adapters/file.star"),
    ],
)
