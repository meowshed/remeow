// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! A new worktree and the issue that it is for.

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    style::Modifier,
    text::{Line, Span},
};

use super::{composer, conversations::fit, popup};
use crate::{
    app::{
        App, Hit, HitMap,
        tracker::{Dialog, Input, Intent, Results},
        worktree_tasks::{self, Form},
    },
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    tracker::{Task, now},
    vcs::{display_path, display_text},
};

type Button<'a> = (&'a str, &'a str, KeyCode, KeyModifiers);

const PLAIN: KeyModifiers = KeyModifiers::NONE;
const CLOSE: Button<'static> = ("Esc", "Close", KeyCode::Esc, PLAIN);
const BACK: Button<'static> = ("Esc", "Back", KeyCode::Esc, PLAIN);
const NEXT: Button<'static> = ("Tab", "Next field", KeyCode::Tab, PLAIN);

const fn enter(label: &str) -> Button<'_> {
    ("Enter", label, KeyCode::Enter, PLAIN)
}

pub(super) fn label(task: &Task) -> String {
    format!(
        "#{} {} · {} · {}",
        display_text(&task.key.issue),
        display_text(&task.title),
        display_text(&task.status).to_lowercase(),
        display_text(&task.key.project),
    )
}

/// The rows of a window. Some rows do something when they are clicked.
struct Window<'a> {
    app: &'a App,
    title: &'a str,
    width: u16,
    columns: u16,
    rows: Vec<Line<'static>>,
    actions: Vec<(usize, Invocation)>,
}

impl<'a> Window<'a> {
    fn new(app: &'a App, area: Rect, title: &'a str, width: u16) -> Self {
        Self {
            app,
            title,
            width,
            columns: popup::content_width(area.width, width),
            rows: Vec::new(),
            actions: Vec::new(),
        }
    }

    fn row(&mut self, text: &str) {
        self.rows
            .push(Line::raw(fit(text, usize::from(self.columns))));
    }

    fn notice(&mut self, notice: Option<&str>) {
        if let Some(notice) = notice {
            self.rows.extend(
                popup::prose(&display_text(notice), self.columns)
                    .into_iter()
                    .take(3),
            );
        }
    }

    /// A field in one row. The one with the keys ends in a caret, and its end
    /// stays visible.
    fn field(&mut self, command: Command, index: usize, label: &str, value: &str, focused: bool) {
        self.actions.push((
            self.rows.len(),
            Invocation {
                command,
                argument: Argument::Number(index + 1),
            },
        ));
        let label = format!("{} {label:<11} ", if focused { ">" } else { " " });
        let room = usize::from(self.columns).saturating_sub(label.chars().count() + 1);
        let value = display_text(value);
        let hidden = value.chars().count().saturating_sub(room);
        if !focused {
            // The end of a folder says more than its start.
            let folder = command == Command::WorktreeField && index == 1;
            if folder && hidden > 0 {
                let end = value.chars().skip(hidden + 1).collect::<String>();
                self.row(&format!("{label}…{end}"));
            } else {
                self.row(&format!("{label}{value}"));
            }
            return;
        }
        self.rows.push(Line::from(vec![
            Span::raw(label),
            Span::raw(value.chars().skip(hidden).collect::<String>()),
            Span::styled(" ", Modifier::REVERSED),
        ]));
    }

