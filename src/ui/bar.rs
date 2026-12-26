// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Draw the top line, and the message line and action bar below the panes.

use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::Line,
    widgets::Paragraph,
};

use super::{agent_activity_label, icons, short_agent_name};
use crate::{
    app::{App, Hit, HitMap, layout::PaneLayout, message::Button},
    config::{Command, ThemeRole, invocation::Invocation},
};

fn cells(text: &str) -> u16 {
    u16::try_from(Line::raw(text).width()).unwrap_or(u16::MAX)
}

/// Cut the end of a text that does not fit.
fn prefix(text: &str, width: u16) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    if cells(text) <= width {
        return text.to_owned();
    }
    let mut kept = String::new();
    for cluster in text.graphemes(true) {
        if cells(&kept) + cells(cluster) + 1 > width {
            break;
        }
        kept.push_str(cluster);
    }
    if width > 0 {
        kept.push('…');
    }
    kept
}

pub(super) fn draw(frame: &mut Frame<'_>, app: &App, layout: &PaneLayout, hits: &mut HitMap) {
    draw_top(frame, app, layout.top, hits);
    draw_message(frame, app, layout.message, hits);
    draw_actions(frame, app, layout.actions, hits);
}

fn draw_message(frame: &mut Frame<'_>, app: &App, area: Rect, hits: &mut HitMap) {
    let color = |role| Style::new().fg(app.settings.theme.color(role).resolve(app.truecolor));
    let mut left = area.x;
    if let Some(message) = app.message() {
        let button = message.button.map(|(label, action)| {
            (
                format!("[{} {label}]", app.key_hint(Command::MessageAction)),
                action,
            )
        });
        // The button stays and the text gives way.
        let reserved = button.as_ref().map_or(0, |(text, _)| cells(text) + 1);
        let text = prefix(
            message.text.lines().next().unwrap_or_default(),
            area.width.saturating_sub(reserved),
        );
        let width = cells(&text);
        frame.render_widget(
            Paragraph::new(text).style(color(ThemeRole::BarText)),
            Rect::new(left, area.y, width.min(area.width), 1),
        );
        left += width + 1;
        if let Some((text, action)) = button {
            let rect = Rect::new(left, area.y, cells(&text), 1).intersection(area);
            frame.render_widget(
                Paragraph::new(text).style(color(ThemeRole::BarText).add_modifier(Modifier::BOLD)),
                rect,
            );
            hits.insert(rect, Hit::Action(action));
            left += reserved;
        }
    }
    // Where the user is takes only the space that is left.
    let mode = app.interaction_mode_label();
    let gap = if mode.is_empty() { "" } else { "  " };
    let state = format!("{mode}{gap}{}", app.reading_focus_label());
    let width = cells(&state);
    if width <= area.right().saturating_sub(left) {
        frame.render_widget(
            Paragraph::new(state).style(color(ThemeRole::BarText)),
            Rect::new(area.right() - width, area.y, width, 1),
        );
    }
}

