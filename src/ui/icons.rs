// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! A single optional glyph vocabulary. Every icon occupies one display cell
//! in a Nerd Font Mono terminal. Text labels remain available in all modes.

use std::path::Path;

use crate::{
    app::{App, Pane},
    vcs::display_path,
};

#[derive(Clone, Copy)]
pub(super) struct Icons(bool, bool);

impl Icons {
    pub(super) fn new(app: &App) -> Self {
        Self(
            app.settings.theme.nerd_fonts && !app.settings.theme.ascii_glyphs,
            app.settings.theme.ascii_glyphs,
        )
    }

    pub(super) fn prefix(self, glyph: &'static str) -> &'static str {
        if self.0 { glyph } else { "" }
    }

    pub(super) fn file(self, path: &Path) -> &'static str {
        if !self.0 {
            return "";
        }
        match path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "rs" => "󱘗 ",
            "py" | "pyi" => "󰌠 ",
            "go" => "󰟓 ",
            "js" | "mjs" | "cjs" | "jsx" => "󰌞 ",
            "ts" | "tsx" => "󰛦 ",
            "md" | "markdown" => "󰍔 ",
            "json" | "jsonc" => "󰘦 ",
            "toml" => " ",
            "yaml" | "yml" => " ",
            "lua" => "󰢱 ",
            "html" | "htm" => "󰌝 ",
            "css" | "scss" => "󰌜 ",
            "sh" | "bash" | "zsh" => " ",
            "c" | "h" => "󰙱 ",
            "cc" | "cpp" | "cxx" | "hpp" => "󰙲 ",
            "java" => "󰬷 ",
            "png" | "jpg" | "jpeg" | "svg" | "webp" => "󰈟 ",
            _ => "󰈔 ",
        }
    }

    pub(super) fn path(self, path: &Path) -> String {
        format!("{}{}", self.file(path), display_path(path))
    }

    pub(super) fn folder(self) -> &'static str {
        self.prefix("󰉋 ")
    }

    pub(super) fn branch(self) -> &'static str {
        self.prefix(" ")
    }

    pub(super) fn fold(self, folded: bool) -> &'static str {
        if self.1 {
            return if folded { ">" } else { "v" };
        }
        match (self.0, folded) {
            (true, true) => "󰅂",
            (true, false) => "󰅀",
            (false, true) => "▸",
            (false, false) => "▾",
        }
    }

    pub(super) fn review(self, mark: char) -> char {
        if self.1 && mark == '✓' {
            return 'v';
        }
        if !self.0 {
            return mark;
        }
        match mark {
            '✓' => '󰄬',
            '!' => '󰀪',
            '+' => '󰐕',
            '-' => '󰍴',
            'M' => '󰏫',
            _ => mark,
        }
    }

    pub(super) fn activity(self, activity: &str) -> &'static str {
        self.prefix(match activity {
            "idle" => "󰄬 ",
            "working" => "󰔟 ",
            "needs_attention" => "󰀪 ",
            "offline" => "󰖪 ",
            _ => "󰋗 ",
        })
    }

    pub(super) fn pane(self, pane: Pane) -> String {
        let glyph = match pane {
            Pane::Main => "󰈔 ",
            Pane::Sidebar => "󰉋 ",
            Pane::Context => "󰍉 ",
            Pane::Drawer => "󰘦 ",
        };
        format!("{}{}", self.prefix(glyph), pane.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

    #[test]
    fn icons_are_optional_and_use_one_source_cell() {
        let plain = Icons(false, false);
        let nerd = Icons(true, false);
        assert_eq!(plain.path(Path::new("src/main.rs")), "src/main.rs");
        assert_eq!(plain.review('✓'), '✓');
        for extension in [
            "rs", "py", "go", "js", "ts", "md", "json", "toml", "yaml", "lua", "html", "css", "sh",
            "c", "cpp", "java", "png", "unknown",
        ] {
            let path = format!("file.{extension}");
            assert_eq!(UnicodeWidthStr::width(nerd.file(Path::new(&path))), 2);
        }
        for symbol in ['✓', '!', '+', '-', 'M'] {
            assert_eq!(nerd.review(symbol).width(), Some(1));
        }
        for fold in [true, false] {
            assert_eq!(UnicodeWidthStr::width(nerd.fold(fold)), 1);
        }
        assert_eq!(nerd.path(Path::new("README.md")), "󰍔 README.md");
    }
}
