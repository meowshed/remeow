// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! The agent of this worktree: what it does, starting one and connecting one.

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    style::Style,
    text::Line,
};

use super::{composer, conversations::fit, popup};
use crate::{
    app::{
        App, Hit, HitMap, binding,
        launch::{AgentRow, Dialog, StartField, StartForm},
    },
    config::{
        Command, ThemeRole,
        invocation::{Argument, Invocation},
    },
    vcs::{display_path, display_text},
};

type Keys = Vec<(&'static str, &'static str, KeyCode, KeyModifiers)>;
type Row = (Line<'static>, Option<Hit>);

const TEXT: usize = 8;

fn plain(key: &'static str, label: &'static str, code: KeyCode) -> Keys {
    vec![(key, label, code, KeyModifiers::NONE)]
}

fn row(text: impl Into<String>) -> Row {
    (Line::raw(text.into()), None)
}

fn pick(index: usize) -> Hit {
    Hit::Action(Invocation {
        command: Command::ChooseAgent,
        argument: Argument::Number(index + 1),
    })
}

fn window(
    frame: &mut Frame<'_>,
    app: &App,
    title: &str,
    rows: Vec<Row>,
    keys: &Keys,
    area: Rect,
    hits: &mut HitMap,
) -> Rect {
    let wanted = u16::try_from(rows.len() + 2).unwrap_or(u16::MAX);
    let rect = popup::place(area, popup::SMALL, wanted);
    let inner = popup::frame(frame, app, title, rect, hits);
    for (row, (line, hit)) in inner.rows().zip(rows) {
        frame.render_widget(line, row);
        if let Some(hit) = hit {
            hits.insert(row, hit);
        }
    }
    popup::buttons(frame, app, rect, keys, hits);
    inner
}

fn warning(app: &App) -> Style {
    Style::new().fg(app
        .settings
        .theme
        .color(ThemeRole::Warning)
        .resolve(app.truecolor))
}

fn notice(app: &App, text: Option<&String>, width: u16) -> Vec<Row> {
    text.map(|text| {
        popup::prose(&display_text(text), width)
            .into_iter()
            .take(4)
            .map(|line| (line.style(warning(app)), None))
            .collect()
    })
    .unwrap_or_default()
}

/// The agent window: its state, and everything that can be done with it.
pub(super) fn draw_status(
    frame: &mut Frame<'_>,
    app: &App,
    selected: usize,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let width = popup::content_width(area.width, popup::SMALL);
    let columns = usize::from(width);
    let agent = app.current_agent();
    let mut rows = Vec::new();
    rows.push(row(agent.map_or_else(
        || "No agent is connected.".into(),
        |agent| {
            let name = super::short_agent_name(&agent.observation);
            match super::agent_activity_label(app, agent.id).as_str() {
                "unknown" => name,
                state => format!("{name} · {state}"),
            }
        },
    )));
    rows.extend(notice(app, app.chat.notice.as_ref(), width));
    rows.push(row(""));
    for (index, entry) in app.agent_rows().into_iter().enumerate() {
        let (key, label) = match entry {
            AgentRow::Open => ('o', "Open the agent".to_owned()),
            AgentRow::Start => ('n', "Start an agent…".into()),
            AgentRow::Use if agent.is_some() => ('u', "Use another running agent…".into()),
            AgentRow::Use => ('u', "Use a running agent…".into()),
            AgentRow::Disconnect => ('d', "Disconnect".into()),
        };
        let pointer = if index == selected { ">" } else { " " };
        rows.push((
            Line::raw(format!("{pointer} {label:<48} {key}")),
            Some(Hit::Key(KeyCode::Char(key), KeyModifiers::NONE)),
        ));
    }
    if let Some(agent) = agent {
        rows.push(row(""));
        let target = &agent.observation;
        for text in [
            format!("Folder   {}", display_path(&target.workspace)),
            format!("Session  {}", display_text(&target.instance)),
        ] {
            rows.push(row(fit(&text, columns)));
        }
    }
    let title = app.workspace.file_name().map_or_else(
        || "Agent".into(),
        |name| format!("Agent · {}", display_text(&name.to_string_lossy())),
    );
    let mut keys = plain("Enter", "Choose", KeyCode::Enter);
    keys.extend(plain("Esc", "Close", KeyCode::Esc));
    let inner = window(frame, app, &title, rows, &keys, area, hits);
    popup::mark_current_row(frame, app, inner)
}

/// Connecting needs an answer only when the result is not clear.
pub(super) fn draw_confirm(
    frame: &mut Frame<'_>,
    app: &App,
    preview: &binding::Preview,
    area: Rect,
    hits: &mut HitMap,
) {
    let width = popup::content_width(area.width, popup::SMALL);
    let columns = usize::from(width);
    let target = &preview.observation;
    let mut rows = notice(app, app.launch_notice.as_ref(), width);
    let mut facts = vec![
        format!("Agent     {}", display_text(&target.label)),
        format!("Folder    {}", display_path(&target.workspace)),
        format!("Session   {}", display_text(&target.instance)),
    ];
    if let Some(previous) = &preview.previous {
        facts.push(format!(
            "Replaces  {}. It keeps its reviews.",
            super::short_agent_name(&previous.observation)
        ));
    }
    rows.extend(facts.into_iter().map(|text| row(fit(&text, columns))));
    let mut keys = plain("Enter", "Connect", KeyCode::Enter);
    keys.extend(plain("Esc", "Cancel", KeyCode::Esc));
    window(frame, app, "Connect this agent?", rows, &keys, area, hits);
}

pub(super) fn draw(
    frame: &mut Frame<'_>,
    app: &App,
    dialog: &Dialog,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let width = popup::content_width(area.width, popup::SMALL);
    let columns = usize::from(width);
    let esc = |label| plain("Esc", label, KeyCode::Esc);
    let (title, rows, keys) = match dialog {
        Dialog::Start(form) => return draw_start(frame, app, form, area, hits),
        Dialog::Preparing(_) => (
            "Start an agent",
            vec![row("Reading the command…")],
            esc("Back"),
        ),
        Dialog::Preview { plan, .. } => {
            let mut rows = vec![row("Start runs this command in the folder below."), row("")];
            rows.extend(
                command(&plan.preview.profile)
                    .iter()
                    .flat_map(|text| super::conversations::wrap(text, width))
                    .map(|line| (line, None)),
            );
            rows.push(row(""));
            rows.push(row(fit(
                &format!("Folder  {}", display_path(&plan.preview.worktree)),
                columns,
            )));
            ("Start an agent › Exact command", rows, esc("Back"))
        }
        Dialog::Starting(form) => (
            "Starting an agent",
            vec![row(format!(
                "Waiting for the session of {}…",
                form.choice().map_or("the agent", |choice| &choice.agent)
            ))],
            esc("Continue in background"),
        ),
        Dialog::DiscoverSelect {
            worktree,
            adapters,
            selected,
        } => {
            let mut rows = notice(app, app.launch_notice.as_ref(), width);
            if let Some(root) = worktree {
                rows.push(row(fit(
                    &format!("Folder  {}", display_path(root)),
                    columns,
                )));
            }
            if adapters.is_empty() {
                rows.push(row(
                    "No agent in the settings can be looked for. See :agent_setup.",
                ));
            }
            let head = rows.len();
            let capacity = usize::from(area.height.saturating_sub(4))
                .saturating_sub(head)
                .max(1);
            let first = (selected + 1).saturating_sub(capacity);
            for (index, label) in adapters
                .iter()
                .map(|name| format!("Look for {name} sessions"))
                .chain(std::iter::once("Read a target file… (advanced)".into()))
                .enumerate()
                .skip(first)
                .take(capacity)
            {
                let pointer = if index == *selected { ">" } else { " " };
                rows.push((
                    Line::raw(fit(&format!("{pointer} {label}"), columns)),
                    Some(pick(index)),
                ));
            }
            let mut keys = plain("Enter", "Choose", KeyCode::Enter);
            if worktree.is_none() && app.command_available(Command::Worktrees) {
                keys.push((
                    "Ctrl-w",
                    "Other worktree…",
                    KeyCode::Char('w'),
                    KeyModifiers::CONTROL,
                ));
            }
            keys.extend(esc("Back"));
            ("Use a running agent", rows, keys)
        }
        Dialog::DiscoverRunning(choice) => (
            "Use a running agent",
            vec![row(format!("Looking for {} sessions…", choice.adapter))],
            esc("Close"),
        ),
        Dialog::DiscoverResults {
            plan,
            observations,
            selected,
        } => {
            let mut rows = Vec::new();
            let capacity = usize::from(area.height.saturating_sub(5)).max(1);
            let first = (selected + 1).saturating_sub(capacity);
            for (index, target) in observations.iter().enumerate().skip(first).take(capacity) {
                let pointer = if index == *selected { ">" } else { " " };
                rows.push((
                    Line::raw(fit(
                        &format!(
                            "{pointer} {} · {}",
                            display_text(&target.label),
                            display_text(&target.instance)
                        ),
                        columns,
                    )),
                    Some(pick(index)),
                ));
            }
            if observations.is_empty() {
                rows.push(row("No sessions found for this folder."));
            } else if let Some(previous) = &plan.previous {
                rows.push(row(fit(
                    &format!(
                        "Replaces {}. It keeps its reviews.",
                        super::short_agent_name(&previous.observation)
                    ),
                    columns,
                )));
            }
            let mut keys = Vec::new();
            if !observations.is_empty() {
                keys.extend(plain("Enter", "Connect", KeyCode::Enter));
            }
            keys.extend(esc("Back"));
            ("Use a running agent", rows, keys)
        }
    };
    let inner = window(frame, app, title, rows, &keys, area, hits);
    popup::mark_current_row(frame, app, inner)
}

fn command(profile: &crate::adapter::OperationPreview) -> Vec<String> {
    match profile {
        crate::adapter::OperationPreview::RunProfile {
            executable, args, ..
        } => {
            let mut lines = vec![display_text(executable)];
            lines.extend(args.iter().map(|arg| format!("  {}", display_text(arg))));
            lines
        }
        crate::adapter::OperationPreview::PublishFile { path } => vec![display_text(path)],
    }
}

fn draw_start(
    frame: &mut Frame<'_>,
    app: &App,
    form: &StartForm,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let width = popup::content_width(area.width, popup::SMALL);
    let columns = usize::from(width);
    let mut rows = notice(app, app.launch_notice.as_ref(), width);
    rows.extend(notice(app, app.composer_notice.as_ref(), width));
    let Some(choice) = form.choice() else {
        rows.push(row(
            "No agent in the settings can be started. See :agent_setup.",
        ));
        let mut keys = plain("u", "Use a running agent…", KeyCode::Char('u'));
        keys.extend(plain("Esc", "Close", KeyCode::Esc));
        window(frame, app, "Start an agent", rows, &keys, area, hits);
        return None;
    };
    let mut current = None;
    let mut field = |rows: &mut Vec<Row>, at: StartField, label: &str, value: String, hit| {
        if form.field == at {
            current = Some(rows.len());
        }
        let pointer = if form.field == at { ">" } else { " " };
        rows.push((
            Line::raw(fit(&format!("{pointer} {label:<8}  {value}"), columns)),
            hit,
        ));
    };
    let cycle = |many: bool, value: String| {
        if many {
            format!("‹ {value} ›")
        } else {
            value
        }
    };
    let click = |at: StartField| {
        Some(Hit::Action(Invocation {
            command: Command::ChooseAgent,
            argument: Argument::Number(at as usize + 1),
        }))
    };
    let name = if form
        .choices
        .iter()
        .any(|other| other.agent == choice.agent && other.adapter != choice.adapter)
    {
        format!("{} · {}", choice.agent, choice.adapter)
    } else {
        choice.agent.clone()
    };
    field(
        &mut rows,
        StartField::Agent,
        "Agent",
        cycle(form.agents() > 1, display_text(&name)),
        click(StartField::Agent),
    );
    field(
        &mut rows,
        StartField::Model,
        "Model",
        cycle(
            form.models() > 1,
            choice
                .model
                .as_deref()
                .map_or_else(|| "chosen by the agent".into(), display_text),
        ),
        click(StartField::Model),
    );
    let folder = app.workspace.file_name().map_or_else(
        || display_path(&app.workspace),
        |name| display_text(&name.to_string_lossy()),
    );
    let place = if form.other_place {
        format!("This folder: {folder} · New worktree…")
    } else {
        format!("This folder: {folder}")
    };
    field(
        &mut rows,
        StartField::Place,
        "Where",
        place,
        click(StartField::Place),
    );
    if let Some(agent) = app.current_agent() {
        rows.push(row(fit(
            &format!(
                "  Replaces  {}. It keeps its reviews.",
                super::short_agent_name(&agent.observation)
            ),
            columns,
        )));
    }
    rows.push(row(fit(
        &format!("  Rights    Set by {}, not by ReMeow", choice.agent),
        columns,
    )));
    let height = usize::from(if area.height < 20 {
        area.height.saturating_sub(2)
    } else {
        area.height.saturating_sub(4)
    });
    // The task, its label, the exact command and two empty rows.
    let written = composer::lines(&form.editor, &form.task, width, usize::MAX).len();
    let mut wanted = written.clamp(3, TEXT);
    let roomy = height >= rows.len() + wanted + 4;
    if !roomy {
        wanted = height.saturating_sub(rows.len() + 2).max(1);
    }
    if !form.with_task
        && let Some(task) = &app.pending_task
    {
        let text = task.draft.instruction.trim().lines().next();
        rows.push(row(fit(
            &format!("  Task      {}", display_text(text.unwrap_or_default())),
            columns,
        )));
    }
    if form.with_task {
        if roomy {
            rows.push(row(""));
        }
        rows.push((
            Line::raw("Task (optional), shown once more before it is sent:"),
            click(StartField::Task),
        ));
        let end = rows.len() + wanted;
        rows.extend(
            composer::lines(&form.editor, &form.task, width, wanted)
                .into_iter()
                .map(|line| {
                    let line = if form.field == StartField::Task {
                        line
                    } else {
                        Line::raw(line.to_string())
                    };
                    (line, None)
                }),
        );
        rows.resize_with(end, || row(""));
    }
    if roomy {
        rows.push(row(""));
    }
    if form.field == StartField::Command {
        current = Some(rows.len());
    }
    let pointer = if form.field == StartField::Command {
        ">"
    } else {
        " "
    };
    rows.push((
        Line::raw(format!("{pointer} Exact command · Alt-x")),
        Some(Hit::Key(KeyCode::Char('x'), KeyModifiers::ALT)),
    ));
    let mut keys = plain(
        "Enter",
        match form.field {
            StartField::Command => "Open",
            StartField::Place if form.other_place => "New worktree…",
            _ => "Start",
        },
        KeyCode::Enter,
    );
    if matches!(form.field, StartField::Agent | StartField::Model) {
        keys.extend(plain("→", "Change", KeyCode::Right));
    }
    keys.extend(plain("Tab", "Next", KeyCode::Tab));
    keys.extend(plain(
        "Esc",
        if form.task.trim().is_empty() {
            "Close"
        } else {
            "Keep draft"
        },
        KeyCode::Esc,
    ));
    let inner = window(frame, app, "Start an agent", rows, &keys, area, hits);
    let row = inner.rows().nth(current?)?;
    popup::mark_current_row(frame, app, row)
}