    fn draw(
        self,
        frame: &mut Frame<'_>,
        buttons: &[Button<'_>],
        area: Rect,
        hits: &mut HitMap,
    ) -> Option<Position> {
        let height = u16::try_from(self.rows.len() + 2).unwrap_or(u16::MAX);
        let rect = popup::place(area, self.width, height.min(24));
        let inner = popup::frame(frame, self.app, self.title, rect, hits);
        for (row, place) in self.rows.into_iter().zip(inner.rows()) {
            frame.render_widget(row, place);
        }
        for (index, action) in self.actions {
            if let Some(place) = inner.rows().nth(index) {
                hits.insert(place, Hit::Action(action));
            }
        }
        popup::buttons(frame, self.app, rect, buttons, hits);
        popup::mark_current_row(frame, self.app, inner)
    }
}

/// The rows a window has for a list or a text under `used` other rows.
fn room(area: Rect, used: usize) -> usize {
    usize::from(area.height.min(24))
        .saturating_sub(used + 2)
        .max(1)
}

pub(super) fn draw(
    frame: &mut Frame<'_>,
    app: &App,
    dialog: &Dialog,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    match dialog {
        Dialog::Input(input, notice) => {
            draw_input(frame, app, (input, notice.as_deref()), area, hits)
        }
        Dialog::Results(results) => draw_results(frame, app, results, area, hits),
        Dialog::Waiting(_, writing) => {
            let mut window = Window::new(app, area, "Issue", popup::SMALL);
            window.row(if *writing {
                "Saving the issue for this worktree…"
            } else {
                "Reading issues…"
            });
            window.draw(frame, if *writing { &[] } else { &[CLOSE] }, area, hits)
        }
        Dialog::Detail {
            task,
            intent,
            include_description,
            offset,
            notice,
            back,
        } => {
            let mut window = Window::new(app, area, "Issue", popup::MEDIUM);
            window.notice(notice.as_deref());
            window.row(&label(&task.task));
            window.row(&display_text(&task.task.url));
            window.row(&format!("Read {}", ago(task.fetched_at)));
            if task.task.shortened {
                window.row("This is only the first part of the description.");
            }
            window.rows.push(Line::default());
            let inspect = *intent == Intent::Inspect;
            let used = window.rows.len() + usize::from(inspect) * 2;
            let columns = window.columns;
            window.rows.extend(
                task.task
                    .description
                    .lines()
                    .skip(*offset)
                    .flat_map(|line| super::conversations::wrap(line, columns))
                    .take(room(area, used)),
            );
            let mut buttons = Vec::new();
            match intent {
                Intent::Create => buttons.push(enter("New worktree…")),
                Intent::Link => buttons.push(enter("Use for this worktree")),
                Intent::Inspect => {
                    window.rows.push(Line::default());
                    window
                        .actions
                        .push((window.rows.len(), Invocation::plain(Command::Pin)));
                    window.row(if *include_description {
                        "[x] Send the description too"
                    } else {
                        "[ ] Send the description too"
                    });
                    buttons.extend([
                        ("S", "Send as task…", KeyCode::Char('S'), PLAIN),
                        ("p", "Description", KeyCode::Char('p'), PLAIN),
                        ("r", "Read again", KeyCode::Char('r'), PLAIN),
                    ]);
                }
            }
            buttons.push(if back.is_some() { BACK } else { CLOSE });
            window.draw(frame, &buttons, area, hits)
        }
    }
}

fn draw_input(
    frame: &mut Frame<'_>,
    app: &App,
    (input, notice): (&Input, Option<&str>),
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let title = match input.intent {
        Intent::Create => "New worktree › From an issue",
        Intent::Link => "Issue for this worktree",
        Intent::Inspect => "Issue",
    };
    let mut window = Window::new(app, area, title, popup::SMALL);
    window.notice(notice);
    for (index, label) in ["Tracker", "Project", "Find"].into_iter().enumerate() {
        let focused = index == input.selected;
        let value = match input.fields[index].as_str() {
            "" if focused => "",
            "" if index == 1 && input.fields[0] == "github" => "(the one of this repository)",
            "" if index == 1 => "(needed)",
            "" if index == 2 => "(all open issues)",
            value => value,
        };
        window.field(Command::TrackerField, index, label, value, focused);
    }
    window.draw(frame, &[enter("Find"), NEXT, CLOSE], area, hits)
}

fn draw_results(
    frame: &mut Frame<'_>,
    app: &App,
    results: &Results,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let tasks = &results.page.tasks;
    let mut window = Window::new(app, area, "Choose an issue", popup::MEDIUM);
    window.notice(results.notice.as_deref());
    window.row(&format!(
        "{} · {} · read {}",
        display_text(&results.input.fields[1]),
        match tasks.len() {
            0 => "no issue matches".into(),
            1 => "1 issue".to_owned(),
            count => format!("{count} issues"),
        },
        ago(results.page.fetched_at),
    ));
    let room = room(area, window.rows.len());
    let first = (results.selected + 1).saturating_sub(room);
    for (index, task) in tasks.iter().enumerate().skip(first).take(room) {
        window.actions.push((
            window.rows.len(),
            Invocation {
                command: Command::Choose,
                argument: Argument::Number(index + 1),
            },
        ));
        let pointer = if index == results.selected { ">" } else { " " };
        window.row(&format!(
            "{pointer} #{:<6} {}  {}",
            display_text(&task.key.issue),
            display_text(&task.title),
            display_text(&task.status).to_lowercase()
        ));
    }
    let mut buttons = Vec::new();
    if !tasks.is_empty() {
        buttons.push(enter("Open"));
    }
    buttons.push(("r", "Read again", KeyCode::Char('r'), PLAIN));
    buttons.push(BACK);
    window.draw(frame, &buttons, area, hits)
}

/// The form for a new worktree and the question before it is created.
pub(super) fn draw_worktree(
    frame: &mut Frame<'_>,
    app: &App,
    dialog: &worktree_tasks::Dialog,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    use worktree_tasks::Dialog;

    let notice = app.worktree_task_notice.as_deref();
    match dialog {
        Dialog::Draft(form) => draw_form(frame, app, form, area, hits),
        Dialog::Preview(preview) => {
            let plan = &preview.plan;
            let mut window = Window::new(app, area, "Create this worktree?", popup::SMALL);
            window.notice(notice);
            if let Some(issue) = &preview.form.issue {
                window.row(&format!("Issue       {}", label(&issue.task)));
            }
            window.row(&format!("Branch      {}", display_text(&plan.branch)));
            let folder = format!("Folder      {}", display_path(&plan.path));
            let columns = window.columns;
            window
                .rows
                .extend(super::conversations::wrap(&folder, columns));
            let revision = plan
                .base
                .revision
                .as_ref()
                .map_or_else(String::new, |base| {
                    format!(" ({})", base.id.chars().take(12).collect::<String>())
                });
            window.row(&format!(
                "Starts from {}{revision}",
                display_text(&plan.base.label)
            ));
            if preview.form.with_task {
                window.row(&format!(
                    "Task        {}",
                    display_text(&preview.form.fields[3])
                ));
                window.row(&format!("Pinned      {}", preview.pins.len()));
            }
            window.rows.push(Line::default());
            window.rows.extend(popup::prose(
                "This adds a folder and a branch. The files you have open stay as they are.",
                columns,
            ));
            window.draw(frame, &[enter("Create"), BACK], area, hits)
        }
        Dialog::Waiting { creating } => {
            let mut window = Window::new(app, area, "New worktree", popup::SMALL);
            window.row(if *creating {
                "Creating the worktree…"
            } else {
                "Checking the branch and the folder…"
            });
            window.draw(frame, if *creating { &[] } else { &[CLOSE] }, area, hits)
        }
        Dialog::Existing(workspace) => {
            let mut window =
                Window::new(app, area, "This issue has a worktree already", popup::SMALL);
            window.notice(notice);
            window.row(&display_path(&workspace.root));
            window.draw(frame, &[enter("Open it"), BACK], area, hits)
        }
    }
}

fn draw_form(
    frame: &mut Frame<'_>,
    app: &App,
    form: &Form,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let title = if form.with_task {
        "New worktree with a task"
    } else {
        "New worktree"
    };
    let mut window = Window::new(app, area, title, popup::SMALL);
    window.notice(app.worktree_task_notice.as_deref());
    if let Some(issue) = &form.issue {
        window.row(&format!("  Issue       {}", label(&issue.task)));
    }
    for (index, label) in ["Branch", "Folder", "Starts from"].into_iter().enumerate() {
        let focused = index == form.selected;
        window.field(
            Command::WorktreeField,
            index,
            label,
            &form.fields[index],
            focused,
        );
    }
    let mut buttons = vec![enter("Continue…"), NEXT];
    if form.with_task {
        if form.selected == 3 {
            window.actions.push((
                window.rows.len(),
                Invocation {
                    command: Command::WorktreeField,
                    argument: Argument::Number(4),
                },
            ));
            window.row("> Task");
            let count = room(area, window.rows.len()).min(8);
            let columns = window.columns;
            window.rows.extend(composer::lines(
                &form.goal_editor,
                &form.fields[3],
                columns,
                count,
            ));
            buttons.push((
                "Ctrl-e",
                "Editor",
                KeyCode::Char('e'),
                KeyModifiers::CONTROL,
            ));
        } else {
            window.field(Command::WorktreeField, 3, "Task", &form.fields[3], false);
        }
    }
    buttons.push(("Esc", "Cancel", KeyCode::Esc, PLAIN));
    window.draw(frame, &buttons, area, hits)
}

fn ago(fetched_at: i64) -> String {
    let seconds = now().saturating_sub(fetched_at).max(0) / 1000;
    match seconds {
        0..60 => "just now".into(),
        60..3_600 => format!("{} min ago", seconds / 60),
        3_600..86_400 => format!("{} h ago", seconds / 3_600),
        _ => format!("{} d ago", seconds / 86_400),
    }
}
