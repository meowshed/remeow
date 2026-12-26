// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Semantic color roles. A theme sets a few base roles and the others link to
//! them, in the way Neovim plugins link their groups to standard ones.

use std::{array, collections::BTreeMap};

use anyhow::{Context, Result, bail, ensure};
use ratatui::style::{Color, Modifier, Style};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{
    Background,
    schema::{BorderStyle, ColorDepth, ColorMode, ThemePreset},
};

/// Text on a mixed background keeps at least this contrast.
pub(crate) const TEXT_CONTRAST: f64 = 4.5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Channel {
    Foreground,
    Background,
}

macro_rules! roles {
    ($($role:ident $name:literal $channel:ident $default:expr;)*) => {
        #[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
        pub enum ThemeRole {
            $(#[serde(rename = $name)] $role,)*
        }

        impl ThemeRole {
            pub const ALL: &'static [Self] = &[$(Self::$role),*];

            pub const fn name(self) -> &'static str {
                match self { $(Self::$role => $name),* }
            }

            const fn channel(self) -> Channel {
                match self { $(Self::$role => Channel::$channel),* }
            }

            fn default_choice(self) -> Choice {
                use ThemeRole::*;
                match self { $(Self::$role => $default),* }
            }
        }
    };
}

roles! {
    Text "text" Foreground color(Color::Reset);
    Background "background" Background color(Color::Reset);
    Muted "muted" Foreground color(Color::DarkGray);
    Accent "accent" Foreground color(Color::Cyan);
    Error "error" Foreground color(Color::Red);
    Warning "warning" Foreground color(Color::Yellow);
    Success "success" Foreground color(Color::Green);
    Info "info" Foreground Choice::Link(Accent);
    Disabled "disabled" Foreground Choice::Link(Muted);
    LineNumber "line_number" Foreground Choice::Link(Muted);
    CommentFix "comment_fix" Foreground Choice::Link(Error);
    CommentQuestion "comment_question" Foreground Choice::Link(Info);
    CommentDesign "comment_design" Foreground Choice::Link(Accent);
    CommentRule "comment_rule" Foreground Choice::Link(Warning);
    CursorLine "cursor_line" Background mix(Text, 8, Modifier::empty());
    Selection "selection" Background mix(Accent, 25, Modifier::REVERSED);
    Visual "visual" Background mix(Text, 20, Modifier::REVERSED);
    Match "match" Background over(Warning, Modifier::empty());
    MatchCurrent "match_current" Background over(Accent, Modifier::BOLD);
    FloatText "float_text" Foreground Choice::Link(Text);
    FloatBackground "float_background" Background Choice::Link(Background);
    FloatBorder "float_border" Foreground Choice::Link(Muted);
    FloatTitle "float_title" Foreground Choice::Link(Accent);
    Border "border" Foreground Choice::Link(Muted);
    BorderActive "border_active" Foreground Choice::Link(Accent);
    BarText "bar_text" Foreground Choice::Link(Text);
    BarBackground "bar_background" Background Choice::Link(Background);
    DiffAdded "diff_added" Foreground Choice::Link(Success);
    DiffRemoved "diff_removed" Foreground Choice::Link(Error);
    DiffChanged "diff_changed" Foreground Choice::Link(Info);
    DiffAddedLine "diff_added_line" Background mix(DiffAdded, 12, Modifier::empty());
    DiffRemovedLine "diff_removed_line" Background mix(DiffRemoved, 12, Modifier::empty());
    DiffChangedLine "diff_changed_line" Background mix(DiffChanged, 12, Modifier::empty());
    DiffAddedWord "diff_added_word" Background mix(DiffAdded, 25, Modifier::UNDERLINED);
    DiffRemovedWord "diff_removed_word" Background mix(DiffRemoved, 25, Modifier::UNDERLINED);
    DiffChangedWord "diff_changed_word" Background mix(DiffChanged, 25, Modifier::UNDERLINED);
    Caret "caret" Background over(Text, Modifier::empty());
    JumpLabel "jump_label" Background over(Warning, Modifier::empty());
    SyntaxKeyword "syntax_keyword" Foreground Choice::Link(Accent);
    SyntaxString "syntax_string" Foreground Choice::Link(Success);
    SyntaxComment "syntax_comment" Foreground Choice::Link(Muted);
    SyntaxConstant "syntax_constant" Foreground Choice::Link(Error);
    SyntaxType "syntax_type" Foreground Choice::Link(Accent);
    SyntaxFunction "syntax_function" Foreground Choice::Inherit;
    SyntaxHeading "syntax_heading" Foreground Choice::Link(Accent);
    SyntaxVariable "syntax_variable" Foreground Choice::Inherit;
    SyntaxParameter "syntax_parameter" Foreground Choice::Link(Warning);
    SyntaxProperty "syntax_property" Foreground Choice::Link(Accent);
    SyntaxNamespace "syntax_namespace" Foreground Choice::Link(Accent);
    SyntaxOperator "syntax_operator" Foreground Choice::Inherit;
    SyntaxMacro "syntax_macro" Foreground Choice::Link(Accent);
}

