# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0
# Palette sources and their licenses are recorded in README.md.

def variant(id, family, name, dark, bg, fg, muted, red, green, yellow, blue, purple, cyan, orange):
    background = [bg, "reset"]
    text = [fg, "reset"]
    subtle = [muted, "reset"]
    accent = [blue, "cyan"]
    added = [green, "green"]
    removed = [red, "red"]
    warning = [yellow, "yellow"]
    return theme_variant(id = id, family = family, name = name, dark = dark, palette = {
        "background": background,
        "text": text,
        "muted": subtle,
        "border": subtle,
        "active_border": accent,
        "modal_border": accent,
        "status": text,
        "diff_added": added,
        "diff_removed": removed,
        "risk": warning,
        "unread": accent,
        "diagnostic": warning,
        "disabled": subtle,
        "caret_foreground": background,
        "caret_background": text,
        "flash_foreground": background,
        "flash_background": warning,
        "syntax_keyword": [purple, "magenta"],
        "syntax_string": added,
        "syntax_comment": subtle,
        "syntax_constant": [orange, "yellow"],
        "syntax_type": [cyan, "cyan"],
        "syntax_function": accent,
        "syntax_heading": accent,
        "syntax_variable": text,
        "syntax_parameter": [orange, "yellow"],
        "syntax_property": [cyan, "cyan"],
        "syntax_namespace": warning,
        "syntax_operator": [purple, "magenta"],
        "syntax_macro": [purple, "magenta"],
    })

