// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Lists and texts about the code and its comments.

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    text::Line,
};

use super::{
    composer, popup,
    window::{Button, CLOSE, PLAIN, Window, enter, letter, seconds_ago},
};
use crate::{
    app::{App, HitMap, activity, directives, layout::wrap_cells, markdown, source_search},
    config::{Command, invocation::Argument},
    vcs::display_text,
};

/// Messages of this worktree, the newest state first.
pub(super) fn draw_messages(
    frame: &mut Frame<'_>,
    app: &App,
    dialog: &activity::Dialog,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let items = app.activity_items();
    let mut window = Window::new(app, area, "Messages", popup::MEDIUM);
    let selected = dialog.selected.min(items.len().saturating_sub(1));
    if items.is_empty() {
        window.row("There are no messages.");
        return window.draw(frame, &[CLOSE], area, hits);
    }
    let titles: Vec<_> = items.iter().map(|item| display_text(&item.title)).collect();
    let room = activity::list_rows(area.height, items.len());
    window.list(&titles, selected, room, Command::ActivitySelect);
    let item = &items[selected];
    let rows = item.rows(window.columns);
    let room = activity::detail_capacity(area.height, items.len());
    let first = dialog.detail_offset.min(rows.len().saturating_sub(room));
    let more = rows.len() > room;
    window.space();
    window.rows.extend(rows.into_iter().skip(first).take(room));
    let action = item.command.map(|command| match command {
        Command::ReviewInfo => "Comparison…",
        Command::Directives | Command::Threads => "Threads…",
        Command::Refresh => "Refresh",
        Command::AgentStatus | Command::AgentConnect => "Agent…",
        Command::Handoffs => "Sent reviews…",
        Command::Dashboard => "Start page",
        Command::CompareAgainst => "Compare with…",
        Command::ReloadConfig => "Load settings again",
        Command::Checks => "Checks…",
        Command::References => "Links…",
        Command::ReviewRound => "Finish review…",
        _ => command.label(),
    });
    let mut buttons = Vec::new();
    if let Some(label) = action {
        buttons.push(enter(label));
    }
    if item.notice.is_some() {
        buttons.push(letter("x", "Remove", 'x'));
    }
    if more {
        buttons.push(("Ctrl-d", "More", KeyCode::Char('d'), KeyModifiers::CONTROL));
    }
    buttons.push(CLOSE);
    window.draw(frame, &buttons, area, hits)
}

/// The runs of the checks for one commit or checkpoint.
pub(super) fn draw_checks(
    frame: &mut Frame<'_>,
    app: &App,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let checks = &app.checks;
    let runs = checks.runs();
    let mut window = Window::new(app, area, "Checks", popup::MEDIUM);
    window.row(&checks.label().unwrap_or_default());
    window.row(app.checks_coverage_label());
    if checks.notice.is_some() {
        window.notice(checks.notice.as_deref());
    } else if let Some(age) = checks.fetched() {
        let seconds = i64::try_from(age.as_secs()).unwrap_or(i64::MAX);
        window.row(&format!("Read {}", seconds_ago(seconds)));
    }
    window.space();
    if runs.is_empty() && checks.notice.is_none() {
        window.row("No checks ran for it.");
    }
    let rows: Vec<_> = runs
        .iter()
        .map(|run| {
            format!(
                "{:<12} {}",
                display_text(run.state_label()),
                display_text(&run.name)
            )
        })
        .collect();
    let room = window.room(6);
    window.list(&rows, checks.selected, room, Command::CheckRow);
    let mut buttons = Vec::new();
    if let Some(run) = runs.get(checks.selected) {
        window.space();
        let mut facts = run.endpoint.label();
        if let Some(stamp) = run.completed_at.as_ref().or(run.started_at.as_ref()) {
            facts = format!("{facts} · {}", display_text(stamp));
        }
        window.row(&facts);
        if let Some(summary) = first_line(run.summary.as_deref()) {
            window.row(&summary);
        }
        if let Some(url) = &run.url {
            window.click(Command::Choose, Argument::None);
            window.row(&display_text(url));
            buttons.push(enter("Open in browser"));
        }
        if let Some(location) = &run.location {
            window.click(Command::LanguageDefinition, Argument::None);
            window.row(&format!("{}:{}", location.path.display(), location.line));
            buttons.push(letter("o", "Show the code", 'o'));
        }
    }
    buttons.push(("Tab", "Other version", KeyCode::Tab, PLAIN));
    buttons.push(letter("r", "Read again", 'r'));
    buttons.push(CLOSE);
    window.draw(frame, &buttons, area, hits)
}

