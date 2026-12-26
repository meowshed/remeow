// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Windows for settings, agents and language servers.

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    style::Modifier,
    text::{Line, Span},
};

use super::{
    popup,
    window::{BACK, CLOSE, PLAIN, Window, enter, letter},
};
use crate::{
    app::{App, HitMap, layout::wrap_cells, theme_picker, workspace_sessions},
    config::{Command, KEPT_NOTICE},
    vcs::{display_path, display_text},
};

/// A field with the end of the text and the caret.
fn field(label: &str, text: &str, columns: u16) -> Line<'static> {
    let room = usize::from(columns).saturating_sub(label.chars().count() + 1);
    let text = display_text(text);
    let shown = super::conversations::fit_place(&text, room);
    Line::from(vec![
        label.to_owned().into(),
        shown.into(),
        Span::styled(" ", Modifier::REVERSED),
    ])
}

/// The program works, and nothing can be chosen.
pub(super) fn draw_waiting(
    frame: &mut Frame<'_>,
    app: &App,
    (title, text): (&str, &str),
    can_close: bool,
    area: Rect,
    hits: &mut HitMap,
) {
    let mut window = Window::new(app, area, title, popup::SMALL);
    window.row(text);
    let buttons: &[_] = if can_close { &[CLOSE] } else { &[] };
    window.draw(frame, buttons, area, hits);
}

/// The selected color scheme is used at once.
pub(super) fn draw_themes(
    frame: &mut Frame<'_>,
    app: &App,
    picker: &theme_picker::Picker,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let mut window = Window::new(app, area, "Color scheme", popup::SMALL);
    window
        .rows
        .push(field("Search: ", &picker.query, window.columns));
    window.row(&format!("{} of {}", picker.rows.len(), picker.total()));
    window.space();
    if picker.rows.is_empty() {
        window.row("No scheme has this name.");
    }
    let rows: Vec<_> = picker
        .rows
        .iter()
        .map(|id| {
            let used = if picker.used() == *id { "in use" } else { "" };
            format!("{:<40} {used}", display_text(id))
        })
        .collect();
    let room = window.room(0);
    window.list(&rows, picker.selected, room, Command::ThemeRow);
    let restore = ("Esc", "Restore", KeyCode::Esc, PLAIN);
    if picker.rows.is_empty() {
        window.draw(frame, &[restore], area, hits)
    } else {
        window.draw(frame, &[enter("Use"), restore], area, hits)
    }
}

pub(super) fn draw_problem(
    frame: &mut Frame<'_>,
    app: &App,
    message: &str,
    area: Rect,
    hits: &mut HitMap,
) {
    let mut window = Window::new(app, area, "Problem in the settings", popup::MEDIUM);
    let kept = app.config_notice.as_deref() == Some(KEPT_NOTICE);
    let room = window.room(if kept { 2 } else { 0 });
    let columns = window.columns;
    window.rows.extend(
        message
            .lines()
            .flat_map(|line| {
                let line = display_text(line);
                // The spaces show the place in the file, so they stay.
                if line.starts_with(' ') || line.contains("  ") {
                    wrap_cells(&line, columns)
                        .into_iter()
                        .map(Line::raw)
                        .collect()
                } else {
                    popup::prose(&line, columns)
                }
            })
            .take(room),
    );
    if kept {
        window.space();
        window.row("The settings from before are still used.");
    }
    window.draw(frame, &[letter("r", "Load again", 'r'), CLOSE], area, hits);
}

/// The path of a file that describes a running agent.
pub(super) fn draw_target(
    frame: &mut Frame<'_>,
    app: &App,
    worktree: Option<&std::path::Path>,
    path: &str,
    area: Rect,
    hits: &mut HitMap,
) {
    let mut window = Window::new(app, area, "Read a target file", popup::MEDIUM);
    let worktree = worktree.map_or_else(|| "as the file says".into(), display_path);
    window.row(&format!("Worktree: {worktree}"));
    window
        .rows
        .push(field("Target file: ", path, window.columns));
    window.space();
    window.prose("The file is JSON and names the agent and where it runs. You see the agent before it is connected.");
    let mut buttons = Vec::new();
    if !path.is_empty() {
        buttons.push(enter("Continue"));
    }
    if app.command_available(Command::Worktrees) {
        buttons.push((
            "Ctrl-w",
            "Worktree…",
            KeyCode::Char('w'),
            KeyModifiers::CONTROL,
        ));
    }
    buttons.push(BACK);
    window.draw(frame, &buttons, area, hits);
}

