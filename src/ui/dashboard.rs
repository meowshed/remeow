// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use crate::config::ThemeRole;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::Line,
    widgets::{Block, Borders, Clear, Paragraph},
};

use crate::{
    app::{App, Hit, HitMap},
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    vcs::display_text,
};

pub(super) fn draw(frame: &mut Frame<'_>, app: &App, area: Rect, hits: &mut HitMap) {
    if area.height < 4 || area.width < 5 {
        return;
    }
    let dashboard = &app.dashboard;
    let theme = &app.settings.theme;
    let color = |choice: crate::config::ThemeColor| choice.resolve(app.truecolor);
    let border = Block::default()
        .title(format!("Dashboard · {}", display_text(&dashboard.profile)))
        .borders(Borders::NONE)
        .title_style(Style::new().fg(color(theme.color(ThemeRole::Accent))));
    let inside = border.inner(area);
    frame.render_widget(Clear, area);
    frame.render_widget(border, area);

    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(inside);
    let filter = if dashboard.editing {
        format!("/{} · Esc finish", dashboard.query.text)
    } else if !dashboard.query.text.is_empty() {
        format!("/{} · / edit", dashboard.query.text)
    } else {
        "/ filter · Enter open · Esc close".into()
    };
    frame.render_widget(
        Paragraph::new(display_text(&filter))
            .style(Style::new().fg(color(theme.color(ThemeRole::Muted)))),
        header,
    );
    let columns = if body.width >= 98 && dashboard.panels.len() > 1 {
        2
    } else {
        1
    };
    let areas = Layout::default()
        .direction(Direction::Horizontal)
        .constraints(vec![Constraint::Fill(1); columns])
        .spacing(u16::from(columns > 1))
        .split(body);
    let visible: Vec<_> = dashboard.visible().collect();
    let mut groups = vec![Vec::<(Line<'static>, Option<usize>)>::new(); columns];
    for (number, panel) in dashboard.panels.iter().enumerate() {
        let lines = &mut groups[number % columns];
        lines.push((
            Line::from(panel.title.clone()).style(
                Style::new()
                    .fg(color(theme.color(ThemeRole::Accent)))
                    .add_modifier(Modifier::BOLD),
            ),
            None,
        ));
        if let Some(error) = &panel.error {
            lines.push((
                Line::from(display_text(error))
                    .style(Style::new().fg(color(theme.color(ThemeRole::Error)))),
                None,
            ));
            continue;
        }
        let mut count = 0;
        for (index, _, item) in visible
            .iter()
            .copied()
            .filter(|(_, group, _)| std::ptr::eq(*group, panel))
        {
            let active = index == dashboard.selected;
            let arrow = if active {
                ">"
            } else if item.action.is_some() {
                "·"
            } else {
                " "
            };
            let icon = if matches!(
                item.action,
                Some(crate::app::dashboard::Action::OpenWorkspace(_, _))
            ) {
                super::icons::Icons::new(app).folder()
            } else {
                ""
            };
            let mut line = Line::from(format!("{arrow} {icon}{}", item.text));
            if active {
                line = line.style(
                    Style::new()
                        .fg(color(theme.color(ThemeRole::Accent)))
                        .add_modifier(Modifier::BOLD),
                );
            }
            lines.push((line, Some(index)));
            count += 1;
        }
        if count == 0 {
            lines.push((
                Line::raw(if dashboard.query.text.is_empty() {
                    "No entries"
                } else {
                    "No matches"
                })
                .style(Style::new().fg(color(theme.color(ThemeRole::Muted)))),
                None,
            ));
        }
    }
    for (column, rect) in groups.into_iter().zip(areas.iter().copied()) {
        let height = usize::from(rect.height);
        let start = column
            .iter()
            .position(|(_, index)| *index == Some(dashboard.selected))
            .map_or(0, |row| row.saturating_sub(height.saturating_sub(1)));
        let lines = column
            .into_iter()
            .skip(start)
            .take(height)
            .enumerate()
            .map(|(offset, (line, row))| {
                if let Some(row) = row {
                    hits.insert(
                        Rect::new(rect.x, rect.y + offset as u16, rect.width, 1),
                        Hit::Action(Invocation {
                            command: Command::DashboardRow,
                            argument: Argument::Number(row + 1),
                        }),
                    );
                }
                line
            })
            .collect::<Vec<_>>();
        frame.render_widget(
            Paragraph::new(lines).style(Style::new().fg(color(theme.color(ThemeRole::Text)))),
            rect,
        );
    }
    let text = if let Some(notice) = &dashboard.notice {
        display_text(notice)
    } else {
        "[Profile] [Refresh] · j/k navigate".into()
    };
    frame.render_widget(
        Paragraph::new(text).style(Style::new().fg(color(theme.color(ThemeRole::Muted)))),
        footer,
    );
    if dashboard.notice.is_none() {
        for (offset, width, command) in [
            (0, 9, Command::DashboardProfile),
            (10, 9, Command::DashboardRefresh),
        ] {
            if footer.width >= offset + width {
                hits.insert(
                    Rect::new(footer.x + offset, footer.y, width, 1),
                    Hit::Action(Invocation::plain(command)),
                );
            }
        }
    }
}