/// Links that tools saved with this review.
pub(super) fn draw_links(
    frame: &mut Frame<'_>,
    app: &App,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let links = &app.references;
    let mut window = Window::new(app, area, "Links", popup::MEDIUM);
    window.notice(links.notice.as_deref());
    if links.entries.is_empty() {
        if links.notice.is_none() {
            window.row("No links are saved with this review.");
            window.space();
            window.prose(
                "Tools add plans, tickets and results here with remeow state references put.",
            );
        }
        let buttons = [letter("r", "Read again", 'r'), CLOSE];
        return window.draw(frame, &buttons, area, hits);
    }
    let rows: Vec<_> = links
        .entries
        .iter()
        .map(|link| {
            format!(
                "{:<13} {}",
                display_text(link.kind.label()),
                display_text(&link.label)
            )
        })
        .collect();
    let room = window.room(7);
    window.list(&rows, links.selected, room, Command::ShowReference);
    if let Some(link) = links.entries.get(links.selected) {
        window.space();
        let mut facts = format!("ID {}", display_text(&link.id));
        if let Some(version) = &link.version {
            facts = format!("{facts} · version {}", display_text(version));
        }
        window.row(&facts);
        if let Some(input) = &link.checked_input {
            let result = link
                .outcome
                .map_or_else(String::new, |outcome| format!(" · {}", outcome.label()));
            window.row(&format!("Checked {}{result}", input.label()));
        }
        if let Some(path) = &link.path {
            window.row(&path.display().to_string());
        }
        if let Some(url) = &link.url {
            window.row(&display_text(url));
        }
        if let Some(summary) = first_line(link.note.as_deref()) {
            window.row(&summary);
        }
    }
    let buttons = [enter("Open"), letter("r", "Read again", 'r'), CLOSE];
    window.draw(frame, &buttons, area, hits)
}

fn first_line(text: Option<&str>) -> Option<String> {
    text?
        .lines()
        .find(|line| !line.trim().is_empty())
        .map(display_text)
}

/// Search in the file or the diff on the screen.
pub(super) fn draw_find(
    frame: &mut Frame<'_>,
    app: &App,
    dialog: &source_search::Dialog,
    area: Rect,
    hits: &mut HitMap,
) {
    let title = if dialog.backwards {
        "Find here, upwards"
    } else {
        "Find here"
    };
    let mut window = Window::new(app, area, title, popup::SMALL);
    let mut line = composer::lines(
        &dialog.editor,
        &dialog.query,
        window.columns.saturating_sub(6),
        1,
    )
    .pop()
    .unwrap_or_default();
    line.spans.insert(0, "Find: ".into());
    window.rows.push(line);
    let count = match dialog.count {
        source_search::MAX_MATCHES => format!("{}+ matches", source_search::MAX_MATCHES),
        1 => "1 match".into(),
        count => format!("{count} matches"),
    };
    window.row(&format!(
        "{count} · {} · {}",
        if dialog.literal {
            "plain text"
        } else {
            "regular expression"
        },
        if dialog.case_sensitive {
            "upper and lower case differ"
        } else {
            "any case"
        }
    ));
    window.notice(dialog.error.as_deref());
    let alt = KeyModifiers::ALT;
    let buttons: [Button<'_>; 4] = [
        enter("Find"),
        ("Alt-r", "Regex", KeyCode::Char('r'), alt),
        ("Alt-c", "Case", KeyCode::Char('c'), alt),
        ("Esc", "Cancel", KeyCode::Esc, PLAIN),
    ];
    window.draw(frame, &buttons, area, hits);
}

