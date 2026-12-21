use std::collections::BTreeMap;

use anyhow::{Result, bail, ensure};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    Close,
    Help,
    Prompt,
    Visual,
    FocusMain,
    FocusSidebar,
    FocusContext,
    FocusDrawer,
    ToggleSidebar,
    ToggleContext,
    ToggleDrawer,
    Zoom,
    Compare,
    JumpForward,
    Refresh,
    ReloadConfig,
    ReviewUp,
    ReviewDown,
    ReviewHalfUp,
    ReviewHalfDown,
    ReviewFirst,
    ReviewLast,
    ReviewPreviousHunk,
    ReviewNextHunk,
    ReviewPreviousUnreviewed,
    ReviewNextUnreviewed,
    ReviewFileScope,
    ReviewToggleFold,
    ReviewFoldAll,
    ReviewUnfoldAll,
    ReviewAcceptHunk,
    ReviewAcceptFile,
}

impl Command {
    const ALL: &[(Self, &str, &str)] = &[
        (Self::Close, "close", "Close pane or quit"),
        (Self::Help, "help", "Open key help"),
        (Self::Prompt, "prompt", "Command prompt"),
        (Self::Visual, "visual", "Toggle Visual mode"),
        (Self::FocusMain, "focus_main", "Focus main pane"),
        (Self::FocusSidebar, "focus_sidebar", "Focus sidebar"),
        (Self::FocusContext, "focus_context", "Focus context pane"),
        (Self::FocusDrawer, "focus_drawer", "Focus drawer"),
        (Self::ToggleSidebar, "toggle_sidebar", "Toggle sidebar"),
        (Self::ToggleContext, "toggle_context", "Toggle context pane"),
        (Self::ToggleDrawer, "toggle_drawer", "Toggle drawer"),
        (Self::Zoom, "zoom", "Toggle pane zoom"),
        (Self::Compare, "compare", "Switch comparison"),
        (Self::JumpForward, "jump_forward", "Jump forward"),
        (Self::Refresh, "refresh", "Refresh comparison"),
        (Self::ReloadConfig, "reload_config", "Reload configuration"),
        (Self::ReviewUp, "review_up", "Move up a review row"),
        (Self::ReviewDown, "review_down", "Move down a review row"),
        (Self::ReviewHalfUp, "review_half_up", "Move up half a page"),
        (
            Self::ReviewHalfDown,
            "review_half_down",
            "Move down half a page",
        ),
        (Self::ReviewFirst, "review_first", "Go to first review row"),
        (Self::ReviewLast, "review_last", "Go to last review row"),
        (
            Self::ReviewPreviousHunk,
            "review_previous_hunk",
            "Previous hunk",
        ),
        (Self::ReviewNextHunk, "review_next_hunk", "Next hunk"),
        (
            Self::ReviewPreviousUnreviewed,
            "review_previous_unreviewed",
            "Previous unreviewed hunk",
        ),
        (
            Self::ReviewNextUnreviewed,
            "review_next_unreviewed",
            "Next unreviewed hunk",
        ),
        (
            Self::ReviewFileScope,
            "review_file_scope",
            "Toggle current-file scope",
        ),
        (
            Self::ReviewToggleFold,
            "review_toggle_fold",
            "Toggle current fold",
        ),
        (Self::ReviewFoldAll, "review_fold_all", "Fold all changes"),
        (
            Self::ReviewUnfoldAll,
            "review_unfold_all",
            "Unfold all changes",
        ),
        (
            Self::ReviewAcceptHunk,
            "review_accept_hunk",
            "Accept current hunk",
        ),
        (
            Self::ReviewAcceptFile,
            "review_accept_file",
            "Accept current file",
        ),
    ];

    pub(crate) fn parse(name: &str) -> Result<Self> {
        Self::ALL
            .iter()
            .find(|(_, id, _)| *id == name)
            .map(|(command, _, _)| *command)
            .ok_or_else(|| anyhow::anyhow!("unknown command {name:?}"))
    }

    pub fn name(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(command, _, _)| *command == self)
            .expect("listed command")
            .1
    }

    pub(crate) fn label(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(command, _, _)| *command == self)
            .expect("listed command")
            .2
    }
}