const ROLES: usize = ThemeRole::ALL.len();

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ThemeColor {
    pub color: Color,
    pub fallback: Color,
}

impl ThemeColor {
    const RESET: Self = Self {
        color: Color::Reset,
        fallback: Color::Reset,
    };

    fn new(color: Color, fallback: Option<Color>) -> Self {
        let fallback = fallback.unwrap_or(match color {
            Color::Rgb(..) => Color::Reset,
            color => color,
        });
        Self { color, fallback }
    }

    pub fn resolve(self, rgb: bool) -> Color {
        if matches!(self.color, Color::Rgb(..)) && !rgb {
            self.fallback
        } else {
            self.color
        }
    }
}

/// What a theme or configuration layer says about one role.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(try_from = "Value")]
enum Choice {
    Color(ThemeColor),
    Link(ThemeRole),
    Mix {
        base: ThemeRole,
        with: ThemeRole,
        percent: u8,
        fallback: Fallback,
    },
    Style {
        foreground: Option<Box<Choice>>,
        background: Option<Box<Choice>>,
        modifiers: Modifier,
    },
    Inherit,
}

/// How a mixed color looks when it cannot be calculated or shown.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Fallback {
    Color(Color),
    Modifier(Modifier),
}

const fn color(color: Color) -> Choice {
    Choice::Color(ThemeColor {
        color,
        fallback: color,
    })
}

const fn mix(with: ThemeRole, percent: u8, fallback: Modifier) -> Choice {
    Choice::Mix {
        base: ThemeRole::Background,
        with,
        percent,
        fallback: Fallback::Modifier(fallback),
    }
}

/// Use another role as the background. The renderer picks readable text.
fn over(role: ThemeRole, modifiers: Modifier) -> Choice {
    Choice::Style {
        foreground: None,
        background: Some(Box::new(Choice::Link(role))),
        modifiers,
    }
}

fn parse_color(name: &str) -> Result<Color> {
    name.parse()
        .map_err(|_| anyhow::anyhow!("unknown terminal color {name:?}"))
}

fn parse_ansi(name: &str) -> Result<Color> {
    let color = parse_color(name)?;
    ensure!(
        !matches!(color, Color::Rgb(..)),
        "theme fallback must use an ANSI color or reset"
    );
    Ok(color)
}

