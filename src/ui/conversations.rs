// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    text::Line,
};

use super::popup;

use crate::{
    app::{
        App, Hit, HitMap,
        conversations::{Dialog, ListScope, Row, ThreadFilter},
    },
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    store::{Conversation, GENERAL_THREAD, Thread, ThreadState},
    vcs::{display_path, display_text},
};

type Actions = Vec<(usize, Invocation)>;
/// The key, what it does, and the same as a key press.
type Keys = Vec<(&'static str, &'static str, KeyCode, KeyModifiers)>;

struct Content {
    title: String,
    lines: Vec<Line<'static>>,
    actions: Actions,
    keys: Keys,
}

fn plain(key: &'static str, label: &'static str, code: KeyCode) -> Keys {
    vec![(key, label, code, KeyModifiers::NONE)]
}

pub(super) fn draw(
    frame: &mut Frame<'_>,
    app: &App,
    dialog: &Dialog,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    let width = popup::content_width(area.width, popup::MEDIUM);
    let rows = usize::from(area.height.saturating_sub(2));
    let content = match dialog {
        Dialog::List { entries, selected } => list(app, entries.as_deref(), *selected, width, rows),
        Dialog::Thread {
            id,
            room,
            offset_from_bottom,
            draft,
        } => {
            let view = View {
                id: *id,
                room: room.as_deref(),
                offset: *offset_from_bottom,
                draft: draft.as_ref(),
            };
            thread(app, &view, width, rows)
        }
    };
    let wanted = u16::try_from(content.lines.len() + 2).unwrap_or(u16::MAX);
    let rect = popup::place(area, popup::MEDIUM, wanted);
    let inner = popup::frame(frame, app, &content.title, rect, hits);
    for (row, line) in inner.rows().zip(content.lines) {
        frame.render_widget(line, row);
    }
    for (offset, action) in content.actions {
        let y = inner.y + u16::try_from(offset).unwrap_or(u16::MAX).min(inner.height);
        if y < inner.bottom() && app.action_available(&action) {
            hits.insert(Rect::new(inner.x, y, inner.width, 1), Hit::Action(action));
        }
    }
    popup::buttons(frame, app, rect, &content.keys, hits);
    popup::mark_current_row(frame, app, inner)
}

/// Cut a text at the end of a row.
pub(super) fn fit(text: &str, width: usize) -> String {
    let mut kept = String::new();
    for ch in text.chars() {
        if Line::raw(kept.as_str()).width() + Line::raw(ch.to_string()).width() > width {
            kept.pop();
            kept.push('…');
            break;
        }
        kept.push(ch);
    }
    kept
}

/// Shorten a place at the start, where the folders are.
pub(super) fn fit_place(place: &str, width: usize) -> String {
    let count = place.chars().count();
    if count <= width {
        return place.to_owned();
    }
    let tail: String = place.chars().skip(count + 1 - width).collect();
    format!("…{tail}")
}

fn first_line(text: &str) -> String {
    display_text(text.trim().lines().next().unwrap_or_default())
}

