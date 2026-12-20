pub mod terminal;

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Style},
    text::Line,
    widgets::{Block, Borders, Clear, Paragraph},
};

use crate::app::{App, MIN_DRAWER_HEIGHT, MIN_SIDE_WIDTH, Modal, Mode, Pane};

pub fn draw(frame: &mut Frame<'_>, app: &App) {
    let area = frame.area();
    let [body, status] = Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(area);
    if app.zoom {
        draw_pane(frame, app, app.focus, body);
    } else {
        draw_panes(frame, app, body);
    }
    let mode = match app.mode {
        Mode::Normal => "NORMAL",
        Mode::Visual => "VISUAL",
    };
    let hint = if app.window_prefix {
        "Ctrl-w  h/j/k/l focus · v context · s drawer · z zoom"
    } else {
        "? help"
    };
    frame.render_widget(
        Paragraph::new(format!("{mode}  {}  {hint}", app.focus.label())),
        status,
    );
    if let Some(modal) = &app.modal {
        draw_modal(frame, app, modal, area);
    }
}

fn draw_panes(frame: &mut Frame<'_>, app: &App, body: Rect) {
    let drawer_height = if app.pane_visible(Pane::Drawer) {
        (body.height / 3).min(8)
    } else {
        0
    };
    let [top, drawer] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(drawer_height)]).areas(body);
    let sidebar_width = if app.pane_visible(Pane::Sidebar) {
        (top.width / 4).min(26)
    } else {
        0
    };
    let context_width = if app.pane_visible(Pane::Context) {
        top.width / 3
    } else {
        0
    };
    let [sidebar, main, context] = Layout::horizontal([
        Constraint::Length(sidebar_width),
        Constraint::Fill(1),
        Constraint::Length(context_width),
    ])
    .areas(top);

    for (pane, rect) in [
        (Pane::Sidebar, sidebar),
        (Pane::Main, main),
        (Pane::Context, context),
        (Pane::Drawer, drawer),
    ] {
        if rect.width != 0 && rect.height != 0 {
            draw_pane(frame, app, pane, rect);
        }
    }
}

fn draw_pane(frame: &mut Frame<'_>, app: &App, pane: Pane, area: Rect) {
    let mut block = Block::default().title(pane.label()).borders(Borders::ALL);
    if pane == app.focus {
        block = block.border_style(Style::new().fg(Color::Cyan));
    }
    let content = match pane {
        Pane::Main => app.workspace.as_str(),
        Pane::Sidebar | Pane::Context | Pane::Drawer => "",
    };
    frame.render_widget(Paragraph::new(content).block(block), area);
}

fn help_lines(app: &App, area: Rect) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    if area.width >= MIN_SIDE_WIDTH {
        lines.extend([
            Line::from("e                  Toggle sidebar"),
            Line::from("Ctrl-w v           Toggle context"),
        ]);
    }
    if area.height >= MIN_DRAWER_HEIGHT {
        lines.push(Line::from("Ctrl-w s           Toggle drawer"));
    }
    let has_auxiliary = [Pane::Sidebar, Pane::Context, Pane::Drawer]
        .into_iter()
        .any(|pane| app.pane_visible(pane));
    if app.zoom {
        lines.push(Line::from("Ctrl-w z           Restore pane layout"));
    } else if has_auxiliary {
        lines.extend([
            Line::from("Ctrl-w h/j/k/l     Focus an open pane"),
            Line::from("Ctrl-w z           Zoom the focused pane"),
        ]);
    }
    lines.extend([
        Line::from("V / Esc            Enter / leave Visual mode"),
        Line::from(":                  Command prompt"),
        Line::from("q / Esc            Close help"),
        Line::from(":quit / Ctrl-c     Quit"),
    ]);
    lines
}

fn draw_modal(frame: &mut Frame<'_>, app: &App, modal: &Modal, area: Rect) {
    let (title, lines) = match modal {
        Modal::Help => ("Keys", help_lines(app, area)),
        Modal::Prompt { text, unknown } => {
            let hint = if *unknown {
                "Unknown command. Try :help or :quit."
            } else {
                "Enter to run · Esc to cancel"
            };
            (
                "Command",
                vec![Line::from(format!(":{text}")), Line::from(hint)],
            )
        }
    };
    let width = area.width.min(56);
    let height = area
        .height
        .min(u16::try_from(lines.len() + 2).unwrap_or(u16::MAX));
    let rect = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Paragraph::new(lines).block(Block::default().title(title).borders(Borders::ALL)),
        rect,
    );
}
