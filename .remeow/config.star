# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

settings = config(
    theme = theme(nerd_fonts = True),
    language_servers = [
        language_server(
            id = "rust-analyzer",
            argv = ["rust-analyzer"],
            filetypes = ["rust"],
            root_markers = ["Cargo.toml"],
            workspace_opt_in = ["."],
            env_allow = [
                "PATH",
                "HOME",
                "USERPROFILE",
                "CARGO_HOME",
                "RUSTUP_HOME",
                "RUSTUP_TOOLCHAIN",
                "TMPDIR",
                "TMP",
                "TEMP",
                "SystemRoot",
            ],
        ),
    ],
)