/// The place on the left, then progress, the agent and its threads.
fn draw_top(frame: &mut Frame<'_>, app: &App, area: Rect, hits: &mut HitMap) {
    let style = Style::new().fg(app
        .settings
        .theme
        .color(ThemeRole::BarText)
        .resolve(app.truecolor));
    let (project, worktree) = app.place();
    let view = app.view_name();
    let place = worktree.as_ref().unwrap_or(&project).clone();
    let full = worktree.as_ref().map_or_else(
        || format!("{project} · {view}"),
        |name| format!("{project} · {name} · {view}"),
    );
    let mut agent = Vec::new();
    if app.repository.is_some() {
        let icons = icons::Icons::new(app);
        if let Some(binding) = app.current_agent() {
            let name = short_agent_name(&binding.observation);
            let state = agent_activity_label(app, binding.id);
            let label = if state == "unknown" {
                format!("[{}{name}]", icons.prefix("󰚩 "))
            } else {
                format!("[{name} · {}{state}]", icons.activity(&state))
            };
            agent.push((label, Command::AgentStatus));
            agent.push((format!("[{}Threads]", icons.prefix("󰍩 ")), Command::Threads));
        } else {
            agent.push((
                format!("[{}Connect agent]", icons.prefix("󰚩 ")),
                Command::AgentConnect,
            ));
        }
    }
    let needs = app.needs_count();
    let mut first = agent[..agent.len().min(1)].to_vec();
    if needs > 0 {
        let button = (format!("[Needs you {needs}]"), Command::NeedsYou);
        agent.insert(agent.len().min(1), button.clone());
        first.push(button);
    }
    let mut all = Vec::new();
    if let Some(progress) = app.file_progress() {
        all.push((progress, Command::Activity));
    }
    all.extend(agent.iter().cloned());
    let short = format!("{place} · {view}");
    let total = |parts: &[(String, Command)]| -> u16 {
        parts.iter().map(|(text, _)| cells(text) + 2).sum()
    };
    // What goes first when space is short: project, progress, threads, view.
    let (left, right) = [
        (&full, &all),
        (&short, &all),
        (&short, &agent),
        (&short, &first),
        (&place, &agent),
        (&place, &first),
    ]
    .into_iter()
    .find(|(left, right)| cells(left) + total(right) <= area.width)
    .map_or_else(
        || {
            // A long name gives way to the agent while enough of it stays.
            let agent = total(&first);
            if agent + 12 <= area.width {
                (prefix(&place, area.width - agent), first.clone())
            } else {
                (prefix(&place, area.width), Vec::new())
            }
        },
        |(left, right)| (left.clone(), right.clone()),
    );
    let rect = Rect::new(area.x, area.y, cells(&left), 1);
    frame.render_widget(
        Paragraph::new(left).style(style.add_modifier(Modifier::BOLD)),
        rect,
    );
    if app.command_available(Command::Worktrees) {
        hits.insert(rect, Hit::Action(Invocation::plain(Command::Worktrees)));
    }
    let mut end = area.right();
    for (text, command) in right.iter().rev() {
        let width = cells(text);
        let rect = Rect::new(end - width, area.y, width, 1);
        frame.render_widget(Paragraph::new(text.as_str()).style(style), rect);
        hits.insert(rect, Hit::Action(Invocation::plain(*command)));
        end = rect.x.saturating_sub(2);
    }
}

fn draw_actions(frame: &mut Frame<'_>, app: &App, area: Rect, hits: &mut HitMap) {
    let mut free = area.width;
    // Menu and Help lead to everything else, so they are the last to go.
    let mut global: Vec<Button> = Vec::new();
    let [send, menu, help] = app.global_buttons();
    for button in [menu, help, send] {
        let width = cells(&button.text) + u16::from(!global.is_empty());
        if width <= free {
            free -= width;
            global.push(button);
        }
    }
    if global.len() == 3 {
        global.rotate_right(1);
    }
    let mut x = area.x;
    for button in app.focus_buttons() {
        let width = cells(&button.text) + 1;
        if width > free {
            break;
        }
        free -= width;
        draw_button(frame, app, &button, x, area.y, hits);
        x += width;
    }
    let mut x = area.x + (x - area.x) + free;
    for button in &global {
        draw_button(frame, app, button, x, area.y, hits);
        x += cells(&button.text) + 1;
    }
}

fn draw_button(
    frame: &mut Frame<'_>,
    app: &App,
    button: &Button,
    x: u16,
    y: u16,
    hits: &mut HitMap,
) {
    let role = if button.available {
        ThemeRole::BarText
    } else {
        ThemeRole::Muted
    };
    let rect = Rect::new(x, y, cells(&button.text), 1);
    let style = Style::new().fg(app.settings.theme.color(role).resolve(app.truecolor));
    frame.render_widget(Paragraph::new(button.text.as_str()).style(style), rect);
    hits.insert(rect, Hit::Action(button.action.clone()));
}