const DEFAULTS: &[(&str, Command)] = &[
    ("q", Command::Close),
    ("?", Command::Help),
    ("<Leader> ?", Command::Help),
    (":", Command::Prompt),
    ("V", Command::Visual),
    ("Ctrl-h", Command::FocusSidebar),
    ("Ctrl-j", Command::FocusDrawer),
    ("Ctrl-k", Command::FocusMain),
    ("Ctrl-l", Command::FocusContext),
    ("Ctrl-w h", Command::FocusSidebar),
    ("Ctrl-w j", Command::FocusDrawer),
    ("Ctrl-w k", Command::FocusMain),
    ("Ctrl-w l", Command::FocusContext),
    ("Ctrl-w v", Command::ToggleContext),
    ("Ctrl-w s", Command::ToggleDrawer),
    ("Ctrl-w z", Command::Zoom),
    ("e", Command::ToggleSidebar),
    ("Tab", Command::Compare),
    ("Ctrl-i", Command::JumpForward),
    ("Alt-i", Command::JumpForward),
    ("r", Command::Refresh),
    ("k", Command::ReviewUp),
    ("j", Command::ReviewDown),
    ("Ctrl-u", Command::ReviewHalfUp),
    ("Ctrl-d", Command::ReviewHalfDown),
    ("g g", Command::ReviewFirst),
    ("G", Command::ReviewLast),
    ("[ c", Command::ReviewPreviousHunk),
    ("] c", Command::ReviewNextHunk),
    ("[ u", Command::ReviewPreviousUnreviewed),
    ("] u", Command::ReviewNextUnreviewed),
    ("f", Command::ReviewFileScope),
    ("z a", Command::ReviewToggleFold),
    ("z m", Command::ReviewFoldAll),
    ("z R", Command::ReviewUnfoldAll),
    ("a", Command::ReviewAcceptHunk),
    ("A", Command::ReviewAcceptFile),
];

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct KeymapPatch {
    pub leader: Option<String>,
    pub hint_delay_ms: Option<u16>,
    pub bindings: BTreeMap<String, Option<String>>,
    #[serde(skip)]
    pub location: Option<String>,
}

impl KeymapPatch {
    pub(super) fn validate(&self) -> Result<()> {
        let leader = self
            .leader
            .as_deref()
            .map(parse_leader)
            .transpose()?
            .unwrap_or_else(default_leader);
        if let Some(delay) = self.hint_delay_ms {
            ensure!(delay <= 3000, "hint_delay_ms must be between 0 and 3000");
        }
        let mut seen: Vec<(&str, Vec<Stroke>)> = Vec::new();
        for (binding, command) in &self.bindings {
            let chord = parse_chord(binding, leader)?;
            ensure!(
                !chord.iter().any(|key| key.reserved()),
                "Esc and Ctrl-c are reserved"
            );
            if let Some(command) = command {
                for (other, keys) in &seen {
                    if self.leader.is_none()
                        && other.contains("<Leader>") != binding.contains("<Leader>")
                    {
                        continue;
                    }
                    validate_chords(other, keys, binding, &chord)?;
                }
                seen.push((binding, chord));
                Command::parse(command)?;
            }
        }
        Ok(())
    }
}

/// A printable key or a terminal key with modifiers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Stroke {
    code: KeyCode,
    modifiers: KeyModifiers,
}

impl Stroke {
    pub(crate) fn new(event: KeyEvent) -> Option<Self> {
        if event.kind == KeyEventKind::Release {
            return None;
        }
        let mut modifiers = event.modifiers;
        if matches!(event.code, KeyCode::Char(_)) && modifiers == KeyModifiers::SHIFT {
            modifiers = KeyModifiers::NONE;
        }
        Some(Self {
            code: event.code,
            modifiers,
        })
    }

    fn reserved(self) -> bool {
        self.code == KeyCode::Esc || self.interrupt()
    }

