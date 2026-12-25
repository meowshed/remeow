// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::Line,
};

use crate::{
    app::tracker::{Dialog, Intent},
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    tracker::{Task, now},
    vcs::display_text,
};

pub(super) fn label(task: &Task) -> String {
    format!(
        "{} #{} · {} · {}",
        display_text(&task.key.project),
        display_text(&task.key.issue),
        display_text(&task.status),
        display_text(&task.title)
    )
}

pub(super) fn dialog(
    dialog: &Dialog,
    area: Rect,
    actions: &mut Vec<(usize, Invocation)>,
) -> (&'static str, Vec<Line<'static>>) {
    let width = super::popup::content_width(area.width, super::popup::MEDIUM).saturating_sub(2);
    let mut lines = Vec::new();
    let title = match dialog {
        Dialog::Input(input, notice) => {
            add_notice(&mut lines, notice.as_deref(), width);
            for (index, label) in ["Provider", "Repository", "Search or issue"]
                .into_iter()
                .enumerate()
            {
                let field = display_text(&input.fields[index]);
                let value = if index == 1 && field.is_empty() {
                    if input.fields[0] == "github" {
                        "Detect from origin"
                    } else {
                        "Enter tracker project"
                    }
                } else {
                    field.as_str()
                };
                actions.push((
                    lines.len(),
                    Invocation {
                        command: Command::TrackerField,
                        argument: Argument::Number(index + 1),
                    },
                ));
                let marker = if index == input.selected { ">" } else { " " };
                lines.push(Line::raw(format!("{marker} {label} · {value}")));
            }
            button(
                &mut lines,
                actions,
                Command::Choose,
                "[Search] · Enter lookup · Tab fields",
            );
            match input.intent {
                Intent::Create => "New worktree from issue",
                Intent::Link => "Link issue to worktree",
                Intent::Inspect => "Worktree issue",
            }
        }
        Dialog::Results(results) => {
            add_notice(&mut lines, results.notice.as_deref(), width);
            lines.push(Line::raw(format!(
                "{} · {} issue(s) · fetched {}s ago",
                display_text(&results.input.fields[1]),
                results.page.tasks.len(),
                age(results.page.fetched_at),
            )));
            let height = usize::from(area.height.saturating_sub(3))
                .saturating_sub(lines.len())
                .max(1);
            let start = results.selected.saturating_sub(height.saturating_sub(1));
            for (index, task) in results
                .page
                .tasks
                .iter()
                .enumerate()
                .skip(start)
                .take(height)
            {
                actions.push((
                    lines.len(),
                    Invocation {
                        command: Command::Choose,
                        argument: Argument::Number(index + 1),
                    },
                ));
                let selected = index == results.selected;
                let marker = if selected { "›" } else { " " };
                let line = Line::raw(format!("{marker} {}", label(task)));
                lines.push(if selected {
                    line.style(Style::new().add_modifier(Modifier::REVERSED))
                } else {
                    line
                });
            }
            if results.page.tasks.is_empty() {
                lines.push(Line::raw("No issues matched"));
            }
            button(
                &mut lines,
                actions,
                Command::Refresh,
                "[Refresh] · Enter inspect · Esc search",
            );
            "Select tracker issue"
        }
        Dialog::Waiting(_, writing) => {
            lines.push(Line::raw(if *writing {
                "Updating worktree issue…"
            } else {
                "Reading tracker issues…"
            }));
            "Tracker"
        }
        Dialog::Detail {
            task,
            intent,
            include_description,
            offset,
            notice,
            ..
        } => {
            add_notice(&mut lines, notice.as_deref(), width);
            lines.push(Line::raw(label(&task.task)));
            lines.push(Line::raw(display_text(&task.task.url)));
            lines.push(Line::raw(format!("Fetched {}s ago", age(task.fetched_at))));
            if task.task.shortened {
                lines.push(Line::raw(
                    "Preview contains the first part of the description",
                ));
            }
            let preview = task
                .task
                .description
                .lines()
                .skip(*offset)
                .flat_map(|line| super::conversations::wrap(line, width));
            let height = usize::from(area.height.saturating_sub(6))
                .saturating_sub(lines.len())
                .max(1);
            lines.extend(preview.take(height));
            match intent {
                Intent::Create => button(
                    &mut lines,
                    actions,
                    Command::Choose,
                    "[Create worktree] · Enter edit checkout",
                ),
                Intent::Link => button(
                    &mut lines,
                    actions,
                    Command::Choose,
                    "[Link issue] · Enter confirm",
                ),
                Intent::Inspect => {
                    button(
                        &mut lines,
                        actions,
                        Command::Pin,
                        if *include_description {
                            "[x] Include issue description · p toggle"
                        } else {
                            "[ ] Include issue description · p toggle"
                        },
                    );
                    button(
                        &mut lines,
                        actions,
                        Command::Send,
                        "[Send agent task] · S review handoff",
                    );
                    button(
                        &mut lines,
                        actions,
                        Command::Refresh,
                        "[Refresh from tracker] · r refresh",
                    );
                }
            }
            "Worktree issue"
        }
    };
    (title, lines)
}

fn age(fetched_at: i64) -> i64 {
    now().saturating_sub(fetched_at).max(0) / 1000
}

fn button(
    lines: &mut Vec<Line<'static>>,
    actions: &mut Vec<(usize, Invocation)>,
    command: Command,
    text: &'static str,
) {
    actions.push((lines.len(), Invocation::plain(command)));
    lines.push(Line::raw(text));
}

fn add_notice(lines: &mut Vec<Line<'static>>, notice: Option<&str>, width: u16) {
    if let Some(notice) = notice {
        lines.extend(
            super::conversations::wrap(notice, width)
                .into_iter()
                .take(3),
        );
    }
}