/// A draft that is open in another editor is not thrown away by accident.
pub(super) fn draw_discard(frame: &mut Frame<'_>, app: &App, area: Rect, hits: &mut HitMap) {
    let mut window = Window::new(app, area, "Discard this draft?", popup::SMALL);
    window.prose("Its text is still open in your editor. Ctrl-r brings it back here.");
    let buttons = [
        letter("d", "Discard", 'd'),
        ("Esc", "Keep editing", KeyCode::Esc, PLAIN),
    ];
    window.draw(frame, &buttons, area, hits);
}

/// The headings of a document, or the links at the caret.
pub(super) fn draw_outline(
    frame: &mut Frame<'_>,
    app: &App,
    picker: &markdown::Picker,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let title = if picker.outline { "Outline" } else { "Links" };
    let mut window = Window::new(app, area, title, popup::MEDIUM);
    let path = display_text(&app.markdown_path().unwrap_or_default());
    window.row(&super::conversations::fit_place(
        &path,
        usize::from(window.columns),
    ));
    window.space();
    if picker.rows.is_empty() {
        window.row("This document has no headings.");
        return window.draw(frame, &[CLOSE], area, hits);
    }
    let width = usize::from(window.columns).saturating_sub(12);
    let rows: Vec<_> = picker
        .rows
        .iter()
        .map(|choice| match choice {
            markdown::Choice::Heading(heading) => {
                let text = format!(
                    "{}{}",
                    "  ".repeat(heading.level.saturating_sub(1)),
                    display_text(&heading.title)
                );
                let text = super::conversations::fit(&text, width);
                let gap = width.saturating_sub(Line::raw(text.as_str()).width());
                format!("{text}{} line {}", " ".repeat(gap), heading.line + 1)
            }
            markdown::Choice::Link(link) => format!(
                "{} · {}",
                display_text(&link.title),
                display_text(&link.destination)
            ),
        })
        .collect();
    let room = window.room(0);
    window.list(&rows, picker.selected, room, Command::Choose);
    window.draw(frame, &[enter("Go to"), CLOSE], area, hits)
}