fn list(app: &App, entries: Option<&[Row]>, selected: usize, width: u16, rows: usize) -> Content {
    let local = matches!(app.chat.scope, ListScope::AtSource(_));
    let mut content = Content {
        title: if local { "Threads here" } else { "Threads" }.into(),
        lines: Vec::new(),
        actions: Vec::new(),
        keys: Vec::new(),
    };
    let Some(entries) = entries else {
        content.lines.push(Line::raw("Loading threads…"));
        content.keys = plain("Esc", "Close", KeyCode::Esc);
        return content;
    };
    let compact = rows <= 14 || width < 48;
    let columns = usize::from(width);
    if !local {
        let filters: Vec<_> = ThreadFilter::EVERY
            .iter()
            .zip(app.chat.counts)
            .map(|(filter, count)| {
                let text = format!("{} {count}", filter.label());
                if *filter == app.chat.filter {
                    format!("[{text}]")
                } else {
                    text
                }
            })
            .collect();
        content
            .actions
            .push((0, Invocation::plain(Command::ThreadFilter)));
        content
            .lines
            .push(Line::raw(fit(&filters.join(" · "), columns)));
        if !compact {
            content.lines.push(Line::raw(""));
        }
    }
    let places: Vec<_> = entries.iter().map(|row| place(app, row)).collect();
    let widest = places.iter().map(|place| place.chars().count()).max();
    let place_width = widest
        .unwrap_or(0)
        .min(columns.saturating_sub(10) / 2)
        .max(1);
    // The selected thread stays visible, with the answer below it.
    let mut shown: Vec<(usize, Line<'static>)> = Vec::new();
    for (index, (row, place)) in entries.iter().zip(&places).enumerate() {
        let (state, text, below) = describe(app, row);
        let pointer = if index == selected { ">" } else { " " };
        let place = fit_place(place, place_width);
        shown.push((
            index,
            Line::raw(fit(
                &format!("{pointer} {state:<6} {place:<place_width$}  {text}"),
                columns,
            )),
        ));
        if !compact && let Some(below) = below {
            shown.push((index, Line::raw(fit(&format!("         {below}"), columns))));
        }
    }
    let notice = app.chat.notice.as_ref();
    let capacity = rows
        .saturating_sub(content.lines.len() + usize::from(notice.is_some()))
        .max(1);
    let end = shown
        .iter()
        .rposition(|(index, _)| *index == selected)
        .map_or(0, |last| last + 1);
    let first = end.saturating_sub(capacity);
    if shown.is_empty() {
        content.lines.push(Line::raw(match app.chat.filter {
            ThreadFilter::NeedsYou => "Nothing needs you.",
            ThreadFilter::Done => "Nothing is done yet.",
            _ => "No threads yet. Press c on a line to comment.",
        }));
    }
    for (index, line) in shown.into_iter().skip(first).take(capacity) {
        let action = match &entries[index] {
            Row::Thread(entry) => Some(with_arg(Command::OpenThread, entry.thread.id.to_string())),
            Row::Draft { .. } => (index == selected).then(|| Invocation::plain(Command::Choose)),
        };
        content
            .actions
            .extend(action.map(|action| (content.lines.len(), action)));
        content.lines.push(line);
    }
    if let Some(notice) = notice {
        content
            .lines
            .push(Line::raw(fit(&display_text(notice), columns)));
    }
    let draft = matches!(entries.get(selected), Some(Row::Draft { .. }));
    if !entries.is_empty() {
        content.keys = plain("Enter", "Open", KeyCode::Enter);
    }
    content.keys.extend(plain("c", "New", KeyCode::Char('c')));
    content.keys.extend(if draft {
        plain("x", "Discard", KeyCode::Char('x'))
    } else {
        plain("d", "Done", KeyCode::Char('d'))
    });
    if !local {
        content.keys.extend(plain("Tab", "Filter", KeyCode::Tab));
    }
    content.keys.extend(plain("Esc", "Close", KeyCode::Esc));
    content
}

/// The state in one word, the comment, and the newest message or reply.
fn describe(app: &App, row: &Row) -> (&'static str, String, Option<String>) {
    let entry = match row {
        Row::Draft { text, .. } => return ("Draft", first_line(text), None),
        Row::Thread(entry) => entry,
    };
    let thread = &entry.thread;
    let state = if entry.unread > 0 {
        "New"
    } else {
        state_word(thread)
    };
    let unsent = thread
        .directive_id
        .as_ref()
        .is_some_and(|id| app.comment_not_sent(id));
    let mut text = match (&entry.first, thread.id == GENERAL_THREAD) {
        (_, true) if entry.first.is_none() => "No messages yet".into(),
        (Some(_), true) => String::new(),
        (first, _) => first.as_deref().map_or_else(String::new, first_line),
    };
    let answered = matches!(entry.last, Some((Some(_), _)));
    let sent = thread.state == ThreadState::Open
        && comment(app, thread)
            .is_some_and(|entry| entry.saved.status == crate::store::DirectiveStatus::Sent);
    let happened = match (moved(app, thread), sent && answered) {
        (true, true) => "Code changed, answered: ",
        (true, false) => "Code changed: ",
        (false, true) => "Answered: ",
        (false, false) if sent => "No change yet: ",
        (false, false) => "",
    };
    if unsent {
        text = format!("Not sent: {text}");
    }
    text.insert_str(0, happened);
    let newest = entry.last.as_ref().map(|(agent, body)| (*agent, body));
    let newest = newest.or_else(|| {
        (thread.id == GENERAL_THREAD)
            .then(|| entry.first.as_ref().map(|body| (None, body)))
            .flatten()
    });
    let mut below =
        newest.map(|(agent, body)| format!("{}: {}", author(app, agent), first_line(body)));
    if let Some(reply) = &entry.reply {
        below = Some(format!("Your reply is not sent: {}", first_line(reply)));
    }
    // The main thread has no comment, so its newest message takes that place.
    if text.is_empty() {
        text = below.take().unwrap_or_default();
    }
    (state, text, below)
}

fn state_word(thread: &Thread) -> &'static str {
    match thread.state {
        ThreadState::Open => "Open",
        ThreadState::Resolved => "Done",
    }
}