    pub(crate) fn interrupt(self) -> bool {
        self.code == KeyCode::Char('c') && self.modifiers == KeyModifiers::CONTROL
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Binding {
    spelling: String,
    keys: Vec<Stroke>,
    command: Command,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Keymap {
    pub leader: String,
    pub hint_delay_ms: u16,
    bindings: Vec<Binding>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self::build("Space".into(), 300, &BTreeMap::new()).expect("valid default keymap")
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Match {
    Command(Command),
    Prefix,
    Missing,
}

impl Keymap {
    pub(super) fn build(
        leader: String,
        hint_delay_ms: u16,
        overrides: &BTreeMap<String, Option<String>>,
    ) -> Result<Self> {
        let leader_key = parse_leader(&leader)?;
        let mut bindings = BTreeMap::new();
        for (spelling, command) in DEFAULTS {
            bindings.insert((*spelling).to_owned(), *command);
        }
        for (spelling, command) in overrides {
            if let Some(command) = command {
                bindings.insert(spelling.clone(), Command::parse(command)?);
            } else {
                let keys = parse_chord(spelling, leader_key)?;
                bindings
                    .retain(|name, _| parse_chord(name, leader_key).ok().as_ref() != Some(&keys));
            }
        }
        let mut resolved: Vec<Binding> = Vec::new();
        for (spelling, command) in bindings {
            let keys = parse_chord(&spelling, leader_key)?;
            ensure!(
                !keys.iter().any(|key| key.reserved()),
                "reserved key in {spelling:?}"
            );
            for existing in &resolved {
                validate_chords(&existing.spelling, &existing.keys, &spelling, &keys)?;
            }
            resolved.push(Binding {
                spelling,
                command,
                keys,
            });
        }
        Ok(Self {
            leader,
            hint_delay_ms,
            bindings: resolved,
        })
    }

    pub fn bindings(&self) -> impl Iterator<Item = (String, Command)> + '_ {
        self.bindings.iter().map(|binding| {
            (
                binding.spelling.replace("<Leader>", &self.leader),
                binding.command,
            )
        })
    }

    pub(crate) fn resolve(&self, prefix: Option<Stroke>, key: Stroke) -> Match {
        for binding in &self.bindings {
            match (prefix, binding.keys.as_slice()) {
                (Some(first), [left, right]) if first == *left && key == *right => {
                    return Match::Command(binding.command);
                }
                (None, [only]) if key == *only => return Match::Command(binding.command),
                (None, [left, _]) if key == *left => return Match::Prefix,
                _ => {}
            }
        }
        Match::Missing
    }
}

fn default_leader() -> Stroke {
    Stroke {
        code: KeyCode::Char(' '),
        modifiers: KeyModifiers::NONE,
    }
}

fn validate_chords(left: &str, a: &[Stroke], right: &str, b: &[Stroke]) -> Result<()> {
    ensure!(
        !a.starts_with(b) && !b.starts_with(a),
        "duplicate or ambiguous bindings {left:?} and {right:?}"
    );
    Ok(())
}

fn parse_leader(label: &str) -> Result<Stroke> {
    let key = parse_stroke(label)?;
    ensure!(!key.reserved(), "leader cannot use Esc or Ctrl-c");
    Ok(key)
}

fn parse_chord(label: &str, leader: Stroke) -> Result<Vec<Stroke>> {
    let keys = label
        .split_whitespace()
        .map(|stroke| {
            if stroke == "<Leader>" {
                Ok(leader)
            } else {
                parse_stroke(stroke)
            }
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        (1..=2).contains(&keys.len()),
        "expected one or two key strokes in {label:?}"
    );
    Ok(keys)
}

fn parse_stroke(label: &str) -> Result<Stroke> {
    let (modifiers, name) = if let Some(name) = label.strip_prefix("Ctrl-") {
        (KeyModifiers::CONTROL, name)
    } else if let Some(name) = label.strip_prefix("Alt-") {
        (KeyModifiers::ALT, name)
    } else {
        (KeyModifiers::NONE, label)
    };
    let code = match name {
        "Space" => KeyCode::Char(' '),
        "Esc" => KeyCode::Esc,
        "Tab" => KeyCode::Tab,
        "Enter" => KeyCode::Enter,
        "Backspace" => KeyCode::Backspace,
        "Up" => KeyCode::Up,
        "Down" => KeyCode::Down,
        "Left" => KeyCode::Left,
        "Right" => KeyCode::Right,
        "Home" => KeyCode::Home,
        "End" => KeyCode::End,
        "PageUp" => KeyCode::PageUp,
        "PageDown" => KeyCode::PageDown,
        _ => {
            let mut chars = name.chars();
            if let Some(ch) = chars.next()
                && chars.next().is_none()
                && !ch.is_control()
                && !ch.is_whitespace()
            {
                KeyCode::Char(ch)
            } else if let Some(number) = name.strip_prefix('F').and_then(|n| n.parse::<u8>().ok())
                && (1..=24).contains(&number)
            {
                KeyCode::F(number)
            } else {
                bail!("unsupported terminal key {label:?}");
            }
        }
    };
    ensure!(
        modifiers.is_empty() || !matches!(code, KeyCode::Char('A'..='Z')),
        "use lowercase modified keys"
    );
    Ok(Stroke { code, modifiers })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_aliases_and_window_zoom_keep_their_default_bindings() {
        let keys = Keymap::default();
        let tab = Stroke::new(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)).unwrap();
        assert_eq!(keys.resolve(None, tab), Match::Command(Command::Compare));
        for modifier in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
            let forward = Stroke::new(KeyEvent::new(KeyCode::Char('i'), modifier)).unwrap();
            assert_eq!(
                keys.resolve(None, forward),
                Match::Command(Command::JumpForward)
            );
        }
        let z = parse_stroke("z").unwrap();
        let window = parse_stroke("Ctrl-w").unwrap();
        assert_eq!(keys.resolve(None, z), Match::Prefix);
        assert_eq!(
            keys.resolve(Some(z), parse_stroke("a").unwrap()),
            Match::Command(Command::ReviewToggleFold)
        );
        assert_eq!(
            keys.resolve(Some(z), parse_stroke("R").unwrap()),
            Match::Command(Command::ReviewUnfoldAll)
        );
        assert_eq!(keys.resolve(None, window), Match::Prefix);
        assert_eq!(keys.resolve(Some(window), z), Match::Command(Command::Zoom));
    }
}