settings = config(themes = [
    variant("catppuccin-latte", "Catppuccin", "Latte", False, "#eff1f5", "#4c4f69", "#6a6d7a", "#d20f39", "#327d22", "#986114", "#1d63ee", "#8839ef", "#13797f", "#bc4a08"),
    variant("catppuccin-frappe", "Catppuccin", "Frapp\u00e9", True, "#303446", "#c6d0f5", "#969cb4", "#e78284", "#a6d189", "#e5c890", "#8caaee", "#ca9ee6", "#81c8be", "#ef9f76"),
    variant("catppuccin-macchiato", "Catppuccin", "Macchiato", True, "#24273a", "#cad3f5", "#888ea8", "#ed8796", "#a6da95", "#eed49f", "#8aadf4", "#c6a0f6", "#8bd5ca", "#f5a97f"),
    variant("catppuccin-mocha", "Catppuccin", "Mocha", True, "#1e1e2e", "#cdd6f4", "#82869e", "#f38ba8", "#a6e3a1", "#f9e2af", "#89b4fa", "#cba6f7", "#94e2d5", "#fab387"),
    variant("tokyonight-night", "Tokyo Night", "Night", True, "#1a1b26", "#c0caf5", "#7b82a3", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#ff9e64"),
    variant("tokyonight-storm", "Tokyo Night", "Storm", True, "#24283b", "#c0caf5", "#898fac", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#ff9e64"),
    variant("tokyonight-moon", "Tokyo Night", "Moon", True, "#222436", "#c8d3f5", "#8189b7", "#ff757f", "#c3e88d", "#ffc777", "#82aaff", "#c099ff", "#86e1fc", "#ff966c"),
    variant("tokyonight-day", "Tokyo Night", "Day", False, "#e1e2e7", "#3760bf", "#536297", "#bf214f", "#526d35", "#7d6037", "#2463b8", "#7e46c8", "#006c91", "#9c5100"),
    variant("gruvbox-dark-soft", "Gruvbox", "Dark Soft", True, "#32302f", "#ebdbb2", "#a89984", "#fc6857", "#b8bb26", "#fabd2f", "#83a598", "#d3869b", "#8ec07c", "#fe8019"),
    variant("gruvbox-dark-medium", "Gruvbox", "Dark Medium", True, "#282828", "#ebdbb2", "#a89984", "#fb5440", "#b8bb26", "#fabd2f", "#83a598", "#d3869b", "#8ec07c", "#fe8019"),
    variant("gruvbox-dark-hard", "Gruvbox", "Dark Hard", True, "#1d2021", "#ebdbb2", "#a89984", "#fb4934", "#b8bb26", "#fabd2f", "#83a598", "#d3869b", "#8ec07c", "#fe8019"),
    variant("gruvbox-light-soft", "Gruvbox", "Light Soft", False, "#f2e5bc", "#3c3836", "#70645a", "#9d0006", "#6d680d", "#8d5c10", "#076678", "#8f3f71", "#3d7151", "#af3a03"),
    variant("gruvbox-light-medium", "Gruvbox", "Light Medium", False, "#fbf1c7", "#3c3836", "#776b60", "#9d0006", "#746f0d", "#966211", "#076678", "#8f3f71", "#417956", "#af3a03"),
    variant("gruvbox-light-hard", "Gruvbox", "Light Hard", False, "#f9f5d7", "#3c3836", "#7a6d62", "#9d0006", "#77720e", "#9a6411", "#076678", "#8f3f71", "#427b58", "#af3a03"),
    variant("rose-pine-main", "Rose Pine", "Main", True, "#191724", "#e0def4", "#908caa", "#eb6f92", "#95b1ac", "#f6c177", "#5089a0", "#c4a7e7", "#9ccfd8", "#ebbcba"),
    variant("rose-pine-moon", "Rose Pine", "Moon", True, "#232136", "#e0def4", "#908caa", "#eb6f92", "#95b1ac", "#f6c177", "#4693b3", "#c4a7e7", "#9ccfd8", "#ea9a97"),
    variant("rose-pine-dawn", "Rose Pine", "Dawn", False, "#faf4ed", "#464261", "#716d89", "#a45a6f", "#597570", "#986622", "#286983", "#7a6890", "#467881", "#9d5f5c"),
    variant("nord", "Nord", "Nord", True, "#2e3440", "#d8dee9", "#979da9", "#cf888f", "#a3be8c", "#ebcb8b", "#81a1c1", "#b690af", "#88c0d0", "#d18b74"),
    variant("dracula", "Dracula", "Dracula", True, "#282a36", "#f8f8f2", "#8390b7", "#ff5555", "#50fa7b", "#f1fa8c", "#8be9fd", "#bd93f9", "#8be9fd", "#ffb86c"),
    variant("dracula-soft", "Dracula", "Soft", True, "#282a36", "#f6f6f4", "#8d919b", "#ee6666", "#62e884", "#e7ee98", "#97e1f1", "#bf9eee", "#97e1f1", "#ffb86c"),
    variant("one-dark-dark", "One Dark", "Dark", True, "#282c34", "#abb2bf", "#8d939f", "#e96b75", "#98c379", "#e5c07b", "#61afef", "#c678dd", "#56b6c2", "#d19a66"),
    variant("one-dark-darker", "One Dark", "Darker", True, "#1f2329", "#a0a8b7", "#838a96", "#e65a66", "#8ebd6b", "#e2b86b", "#4fa6ed", "#bf68d9", "#48b0bd", "#cc9057"),
    variant("one-dark-cool", "One Dark", "Cool", True, "#242b38", "#a5b0c5", "#8792a7", "#ef646f", "#97ca72", "#ebc275", "#5ab0f6", "#ca72e4", "#4dbdcb", "#d99a5e"),
    variant("one-dark-deep", "One Dark", "Deep", True, "#1a212e", "#93a4c3", "#7989a5", "#f65866", "#8bcd5b", "#efbd5d", "#41a7fc", "#c75ae8", "#34bfd0", "#dd9046"),
    variant("one-dark-warm", "One Dark", "Warm", True, "#2c2d30", "#b1b4b9", "#929498", "#e2717b", "#99bc80", "#dfbe81", "#68aee8", "#c27fd7", "#5fafb9", "#c99a6e"),
    variant("one-dark-warmer", "One Dark", "Warmer", True, "#232326", "#a7aab0", "#898a8e", "#df626d", "#8fb573", "#dbb671", "#57a5e5", "#bb70d2", "#51a8b3", "#c49060"),
    variant("one-dark-light", "One Dark", "Light", False, "#fafafa", "#383a42", "#727377", "#c44a3f", "#40813f", "#986801", "#3a6ddc", "#a626a4", "#017baf", "#9a6a01"),
    variant("solarized-dark", "Solarized", "Dark", True, "#002b36", "#839496", "#809196", "#e56563", "#859900", "#b58900", "#3794d6", "#8488cd", "#2aa198", "#d67147"),
    variant("solarized-light", "Solarized", "Light", False, "#fdf6e3", "#5f747b", "#687272", "#d5302e", "#687700", "#8f6c00", "#2076b2", "#666ab8", "#217e77", "#c34815"),
])
