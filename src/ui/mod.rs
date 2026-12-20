pub mod terminal;

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Style,
    text::Line,
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};

use crate::app::{App, Modal, Mode, Pane};
use crate::config::Command;
use crate::vcs::{ChangeKind, Content, Unavailable, display_path, display_text};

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
    let hint = if app.prefix.is_some() {
        "Key prefix · Esc cancel".into()
    } else {
        app.settings
            .keymap
            .bindings()
            .filter(|(_, command)| *command == Command::Help)
            .min_by_key(|(key, _)| key.len())
            .map_or_else(String::new, |(key, _)| format!("{key} help"))
    };
    frame.render_widget(
        Paragraph::new(format!("{mode}  {}  {hint}", app.focus.label()))
            .style(Style::new().fg(app.settings.theme.status.resolve(app.truecolor))),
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
    let theme = &app.settings.theme;
    let border = if pane == app.focus {
        theme.active_border
    } else {
        theme.border
    };
    let block = Block::default()
        .title(pane.label())
        .borders(Borders::ALL)
        .border_style(Style::new().fg(border.resolve(app.truecolor)));
    let lines = match pane {
        Pane::Main => workspace_lines(app, usize::from(area.height.saturating_sub(2))),
        Pane::Sidebar | Pane::Context | Pane::Drawer => Vec::new(),
    };
    frame.render_widget(
        Paragraph::new(lines)
            .style(Style::new().fg(theme.text.resolve(app.truecolor)))
            .block(block),
        area,
    );
}

fn workspace_lines(app: &App, height: usize) -> Vec<Line<'static>> {
    let mut lines = vec![Line::from(display_path(&app.workspace))];
    if let Some(notice) = &app.config_notice {
        lines.push(
            Line::from(display_text(notice))
                .style(Style::new().fg(app.settings.theme.muted.resolve(app.truecolor))),
        );
    }
    if let Some(view) = &app.repository {
        let comparison = &view.comparison;
        let label = display_text(&comparison.base.label);
        let revision = comparison.base.revision.as_ref().map_or_else(
            || "empty tree".into(),
            |revision| revision.id.chars().take(12).collect::<String>(),
        );
        lines.push(Line::from(format!("Git  ·  Base {label} ({revision})")));
        let (mut staged, mut unstaged, mut untracked, mut incomplete) = (0, 0, 0, 0);
        for file in &comparison.changes {
            staged += usize::from(file.provenance.staged);
            unstaged += usize::from(file.provenance.unstaged);
            untracked += usize::from(file.provenance.untracked);
            incomplete += usize::from(file.provenance.incomplete);
        }
        lines.push(Line::from(format!(
            "{staged} staged · {unstaged} unstaged · {untracked} untracked · {incomplete} incomplete"
        )));
        if !comparison.ignored.is_empty() {
            lines.push(Line::from(format!(
                "{} ignored paths",
                comparison.ignored.len()
            )));
        }
        let reserved = usize::from(app.repository_notice.is_some());
        let slots = height.saturating_sub(lines.len() + reserved);
        for change in comparison.changes.iter().take(slots) {
            let state = match change.kind {
                ChangeKind::Added if change.provenance.untracked => "untracked",
                ChangeKind::Added => "added",
                ChangeKind::Deleted => "deleted",
                ChangeKind::Modified => "modified",
                ChangeKind::Renamed => "renamed",
                ChangeKind::Conflict => "conflict",
                ChangeKind::IndexOnly => "index only",
                ChangeKind::Unavailable => {
                    match change.working.as_ref().map(|file| &file.content) {
                        Some(Content::Unavailable(Unavailable::Sparse)) => "sparse",
                        Some(Content::Unavailable(Unavailable::Obstructed)) => "obstructed",
                        Some(Content::Oversized { .. }) => "oversized",
                        _ => "unavailable",
                    }
                }
            };
            lines.push(Line::from(format!(
                "{state:>12}  {}",
                display_path(&change.path)
            )));
        }
    }
    if let Some(notice) = &app.repository_notice {
        lines.push(Line::from(display_text(notice)));
    }
    lines
}

