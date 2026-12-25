// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Sent reviews: where each one is, and what to do when it did not arrive.

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    text::Line,
};

use super::{
    conversations::fit,
    popup::{self, prose},
};
use crate::{
    app::{
        App, Hit, HitMap,
        handoff::{Delivery, delivery},
    },
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    store::SentReview,
    vcs::display_text,
};

type Keys = Vec<(&'static str, &'static str, KeyCode, KeyModifiers)>;

/// Comments shown in the details of one review.
const COMMENTS: usize = 5;

fn plain(key: &'static str, label: &'static str, code: KeyCode) -> Keys {
    vec![(key, label, code, KeyModifiers::NONE)]
}

fn state(review: &SentReview) -> &'static str {
    match delivery(review) {
        Delivery::Received => "Received",
        Delivery::Reading => "Being read",
        Delivery::Failed(_) => "Not delivered",
        Delivery::Unknown => "Unknown",
        Delivery::Told | Delivery::Waiting => "Waiting",
    }
}

fn contents(review: &SentReview) -> String {
    let content = review.packet.content();
    let mut parts = Vec::new();
    for (count, one) in [
        (content.directives.len(), "comment"),
        (content.pins.len(), "pinned section"),
    ] {
        if count > 0 {
            parts.push(format!(
                "{count} {one}{}",
                if count == 1 { "" } else { "s" }
            ));
        }
    }
    if parts.is_empty() {
        parts.push(message(review).unwrap_or_default());
    }
    parts.join(", ")
}

fn message(review: &SentReview) -> Option<String> {
    let text = review.packet.content().instruction.as_deref()?;
    Some(display_text(text.trim().lines().next().unwrap_or_default()))
}

pub(super) fn draw(
    frame: &mut Frame<'_>,
    app: &App,
    entries: &[SentReview],
    selected: usize,
    open: bool,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    if open && let Some(review) = entries.get(selected) {
        details(frame, app, review, area, hits);
        return None;
    }
    let rows = u16::try_from(entries.len().max(1) + 2).unwrap_or(u16::MAX);
    let rect = popup::place(area, popup::MEDIUM, rows.min(22));
    let inner = popup::frame(frame, app, "Sent reviews", rect, hits);
    if entries.is_empty() {
        frame.render_widget("Nothing was sent yet.", inner);
        popup::buttons(frame, app, rect, &plain("Esc", "Close", KeyCode::Esc), hits);
        return None;
    }
    let capacity = usize::from(inner.height).max(1);
    let first = (selected + 1).saturating_sub(capacity);
    for ((index, review), row) in entries.iter().enumerate().skip(first).zip(inner.rows()) {
        let pointer = if index == selected { ">" } else { " " };
        let text = format!(
            "{pointer} Review {:<3} {:<13}  {}  {}",
            review.receipt.iteration,
            state(review),
            super::short_agent_name(&review.recipient),
            contents(review)
        );
        frame.render_widget(Line::raw(fit(&text, usize::from(inner.width))), row);
        hits.insert(
            row,
            Hit::Action(Invocation {
                command: Command::Choose,
                argument: Argument::Number(index + 1),
            }),
        );
    }
    let mut keys = plain("Enter", "Open", KeyCode::Enter);
    keys.extend(plain("v", "Changes since", KeyCode::Char('v')));
    keys.extend(plain("Esc", "Close", KeyCode::Esc));
    popup::buttons(frame, app, rect, &keys, hits);
    popup::mark_current_row(frame, app, inner)
}

fn details(frame: &mut Frame<'_>, app: &App, review: &SentReview, area: Rect, hits: &mut HitMap) {
    let name = super::short_agent_name(&review.recipient);
    let state = delivery(review);
    let connected = app
        .current_agent()
        .is_some_and(|agent| agent.id == review.receipt.binding_id);
    let failed = matches!(state, Delivery::Failed(_));
    let title = if failed {
        "Review not delivered".to_owned()
    } else {
        format!("Sent reviews › Review {}", review.receipt.iteration)
    };
    let arrived = matches!(state, Delivery::Received | Delivery::Reading);
    let mut text = vec![match state {
        Delivery::Received => format!("{name} received this review."),
        Delivery::Reading => format!("{name} took this review and is reading it."),
        Delivery::Told => format!("{name} was told about this review and did not take it yet."),
        Delivery::Waiting => {
            format!("This review waits for {name}. Ask it to check ReMeow.")
        }
        Delivery::Unknown => format!("It is not known whether {name} was told about this review."),
        Delivery::Failed(reason) => format!("Failed: {}", display_text(reason)),
    }];
    if !arrived {
        text.push(String::new());
        if !connected {
            text.push(format!("That session of {name} is not connected now."));
        }
        text.push(format!(
            "The review is saved and waits for this session of {name}. A new agent does not \
             receive it by itself. Retrying does not create a second review. Sending to another \
             agent does."
        ));
    }
    text.push(String::new());
    if let Some(message) = message(review) {
        text.push(message);
    }
    let width = popup::content_width(area.width, popup::SMALL);
    let mut lines: Vec<Line<'static>> = text.iter().flat_map(|text| prose(text, width)).collect();
    let columns = usize::from(width);
    let comments = &review.packet.content().directives;
    lines.extend(comments.iter().take(COMMENTS).map(|entry| {
        let text = entry.instruction.trim().lines().next().unwrap_or_default();
        Line::raw(fit(
            &format!(
                "{:<8} {}  {}",
                entry.kind.label(),
                entry.location.place(),
                display_text(text)
            ),
            columns,
        ))
    }));
    if comments.len() > COMMENTS {
        lines.push(Line::raw(format!("and {} more", comments.len() - COMMENTS)));
    }
    let rect = popup::place(
        area,
        popup::SMALL,
        u16::try_from(lines.len() + 2).unwrap_or(u16::MAX),
    );
    let inner = popup::frame(frame, app, &title, rect, hits);
    for (row, line) in inner.rows().zip(lines) {
        frame.render_widget(line, row);
    }
    let mut keys = Vec::new();
    if connected && !arrived {
        keys.extend(plain("Enter", "Open agent", KeyCode::Enter));
        if crate::adapter::notifies(&app.settings, &review.recipient, false) {
            keys.extend(plain("r", "Retry", KeyCode::Char('r')));
        }
    } else {
        keys.extend(plain("Enter", "Changes since", KeyCode::Enter));
    }
    if !arrived {
        keys.extend(plain("s", "Other agent…", KeyCode::Char('s')));
    }
    keys.extend(plain("Esc", "Back", KeyCode::Esc));
    popup::buttons(frame, app, rect, &keys, hits);
}
