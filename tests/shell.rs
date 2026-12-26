// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};
use remeow::{
    app::{App, Update},
    ui,
};

fn key(app: &mut App, code: KeyCode, modifiers: KeyModifiers) -> Update {
    app.handle(Event::Key(KeyEvent::new(code, modifiers)))
}

fn normal(app: &mut App, ch: char) -> Update {
    key(app, KeyCode::Char(ch), KeyModifiers::NONE)
}

fn window(app: &mut App, ch: char) {
    key(app, KeyCode::Char('w'), KeyModifiers::CONTROL);
    normal(app, ch);
}

fn render(app: &App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| ui::draw(frame, app)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..height)
        .map(|y| {
            (0..width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn fixed_panes_zoom_and_keep_focus_through_help_and_compact_resize() {
    let mut app = App::new("test-workspace", 100, 24);
    app.use_keys(remeow::config::KeySet::Vim);
    normal(&mut app, ' ');
    normal(&mut app, 'e');
    window(&mut app, 'v');
    window(&mut app, 's');
    window(&mut app, 'k');
    window(&mut app, 'l');
    let wide = render(&app, 100, 24);
    for label in ["Sidebar", "Context", "Drawer", "NORMAL  Context"] {
        assert!(wide.contains(label), "missing {label}");
    }

    normal(&mut app, '?');
    app.handle(Event::Paste("focus context pane".into()));
    assert!(render(&app, 100, 24).contains("Focus context pane"));
    key(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    key(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert!(render(&app, 100, 24).contains("NORMAL  Context"));
    window(&mut app, 'z');
    assert!(!render(&app, 100, 24).contains("Sidebar"));

    app.handle(Event::Resize(40, 10));
    let compact = render(&app, 40, 10);
    assert!(compact.contains("NORMAL  Context"));
    assert!(!compact.contains("Sidebar"));
    assert!(!compact.contains("Drawer"));
    window(&mut app, 'h');
    assert!(render(&app, 40, 10).contains("test-workspace"));
    normal(&mut app, '?');
    app.handle(Event::Paste("command prompt".into()));
    assert!(render(&app, 40, 10).contains("Command prompt"));
}

#[test]
fn visual_and_prompt_do_not_turn_text_input_into_global_commands() {
    let mut app = App::new("workspace", 80, 20);
    app.use_keys(remeow::config::KeySet::Vim);
    normal(&mut app, 'V');
    assert!(render(&app, 80, 20).contains("VISUAL"));
    key(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    normal(&mut app, ':');
    assert_eq!(normal(&mut app, 'q'), Update::Redraw);
    assert!(render(&app, 80, 20).contains(":q"));
    key(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    normal(&mut app, ':');
    app.handle(Event::Paste("help\n".into()));
    assert!(!render(&app, 80, 20).contains("Toggle sidebar"));
    assert_eq!(
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE),
        Update::Redraw
    );
    app.handle(Event::Paste("toggle sidebar".into()));
    assert!(render(&app, 80, 20).contains("Toggle sidebar"));
}