/// What the language server says about the name at the caret.
pub(super) fn draw_symbol(
    frame: &mut Frame<'_>,
    app: &App,
    text: &str,
    offset: usize,
    area: Rect,
    hits: &mut HitMap,
) {
    let mut window = Window::new(app, area, "About this name", popup::MEDIUM);
    let columns = window.columns;
    let rows: Vec<_> = text
        .lines()
        .skip(offset)
        .flat_map(|line| wrap_cells(&display_text(line), columns))
        .collect();
    let room = window.room(0);
    let more = rows.len() > room;
    window
        .rows
        .extend(rows.into_iter().take(room).map(Line::raw));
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

/// Several comments belong to the same lines.
pub(super) fn draw_comments(
    frame: &mut Frame<'_>,
    app: &App,
    selected: usize,
    matching: Option<&directives::Capture>,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let mut window = Window::new(app, area, "Comments on these lines", popup::MEDIUM);
    let entries: Vec<_> = app
        .directive_entries(matching.map(|capture| &capture.location))
        .collect();
    if entries.is_empty() {
        window.row("There are no comments.");
    }
    let room = window.room(0);
    let first = (selected + 1).saturating_sub(room);
    for (index, entry) in entries.iter().enumerate().skip(first).take(room) {
        let directive = &entry.saved.directive;
        window.click(Command::Directive, Argument::Text(directive.id.clone()));
        let pointer = if index == selected { ">" } else { " " };
        let text = directive.instruction.lines().next().unwrap_or_default();
        window.row(&format!(
            "{pointer} {:<16} {}",
            display_text(&entry.location().place()),
            display_text(text)
        ));
    }
    let mut buttons = Vec::new();
    if !entries.is_empty() {
        buttons.extend([
            enter("Edit"),
            letter("d", "Done", 'd'),
            letter("h", "History", 'h'),
        ]);
    }
    if matching.is_some() {
        buttons.push(letter("n", "New comment", 'n'));
    }
    buttons.push(CLOSE);
    window.draw(frame, &buttons, area, hits)
}

/// The messages of a comment, and where its code may be now.
pub(super) fn draw_history(
    frame: &mut Frame<'_>,
    app: &App,
    history: &directives::History,
    (offset, candidate): (usize, usize),
    area: Rect,
    hits: &mut HitMap,
) {
    let mut window = Window::new(app, area, "Comment history", popup::MEDIUM);
    let columns = window.columns;
    let id = history.thread.directive_id.as_deref().unwrap_or_default();
    let entry = app
        .directives
        .entries
        .iter()
        .find(|entry| entry.saved.directive.id == id);
    let place = entry.and_then(|entry| entry.attached.as_ref());
    if let Some(place) = place {
        window.row(&display_text(&place.place()));
    }
    if place.is_some() && entry.is_none_or(|entry| !entry.rewritten) {
        // The text is the one of the comment.
    } else if let Some(anchor) = &history.thread.confirmed_anchor {
        window.prose(&format!(
            "The code changed. The comment was at {}.",
            display_text(&anchor.location.place())
        ));
        if let Some(proposed) = history.candidates.get(candidate) {
            window.row(&format!(
                "Possible place {} of {}: {}:{}",
                candidate + 1,
                history.candidates.len(),
                display_text(&proposed.path.display().to_string()),
                if proposed.range.start == proposed.range.end {
                    proposed.range.start.to_string()
                } else {
                    format!("{}–{}", proposed.range.start, proposed.range.end)
                },
            ));
            window.row(&format!("Why: {}", proposed.reason));
            window.space();
            let half = usize::from(columns.saturating_sub(3)) / 2;
            let before = anchor.location.excerpt.as_deref().unwrap_or_default();
            let left = std::iter::once("Before").chain(before.lines());
            let right = std::iter::once("Now").chain(proposed.context.lines());
            let count = left.clone().count().max(right.clone().count()).min(6);
            let left = left.chain(std::iter::repeat(""));
            let right = right.chain(std::iter::repeat(""));
            for (old, new) in left.zip(right).take(count) {
                let old = super::conversations::fit(&display_text(old), half);
                let gap = half.saturating_sub(Line::raw(old.as_str()).width());
                window.row(&format!("{old}{} │ {}", " ".repeat(gap), display_text(new)));
            }
        }
    }
    window.space();
    let messages: Vec<_> = history
        .messages
        .iter()
        .flat_map(|message| {
            let author = if message.agent_binding_id.is_some() {
                "Agent"
            } else {
                "You"
            };
            std::iter::once(author.to_owned()).chain(
                message
                    .body
                    .lines()
                    .map(|line| format!("  {}", display_text(line))),
            )
        })
        .skip(offset)
        .collect();
    let room = window.room(0);
    let more = messages.len() > room;
    for row in messages.iter().take(room) {
        window.row(row);
    }
    let mut buttons = vec![enter("Open thread")];
    if history.candidates.len() > 1 {
        buttons.push(("Tab", "Next place", KeyCode::Tab, PLAIN));
    }
    if app.command_available(Command::DirectiveReattach) {
        buttons.push(letter("m", "Move here", 'm'));
    }
    if more {
        buttons.push(letter("j", "More", 'j'));
    }
    buttons.push(CLOSE);
    window.draw(frame, &buttons, area, hits);
}