fn parse_attribute(name: &str) -> Option<Modifier> {
    Some(match name {
        "reverse" => Modifier::REVERSED,
        "underline" => Modifier::UNDERLINED,
        "bold" => Modifier::BOLD,
        "none" => Modifier::empty(),
        _ => return None,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkFields {
    link: ThemeRole,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MixFields {
    mix: [ThemeRole; 2],
    percent: u8,
    fallback: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StyleFields {
    style: StyleParts,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct StyleParts {
    foreground: Option<Choice>,
    background: Option<Choice>,
    bold: bool,
    underline: bool,
    reverse: bool,
}

impl TryFrom<Value> for Choice {
    type Error = anyhow::Error;

    fn try_from(value: Value) -> Result<Self> {
        match value {
            Value::String(name) => Ok(Self::Color(ThemeColor::new(parse_color(&name)?, None))),
            Value::Array(values) => {
                let [color, fallback] = serde_json::from_value::<[String; 2]>(Value::Array(values))
                    .context("a color list needs a color and its fallback")?;
                Ok(Self::Color(ThemeColor::new(
                    parse_color(&color)?,
                    Some(parse_ansi(&fallback)?),
                )))
            }
            Value::Object(fields) if fields.contains_key("link") => {
                let fields: LinkFields = serde_json::from_value(Value::Object(fields))?;
                Ok(Self::Link(fields.link))
            }
            Value::Object(fields) if fields.contains_key("mix") => {
                let fields: MixFields = serde_json::from_value(Value::Object(fields))?;
                ensure!(fields.percent <= 100, "mix percent must be 0-100");
                let fallback = match fields.fallback.as_deref() {
                    None => Fallback::Modifier(Modifier::empty()),
                    Some(name) => match parse_attribute(name) {
                        Some(modifier) => Fallback::Modifier(modifier),
                        None => Fallback::Color(parse_ansi(name)?),
                    },
                };
                Ok(Self::Mix {
                    base: fields.mix[0],
                    with: fields.mix[1],
                    percent: fields.percent,
                    fallback,
                })
            }
            Value::Object(fields) if fields.contains_key("style") => {
                let StyleParts {
                    foreground,
                    background,
                    bold,
                    underline,
                    reverse,
                } = serde_json::from_value::<StyleFields>(Value::Object(fields))?.style;
                ensure!(
                    ![&foreground, &background]
                        .into_iter()
                        .any(|part| matches!(part, Some(Self::Style { .. }))),
                    "a style cannot contain another style"
                );
                let mut modifiers = Modifier::empty();
                modifiers.set(Modifier::BOLD, bold);
                modifiers.set(Modifier::UNDERLINED, underline);
                modifiers.set(Modifier::REVERSED, reverse);
                Ok(Self::Style {
                    foreground: foreground.map(Box::new),
                    background: background.map(Box::new),
                    modifiers,
                })
            }
            _ => bail!("expected a color, a color with a fallback, link(), mix() or style()"),
        }
    }
}

/// A resolved role.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Look {
    pub foreground: Option<ThemeColor>,
    pub background: Option<ThemeColor>,
    pub modifiers: Modifier,
    /// Added when the background is unknown or cannot be shown.
    without_background: Modifier,
}

impl Look {
    fn new(channel: Channel, color: ThemeColor) -> Self {
        match channel {
            Channel::Foreground => Self {
                foreground: Some(color),
                ..Self::default()
            },
            Channel::Background => Self {
                background: Some(color),
                ..Self::default()
            },
        }
    }

    fn color(&self, channel: Channel) -> Option<ThemeColor> {
        match channel {
            Channel::Foreground => self.foreground.or(self.background),
            Channel::Background => self.background.or(self.foreground),
        }
    }

    pub fn style(&self, rgb: bool) -> Style {
        let mut style = Style::new().add_modifier(self.modifiers);
        if let Some(color) = self.foreground {
            style = style.fg(color.resolve(rgb));
        }
        match self.background.map(|color| color.resolve(rgb)) {
            None | Some(Color::Reset) => style.add_modifier(self.without_background),
            Some(color) => style.bg(color),
        }
    }

    fn describe(&self) -> Value {
        let color = |value: ThemeColor| json!({"color": value.color.to_string(), "fallback": value.fallback.to_string()});
        let mut fields = Map::new();
        for (name, value) in [
            ("foreground", self.foreground),
            ("background", self.background),
        ] {
            if let Some(value) = value {
                fields.insert(name.into(), color(value));
            }
        }
        for (name, modifiers) in [
            ("attributes", self.modifiers),
            ("without_background", self.without_background),
        ] {
            let names: Vec<_> = [
                (Modifier::BOLD, "bold"),
                (Modifier::UNDERLINED, "underline"),
                (Modifier::REVERSED, "reverse"),
            ]
            .into_iter()
            .filter_map(|(modifier, name)| modifiers.contains(modifier).then_some(name))
            .collect();
            if !names.is_empty() {
                fields.insert(name.into(), json!(names));
            }
        }
        Value::Object(fields)
    }
}

struct Resolver<'a> {
    choices: &'a BTreeMap<ThemeRole, Choice>,
    looks: [Option<Look>; ROLES],
    path: Vec<ThemeRole>,
}

impl Resolver<'_> {
    fn role(&mut self, role: ThemeRole) -> Result<Look> {
        if let Some(look) = self.looks[role as usize] {
            return Ok(look);
        }
        if let Some(start) = self.path.iter().position(|seen| *seen == role) {
            let names: Vec<_> = self.path[start..]
                .iter()
                .chain([&role])
                .map(|role| role.name())
                .collect();
            bail!("theme roles link in a circle: {}", names.join(" → "));
        }
        self.path.push(role);
        let choice = self
            .choices
            .get(&role)
            .cloned()
            .unwrap_or_else(|| role.default_choice());
        let look = self.choice(&choice, role.channel())?;
        self.path.pop();
        self.looks[role as usize] = Some(look);
        Ok(look)
    }

    fn color(&mut self, role: ThemeRole) -> Result<ThemeColor> {
        Ok(self
            .role(role)?
            .color(role.channel())
            .unwrap_or(ThemeColor::RESET))
    }

    fn choice(&mut self, choice: &Choice, channel: Channel) -> Result<Look> {
        Ok(match choice {
            Choice::Inherit => Look::default(),
            Choice::Color(color) => Look::new(channel, *color),
            Choice::Link(target) if target.channel() == channel => self.role(*target)?,
            Choice::Link(target) => Look::new(channel, self.color(*target)?),
            Choice::Mix {
                base,
                with,
                percent,
                fallback,
            } => {
                let (base, with) = (self.color(*base)?, self.color(*with)?);
                let ansi = match fallback {
                    Fallback::Color(color) => *color,
                    Fallback::Modifier(_) => Color::Reset,
                };
                let color = match (base.color, with.color) {
                    (Color::Rgb(..), Color::Rgb(..)) => {
                        let text = match channel {
                            Channel::Background => Some(self.color(ThemeRole::Text)?.color),
                            Channel::Foreground => None,
                        };
                        readable_mix(base.color, with.color, *percent, text)
                    }
                    _ => ansi,
                };
                let mut look = Look::new(channel, ThemeColor::new(color, Some(ansi)));
                if let Fallback::Modifier(modifier) = fallback {
                    look.without_background = *modifier;
                }
                look
            }
            Choice::Style {
                foreground,
                background,
                modifiers,
            } => {
                let mut look = Look {
                    modifiers: *modifiers,
                    ..Look::default()
                };
                if let Some(choice) = foreground {
                    look.foreground = self
                        .choice(choice, Channel::Foreground)?
                        .color(Channel::Foreground);
                }
                if let Some(choice) = background {
                    look.background = self
                        .choice(choice, Channel::Background)?
                        .color(Channel::Background);
                    look.without_background = Modifier::REVERSED;
                }
                look
            }
        })
    }
}

/// Use the strongest mix up to `percent` that keeps `text` readable on it.
fn readable_mix(base: Color, with: Color, percent: u8, text: Option<Color>) -> Color {
    (0..=percent)
        .rev()
        .map(|percent| blend(base, with, percent))
        .find(|mixed| {
            text.and_then(|text| contrast(text, *mixed))
                .is_none_or(|contrast| contrast >= TEXT_CONTRAST)
        })
        .unwrap_or(base)
}

fn blend(base: Color, with: Color, percent: u8) -> Color {
    let (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) = (base, with) else {
        return base;
    };
    let channel = |from: u8, to: u8| {
        let mixed = u16::from(from) * u16::from(100 - percent) + u16::from(to) * u16::from(percent);
        ((mixed + 50) / 100) as u8
    };
    Color::Rgb(channel(r1, r2), channel(g1, g2), channel(b1, b2))
}

pub(crate) fn relative_luminance(rgb: [u8; 3]) -> f64 {
    rgb.into_iter()
        .zip([0.2126, 0.7152, 0.0722])
        .map(|(channel, weight)| {
            let value = f64::from(channel) / 255.0;
            let linear = if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            };
            weight * linear
        })
        .sum()
}

/// WCAG contrast of two RGB colors. Terminal palette colors have no known value.
pub(crate) fn contrast(a: Color, b: Color) -> Option<f64> {
    let (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) = (a, b) else {
        return None;
    };
    let (a, b) = (
        relative_luminance([r1, g1, b1]),
        relative_luminance([r2, g2, b2]),
    );
    Some((a.max(b) + 0.05) / (a.min(b) + 0.05))
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct ThemePatch {
    pub scheme: Option<String>,
    dark: Option<String>,
    light: Option<String>,
    pub transparent: Option<bool>,
    pub preset: Option<ThemePreset>,
    pub nerd_fonts: Option<bool>,
    pub border_style: Option<BorderStyle>,
    pub color_mode: Option<ColorMode>,
    pub color_depth: Option<ColorDepth>,
    pub ascii_glyphs: Option<bool>,
    colors: BTreeMap<ThemeRole, Choice>,
}

impl ThemePatch {
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            self.scheme.is_none() || self.preset.is_none(),
            "theme scheme and preset are mutually exclusive"
        );
        ensure!(
            self.dark.is_some() == self.light.is_some(),
            "theme dark and light need each other"
        );
        ensure!(
            self.dark.is_none() || (self.scheme.is_none() && self.preset.is_none()),
            "theme dark and light replace scheme and preset"
        );
        if let Some(style) = &self.border_style {
            style.validate()?;
        }
        Ok(())
    }

    /// Whether this layer selects a scheme, a pair or a preset.
    pub(super) fn selects(&self) -> bool {
        self.scheme.is_some() || self.preset.is_some() || self.dark.is_some()
    }

    pub(super) fn pair(&self) -> Option<ThemePair> {
        Some(ThemePair {
            dark: self.dark.clone()?,
            light: self.light.clone()?,
        })
    }

    pub(super) fn roles(&self) -> impl Iterator<Item = ThemeRole> + '_ {
        self.colors.keys().copied()
    }

    /// Merge a layer. Call [`Theme::resolve`] after the last one.
    pub(super) fn apply(self, theme: &mut Theme) {
        if let Some(preset) = self.preset {
            theme.apply_preset(preset);
        }
        if let Some(value) = self.transparent {
            theme.transparent = value;
        }
        if let Some(value) = self.color_mode {
            theme.color_mode = value;
        }
        if let Some(value) = self.color_depth {
            theme.color_depth = value;
        }
        if let Some(value) = self.ascii_glyphs {
            theme.ascii_glyphs = value;
        }
        if let Some(value) = self.nerd_fonts {
            theme.nerd_fonts = value;
        }
        if let Some(value) = self.border_style {
            theme.border_style = value;
        }
        theme.choices.extend(self.colors);
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeVariant {
    pub family: String,
    pub name: String,
    pub dark: bool,
    palette: BTreeMap<ThemeRole, Choice>,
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
        self.apply(&mut Theme::default(), "")
    }

    pub(super) fn apply(&self, theme: &mut Theme, id: &str) -> Result<()> {
        theme.apply_preset(if self.dark {
            ThemePreset::Dark
        } else {
            ThemePreset::Light
        });
        theme.choices.extend(self.palette.clone());
        theme.resolve()?;
        theme.scheme = Some(id.to_owned());
        Ok(())
    }
}

/// Roles that the configuration sets on top of a scheme.
pub(super) struct Overrides(BTreeMap<ThemeRole, Choice>);

/// The schemes for a dark and for a light terminal.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ThemePair {
    pub dark: String,
    pub light: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Theme {
    pub scheme: Option<String>,
    pub pair: Option<ThemePair>,
    /// Leave the background to the terminal.
    pub transparent: bool,
    /// What the terminal said about its background, for its own colors.
    terminal: Background,
    pub preset: ThemePreset,
    pub nerd_fonts: bool,
    pub border_style: BorderStyle,
    pub color_mode: ColorMode,
    pub color_depth: ColorDepth,
    pub ascii_glyphs: bool,
    choices: BTreeMap<ThemeRole, Choice>,
    looks: [Look; ROLES],
}

impl Default for Theme {
    fn default() -> Self {
        let mut theme = Self {
            scheme: None,
            pair: None,
            transparent: false,
            terminal: Background::NotAsked,
            preset: ThemePreset::Adaptive,
            nerd_fonts: false,
            border_style: BorderStyle::default(),
            color_mode: ColorMode::Auto,
            color_depth: ColorDepth::Auto,
            ascii_glyphs: false,
            choices: BTreeMap::new(),
            looks: [Look::default(); ROLES],
        };
        theme.resolve().expect("default roles have no circle");
        theme
    }
}

impl Theme {
    pub(super) fn take_overrides(&mut self) -> Overrides {
        Overrides(std::mem::take(&mut self.choices))
    }

    pub(super) fn add_overrides(&mut self, overrides: Overrides) {
        self.choices.extend(overrides.0);
    }

    pub fn colors_enabled(&self, no_color: bool, dumb_terminal: bool) -> bool {
        match self.color_mode {
            ColorMode::Always => true,
            ColorMode::Never => false,
            ColorMode::Auto => {
                !no_color && !dumb_terminal && self.preset != ThemePreset::Monochrome
            }
        }
    }

    pub fn look(&self, role: ThemeRole) -> Look {
        self.looks[role as usize]
    }

    /// The main color of a role: its background for roles that fill a row,
    /// its foreground otherwise.
    pub fn color(&self, role: ThemeRole) -> ThemeColor {
        self.look(role)
            .color(role.channel())
            .unwrap_or(ThemeColor::RESET)
    }

    pub(super) fn describe(&self) -> Value {
        ThemeRole::ALL
            .iter()
            .map(|role| (role.name().to_owned(), self.look(*role).describe()))
            .collect::<Map<_, _>>()
            .into()
    }

    pub(super) fn set_terminal(&mut self, background: Background) {
        self.terminal = background;
        // The same choices were resolved before without an error.
        let _ = self.resolve();
    }

    /// Terminal colors have no known value to mix. A quiet tint fits every dark
    /// or light background, so changed lines keep the colors of their syntax.
    fn tint_changes(&mut self) {
        if self.preset != ThemePreset::Adaptive {
            return;
        }
        let tints = match self.terminal {
            Background::Dark => [0x12301F, 0x3D1B20, 0x142C47, 0x1E5634, 0x6A2932, 0x1F4A78],
            Background::Light => [0xDDF4E4, 0xFBE2E4, 0xDCEBFA, 0xB0E5C0, 0xF4BCC2, 0xB4D4F4],
            Background::NotAsked | Background::Unknown => return,
        };
        let roles = [
            ThemeRole::DiffAddedLine,
            ThemeRole::DiffRemovedLine,
            ThemeRole::DiffChangedLine,
            ThemeRole::DiffAddedWord,
            ThemeRole::DiffRemovedWord,
            ThemeRole::DiffChangedWord,
        ];
        let cursor = match self.terminal {
            Background::Light => 0xECEEF1,
            _ => 0x2A2D33,
        };
        let tints = roles.into_iter().zip(tints);
        for (role, tint) in tints.chain([(ThemeRole::CursorLine, cursor)]) {
            let look = &mut self.looks[role as usize];
            if !self.choices.contains_key(&role)
                && look
                    .background
                    .is_none_or(|color| color.color == Color::Reset)
            {
                look.background = Some(ThemeColor::new(Color::from_u32(tint), None));
            }
        }
    }

    /// The look of a row with the cursor. A row that already has a background
    /// keeps its meaning and gets a stronger one.
    pub(crate) fn cursor_line(&self, row: Style, rgb: bool) -> Style {
        let Some(base @ Color::Rgb(r, g, b)) = row.bg else {
            return row.patch(self.look(ThemeRole::CursorLine).style(rgb));
        };
        let with = if relative_luminance([r, g, b]) < 0.18 {
            Color::Rgb(255, 255, 255)
        } else {
            Color::Rgb(0, 0, 0)
        };
        let text = self.color(ThemeRole::Text).color;
        row.bg(readable_mix(base, with, 12, Some(text)))
    }

    /// Follow links and calculate mixes from the merged choices.
    pub(super) fn resolve(&mut self) -> Result<()> {
        let mut resolver = Resolver {
            choices: &self.choices,
            looks: [None; ROLES],
            path: Vec::new(),
        };
        for role in ThemeRole::ALL {
            resolver
                .role(*role)
                .with_context(|| format!("theme role {}", role.name()))?;
        }
        let looks = resolver.looks;
        self.looks = array::from_fn(|index| looks[index].unwrap_or_default());
        if self.transparent {
            // Mixes above still use the color of the scheme for their contrast.
            let base = self.look(ThemeRole::Background).background;
            for role in [
                ThemeRole::Background,
                ThemeRole::FloatBackground,
                ThemeRole::BarBackground,
            ] {
                let look = &mut self.looks[role as usize];
                if look.background == base {
                    look.background = Some(ThemeColor::RESET);
                }
            }
        }
        self.tint_changes();
        Ok(())
    }

    pub(crate) fn apply_preset(&mut self, preset: ThemePreset) {
        self.preset = preset;
        self.scheme = None;
        self.pair = None;
        self.choices.clear();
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
            // Every color has a contrast of at least 7:1 on white.
            ThemePreset::HighContrastLight => Some([
                0xFFFFFF, 0x000000, 0x3A3A3A, 0x00449E, 0x00530F, 0x9B0000, 0x6B4300,
            ]),
        };
        if let Some(values) = palette {
            let roles = [
                (ThemeRole::Background, Color::Reset),
                (ThemeRole::Text, Color::Reset),
                (ThemeRole::Muted, Color::Reset),
                (ThemeRole::Accent, Color::Cyan),
                (ThemeRole::Success, Color::Green),
                (ThemeRole::Error, Color::Red),
                (ThemeRole::Warning, Color::Yellow),
            ];
            for ((role, fallback), value) in roles.into_iter().zip(values) {
                self.choices.insert(
                    role,
                    Choice::Color(ThemeColor {
                        color: Color::from_u32(value),
                        fallback,
                    }),
                );
            }
        }
        self.resolve().expect("preset roles have no circle");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(colors: Value) -> Result<Theme> {
        let patch: ThemePatch = serde_json::from_value(json!({ "colors": colors }))?;
        let mut theme = Theme::default();
        theme.apply_preset(ThemePreset::Dark);
        patch.apply(&mut theme);
        theme.resolve()?;
        Ok(theme)
    }

    #[test]
    fn roles_follow_links_until_they_are_set() {
        let theme = theme(json!({
            "error": "#ff0000",
            "comment_rule": "blue",
            "selection": {"link": "visual"},
        }))
        .unwrap();
        for role in [
            ThemeRole::CommentFix,
            ThemeRole::DiffRemoved,
            ThemeRole::SyntaxConstant,
        ] {
            assert_eq!(theme.color(role).color, Color::Rgb(255, 0, 0), "{role:?}");
        }
        assert_eq!(theme.color(ThemeRole::CommentRule).color, Color::Blue);
        assert_eq!(
            theme.look(ThemeRole::Selection),
            theme.look(ThemeRole::Visual)
        );
        assert_eq!(theme.look(ThemeRole::SyntaxFunction), Look::default());
    }

    #[test]
    fn circular_links_name_their_roles() {
        let error = theme(json!({"muted": {"link": "border"}})).unwrap_err();
        assert!(
            format!("{error:#}").contains("muted → border → muted"),
            "{error:#}"
        );
        for invalid in [
            json!({"text": {"link": "missing"}}),
            json!({"text": {"mix": ["text", "background"], "percent": 101}}),
            json!({"text": ["blue", "#112233"]}),
            json!({"text": {"style": {"foreground": {"style": {}}}}}),
            json!({"text": 4}),
        ] {
            assert!(theme(invalid.clone()).is_err(), "{invalid}");
        }
    }

    #[test]
    fn unknown_or_reduced_colors_use_the_declared_fallback() {
        let adaptive = Theme::default();
        let style = adaptive.look(ThemeRole::Selection).style(true);
        assert_eq!(style.bg, None);
        assert!(style.add_modifier.contains(Modifier::REVERSED));

        let theme = theme(json!({
            "cursor_line": {"mix": ["background", "text"], "percent": 6, "fallback": "blue"},
        }))
        .unwrap();
        let cursor = theme.look(ThemeRole::CursorLine);
        assert!(matches!(cursor.style(true).bg, Some(Color::Rgb(..))));
        assert_eq!(cursor.style(false).bg, Some(Color::Blue));
        let word = theme.look(ThemeRole::DiffAddedWord);
        assert!(!word.style(true).add_modifier.contains(Modifier::UNDERLINED));
        assert!(
            word.style(false)
                .add_modifier
                .contains(Modifier::UNDERLINED)
        );
    }

    #[test]
    fn terminal_colors_get_change_tints_for_a_known_background() {
        let mut theme = Theme::default();
        let line = |theme: &Theme| theme.color(ThemeRole::DiffAddedLine).color;
        assert_eq!(line(&theme), Color::Reset);
        for (background, text) in [
            (Background::Dark, Color::Rgb(220, 220, 220)),
            (Background::Light, Color::Rgb(30, 30, 30)),
        ] {
            theme.set_terminal(background);
            for role in [
                ThemeRole::DiffAddedLine,
                ThemeRole::DiffRemovedLine,
                ThemeRole::DiffChangedLine,
                ThemeRole::DiffAddedWord,
                ThemeRole::DiffRemovedWord,
                ThemeRole::DiffChangedWord,
            ] {
                let color = theme.color(role);
                assert!(contrast(text, color.color).unwrap() >= TEXT_CONTRAST);
                assert_eq!(color.resolve(false), Color::Reset);
            }
        }
        theme.apply_preset(ThemePreset::Dark);
        assert_ne!(line(&theme), Color::from_u32(0xDDF4E4));
        theme.apply_preset(ThemePreset::Adaptive);
        assert_eq!(line(&theme), Color::from_u32(0xDDF4E4));
    }

    #[test]
    fn mixes_stop_before_text_becomes_unreadable() {
        let base = Color::Rgb(255, 255, 255);
        let text = Color::Rgb(100, 100, 100);
        let mixed = readable_mix(base, Color::Rgb(0, 0, 0), 60, Some(text));
        assert_ne!(mixed, base);
        assert!(contrast(text, mixed).unwrap() >= TEXT_CONTRAST);
        assert!(contrast(text, blend(base, Color::Rgb(0, 0, 0), 60)).unwrap() < TEXT_CONTRAST);
    }
}