fn help_lines(app: &App) -> Vec<Line<'static>> {
    let mut groups: Vec<(Command, Vec<String>)> = Vec::new();
    for (key, command) in app
        .settings
        .keymap
        .bindings()
        .filter(|(_, command)| app.command_available(*command))
    {
        if let Some((_, keys)) = groups.iter_mut().find(|(existing, _)| *existing == command) {
            keys.push(key);
        } else {
            groups.push((command, vec![key]));
        }
    }
    let mut lines = vec![Line::from("Esc close help · Ctrl-c quit · :reload config")];
    lines.extend(groups.into_iter().map(|(command, keys)| {
        Line::from(format!("{:<23} {}", keys.join(" / "), command.label()))
    }));
    if app.repository.is_some() {
        lines.extend([
            Line::from(":base REV          Select a comparison base"),
            Line::from(":worktrees         List worktrees"),
            Line::from(":refresh           Refresh comparison"),
        ]);
    }
    lines
}

fn draw_modal(frame: &mut Frame<'_>, app: &App, modal: &Modal, area: Rect) {
    let (title, lines) = match modal {
        Modal::Help => ("Keys", help_lines(app)),
        Modal::ConfigError { message } => {
            let mut lines = message
                .lines()
                .map(|line| Line::from(display_text(line)))
                .collect::<Vec<_>>();
            lines.push(Line::from("Esc to close"));
            ("Config error", lines)
        }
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
        Modal::Worktrees { selected } => {
            let mut lines = Vec::new();
            if let Some(view) = &app.repository {
                let visible = usize::from(area.height.saturating_sub(3));
                let first = selected.saturating_sub(visible.saturating_sub(1));
                for (index, workspace) in
                    view.worktrees.iter().enumerate().skip(first).take(visible)
                {
                    let active = workspace.root == view.comparison.workspace.root;
                    let state = if !workspace.available {
                        " · unavailable"
                    } else if active {
                        let dirty = view.comparison.changes.iter().any(|change| {
                            change.provenance.staged
                                || change.provenance.unstaged
                                || change.provenance.untracked
                                || change.kind == ChangeKind::Conflict
                        });
                        if dirty {
                            " · active, dirty"
                        } else {
                            " · active"
                        }
                    } else if workspace.locked {
                        " · locked"
                    } else {
                        " · status unscanned"
                    };
                    let branch = workspace.branch.as_deref().map_or_else(
                        || "detached".into(),
                        |branch| display_text(branch.strip_prefix("refs/heads/").unwrap_or(branch)),
                    );
                    lines.push(Line::from(format!(
                        "{} {}  {} ({branch}){state}",
                        if index == *selected { ">" } else { " " },
                        index + 1,
                        display_path(&workspace.root)
                    )));
                }
                lines.push(Line::from("j/k move · Enter switch · Esc close"));
            } else {
                lines.push(Line::from("No Git worktree found"));
            }
            ("Worktrees", lines)
        }
    };
    let diagnostic = matches!(modal, Modal::ConfigError { .. });
    let width = area.width.min(if diagnostic { 92 } else { 56 });
    let desired_height = if diagnostic {
        10
    } else {
        u16::try_from(lines.len() + 2).unwrap_or(u16::MAX)
    };
    let height = area.height.min(desired_height);
    let rect = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, rect);
    let paragraph = Paragraph::new(lines)
        .style(Style::new().fg(app.settings.theme.text.resolve(app.truecolor)))
        .block(
            Block::default()
                .title(title)
                .borders(Borders::ALL)
                .border_style(
                    Style::new().fg(app.settings.theme.modal_border.resolve(app.truecolor)),
                ),
        );
    frame.render_widget(
        if diagnostic {
            paragraph.wrap(Wrap { trim: false })
        } else {
            paragraph
        },
        rect,
    );
}