fn author(app: &App, binding: Option<i64>) -> String {
    match (binding, app.current_agent()) {
        (None, _) => "You".into(),
        (Some(id), Some(agent)) if agent.id == id => super::short_agent_name(&agent.observation),
        _ => "Agent".into(),
    }
}

fn place(app: &App, row: &Row) -> String {
    match row {
        Row::Draft { place, .. } => place.clone(),
        Row::Thread(entry) => thread_place(app, &entry.thread),
    }
}

struct View<'a> {
    id: i64,
    room: Option<&'a Conversation>,
    offset: usize,
    draft: Option<&'a crate::app::composer::Text>,
}

fn thread(app: &App, view: &View<'_>, width: u16, rows: usize) -> Content {
    let from_list = app.chat.back.is_some();
    let leave = if from_list { "Back" } else { "Close" };
    let mut content = Content {
        title: "Thread".into(),
        lines: Vec::new(),
        actions: Vec::new(),
        keys: Vec::new(),
    };
    if view.id == GENERAL_THREAD {
        content.title = "Threads › Main thread".into();
    } else if let Some(room) = view.room {
        content.title = format!("Threads › {}", thread_place(app, &room.thread));
    }
    if app.chat.anchor_details {
        if let Some(room) = view.room {
            anchor_lines(
                app,
                &room.thread,
                width,
                rows,
                &mut content.lines,
                &mut content.actions,
            );
        } else {
            content.lines.push(Line::raw("Loading places…"));
        }
        content.keys = plain("Enter", "Show", KeyCode::Enter);
        content.keys.extend(plain("Esc", "Back", KeyCode::Esc));
        return content;
    }
    let compact = rows <= 14 || width < 48;
    header(app, view, &mut content.lines);
    if view.room.is_none() && view.draft.is_none() && app.chat.notice.is_none() {
        content.lines.push(Line::raw("Loading messages…"));
    }
    let mut footer: Vec<(Line<'static>, Option<Invocation>)> = Vec::new();
    if let Some(notice) = &app.chat.notice {
        footer.push((Line::raw(display_text(notice)), None));
    }
    let connected = app.current_agent();
    if let Some(draft) = view.draft {
        if let Some(notice) = &app.composer_notice {
            footer.push((Line::raw(display_text(notice)), None));
        }
        if !compact {
            footer.push((Line::raw(""), None));
        }
        footer.push((
            Line::raw(match connected {
                Some(agent) => format!(
                    "{} sees your reply as soon as you send it:",
                    super::short_agent_name(&agent.observation)
                ),
                None => "No agent is connected. Your reply:".into(),
            }),
            None,
        ));
        let capacity = rows
            .saturating_sub(content.lines.len() + footer.len() + usize::from(!compact) * 3)
            .max(1);
        let text = super::composer::lines(&draft.editor, &draft.body, width, capacity);
        footer.extend(text.into_iter().map(|line| (line, None)));
        content.keys = plain(
            "Enter",
            match (app.chat.effect.is_some(), connected.is_some()) {
                (true, _) => "Sending…",
                (_, true) => "Send now",
                _ => "Connect agent",
            },
            KeyCode::Enter,
        );
        content.keys.push((
            "Ctrl-j",
            "New line",
            KeyCode::Char('j'),
            KeyModifiers::CONTROL,
        ));
        let empty = draft.body.trim().is_empty();
        content.keys.extend(plain(
            "Esc",
            if empty { "Back" } else { "Keep draft" },
            KeyCode::Esc,
        ));
    } else if let Some(room) = view.room {
        if let Some(selected) = app.chat.action_index {
            let menu = app.conversation_actions();
            let selected = selected.min(menu.len().saturating_sub(1));
            let capacity = rows.saturating_sub(content.lines.len() + footer.len());
            let first = (selected + 1).saturating_sub(capacity);
            for (index, (label, action)) in menu.into_iter().enumerate().skip(first).take(capacity)
            {
                let marker = if selected == index { ">" } else { " " };
                footer.push((Line::raw(format!("{marker} {label}")), Some(action)));
            }
            content.keys = plain("Enter", "Select", KeyCode::Enter);
            content.keys.extend(plain("c", "Reply", KeyCode::Char('c')));
            content.keys.extend(plain("Tab", "Messages", KeyCode::Tab));
        } else {
            if let Some(receipt) = room
                .lines
                .iter()
                .rev()
                .filter_map(|line| line.receipt.as_ref())
                .find(|receipt| !receipt.acknowledged)
            {
                footer.push((
                    Line::raw(format!("[r Notify again] {}", receipt.delivery_id)),
                    Some(with_arg(Command::RetryMessage, receipt.delivery_id.clone())),
                ));
            }
            content.keys = plain("c", "Reply", KeyCode::Char('c'));
            if view.id != GENERAL_THREAD {
                content
                    .keys
                    .extend(plain("o", "Show code", KeyCode::Char('o')));
                content.keys.extend(plain(
                    "d",
                    match room.thread.state {
                        ThreadState::Open => "Done",
                        ThreadState::Resolved => "Open again",
                    },
                    KeyCode::Char('d'),
                ));
            }
            content.keys.extend(plain("Tab", "More", KeyCode::Tab));
        }
        content.keys.extend(plain("Esc", leave, KeyCode::Esc));
    } else {
        content.keys = plain("Esc", leave, KeyCode::Esc);
    }
    if let Some(room) = view.room {
        let mut history = history(app, room, width);
        history.splice(0..0, earlier_code(app, &room.thread, width));
        let end = history
            .len()
            .saturating_sub(view.offset.min(history.len().saturating_sub(1)));
        let start = end.saturating_sub(rows.saturating_sub(content.lines.len() + footer.len()));
        for (line, action) in history.drain(start..end) {
            if view.draft.is_none()
                && let Some(action) = action
            {
                content.actions.push((content.lines.len(), action));
            }
            content.lines.push(line);
        }
    }
    for (line, action) in footer {
        if let Some(action) = action {
            content.actions.push((content.lines.len(), action));
        }
        content.lines.push(line);
    }
    content
}

/// The state of the thread and of the agent, and the linked issue.
fn header(app: &App, view: &View<'_>, lines: &mut Vec<Line<'static>>) {
    let mut parts = Vec::new();
    if view.id != GENERAL_THREAD
        && let Some(room) = view.room
    {
        parts.push(state_word(&room.thread).to_owned());
        if room
            .thread
            .directive_id
            .as_ref()
            .is_some_and(|id| app.comment_not_sent(id))
        {
            parts.push("Not sent".into());
        }
        if moved(app, &room.thread) {
            parts.push("Code changed".into());
        }
    }
    parts.push(app.current_agent().map_or_else(
        || "No agent connected".into(),
        |agent| {
            let name = super::short_agent_name(&agent.observation);
            match super::agent_activity_label(app, agent.id).as_str() {
                "unknown" => name,
                state => format!("{name} {state}"),
            }
        },
    ));
    lines.push(Line::raw(parts.join(" · ")));
    if view.id == GENERAL_THREAD
        && let Some(task) = app
            .repository
            .as_ref()
            .and_then(|view| view.linked_task.as_ref())
    {
        lines.push(Line::raw(super::tracker::label(&task.task)));
    }
}

fn history(app: &App, room: &Conversation, width: u16) -> Vec<(Line<'static>, Option<Invocation>)> {
    let mut history = Vec::new();
    for line in &room.lines {
        let mut author = author(app, line.message.agent_binding_id);
        if line.unstructured {
            author.push_str(" · Imported reply");
        }
        if let Some(receipt) = &line.receipt {
            author.push_str(if receipt.acknowledged {
                " · Received"
            } else if app
                .current_agent()
                .is_none_or(|binding| binding.id != receipt.binding)
            {
                " · Not received, that agent is not connected"
            } else {
                " · Sent, not picked up yet"
            });
        }
        history.push((Line::raw(author), None));
        history.extend(
            wrap(&line.message.body, width.saturating_sub(2))
                .into_iter()
                .map(|line| (Line::raw(format!("  {line}")), None)),
        );
        for artifact in &line.artifacts {
            history.push((
                Line::raw(format!(
                    "  File {} · {} · {}",
                    artifact.id,
                    artifact.media().label(),
                    display_text(artifact.name())
                )),
                usize::try_from(artifact.id).ok().map(|id| Invocation {
                    command: Command::Artifact,
                    argument: Argument::Number(id),
                }),
            ));
        }
    }
    history
}

fn anchor_lines(
    app: &App,
    thread: &Thread,
    width: u16,
    rows: usize,
    lines: &mut Vec<Line<'static>>,
    actions: &mut Vec<(usize, Invocation)>,
) {
    if let Some(original) = &thread.original_anchor {
        let path = original
            .location
            .path
            .to_native()
            .ok()
            .map(|path| display_path(&path))
            .unwrap_or_default();
        let range = original
            .location
            .range
            .map(|range| format!(":{}–{}", range.start, range.end))
            .unwrap_or_default();
        lines.push(Line::raw(format!("Original: {path}{range}")));
        if let Some(excerpt) = &original.location.excerpt {
            lines.extend(
                wrap(excerpt, width)
                    .into_iter()
                    .take(rows.saturating_sub(6).min(5)),
            );
        }
    }
    let capacity = rows.saturating_sub(lines.len() + 2);
    if app.chat.candidates.is_empty() {
        lines.push(Line::raw("No place has the same text"));
    } else {
        let first = app
            .chat
            .candidate
            .saturating_sub(capacity.saturating_sub(1));
        for (index, candidate) in app
            .chat
            .candidates
            .iter()
            .enumerate()
            .skip(first)
            .take(capacity)
        {
            let path = candidate
                .path
                .to_native()
                .ok()
                .map(|path| display_path(&path))
                .unwrap_or_default();
            let marker = if index == app.chat.candidate {
                ">"
            } else {
                " "
            };
            actions.push((
                lines.len(),
                Invocation {
                    command: Command::ThreadCandidate,
                    argument: Argument::Number(index + 1),
                },
            ));
            lines.push(Line::raw(format!(
                "{marker} {path}:{}–{} · {}",
                candidate.range.start, candidate.range.end, candidate.reason
            )));
        }
    }
    lines.push(Line::raw(format!(
        ":thread_move {} moves the thread to the selected lines",
        thread.id
    )));
}

fn with_arg(command: Command, value: String) -> Invocation {
    Invocation {
        command,
        argument: Argument::Text(value),
    }
}

/// What the reviewer saw when the code of the thread is another one now.
fn earlier_code(
    app: &App,
    thread: &Thread,
    width: u16,
) -> Vec<(Line<'static>, Option<Invocation>)> {
    let excerpt = thread
        .confirmed_anchor
        .as_ref()
        .filter(|_| moved(app, thread))
        .and_then(|anchor| anchor.location.excerpt.as_deref());
    let Some(excerpt) = excerpt else {
        return Vec::new();
    };
    let count = excerpt.lines().count();
    let mut lines = vec![Line::raw("The code changed. It was:")];
    lines.extend(excerpt.lines().take(5).map(|line| {
        let line = display_text(line);
        Line::raw(format!(
            "  {}",
            fit(&line, usize::from(width.saturating_sub(2)))
        ))
    }));
    if count > 5 {
        lines.push(Line::raw(format!("  … {} more lines", count - 5)));
    }
    lines.push(Line::raw(""));
    lines.into_iter().map(|line| (line, None)).collect()
}

/// Whether the code of a thread was rewritten or is gone.
fn moved(app: &App, thread: &Thread) -> bool {
    if thread.id == GENERAL_THREAD {
        return false;
    }
    app.chat
        .source_threads
        .iter()
        .find(|entry| entry.preview.thread.id == thread.id)
        .map_or_else(
            || {
                comment(app, thread)
                    .is_some_and(|entry| entry.rewritten || entry.attached.is_none())
            },
            |entry| entry.rewritten || entry.attached.is_none(),
        )
}

fn comment<'a>(app: &'a App, thread: &Thread) -> Option<&'a crate::app::directives::Entry> {
    let id = thread.directive_id.as_ref()?;
    app.directives
        .entries
        .iter()
        .find(|entry| &entry.saved.directive.id == id)
}