/// What ReMeow can do with each agent in the settings.
pub(super) fn draw_agents(
    frame: &mut Frame<'_>,
    app: &App,
    offset: usize,
    area: Rect,
    hits: &mut HitMap,
) {
    let catalogue = crate::adapter::lifecycle::Catalogue::from_settings(&app.settings);
    let mut window = Window::new(app, area, "Agent setup", popup::MEDIUM);
    let mut rows = Vec::new();
    for adapter in catalogue.adapters.iter().skip(offset) {
        let used = catalogue.defaults.adapter.as_ref() == Some(&adapter.id);
        rows.push(format!(
            "{}{}",
            display_text(&adapter.id),
            if used { " · used by default" } else { "" }
        ));
        let abilities: Vec<_> = [
            (adapter.discover, "find running agents"),
            (adapter.launch, "start an agent"),
            (adapter.focus, "open its terminal"),
            (adapter.chat_wake, "tell it about messages"),
            (adapter.review_wake, "tell it about reviews"),
        ]
        .into_iter()
        .filter_map(|(works, text)| works.then_some(text))
        .collect();
        let can = if abilities.is_empty() {
            "read a target file".into()
        } else {
            abilities.join(", ")
        };
        rows.extend(
            popup::prose(&format!("Can {can}."), window.columns.saturating_sub(2))
                .into_iter()
                .map(|line| format!("  {line}")),
        );
        for (id, agent) in &adapter.agents {
            let models = if agent.models.is_empty() {
                "its own default model".into()
            } else {
                display_text(&agent.models.join(", "))
            };
            rows.push(format!("  {}: {models}", display_text(id)));
        }
    }
    if rows.is_empty() {
        window.row("There are no agents in the settings.");
        window.space();
        if let Some(path) = crate::config::user_file() {
            window.prose("1. Add an agent to your settings:");
            window.row(&format!("   {}", display_path(&path)));
        } else {
            window.prose("1. Add an agent to your settings.");
        }
        window.prose("Copy one of examples/adapters/*-config.star with the .star file it loads. There is one for Claude Code, Codex, OpenCode, Copilot, Pi and Antigravity.");
        window.prose("2. Run :reload_config. Then :agent_setup lists the agent.");
        let send = app.key_hint(Command::Send);
        window.prose(&format!("3. Start or connect it with {send}."));
        window.space();
        window.prose("GETTING_STARTED.md goes through it step by step.");
    }
    let room = window.room(0);
    let more = rows.len() > room;
    for row in rows.iter().take(room) {
        window.row(row);
    }
    let mut buttons = Vec::new();
    if more {
        buttons.push(letter("j", "More", 'j'));
    }
    if offset > 0 {
        buttons.push(letter("k", "Up", 'k'));
    }
    buttons.push(CLOSE);
    window.draw(frame, &buttons, area, hits);
}

/// Everything that will run is shown before the answer.
pub(super) fn draw_server(
    frame: &mut Frame<'_>,
    app: &App,
    offset: u16,
    area: Rect,
    hits: &mut HitMap,
) {
    let Some(plan) = &app.language.preview else {
        return;
    };
    let mut window = Window::new(app, area, "Start language server", popup::MEDIUM);
    window.prose("It reads the code in this folder to find definitions, uses and errors.");
    window.space();
    let mut text = vec![
        format!("Server     {}", display_text(&plan.key.id)),
        format!("Folder     {}", display_path(&plan.key.root)),
        format!("Program    {}", display_path(&plan.executable)),
    ];
    text.extend(
        plan.declaration.value.argv[1..]
            .iter()
            .enumerate()
            .map(|(index, arg)| format!("Argument {} {arg:?}", index + 1)),
    );
    if let Some(path) = &plan.declaration.origin.source {
        text.push(format!("Set in     {}", display_path(path)));
    }
    let names = plan.declaration.value.env_allow.join(", ");
    text.push(format!(
        "Variables  {}",
        if names.is_empty() {
            "none"
        } else {
            names.as_str()
        }
    ));
    let rows: Vec<_> = text
        .iter()
        .flat_map(|line| wrap_cells(line, window.columns))
        .collect();
    let room = window.room(0);
    let first = usize::from(offset).min(rows.len().saturating_sub(room));
    let more = first + room < rows.len();
    window
        .rows
        .extend(rows.into_iter().skip(first).take(room).map(Line::raw));
    let mut buttons = vec![
        enter("Start"),
        ("Esc", "Not now", KeyCode::Esc, PLAIN),
        letter("n", "Never here", 'n'),
    ];
    if more {
        buttons.push(letter("j", "More", 'j'));
    }
    window.draw(frame, &buttons, area, hits);
}

/// Saved layouts, or the worktrees in one of them.
pub(super) fn draw_layouts(
    frame: &mut Frame<'_>,
    app: &App,
    dialog: &workspace_sessions::Dialog,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let (title, selected, rows, removable) = app.workspace_dialog_rows(dialog);
    let mut window = Window::new(app, area, &title, popup::MEDIUM);
    let layouts = matches!(dialog, workspace_sessions::Dialog::Sessions { .. });
    if rows.is_empty() {
        window.prose(if layouts {
            "No layouts are saved. :save_layout saves the open worktrees and panes."
        } else {
            "This layout has no worktrees."
        });
    }
    let room = window.room(0);
    window.list(&rows, selected, room, Command::WorkspaceSessionRow);
    let mut buttons = Vec::new();
    if !rows.is_empty() {
        buttons.push(enter("Open"));
    }
    if removable {
        buttons.push(letter("x", "Remove from layout", 'x'));
    }
    buttons.push(CLOSE);
    window.draw(frame, &buttons, area, hits)
}
