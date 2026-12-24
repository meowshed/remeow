// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use ratatui::text::{Line, Span};

use crate::{
    app::{
        App,
        conversations::{Dialog, ListScope},
    },
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    store::{GENERAL_THREAD, Thread, ThreadState},
    vcs::{display_path, display_text},
};

pub(super) fn lines(
    app: &App,
    dialog: &Dialog,
    width: u16,
    height: u16,
    actions: &mut Vec<(usize, Invocation)>,
) -> (&'static str, Vec<Line<'static>>) {
    let rows = usize::from(height.saturating_sub(2));
    let compact = height <= 16 || width < 50;
    let mut lines = Vec::new();
    let title = match dialog {
        Dialog::List { entries, selected } => {
            if let Some(entries) = entries {
                let capacity = rows.saturating_sub(if compact { 1 } else { 3 });
                let first = selected.saturating_sub(capacity.saturating_sub(1));
                for (index, entry) in entries.iter().enumerate().skip(first).take(capacity) {
                    let marker = if index == *selected { ">" } else { " " };
                    let unread = if entry.unread == 0 {
                        String::new()
                    } else {
                        format!(" · {} new", entry.unread)
                    };
                    actions.push((
                        lines.len(),
                        with_arg(Command::OpenThread, entry.thread.id.to_string()),
                    ));
                    lines.push(Line::raw(format!(
                        "{marker} {}{unread}",
                        thread_label(app, &entry.thread)
                    )));
                }
                let local = matches!(app.chat.scope, ListScope::AtSource(_));
                if !compact {
                    if local {
                        actions.push((lines.len(), Invocation::plain(Command::ThreadNew)));
                        lines.push(Line::raw("[New directive] · c"));
                    } else {
                        actions.push((lines.len(), Invocation::plain(Command::ThreadFilter)));
                        lines.push(Line::raw(format!(
                            "[Filter: {}] · Tab",
                            app.chat.filter.label()
                        )));
                    }
                    if entries
                        .get(*selected)
                        .is_some_and(|entry| entry.thread.id != GENERAL_THREAD)
                    {
                        actions.push((lines.len(), Invocation::plain(Command::ThreadAnchor)));
                        lines.push(Line::raw(
                            "[Anchor] · K · Alt-r resolve/reopen · Alt-t reattach",
                        ));
                    }
                }
                lines.push(Line::raw(if local {
                    "Enter open · c new · Esc return"
                } else {
                    "Enter open · Esc return"
                }));
            } else {
                lines.push(Line::raw("Loading threads…"));
            }
            if matches!(app.chat.scope, ListScope::AtSource(_)) {
                "Threads at caret"
            } else {
                "Worktree threads"
            }
        }
        Dialog::Thread {
            id,
            room,
            offset_from_bottom,
            draft,
        } => {
            if app.chat.anchor_details {
                if let Some(room) = room {
                    anchor_lines(app, &room.thread, width, rows, &mut lines, actions);
                } else {
                    lines.push(Line::raw("Loading anchor…"));
                }
                return ("Thread anchor", lines);
            }
            if let Some(room) = room {
                lines.push(Line::raw(thread_label(app, &room.thread)));
            } else if app.chat.notice.is_none() {
                lines.push(Line::raw("Loading conversation…"));
            }
            if let Some(binding) = app.current_agent() {
                let activity = if app.chat.status.binding == Some(binding.id) {
                    app.chat.status.activity.name()
                } else {
                    "unknown"
                };
                lines.push(Line::raw(format!(
                    "{} · #{id} · {activity}",
                    display_text(&binding.observation.label)
                )));
            } else {
                actions.push((lines.len(), Invocation::plain(Command::AgentConnect)));
                lines.push(Line::raw("[Connect agent] · :agent_connect"));
            }
            let mut footer = Vec::new();
            if app.current_agent().is_some() && draft.is_none() && !compact {
                footer.push((
                    Line::raw("[Open agent terminal]"),
                    Some(Invocation::plain(Command::OpenAgentTerminal)),
                ));
            }
            if *id == GENERAL_THREAD && draft.is_none() {
                if let Some(task) = app
                    .repository
                    .as_ref()
                    .and_then(|view| view.linked_task.as_ref())
                {
                    actions.push((lines.len(), Invocation::plain(Command::WorktreeIssue)));
                    lines.push(Line::raw(super::tracker::label(&task.task)));
                } else {
                    actions.push((lines.len(), Invocation::plain(Command::LinkIssue)));
                    lines.push(Line::raw("[Link issue to worktree] · :link_issue"));
                }
                if !compact && app.command_available(Command::NewIssueWorktree) {
                    footer.push((
                        Line::raw("[New worktree from issue]"),
                        Some(Invocation::plain(Command::NewIssueWorktree)),
                    ));
                }
                if !compact {
                    footer.push((
                        Line::raw("[New agent session]"),
                        Some(Invocation::plain(Command::NewAgent)),
                    ));
                    footer.push((
                        Line::raw("[Send agent task]"),
                        Some(Invocation::plain(Command::SendAgentTask)),
                    ));
                }
            }
            if *id != GENERAL_THREAD && draft.is_none() && !compact {
                footer.push((
                    Line::raw("[Show source]"),
                    Some(Invocation::plain(Command::ThreadSource)),
                ));
                footer.push((
                    Line::raw("[Anchor] · K · Alt-r resolve/reopen · Alt-t reattach"),
                    Some(Invocation::plain(Command::ThreadAnchor)),
                ));
            }
            if let Some(notice) = &app.chat.notice {
                footer.push((Line::raw(display_text(notice)), None));
            }
            if let Some(draft) = draft {
                if let Some(notice) = &app.composer_notice {
                    footer.push((Line::raw(display_text(notice)), None));
                }
                if !compact {
                    footer.push((Line::raw("Ctrl-e editor · Ctrl-r import"), None));
                }
                let capacity = rows.saturating_sub(lines.len() + footer.len() + 2).max(1);
                footer.extend(
                    super::composer::lines(&draft.editor, &draft.body, width, capacity)
                        .into_iter()
                        .map(|line| (line, None)),
                );
                let (label, action) = if app.chat.effect.is_some() {
                    ("Queueing message…", None)
                } else if app.current_agent().is_some() {
                    (
                        if compact {
                            "[Send] · Esc cancel"
                        } else {
                            "[Send] · Ctrl-s · Alt-Enter newline · Esc cancel"
                        },
                        Some(Invocation::plain(Command::Choose)),
                    )
                } else {
                    (
                        "[Connect agent] · Esc cancel",
                        Some(Invocation::plain(Command::AgentConnect)),
                    )
                };
                footer.push((Line::raw(label), action));
            } else if let Some(room) = room {
                if let Some(receipt) = room
                    .lines
                    .iter()
                    .rev()
                    .filter_map(|line| line.receipt.as_ref())
                    .find(|receipt| !receipt.acknowledged)
                {
                    footer.push((
                        Line::raw(format!("[Retry {}] · r", receipt.delivery_id)),
                        Some(with_arg(Command::RetryMessage, receipt.delivery_id.clone())),
                    ));
                }
                let hint = if compact {
                    "c reply · j/k · Esc back"
                } else if room.lines.iter().any(|line| !line.artifacts.is_empty()) {
                    "[Compose] · c · Alt-o artifacts · j/k history · Esc return"
                } else {
                    "[Compose] · c · j/k history · Esc return"
                };
                footer.push((Line::raw(hint), Some(Invocation::plain(Command::Directive))));
            }
            if let Some(room) = room {
                let mut history = Vec::new();
                for line in &room.lines {
                    let author = if line.unstructured {
                        "Unstructured reply"
                    } else if line.message.agent_binding_id.is_some() {
                        "Agent"
                    } else {
                        "You"
                    };
                    let header = if let Some(receipt) = &line.receipt {
                        let state = if receipt.acknowledged {
                            "Acknowledged"
                        } else if app
                            .current_agent()
                            .is_none_or(|binding| binding.id != receipt.binding)
                        {
                            "Original target unavailable"
                        } else {
                            "Pending pickup"
                        };
                        format!("{author} · {} · {state}", receipt.delivery_id)
                    } else if let Some(binding) = line.message.agent_binding_id {
                        format!("{author} #{binding}")
                    } else {
                        author.into()
                    };
                    history.push((Line::from(Span::raw(header)), None));
                    history.extend(
                        wrap(&line.message.body, width)
                            .into_iter()
                            .map(|line| (line, None)),
                    );
                    for artifact in &line.artifacts {
                        history.push((
                            Line::raw(format!(
                                "  Artifact #{} · {} · {}",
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
                let end = history
                    .len()
                    .saturating_sub((*offset_from_bottom).min(history.len().saturating_sub(1)));
                let start = end.saturating_sub(rows.saturating_sub(lines.len() + footer.len()));
                for (line, action) in history.drain(start..end) {
                    if draft.is_none()
                        && let Some(action) = action
                    {
                        actions.push((lines.len(), action));
                    }
                    lines.push(line);
                }
            }
            for (line, action) in footer {
                if let Some(action) = action {
                    actions.push((lines.len(), action));
                }
                lines.push(line);
            }
            "Conversation"
        }
    };
    (title, lines)
}

fn anchor_lines(
    app: &App,
    thread: &Thread,
    width: u16,
    rows: usize,
    lines: &mut Vec<Line<'static>>,
    actions: &mut Vec<(usize, Invocation)>,
) {
    lines.push(Line::raw(thread_label(app, thread)));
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
        lines.push(Line::raw("No candidate locations"));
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
        "Enter inspect · :thread_reattach {}",
        thread.id
    )));
    lines.push(Line::raw("Esc return to history"));
}

fn with_arg(command: Command, value: String) -> Invocation {
    Invocation {
        command,
        argument: Argument::Text(value),
    }
}

fn thread_label(app: &App, thread: &Thread) -> String {
    if thread.id == GENERAL_THREAD {
        return "General".into();
    }
    let state = match thread.state {
        ThreadState::Open => "open",
        ThreadState::Resolved => "resolved",
    };
    let attached = thread.directive_id.as_ref().and_then(|id| {
        app.directives
            .entries
            .iter()
            .find(|entry| &entry.saved.directive.id == id)
    });
    let projected = app
        .chat
        .source_threads
        .iter()
        .find(|entry| entry.preview.thread.id == thread.id);
    let stale = projected.map_or_else(
        || attached.is_some_and(|entry| entry.attached.is_none()),
        |thread| thread.attached.is_none(),
    );
    let location = projected
        .and_then(|entry| entry.attached.as_ref())
        .or_else(|| attached.and_then(|entry| entry.attached.as_ref()))
        .or_else(|| {
            thread
                .confirmed_anchor
                .as_ref()
                .map(|anchor| &anchor.location)
        })
        .or_else(|| {
            thread
                .original_anchor
                .as_ref()
                .map(|anchor| &anchor.location)
        });
    let place = location.and_then(|location| {
        location.path.to_native().ok().map(|path| {
            let path = display_path(&path);
            match location.range {
                Some(range) => format!("{path}:{}", range.start),
                None => path,
            }
        })
    });
    let marker = if stale { " · stale" } else { "" };
    format!(
        "#{} · {} · {state}{marker}",
        thread.id,
        place.as_deref().unwrap_or("Anchor unavailable")
    )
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
