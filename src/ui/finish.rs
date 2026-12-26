// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! The windows that end a review: the result, a section, a patch, Git.

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{Frame, layout::Rect, text::Line, widgets::Paragraph};

use super::{composer, conversations::fit, popup};
use crate::{
    app::{App, Hit, HitMap, Modal, reject::Dialog as Reject, rounds},
    config::{Command, invocation::Invocation},
    store::Verdict,
    vcs::{display_path, display_text},
};

type Button<'a> = (&'a str, &'a str, KeyCode, KeyModifiers);

const PLAIN: KeyModifiers = KeyModifiers::NONE;
const CLOSE: Button<'static> = ("Esc", "Close", KeyCode::Esc, PLAIN);
const CANCEL: Button<'static> = ("Esc", "Cancel", KeyCode::Esc, PLAIN);

/// A window whose rows are already as wide as its content.
fn window(
    frame: &mut Frame<'_>,
    app: &App,
    title: &str,
    (width, rows): (u16, Vec<Line<'static>>),
    buttons: &[Button<'_>],
    area: Rect,
    hits: &mut HitMap,
) -> Rect {
    let height = u16::try_from(rows.len() + 2).unwrap_or(u16::MAX);
    let rect = popup::place(area, width, height);
    let inner = popup::frame(frame, app, title, rect, hits);
    frame.render_widget(Paragraph::new(rows), inner);
    popup::buttons(frame, app, rect, buttons, hits);
    inner
}

/// Finish the review with one of two answers.
pub(super) fn draw_round(
    frame: &mut Frame<'_>,
    app: &App,
    dialog: &rounds::Dialog,
    area: Rect,
    hits: &mut HitMap,
) {
    let width = popup::content_width(area.width, popup::SMALL);
    let columns = usize::from(width);
    let mut rows: Vec<Line<'static>> = app
        .comparison_summary()
        .into_iter()
        .map(|(name, value)| Line::raw(fit(&format!("{name:<11} {value}"), columns)))
        .collect();
    let open = app
        .directives
        .entries
        .iter()
        .filter(|entry| entry.actionable())
        .count();
    rows.push(Line::raw(format!("{:<11} {open} open", "Comments")));
    rows.push(Line::raw(fit(
        &format!("{:<11} {}", "Checks", app.checks_coverage_label()),
        columns,
    )));
    // The answer and the message stay reachable on a low screen.
    let room = usize::from(area.height).saturating_sub(7);
    rows.truncate(room);
    rows.push(Line::default());
    let answer = rows.len();
    let mark = |on| if on { "(*)" } else { "( )" };
    let approve = dialog.verdict == Verdict::Reviewed;
    rows.push(Line::raw(format!(
        "{} Approve   {} Ask for changes",
        mark(approve),
        mark(!approve)
    )));
    let mut message = composer::lines(
        &dialog.summary.editor,
        &dialog.summary.text,
        width.saturating_sub(20),
        1,
    )
    .pop()
    .unwrap_or_default();
    message.spans.insert(0, "Message (optional): ".into());
    rows.push(message);
    if let Some(notice) = &app.round_notice {
        rows.extend(popup::prose(&display_text(notice), width));
    }
    let inner = window(
        frame,
        app,
        "Finish review",
        (popup::SMALL, rows),
        &[
            ("Enter", "Finish", KeyCode::Enter, PLAIN),
            ("Tab", "Change answer", KeyCode::Tab, PLAIN),
            (
                "Ctrl-a",
                "Accept all",
                KeyCode::Char('a'),
                KeyModifiers::CONTROL,
            ),
            CANCEL,
        ],
        area,
        hits,
    );
    if let Some(place) = inner.rows().nth(answer) {
        hits.insert(place, Hit::Action(Invocation::plain(Command::RoundVerdict)));
    }
}

pub(super) fn draw_checkpoint(
    frame: &mut Frame<'_>,
    app: &App,
    name: &str,
    area: Rect,
    hits: &mut HitMap,
) {
    let width = popup::content_width(area.width, popup::SMALL);
    let mut rows = vec![Line::from(vec![
        "Name: ".into(),
        display_text(name).into(),
        ratatui::text::Span::styled(" ", ratatui::style::Modifier::REVERSED),
    ])];
    rows.extend(popup::prose(
        "A saved point to compare with. Your files stay as they are.",
        width,
    ));
    window(
        frame,
        app,
        "New checkpoint",
        (popup::SMALL, rows),
        &[("Enter", "Save", KeyCode::Enter, PLAIN), CANCEL],
        area,
        hits,
    );
}

/// The section of a document before all of it is accepted.
pub(super) fn draw_section(
    frame: &mut Frame<'_>,
    app: &App,
    modal: &Modal,
    area: Rect,
    hits: &mut HitMap,
) {
    let Modal::AcceptSection {
        ids,
        skipped,
        path,
        section,
        ..
    } = modal
    else {
        return;
    };
    let columns = usize::from(popup::content_width(area.width, popup::SMALL));
    let changes = |count: usize| match count {
        1 => "1 change".to_owned(),
        _ => format!("{count} changes"),
    };
    // Without a path it is about all files.
    let all = path.as_os_str().is_empty();
    let mut rows = Vec::new();
    if !all {
        rows.push(Line::raw(fit(&display_path(path), columns)));
        rows.push(Line::raw(fit(&display_text(&section.title), columns)));
    }
    rows.push(Line::raw(format!("Accepts {}", changes(ids.len()))));
    if *skipped > 0 {
        rows.push(Line::raw(format!(
            "Leaves out {} with an open Fix comment{}",
            changes(*skipped),
            if all { " or unreadable text" } else { "" }
        )));
    }
    if section.mixed > 0 {
        rows.push(Line::raw(format!(
            "Leaves out {} that reach outside the section",
            changes(section.mixed)
        )));
    }
    rows.push(Line::default());
    let room = usize::from(area.height.min(24)).saturating_sub(rows.len() + 2);
    let first = section.offset.min(section.hunks.len().saturating_sub(room));
    rows.extend(
        section
            .hunks
            .iter()
            .skip(first)
            .take(room)
            .map(|row| Line::raw(fit(row, columns))),
    );
    window(
        frame,
        app,
        if all {
            "Accept all changes?"
        } else {
            "Accept this section?"
        },
        (popup::SMALL, rows),
        &[("Enter", "Accept", KeyCode::Enter, PLAIN), CANCEL],
        area,
        hits,
    );
}

pub(super) fn draw_reject(
    frame: &mut Frame<'_>,
    app: &App,
    dialog: &Reject,
    area: Rect,
    hits: &mut HitMap,
) {
    use crate::store::MutationState;

    let small = popup::content_width(area.width, popup::SMALL);
    let columns = usize::from(popup::content_width(area.width, popup::MEDIUM));
    // The rows of a patch between the lines that explain it.
    let excerpt = |text: &str, offset: usize, around: usize| {
        let room = usize::from(area.height.min(24)).saturating_sub(around + 2);
        let lines = text.split_terminator('\n');
        let first = offset.min(lines.clone().count().saturating_sub(room));
        lines
            .skip(first)
            .take(room)
            .map(|row| Line::raw(fit(&display_text(row), columns)))
            .collect::<Vec<_>>()
    };
    let say = |text: &str| (popup::SMALL, popup::prose(text, small));
    let (title, rows, buttons) = match dialog {
        Reject::Loading => ("Reverse patch", say("Reading the source…"), vec![CLOSE]),
        Reject::Patch { offset } => {
            let mut rows = Vec::new();
            if let Some(plan) = &app.reject_preview {
                rows.push(Line::raw(fit(
                    &format!("File  {}", display_path(&plan.path)),
                    columns,
                )));
                rows.push(Line::raw(fit(
                    &format!("Base  {}", display_text(&plan.base)),
                    columns,
                )));
                rows.extend(excerpt(&plan.patch, *offset, 4));
                rows.push(Line::default());
                rows.push(Line::raw(fit(
                    "Nothing is written. Save it with :reject_patch PATH",
                    columns,
                )));
            }
            ("Reverse patch", (popup::MEDIUM, rows), vec![CLOSE])
        }
        Reject::History { records, offset } => {
            let room = usize::from(area.height.min(24)).saturating_sub(2);
            let rows = records
                .iter()
                .skip(*offset)
                .take(room)
                .map(|record| {
                    let state = match record.state {
                        MutationState::Applied => "done",
                        MutationState::NotApplied => "not done",
                        MutationState::Pending => "not finished",
                        MutationState::NeedsAttention => "needs you",
                    };
                    Line::raw(fit(
                        &format!(
                            "{state:<13} checkpoint {} → {}  {}",
                            record.before_id,
                            record.after_id,
                            display_text(&record.id)
                        ),
                        columns,
                    ))
                })
                .collect::<Vec<_>>();
            let rows = if rows.is_empty() {
                say("ReMeow has not written any files here.")
            } else {
                (popup::MEDIUM, rows)
            };
            ("Files written by ReMeow", rows, vec![CLOSE])
        }
        Reject::Exported(path) => ("Patch saved", say(&display_path(path)), vec![CLOSE]),
        Reject::Unavailable(error) => (
            "This change cannot be reversed",
            say(&display_text(error)),
            vec![CLOSE],
        ),
        Reject::CheckingStage => (
            "Stage this change in Git?",
            say("Reading the Git index…"),
            vec![CANCEL],
        ),
        Reject::Stage { plan, offset } => {
            let mut rows = vec![Line::raw(fit(&display_path(&plan.path), columns))];
            if plan.partly_staged {
                rows.push(Line::raw("Other changes of this file are staged already."));
            }
            // The file is named above, so its header in the patch is left out.
            let start = plan.preview.find("\n@@").map_or(0, |at| at + 1);
            rows.extend(excerpt(&plan.preview[start..], *offset, rows.len() + 2));
            rows.push(Line::default());
            rows.push(Line::raw(fit(
                "This changes the Git index. Your files stay as they are.",
                columns,
            )));
            (
                "Stage this change in Git?",
                (popup::MEDIUM, rows),
                vec![("s", "Stage", KeyCode::Char('s'), PLAIN), CANCEL],
            )
        }
        Reject::Staged => (
            "Staged in Git",
            say("The change is in the Git index. Your files stay as they are."),
            vec![CLOSE],
        ),
        Reject::StageError(error) => ("Not staged", say(&display_text(error)), vec![CLOSE]),
    };
    window(frame, app, title, rows, &buttons, area, hits);
}
