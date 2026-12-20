use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::Pane;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Close,
    Help,
    Prompt,
    Visual,
    WindowPrefix,
    Focus(Pane),
    Toggle(Pane),
    Zoom,
    Compare,
    JumpForward,
    Refresh,
    Interrupt,
}

pub(super) fn command(key: KeyEvent, window_prefix: bool) -> Option<Command> {
    if key.kind == KeyEventKind::Release {
        return None;
    }
    if key.modifiers == KeyModifiers::CONTROL {
        return match key.code {
            KeyCode::Char('c') => Some(Command::Interrupt),
            KeyCode::Char('w') => Some(Command::WindowPrefix),
            KeyCode::Char('h') => Some(Command::Focus(Pane::Sidebar)),
            KeyCode::Char('j') => Some(Command::Focus(Pane::Drawer)),
            KeyCode::Char('k') => Some(Command::Focus(Pane::Main)),
            KeyCode::Char('l') => Some(Command::Focus(Pane::Context)),
            KeyCode::Char('i') => Some(Command::JumpForward),
            _ => None,
        };
    }
    if key.modifiers == KeyModifiers::ALT && key.code == KeyCode::Char('i') {
        return Some(Command::JumpForward);
    }
    if !matches!(key.modifiers, KeyModifiers::NONE | KeyModifiers::SHIFT) {
        return None;
    }
    if window_prefix {
        return match key.code {
            KeyCode::Char('h') => Some(Command::Focus(Pane::Sidebar)),
            KeyCode::Char('j') => Some(Command::Focus(Pane::Drawer)),
            KeyCode::Char('k') => Some(Command::Focus(Pane::Main)),
            KeyCode::Char('l') => Some(Command::Focus(Pane::Context)),
            KeyCode::Char('v') => Some(Command::Toggle(Pane::Context)),
            KeyCode::Char('s') => Some(Command::Toggle(Pane::Drawer)),
            KeyCode::Char('z') => Some(Command::Zoom),
            _ => None,
        };
    }
    match key.code {
        KeyCode::Char('q') | KeyCode::Esc => Some(Command::Close),
        KeyCode::Char('?') => Some(Command::Help),
        KeyCode::Char(':') => Some(Command::Prompt),
        KeyCode::Char('V') => Some(Command::Visual),
        KeyCode::Char('e') => Some(Command::Toggle(Pane::Sidebar)),
        KeyCode::Char('r') => Some(Command::Refresh),
        KeyCode::Tab => Some(Command::Compare),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_tab_keeps_its_meaning_and_alt_i_reaches_jump_forward() {
        assert_eq!(
            command(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE), false),
            Some(Command::Compare)
        );
        for modifier in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
            assert_eq!(
                command(KeyEvent::new(KeyCode::Char('i'), modifier), false),
                Some(Command::JumpForward)
            );
        }
    }

    #[test]
    fn zoom_has_a_dedicated_prefix_and_plain_z_remains_free() {
        let z = KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE);
        assert_eq!(command(z, false), None);
        assert_eq!(command(z, true), Some(Command::Zoom));
    }
}
