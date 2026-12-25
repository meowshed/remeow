// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
};

use anyhow::{Result, bail, ensure};
use ratatui::{style::Color, symbols::border};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::keys::KeymapPatch;
use crate::{store::Retention, vcs::snapshot::CaptureLimits};

pub const SCHEMA_VERSION: i32 = 1;

#[derive(Clone, Debug)]
pub(super) struct Layer {
    pub theme: Option<ThemePatch>,
    pub themes: Vec<Declaration<ThemeVariant>>,
    pub storage: Option<StoragePatch>,
    pub risk: Option<RiskPatch>,
    pub reading: Option<ReadingPatch>,
    pub todo_markers: Option<Vec<String>>,
    pub keymap: Option<KeymapPatch>,
    pub mouse_capture: Option<bool>,
    pub mouse_scroll_lines: Option<u8>,
    pub language_servers: Vec<Declaration<LanguageServer>>,
    pub command_profiles: Vec<Declaration<CommandProfile>>,
    pub adapters: Vec<Declaration<Adapter>>,
    pub agent_defaults: Option<AgentDefaults>,
    pub editor: Option<EditorAdapter>,
    pub backends: Vec<Declaration<Backend>>,
    pub dashboard: Option<super::dashboard::DashboardPatch>,
    pub dashboard_widgets: Vec<Declaration<super::dashboard::Widget>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct ReadingPatch {
    pub wrap: Option<bool>,
    pub intraline: Option<bool>,
    pub semantic_tokens: Option<bool>,
    pub relative_numbers: Option<bool>,
    pub position: Option<bool>,
    pub scrolloff: Option<u16>,
    pub sidescrolloff: Option<u16>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ReadingPreferences {
    pub wrap: bool,
    pub intraline: bool,
    pub semantic_tokens: bool,
    pub relative_numbers: bool,
    pub position: bool,
    pub scrolloff: u16,
    pub sidescrolloff: u16,
}

impl Default for ReadingPreferences {
    fn default() -> Self {
        Self {
            wrap: false,
            intraline: true,
            semantic_tokens: true,
            relative_numbers: false,
            position: true,
            scrolloff: 2,
            sidescrolloff: 4,
        }
    }
}

impl ReadingPatch {
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            self.scrolloff.is_none_or(|value| value <= 100),
            "reading scrolloff must be between 0 and 100"
        );
        ensure!(
            self.sidescrolloff.is_none_or(|value| value <= 100),
            "reading sidescrolloff must be between 0 and 100"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RiskPatch {
    pub disabled: Option<std::collections::BTreeSet<crate::review::risk::Rule>>,
    pub summary_hunks: Option<usize>,
    pub assertion_drop_min: Option<usize>,
}

impl RiskPatch {
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            self.summary_hunks.is_none_or(|count| count <= 300_000),
            "risk summary_hunks must be between 0 and 300000"
        );
        ensure!(
            self.assertion_drop_min
                .is_none_or(|count| (1..=100).contains(&count)),
            "risk assertion_drop_min must be between 1 and 100"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
pub struct Storage {
    pub capture: CaptureLimits,
    pub retention: Retention,
    pub scope: crate::vcs::checkpoint::CaptureScope,
    pub observe_editor: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StoragePatch {
    pub include: Option<Vec<String>>,
    pub exclude: Option<Vec<String>>,
    pub observe_editor: Option<bool>,
    pub file_bytes: Option<u64>,
    pub capture_bytes: Option<u64>,
    pub capture_paths: Option<usize>,
    pub retained_snapshots: Option<u32>,
    pub manifest_rows: Option<u32>,
    pub blob_bytes: Option<u64>,
}

impl StoragePatch {
    pub(super) fn validate(&self) -> Result<()> {
        crate::vcs::checkpoint::CaptureScope {
            include: self.include.clone().unwrap_or_default(),
            exclude: self.exclude.clone().unwrap_or_default(),
        }
        .validate()?;
        ensure!(
            self.file_bytes != Some(0)
                && self.capture_bytes != Some(0)
                && self.capture_paths != Some(0),
            "storage capture limits must be positive"
        );
        Ok(())
    }

    pub(super) fn apply(&self, storage: &mut Storage) {
        if let Some(observe) = self.observe_editor {
            storage.observe_editor = observe;
        }
        if let Some(paths) = &self.include {
            storage.scope.include.clone_from(paths);
        }
        if let Some(paths) = &self.exclude {
            storage.scope.exclude.clone_from(paths);
        }
        let limits = &mut storage.capture;
        limits.file_bytes = self.file_bytes.unwrap_or(limits.file_bytes);
        limits.total_bytes = self.capture_bytes.unwrap_or(limits.total_bytes);
        limits.paths = self.capture_paths.unwrap_or(limits.paths);
        let budget = &mut storage.retention;
        budget.snapshots = self.retained_snapshots.unwrap_or(budget.snapshots);
        budget.manifest_rows = self.manifest_rows.unwrap_or(budget.manifest_rows);
        budget.blob_bytes = self.blob_bytes.unwrap_or(budget.blob_bytes);
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct ThemePatch {
    pub scheme: Option<String>,
    pub nerd_fonts: Option<bool>,
    pub border_style: Option<BorderStyle>,
    pub text: Option<ColorChoice>,
    pub muted: Option<ColorChoice>,
    pub border: Option<ColorChoice>,
    pub active_border: Option<ColorChoice>,
    pub modal_border: Option<ColorChoice>,
    pub status: Option<ColorChoice>,
    pub diff_added: Option<ColorChoice>,
    pub diff_removed: Option<ColorChoice>,
    pub preset: Option<ThemePreset>,
    pub color_mode: Option<ColorMode>,
    pub color_depth: Option<ColorDepth>,
    pub ascii_glyphs: Option<bool>,
    pub background: Option<ColorChoice>,
    pub caret_foreground: Option<ColorChoice>,
    pub caret_background: Option<ColorChoice>,
    pub flash_foreground: Option<ColorChoice>,
    pub flash_background: Option<ColorChoice>,
    pub risk: Option<ColorChoice>,
    pub unread: Option<ColorChoice>,
    pub diagnostic: Option<ColorChoice>,
    pub disabled: Option<ColorChoice>,
    pub syntax_keyword: Option<ColorChoice>,
    pub syntax_string: Option<ColorChoice>,
    pub syntax_comment: Option<ColorChoice>,
    pub syntax_constant: Option<ColorChoice>,
    pub syntax_type: Option<ColorChoice>,
    pub syntax_function: Option<ColorChoice>,
    pub syntax_heading: Option<ColorChoice>,
    pub syntax_variable: Option<ColorChoice>,
    pub syntax_parameter: Option<ColorChoice>,
    pub syntax_property: Option<ColorChoice>,
    pub syntax_namespace: Option<ColorChoice>,
    pub syntax_operator: Option<ColorChoice>,
    pub syntax_macro: Option<ColorChoice>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub(super) enum ColorChoice {
    Single(String),
    WithFallback([String; 2]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ThemeColor {
    pub color: Color,
    pub fallback: Color,
}

impl ThemeColor {
    const fn plain(color: Color) -> Self {
        Self {
            color,
            fallback: color,
        }
    }

    pub fn resolve(self, rgb: bool) -> Color {
        if matches!(self.color, Color::Rgb(..)) && !rgb {
            self.fallback
        } else {
            self.color
        }
    }
}

impl ColorChoice {
    fn resolve(&self) -> Result<ThemeColor> {
        match self {
            Self::Single(name) => {
                let color = parse_color(name)?;
                let fallback = if matches!(color, Color::Rgb(..)) {
                    Color::Reset
                } else {
                    color
                };
                Ok(ThemeColor { color, fallback })
            }
            Self::WithFallback([name, fallback]) => {
                let color = parse_color(name)?;
                let fallback = parse_color(fallback)?;
                ensure!(
                    !matches!(fallback, Color::Rgb(..)),
                    "theme fallback must use an ANSI color or reset"
                );
                Ok(ThemeColor { color, fallback })
            }
        }
    }
}

fn parse_color(name: &str) -> Result<Color> {
    name.parse()
        .map_err(|_| anyhow::anyhow!("unknown terminal color {name:?}"))
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BorderPreset {
    #[default]
    Rounded,
    Single,
    Double,
    Bold,
    Ascii,
    Hidden,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BorderGlyphs {
    top_left: String,
    top_right: String,
    bottom_left: String,
    bottom_right: String,
    horizontal_top: String,
    horizontal_bottom: String,
    vertical_left: String,
    vertical_right: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum BorderStyle {
    Preset(BorderPreset),
    Custom(BorderGlyphs),
}

impl Default for BorderStyle {
    fn default() -> Self {
        Self::Preset(BorderPreset::Rounded)
    }
}

impl BorderStyle {
    pub(super) fn validate(&self) -> Result<()> {
        if let Self::Custom(glyphs) = self {
            for (name, value) in [
                ("top_left", &glyphs.top_left),
                ("top_right", &glyphs.top_right),
                ("bottom_left", &glyphs.bottom_left),
                ("bottom_right", &glyphs.bottom_right),
                ("horizontal_top", &glyphs.horizontal_top),
                ("horizontal_bottom", &glyphs.horizontal_bottom),
                ("vertical_left", &glyphs.vertical_left),
                ("vertical_right", &glyphs.vertical_right),
            ] {
                ensure!(
                    value.graphemes(true).count() == 1
                        && value.width() == 1
                        && !value.chars().any(char::is_control),
                    "theme border_style {name} must be a single terminal-cell grapheme"
                );
            }
        }
        Ok(())
    }

    pub(crate) fn symbols(&self) -> border::Set<'_> {
        match self {
            Self::Preset(preset) => match preset {
                BorderPreset::Rounded => border::ROUNDED,
                BorderPreset::Single => border::PLAIN,
                BorderPreset::Double => border::DOUBLE,
                BorderPreset::Bold => border::THICK,
                BorderPreset::Hidden => border::EMPTY,
                BorderPreset::Ascii => border::Set {
                    top_left: "+",
                    top_right: "+",
                    bottom_left: "+",
                    bottom_right: "+",
                    vertical_left: "|",
                    vertical_right: "|",
                    horizontal_top: "-",
                    horizontal_bottom: "-",
                },
            },
            Self::Custom(glyphs) => border::Set {
                top_left: &glyphs.top_left,
                top_right: &glyphs.top_right,
                bottom_left: &glyphs.bottom_left,
                bottom_right: &glyphs.bottom_right,
                vertical_left: &glyphs.vertical_left,
                vertical_right: &glyphs.vertical_right,
                horizontal_top: &glyphs.horizontal_top,
                horizontal_bottom: &glyphs.horizontal_bottom,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreset {
    #[default]
    Adaptive,
    Dark,
    Light,
    HighContrast,
    Monochrome,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorMode {
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorDepth {
    #[default]
    Auto,
    Ansi16,
    Ansi256,
    Truecolor,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Theme {
    pub scheme: Option<String>,
    pub syntax_keyword: Option<ThemeColor>,
    pub syntax_string: Option<ThemeColor>,
    pub syntax_comment: Option<ThemeColor>,
    pub syntax_constant: Option<ThemeColor>,
    pub syntax_type: Option<ThemeColor>,
    pub syntax_function: Option<ThemeColor>,
    pub syntax_heading: Option<ThemeColor>,
    pub syntax_variable: Option<ThemeColor>,
    pub syntax_parameter: Option<ThemeColor>,
    pub syntax_property: Option<ThemeColor>,
    pub syntax_namespace: Option<ThemeColor>,
    pub syntax_operator: Option<ThemeColor>,
    pub syntax_macro: Option<ThemeColor>,
    pub nerd_fonts: bool,
    pub border_style: BorderStyle,
    pub text: ThemeColor,
    pub muted: ThemeColor,
    pub border: ThemeColor,
    pub active_border: ThemeColor,
    pub modal_border: ThemeColor,
    pub status: ThemeColor,
    pub diff_added: ThemeColor,
    pub diff_removed: ThemeColor,
    pub preset: ThemePreset,
    pub color_mode: ColorMode,
    pub color_depth: ColorDepth,
    pub ascii_glyphs: bool,
    pub background: ThemeColor,
    pub caret_foreground: ThemeColor,
    pub caret_background: ThemeColor,
    pub flash_foreground: ThemeColor,
    pub flash_background: ThemeColor,
    pub risk: ThemeColor,
    pub unread: ThemeColor,
    pub diagnostic: ThemeColor,
    pub disabled: ThemeColor,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            scheme: None,
            syntax_keyword: None,
            syntax_string: None,
            syntax_comment: None,
            syntax_constant: None,
            syntax_type: None,
            syntax_function: None,
            syntax_heading: None,
            syntax_variable: None,
            syntax_parameter: None,
            syntax_property: None,
            syntax_namespace: None,
            syntax_operator: None,
            syntax_macro: None,
            nerd_fonts: false,
            border_style: BorderStyle::default(),
            text: ThemeColor::plain(Color::Reset),
            muted: ThemeColor::plain(Color::DarkGray),
            border: ThemeColor::plain(Color::Reset),
            active_border: ThemeColor::plain(Color::Cyan),
            modal_border: ThemeColor::plain(Color::Cyan),
            status: ThemeColor::plain(Color::Reset),
            diff_added: ThemeColor::plain(Color::Green),
            diff_removed: ThemeColor::plain(Color::Red),
            preset: ThemePreset::Adaptive,
            color_mode: ColorMode::Auto,
            color_depth: ColorDepth::Auto,
            ascii_glyphs: false,
            background: ThemeColor::plain(Color::Reset),
            caret_foreground: ThemeColor::plain(Color::Reset),
            caret_background: ThemeColor::plain(Color::Reset),
            flash_foreground: ThemeColor::plain(Color::Reset),
            flash_background: ThemeColor::plain(Color::Reset),
            risk: ThemeColor::plain(Color::Yellow),
            unread: ThemeColor::plain(Color::Cyan),
            diagnostic: ThemeColor::plain(Color::Yellow),
            disabled: ThemeColor::plain(Color::DarkGray),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeVariant {
    pub family: String,
    pub name: String,
    pub dark: bool,
    palette: ThemePatch,
}

impl ThemeVariant {
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            [&self.family, &self.name]
                .iter()
                .all(|value| !value.trim().is_empty()
                    && value.len() <= 100
                    && !value.chars().any(char::is_control)),
            "theme variant names must be printable and nonempty"
        );
        let palette = &self.palette;
        ensure!(
            palette.scheme.is_none()
                && palette.preset.is_none()
                && palette.nerd_fonts.is_none()
                && palette.border_style.is_none()
                && palette.color_mode.is_none()
                && palette.color_depth.is_none()
                && palette.ascii_glyphs.is_none(),
            "theme variant palette accepts color roles only"
        );
        for (_, value) in palette.values() {
            value?;
        }
        Ok(())
    }

    pub(super) fn apply(&self, theme: &mut Theme, id: &str) -> Result<()> {
        theme.apply_preset(if self.dark {
            ThemePreset::Dark
        } else {
            ThemePreset::Light
        });
        self.palette.apply(theme)?;
        theme.scheme = Some(id.to_owned());
        Ok(())
    }
}

impl Theme {
    pub fn colors_enabled(&self, no_color: bool, dumb_terminal: bool) -> bool {
        match self.color_mode {
            ColorMode::Always => true,
            ColorMode::Never => false,
            ColorMode::Auto => {
                !no_color && !dumb_terminal && self.preset != ThemePreset::Monochrome
            }
        }
    }

    pub(crate) fn apply_preset(&mut self, preset: ThemePreset) {
        let mut next = Self {
            preset,
            ..Self::default()
        };
        let rgb = |value: u32, fallback| ThemeColor {
            color: Color::Rgb((value >> 16) as u8, (value >> 8) as u8, value as u8),
            fallback,
        };
        let palette = match preset {
            ThemePreset::Adaptive | ThemePreset::Monochrome => None,
            ThemePreset::Dark => Some([
                0x101419, 0xE6EDF3, 0x9CAAB8, 0x8DD7FF, 0x90E0AA, 0xFF9B9B, 0xFFD166,
            ]),
            ThemePreset::Light => Some([
                0xFAFAFA, 0x1A1D23, 0x505B66, 0x075985, 0x166534, 0x991B1B, 0x854D0E,
            ]),
            ThemePreset::HighContrast => Some([
                0x000000, 0xFFFFFF, 0xD4D4D4, 0x00FFFF, 0x00FF00, 0xFF8080, 0xFFFF00,
            ]),
        };
        if let Some([background, text, muted, active, added, removed, risk]) = palette {
            next.background = rgb(background, Color::Reset);
            next.text = rgb(text, Color::Reset);
            next.muted = rgb(muted, Color::Reset);
            next.border = next.muted;
            next.active_border = rgb(active, Color::Cyan);
            next.modal_border = next.active_border;
            next.status = next.text;
            next.diff_added = rgb(added, Color::Green);
            next.diff_removed = rgb(removed, Color::Red);
            next.risk = rgb(risk, Color::Yellow);
            next.diagnostic = next.risk;
            next.unread = next.active_border;
            next.disabled = next.muted;
        }
        next.nerd_fonts = self.nerd_fonts;
        next.ascii_glyphs = self.ascii_glyphs;
        next.border_style = self.border_style.clone();
        next.color_mode = self.color_mode;
        next.color_depth = self.color_depth;
        *self = next;
    }
}

impl ThemePatch {
    pub(super) fn values(&self) -> impl Iterator<Item = (&'static str, Result<ThemeColor>)> + '_ {
        [
            ("text", &self.text),
            ("muted", &self.muted),
            ("border", &self.border),
            ("active_border", &self.active_border),
            ("modal_border", &self.modal_border),
            ("status", &self.status),
            ("diff_added", &self.diff_added),
            ("diff_removed", &self.diff_removed),
            ("background", &self.background),
            ("caret_foreground", &self.caret_foreground),
            ("caret_background", &self.caret_background),
            ("flash_foreground", &self.flash_foreground),
            ("flash_background", &self.flash_background),
            ("risk", &self.risk),
            ("unread", &self.unread),
            ("diagnostic", &self.diagnostic),
            ("disabled", &self.disabled),
            ("syntax_keyword", &self.syntax_keyword),
            ("syntax_string", &self.syntax_string),
            ("syntax_comment", &self.syntax_comment),
            ("syntax_constant", &self.syntax_constant),
            ("syntax_type", &self.syntax_type),
            ("syntax_function", &self.syntax_function),
            ("syntax_heading", &self.syntax_heading),
            ("syntax_variable", &self.syntax_variable),
            ("syntax_parameter", &self.syntax_parameter),
            ("syntax_property", &self.syntax_property),
            ("syntax_namespace", &self.syntax_namespace),
            ("syntax_operator", &self.syntax_operator),
            ("syntax_macro", &self.syntax_macro),
        ]
        .into_iter()
        .filter_map(|(name, choice)| choice.as_ref().map(|choice| (name, choice.resolve())))
    }

    pub(super) fn apply(&self, theme: &mut Theme) -> Result<()> {
        if let Some(preset) = self.preset {
            theme.apply_preset(preset);
        }
        if let Some(color_mode) = self.color_mode {
            theme.color_mode = color_mode;
        }
        if let Some(color_depth) = self.color_depth {
            theme.color_depth = color_depth;
        }
        if let Some(ascii) = self.ascii_glyphs {
            theme.ascii_glyphs = ascii;
        }
        if let Some(enabled) = self.nerd_fonts {
            theme.nerd_fonts = enabled;
        }
        if let Some(border_style) = &self.border_style {
            border_style.validate()?;
            theme.border_style = border_style.clone();
        }
        for (target, value) in [
            (&mut theme.text, &self.text),
            (&mut theme.muted, &self.muted),
            (&mut theme.border, &self.border),
            (&mut theme.active_border, &self.active_border),
            (&mut theme.modal_border, &self.modal_border),
            (&mut theme.status, &self.status),
            (&mut theme.diff_added, &self.diff_added),
            (&mut theme.diff_removed, &self.diff_removed),
            (&mut theme.background, &self.background),
            (&mut theme.caret_foreground, &self.caret_foreground),
            (&mut theme.caret_background, &self.caret_background),
            (&mut theme.flash_foreground, &self.flash_foreground),
            (&mut theme.flash_background, &self.flash_background),
            (&mut theme.risk, &self.risk),
            (&mut theme.unread, &self.unread),
            (&mut theme.diagnostic, &self.diagnostic),
            (&mut theme.disabled, &self.disabled),
        ] {
            if let Some(value) = value {
                *target = value.resolve()?;
            }
        }
        if let Some(value) = &self.syntax_keyword {
            theme.syntax_keyword = Some(value.resolve()?);
        }
        if let Some(value) = &self.syntax_string {
            theme.syntax_string = Some(value.resolve()?);
        }
        if let Some(value) = &self.syntax_comment {
            theme.syntax_comment = Some(value.resolve()?);
        }
        if let Some(value) = &self.syntax_constant {
            theme.syntax_constant = Some(value.resolve()?);
        }
        if let Some(value) = &self.syntax_type {
            theme.syntax_type = Some(value.resolve()?);
        }
        if let Some(value) = &self.syntax_function {
            theme.syntax_function = Some(value.resolve()?);
        }
        if let Some(value) = &self.syntax_heading {
            theme.syntax_heading = Some(value.resolve()?);
        }
        if let Some(value) = &self.syntax_variable {
            theme.syntax_variable = Some(value.resolve()?);
        }
        if let Some(value) = &self.syntax_parameter {
            theme.syntax_parameter = Some(value.resolve()?);
        }
        if let Some(value) = &self.syntax_property {
            theme.syntax_property = Some(value.resolve()?);
        }
        if let Some(value) = &self.syntax_namespace {
            theme.syntax_namespace = Some(value.resolve()?);
        }
        if let Some(value) = &self.syntax_operator {
            theme.syntax_operator = Some(value.resolve()?);
        }
        if let Some(value) = &self.syntax_macro {
            theme.syntax_macro = Some(value.resolve()?);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mouse {
    pub capture: bool,
    pub scroll_lines: u8,
}

impl Default for Mouse {
    fn default() -> Self {
        Self {
            capture: false,
            scroll_lines: 3,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LanguageServer {
    pub argv: Vec<String>,
    #[serde(default)]
    pub filetypes: Vec<String>,
    #[serde(default)]
    pub globs: Vec<String>,
    #[serde(default)]
    pub root_markers: Vec<String>,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub initialization_options: Value,
    #[serde(default)]
    pub settings: Value,
    #[serde(default)]
    pub env_allow: Vec<String>,
    /// Roots eligible for a separately authorized server launch.
    #[serde(default)]
    pub workspace_opt_in: Vec<PathBuf>,
}

impl LanguageServer {
    pub fn workspace_enabled(&self, root: &Path) -> bool {
        self.workspace_opt_in.iter().any(|entry| entry == root)
    }

    pub(crate) fn validate(&self) -> Result<()> {
        validate_argv(&self.argv)?;
        ensure!(
            !self.filetypes.is_empty() || !self.globs.is_empty(),
            "language_server requires filetypes or globs"
        );
        validate_strings(&self.filetypes, "filetype")?;
        validate_strings(&self.globs, "glob")?;
        for glob in &self.globs {
            globset::Glob::new(glob)?;
        }
        validate_strings(&self.root_markers, "root marker")?;
        for marker in &self.root_markers {
            relative(Path::new(marker))?;
        }
        validate_environment(&self.env_allow)?;
        for workspace in &self.workspace_opt_in {
            ensure!(
                workspace.is_absolute() || workspace == Path::new("."),
                "language-server workspace opt-ins must be absolute paths or '.' in a trusted worktree config"
            );
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Delivery,
    Discover,
    Launch,
    Editor,
    Focus,
    Wake,
    VcsRead,
    TrackerRead,
    CheckRead,
    ArtifactOpen,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Parameter {
    Token,
    Text,
    U16,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CommandProfile {
    pub argv: Vec<String>,
    pub purpose: Purpose,
    #[serde(default)]
    pub env_allow: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_set: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_no_match: bool,
    #[serde(default)]
    pub target_kind: Option<String>,
    #[serde(default)]
    pub parameters: BTreeMap<String, Parameter>,
}

impl CommandProfile {
    pub(super) fn validate(&self) -> Result<()> {
        validate_argv(&self.argv)?;
        ensure!(
            !self.allow_no_match || self.purpose == Purpose::VcsRead,
            "only a VCS read profile can allow a no-match exit"
        );
        validate_environment(&self.env_allow)?;
        validate_environment(&self.env_set.keys().cloned().collect::<Vec<_>>())?;
        ensure!(
            self.env_set
                .values()
                .all(|value| value.len() <= 4096 && !value.contains('\0')),
            "invalid literal profile environment value"
        );
        if let Some(kind) = &self.target_kind {
            identifier(kind)?;
        }
        for name in self.parameters.keys() {
            identifier(name)?;
        }
        ensure!(self.parameters.len() <= 16, "too many profile parameters");
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Adapter {
    pub module: PathBuf,
    #[serde(default = "prepare")]
    pub entry: String,
    #[serde(default)]
    pub profiles: Vec<String>,
    #[serde(default = "review_delivery")]
    pub review_delivery: bool,
    #[serde(default)]
    pub agents: BTreeMap<String, AgentDefinition>,
    pub lifecycle: Option<Lifecycle>,
    pub tracker: Option<ReadAdapter>,
    pub checks: Option<ReadAdapter>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadAdapter {
    pub prepare: String,
    pub decode: String,
    pub profiles: Vec<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentDefaults {
    pub adapter: Option<String>,
    pub agent: Option<String>,
    pub model: Option<String>,
    pub worktree_base: Option<String>,
    pub worktree_prefix: Option<String>,
    pub worktree_directory: Option<PathBuf>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentDefinition {
    pub provider: String,
    #[serde(default)]
    pub models: Vec<String>,
    pub default_model: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Lifecycle {
    pub discover: Option<String>,
    pub launch: Option<String>,
    #[serde(default)]
    pub profiles: Vec<String>,
    pub focus_profile: Option<String>,
    #[serde(default)]
    pub focus_from_binding: bool,
    pub chat_wake_profile: Option<String>,
    pub review_wake_profile: Option<String>,
    #[serde(default)]
    pub wake_from_binding: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditorAdapter {
    pub module: PathBuf,
    #[serde(default = "edit_entry")]
    pub entry: String,
    pub profiles: Vec<String>,
}

fn edit_entry() -> String {
    "open_editor".into()
}

fn review_delivery() -> bool {
    true
}

fn prepare() -> String {
    "prepare".into()
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backend {
    pub module: PathBuf,
    #[serde(default)]
    pub marker: Option<PathBuf>,
    #[serde(default)]
    pub auto_discover: bool,
    #[serde(default)]
    pub absent_metadata: Vec<PathBuf>,
    #[serde(default)]
    pub profiles: Vec<String>,
}

pub(super) fn validate_module(module: &Path, profiles: &[String]) -> Result<()> {
    relative(module)?;
    ensure!(
        module.extension().is_some_and(|ext| ext == "star"),
        "expected a .star module"
    );
    for profile in profiles {
        identifier(profile)?;
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub(super) struct Declaration<T> {
    pub id: String,
    pub value: Option<T>,
}

pub(super) fn split_declaration(
    mut fields: serde_json::Map<String, Value>,
) -> Result<(String, Option<Value>)> {
    let id = fields
        .remove("id")
        .and_then(|value| value.as_str().map(str::to_owned))
        .ok_or_else(|| anyhow::anyhow!("declaration requires a string id"))?;
    identifier(&id)?;
    let enabled = match fields.remove("enabled") {
        Some(Value::Bool(value)) => value,
        None => true,
        _ => bail!("enabled must be a boolean"),
    };
    if enabled {
        Ok((id, Some(Value::Object(fields))))
    } else {
        ensure!(
            fields.is_empty(),
            "a disabled declaration takes only id and enabled"
        );
        Ok((id, None))
    }
}

fn validate_argv(args: &[String]) -> Result<()> {
    ensure!(
        args.first().is_some_and(|name| !name.trim().is_empty()),
        "argv requires an executable"
    );
    ensure!(
        args.len() <= 128 && args.iter().all(|arg| !arg.contains('\0')),
        "invalid argv"
    );
    Ok(())
}

fn validate_environment(names: &[String]) -> Result<()> {
    for name in names {
        ensure!(
            name.as_bytes().iter().enumerate().all(|(index, ch)| {
                *ch == b'_' || ch.is_ascii_alphabetic() || (index > 0 && ch.is_ascii_digit())
            }) && !name.is_empty(),
            "invalid environment variable name"
        );
    }
    Ok(())
}

fn validate_strings(values: &[String], name: &str) -> Result<()> {
    ensure!(
        values
            .iter()
            .all(|value| !value.is_empty() && !value.chars().any(char::is_control)),
        "invalid {name}"
    );
    Ok(())
}

pub(super) fn identifier(id: &str) -> Result<()> {
    ensure!(
        id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
            && id
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_')),
        "id must contain letters, digits, underscores or hyphens and begin with a letter or digit"
    );
    Ok(())
}

pub(super) fn relative(path: &Path) -> Result<()> {
    ensure!(
        !path.as_os_str().is_empty()
            && path
                .components()
                .all(|part| matches!(part, Component::Normal(_))),
        "expected a relative path with no parent components"
    );
    Ok(())
}

pub(super) fn unique<T>(definitions: &[Declaration<T>]) -> Result<()> {
    let mut ids = BTreeMap::new();
    for definition in definitions {
        ensure!(
            ids.insert(&definition.id, ()).is_none(),
            "duplicate declaration {:?}",
            definition.id
        );
    }
    Ok(())
}
