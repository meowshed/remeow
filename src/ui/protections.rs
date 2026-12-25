// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use ratatui::text::Line;

use crate::{
    app::App,
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    review::protection::Status,
    vcs::display_text,
};

pub(super) fn activity(app: &App) -> Option<String> {
    let entries = app.protection_entries();
    if entries.is_empty() {
        return None;
    }
    let changed = entries
        .iter()
        .filter(|entry| entry.status.changed())
        .count();
    let pending = app
        .repository
        .as_ref()
        .and_then(|view| view.watch.as_ref())
        .is_some_and(|watch| {
            entries.iter().any(|entry| {
                entry
                    .saved
                    .region
                    .location
                    .path
                    .to_native()
                    .is_ok_and(|path| watch.monitor.might_affect(&path))
            })
        });
    let text = if changed != 0 {
        format!("Protection changed ({changed})")
    } else if pending {
        "Protection check pending".into()
    } else {
        format!("Protected regions ({})", entries.len())
    };
    Some(text)
}

pub(super) fn list(
    app: &App,
    selected: usize,
    height: u16,
    actions: &mut Vec<(usize, Invocation)>,
) -> Vec<Line<'static>> {
    let visible = usize::from(height.saturating_sub(4)).max(1);
    let first = selected.saturating_sub(visible.saturating_sub(1));
    let mut lines = Vec::new();
    for (index, entry) in app
        .protection_entries()
        .iter()
        .enumerate()
        .skip(first)
        .take(visible)
    {
        let marker = if index == selected { "›" } else { " " };
        let region = &entry.saved.region;
        let range = region.location.range.map_or_else(String::new, |range| {
            format!(":{}-{}", range.start, range.end)
        });
        actions.push((
            lines.len(),
            Invocation {
                command: Command::InspectProtection,
                argument: Argument::Text(region.id.clone()),
            },
        ));
        lines.push(Line::raw(format!(
            "{marker} {} · {} · {}{range}",
            display_text(&region.id),
            entry.status.label(),
            region.location.path.display(),
        )));
    }
    if lines.is_empty() {
        lines.push(Line::raw("No protected regions"));
    } else {
        lines.push(Line::raw(
            "Enter evidence · :protection_source · Ctrl-x unprotect",
        ));
    }
    lines
}

pub(super) fn evidence(
    app: &App,
    selected: usize,
    offset: usize,
    height: u16,
    actions: &mut Vec<(usize, Invocation)>,
) -> Vec<Line<'static>> {
    let Some(entry) = app.protection_entries().get(selected) else {
        return vec![Line::raw("Protection no longer exists")];
    };
    let region = &entry.saved.region;
    let mut lines = vec![
        Line::raw(format!(
            "{} · {}",
            region.location.path.display(),
            display_text(&region.id)
        )),
        Line::raw(entry.status.label()),
    ];
    let mut body = vec![Line::raw("Protected text")];
    if let Some(text) = &region.location.excerpt {
        body.extend(
            text.split_terminator('\n')
                .map(|line| Line::raw(display_text(line))),
        );
    }
    body.push(Line::raw("Observed at last refresh"));
    match &entry.status {
        Status::Verified(_) => body.push(Line::raw("Protected text matches")),
        Status::Changed(Some(span)) if span.observed.is_empty() => {
            body.push(Line::raw("Range is empty"))
        }
        Status::Changed(Some(span)) => body.extend(
            span.observed
                .split_terminator('\n')
                .map(|line| Line::raw(display_text(line))),
        ),
        Status::Changed(None) => body.push(Line::raw(
            "Protected text absent · replacement range unclear",
        )),
        Status::Removed => body.push(Line::raw("Path absent")),
        Status::Ambiguous => body.push(Line::raw("Text found · location unclear")),
        Status::Unavailable => body.push(Line::raw("Source observation unavailable")),
    }
    let visible = usize::from(height.saturating_sub(8)).max(1);
    let first = offset.min(body.len().saturating_sub(visible));
    lines.extend(body.into_iter().skip(first).take(visible));
    if matches!(entry.status, Status::Changed(Some(_))) {
        actions.push((lines.len(), Invocation::plain(Command::RestoreRegion)));
        lines.push(Line::raw("[Preview restore] · Ctrl-r"));
    } else if !matches!(entry.status, Status::Verified(_)) {
        lines.push(Line::raw("Restore preview requires a unique source range"));
    }
    actions.push((lines.len(), Invocation::plain(Command::ProtectionSource)));
    lines.push(Line::raw("[Open source] · o"));
    actions.push((lines.len(), Invocation::plain(Command::Unprotect)));
    lines.push(Line::raw("[Unprotect] · Ctrl-x · Esc list"));
    lines
}
