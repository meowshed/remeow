// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! The form that sends a review, and the exact text the agent receives.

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
        App, Hit, HitMap,
        handoff::{DraftForm, Field, exact_rows},
    },
    config::{
        Command, ThemeRole,
        invocation::{Argument, Invocation},
    },
    handoff::Preview,
    packet::{Exclusion, Location, OmissionReason, PacketContent, Section},
    vcs::display_text,
};

type Keys = Vec<(&'static str, &'static str, KeyCode, KeyModifiers)>;
type Row = (Line<'static>, Option<Hit>);

const TEXT: usize = 8;

pub(super) fn draw(
    frame: &mut Frame<'_>,
    app: &App,
    form: &DraftForm,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let warning = Style::new().fg(app
        .settings
        .theme
        .color(ThemeRole::Warning)
        .resolve(app.truecolor));
    let width = popup::content_width(area.width, popup::SMALL);
    let columns = usize::from(width);
    let mut head = vec![(recipient(app, form, columns), None)];
    // Every group is one row. The entries below it leave first on a low screen.
    let mut groups: Vec<(Row, Vec<Line<'static>>)> = Vec::new();
    let mut current = None;
    if let Some(plan) = &form.plan {
        for (field, command, on, one, many) in [
            (
                Field::Comments,
                Command::SendDirectives,
                form.directives,
                "comment",
                "comments",
            ),
            (
                Field::Pins,
                Command::SendPins,
                form.pins,
                "pinned section",
                "pinned sections",
            ),
            (
                Field::References,
                Command::SendReferences,
                form.references,
                "reference",
                "references",
            ),
        ] {
            let entries = entries(field, plan, form.earlier.as_deref());
            if on && entries.is_empty() {
                continue;
            }
            if form.field == field {
                current = Some(groups.len());
            }
            let pointer = if form.field == field { ">" } else { " " };
            let text = if on {
                let count = entries.len();
                format!("[x] {count} {}", if count == 1 { one } else { many })
            } else {
                format!("[ ] {many}, left out")
            };
            groups.push((
                (
                    Line::raw(format!("{pointer} {text}")),
                    Some(Hit::Action(Invocation::plain(command))),
                ),
                entries
                    .into_iter()
                    .map(|text| Line::raw(fit(&format!("      {text}"), columns)))
                    .collect(),
            ));
        }
        let rules = plan.packet.content().protected.len();
        if rules > 0 {
            groups.push((
                (
                    Line::raw(format!("  {}", count(rules, "protected section"))),
                    None,
                ),
                Vec::new(),
            ));
        }
    }
    let mut tail: Vec<Row> = Vec::new();
    let left_out = left_out(app, form);
    if !left_out.is_empty() {
        tail.push((
            Line::raw(fit(&format!("Left out  {}", left_out.join(", ")), columns)),
            None,
        ));
    }
    if let Some(reason) = &form.silent {
        let text = format!("The agent will not notice this. {reason}");
        let lines = popup::prose(&text, width).into_iter().take(6);
        tail.extend(lines.map(|line| (line.style(warning), None)));
    }
    for notice in [&form.problem, &app.composer_notice].into_iter().flatten() {
        tail.extend(
            popup::prose(notice, width)
                .into_iter()
                .take(3)
                .map(|line| (line.style(warning), None)),
        );
    }
    if form.earlier.is_some() {
        tail.push((
            Line::styled("This changed while the form was open. Check it.", warning),
            None,
        ));
    }

    let written = composer::lines(&form.editor, &form.instruction, width, usize::MAX).len();
    let wanted = written.clamp(3, TEXT);
    let listed: usize = groups.iter().map(|(_, entries)| entries.len().min(6)).sum();
    // The label, the exact text, two empty rows and two borders.
    let rows = head.len() + groups.len() + listed + tail.len() + wanted + 6;
    let rect = popup::place(area, popup::SMALL, u16::try_from(rows).unwrap_or(u16::MAX));
    let inner = popup::frame(frame, app, "Send review", rect, hits);
    popup::buttons(frame, app, rect, &keys(form), hits);

    let height = usize::from(inner.height);
    let fixed = head.len() + groups.len() + tail.len() + 2;
    let roomy = height >= fixed + listed + wanted + 2;
    let mut space = if roomy {
        listed
    } else {
        height.saturating_sub(fixed + 2)
    };
    let mut current_row = None;
    for (index, (row, mut entries)) in groups.into_iter().enumerate() {
        if current == Some(index) {
            current_row = Some(head.len());
        }
        head.push(row);
        let room = space.min(6);
        if entries.len() > room {
            let more = entries.len() - room.saturating_sub(1);
            entries.truncate(room.saturating_sub(1));
            if room > 0 {
                entries.push(Line::raw(format!("      and {more} more")));
            }
        }
        space -= entries.len();
        head.extend(entries.into_iter().map(|line| (line, None)));
    }
    head.append(&mut tail);
    if roomy {
        head.push((Line::raw(""), None));
    }
    head.push((
        Line::raw(if sends_something(form) {
            "Message (optional):"
        } else {
            "Message:"
        }),
        None,
    ));
    let count = height
        .saturating_sub(head.len() + 1 + usize::from(roomy))
        .max(1);
    let end = head.len() + count;
    head.extend(
        composer::lines(&form.editor, &form.instruction, width, count)
            .into_iter()
            .map(|line| {
                let line = if form.field == Field::Message {
                    line
                } else {
                    // The cursor is at another row.
                    Line::raw(line.to_string())
                };
                (line, None)
            }),
    );
    head.resize_with(end + usize::from(roomy), || (Line::default(), None));
    if form.field == Field::Exact {
        current_row = Some(head.len());
    }
    head.push((
        Line::raw(format!(
            "{} Exact text and IDs · Alt-x",
            if form.field == Field::Exact { ">" } else { " " }
        )),
        Some(Hit::Key(KeyCode::Char('x'), KeyModifiers::ALT)),
    ));
    for (row, (line, hit)) in inner.rows().zip(head) {
        frame.render_widget(line, row);
        if let Some(hit) = hit {
            hits.insert(row, hit);
        }
    }
    let row = inner.rows().nth(current_row?)?;
    popup::mark_current_row(frame, app, row)
}

fn keys(form: &DraftForm) -> Keys {
    let plain = KeyModifiers::NONE;
    let enter = match form.field {
        Field::Exact => "Open",
        _ if form.plan.is_none() && form.problem.is_none() => "Checking…",
        _ if form.earlier.is_some() => "I checked it",
        _ => "Send now",
    };
    let mut keys = vec![("Enter", enter, KeyCode::Enter, plain)];
    if matches!(
        form.field,
        Field::Comments | Field::Pins | Field::References
    ) {
        keys.push(("Space", "Include", KeyCode::Char(' '), plain));
    }
    keys.push(("Tab", "Next", KeyCode::Tab, plain));
    let written = !form.instruction.trim().is_empty();
    keys.push((
        "Esc",
        if written { "Keep draft" } else { "Close" },
        KeyCode::Esc,
        plain,
    ));
    keys
}

fn recipient(app: &App, form: &DraftForm, columns: usize) -> Line<'static> {
    let Some(plan) = &form.plan else {
        return Line::raw("Checking what will be sent…");
    };
    let target = &plan.binding.observation;
    let mut text = format!("To        {}", super::short_agent_name(target));
    if let Some(name) = target.workspace.file_name() {
        text.push_str(" in ");
        text.push_str(&display_text(&name.to_string_lossy()));
    }
    if form
        .earlier
        .as_ref()
        .is_some_and(|earlier| earlier.binding.id != plan.binding.id)
    {
        text.push_str(" · changed");
    }
    if !crate::adapter::notifies(&app.settings, target, false) {
        text.push_str(" · ask it to check ReMeow");
    }
    Line::raw(fit(&text, columns))
}

fn sends_something(form: &DraftForm) -> bool {
    form.plan.as_ref().is_some_and(|plan| {
        let content = plan.packet.content();
        !content.directives.is_empty() || !content.pins.is_empty()
    })
}

fn count(number: usize, one: &str) -> String {
    format!("{number} {one}{}", if number == 1 { "" } else { "s" })
}

fn entries(field: Field, plan: &Preview, earlier: Option<&Preview>) -> Vec<String> {
    let content = plan.packet.content();
    let before = earlier.map(|plan| plan.packet.content());
    let changed = |known: Option<bool>| {
        if known == Some(false) {
            "changed · "
        } else {
            ""
        }
    };
    match field {
        Field::Comments => content
            .directives
            .iter()
            .map(|entry| {
                let known = before.map(|before| before.directives.contains(entry));
                format!(
                    "{}{:<8} {}  {}",
                    changed(known),
                    entry.kind.label(),
                    entry.location.place(),
                    first_line(&entry.instruction)
                )
            })
            .collect(),
        Field::Pins => content
            .pins
            .iter()
            .map(|pin| {
                let known = before.map(|before| before.pins.contains(pin));
                format!("{}{}", changed(known), pinned(&pin.location))
            })
            .collect(),
        Field::References => content
            .references
            .iter()
            .map(|reference| {
                let known =
                    before.map(|before: &PacketContent| before.references.contains(reference));
                format!("{}{}", changed(known), display_text(&reference.label))
            })
            .collect(),
        Field::Message | Field::Exact => Vec::new(),
    }
}

fn pinned(location: &Location) -> String {
    let text = location.excerpt.as_deref().map(first_line);
    format!("{}  {}", location.place(), text.unwrap_or_default())
}

fn first_line(text: &str) -> String {
    display_text(text.trim().lines().next().unwrap_or_default())
}

/// Everything that stays here, so that nothing is missed without a word.
fn left_out(app: &App, form: &DraftForm) -> Vec<String> {
    let mut parts = Vec::new();
    let drafts = app.drafts.len();
    if drafts > 0 {
        parts.push(count(drafts, "draft"));
    }
    let Some(plan) = &form.plan else {
        return parts;
    };
    for (section, one) in [
        (Section::Directives, "comment"),
        (Section::Pins, "pinned section"),
        (Section::Protected, "protected section"),
    ] {
        let number = plan
            .packet
            .content()
            .exclusions
            .iter()
            .filter(|entry| {
                matches!(entry, Exclusion::Item { section: of, reason, .. }
                    if *of == section && *reason != OmissionReason::ExcerptTooLarge)
            })
            .count();
        if number > 0 {
            parts.push(format!("{} whose code changed", count(number, one)));
        }
    }
    parts
}

pub(super) fn draw_exact(
    frame: &mut Frame<'_>,
    app: &App,
    plan: &Preview,
    offset: u16,
    area: Rect,
    hits: &mut HitMap,
) {
    let rect = popup::place(area, popup::MEDIUM, 22);
    let inner = popup::frame(frame, app, "Send review › Exact text and IDs", rect, hits);
    let text = plan.packet.to_markdown();
    let mut lines = vec![
        Line::raw(fit(
            &format!(
                "This is what {} receives · {:.1} KB",
                super::short_agent_name(&plan.binding.observation),
                text.len() as f64 / 1000.0
            ),
            usize::from(inner.width),
        )),
        Line::raw(fit(
            &format!("Review ID {}", plan.packet.content().packet_id),
            usize::from(inner.width),
        )),
        Line::raw(""),
    ];
    let rows = exact_rows(plan, inner.width);
    let body = usize::from(inner.height).saturating_sub(lines.len());
    let start = usize::from(offset).min(rows.len().saturating_sub(body));
    lines.extend(rows.into_iter().skip(start).take(body).map(Line::raw));
    for (row, line) in inner.rows().zip(lines) {
        frame.render_widget(line, row);
    }
    popup::buttons(
        frame,
        app,
        rect,
        &[
            ("↓", "Scroll", KeyCode::Down, KeyModifiers::NONE),
            ("y", "Copy", KeyCode::Char('y'), KeyModifiers::NONE),
            ("Esc", "Back", KeyCode::Esc, KeyModifiers::NONE),
        ],
        hits,
    );
}

/// Sending needs an agent first.
pub(super) fn draw_no_agent(
    frame: &mut Frame<'_>,
    app: &App,
    selected: usize,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let rect = popup::place(area, popup::SMALL, 6);
    let inner = popup::frame(frame, app, "Send review", rect, hits);
    let comments = app.unsent_comments();
    let mut lines = vec![
        Line::raw(match comments {
            0 => "No agent is connected.".into(),
            1 => "No agent is connected. Your comment is saved.".into(),
            _ => format!("No agent is connected. Your {comments} comments are saved."),
        }),
        Line::raw(""),
    ];
    for (index, label) in ["Start an agent here…", "Use a running agent…"]
        .into_iter()
        .enumerate()
    {
        let y = inner.y + u16::try_from(lines.len()).unwrap_or(u16::MAX);
        if y < inner.bottom() {
            hits.insert(
                Rect::new(inner.x, y, inner.width, 1),
                Hit::Action(Invocation {
                    command: Command::Choose,
                    argument: Argument::Number(index + 1),
                }),
            );
        }
        let pointer = if index == selected { ">" } else { " " };
        lines.push(Line::raw(format!("{pointer} {label}")));
    }
    for (row, line) in inner.rows().zip(lines) {
        frame.render_widget(line, row);
    }
    popup::buttons(
        frame,
        app,
        rect,
        &[
            ("Enter", "Choose", KeyCode::Enter, KeyModifiers::NONE),
            ("Esc", "Close", KeyCode::Esc, KeyModifiers::NONE),
        ],
        hits,
    );
    popup::mark_current_row(frame, app, inner)
}