/// Where the thread is now, or where it was when its code is gone.
fn thread_place(app: &App, thread: &Thread) -> String {
    if thread.id == GENERAL_THREAD {
        return "Main thread".into();
    }
    let anchor = |anchor: &'_ Option<crate::store::ThreadAnchor>| {
        anchor.as_ref().map(|anchor| anchor.location.place())
    };
    app.chat
        .source_threads
        .iter()
        .find(|entry| entry.preview.thread.id == thread.id)
        .and_then(|entry| entry.attached.as_ref())
        .or_else(|| comment(app, thread).and_then(|entry| entry.attached.as_ref()))
        .map(crate::packet::Location::place)
        .or_else(|| anchor(&thread.confirmed_anchor))
        .or_else(|| anchor(&thread.original_anchor))
        .unwrap_or_else(|| format!("Thread {}", thread.id))
}

pub(super) fn wrap(body: &str, width: u16) -> Vec<Line<'static>> {
    let width = usize::from(width.max(1));
    let mut rows = Vec::new();
    for raw in body.split('\n') {
        let text = display_text(raw);
        let mut row = String::new();
        for ch in text.chars() {
            if !row.is_empty()
                && Line::raw(row.as_str()).width() + Line::raw(ch.to_string()).width() > width
            {
                rows.push(Line::raw(std::mem::take(&mut row)));
            }
            row.push(ch);
        }
        rows.push(Line::raw(row));
    }
    rows
}
