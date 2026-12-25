// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write as _;

use super::*;

pub(super) fn render(content: &PacketContent) -> String {
    let mut out = String::new();
    let intent = match content.intent {
        Intent::Task => "Task",
        Intent::Revision => "Revision",
    };
    writeln!(out, "# Remeow review packet — {intent}\n").unwrap();
    let mut scope = format!(
        "Packet: {}\nSession: {}\nBackend: {}\nWorkspace: {}\n",
        content.packet_id,
        content.session_id,
        content.workspace.backend.0,
        content.workspace.workspace_id,
    );
    match &content.comparison.baseline {
        Some(revision) => writeln!(scope, "Baseline: {}", revision.id).unwrap(),
        None => scope.push_str("Baseline: empty\n"),
    }
    if let Some(snapshot) = &content.comparison.previous_snapshot_id {
        writeln!(scope, "Previous snapshot: {snapshot}").unwrap();
    }
    if let Some(snapshot) = &content.comparison.snapshot_id {
        writeln!(scope, "Snapshot: {snapshot}").unwrap();
    }
    block(&mut out, &scope);
    if let Some(instruction) = &content.instruction {
        out.push_str("## General instruction\n\n");
        block(&mut out, instruction);
    }
    if !content.pins.is_empty() {
        out.push_str("## Pinned context\n\n");
        for pin in &content.pins {
            location(&mut out, &pin.id, &pin.location);
            excerpt(&mut out, &pin.location);
        }
    }
    if !content.directives.is_empty() {
        out.push_str("## Review directives\n\n");
        for directive in &content.directives {
            let kind = match directive.kind {
                DirectiveKind::Fix => "Fix",
                DirectiveKind::Design => "Design",
                DirectiveKind::Question => "Question",
                DirectiveKind::Constraint => "Constraint",
            };
            writeln!(out, "### {kind}\n").unwrap();
            location(&mut out, &directive.id, &directive.location);
            if directive.location.range.is_none() {
                out.push_str("This applies to the whole file.\n\n");
            }
            out.push_str("Reviewer instruction:\n\n");
            block(&mut out, &directive.instruction);
            excerpt(&mut out, &directive.location);
        }
    }
    if !content.accepted.is_empty() {
        out.push_str("## Accepted regions\n\nPlease leave these reviewed regions unchanged.\n\n");
        for region in &content.accepted {
            location(&mut out, &region.id, &region.location);
            excerpt(&mut out, &region.location);
        }
    }
    if !content.protected.is_empty() {
        out.push_str(
            "## Protected regions\n\nKeep these explicitly protected regions unchanged.\n\n",
        );
        for region in &content.protected {
            location(&mut out, &region.id, &region.location);
            excerpt(&mut out, &region.location);
        }
    }
    if !content.references.is_empty() {
        out.push_str("## Workflow references\n\n");
        for reference in &content.references {
            let mut record = format!(
                "{}: {}\nID: {}\n",
                reference.kind.label(),
                reference.label,
                reference.id
            );
            if let Some(version) = &reference.version {
                writeln!(record, "Version: {version}").unwrap();
            }
            if let Some(checked) = &reference.checked_input {
                writeln!(record, "Checked input: {}", checked.label()).unwrap();
            }
            if let Some(outcome) = reference.outcome {
                writeln!(record, "Result: {}", outcome.label()).unwrap();
            }
            if let Some(path) = &reference.path {
                writeln!(record, "Path: {}", path.display()).unwrap();
            }
            if let Some(url) = &reference.url {
                writeln!(record, "URL: {url}").unwrap();
            }
            if let Some(note) = &reference.note {
                writeln!(record, "Note: {note}").unwrap();
            }
            block(&mut out, &record);
        }
    }
    if !content.exclusions.is_empty() {
        out.push_str("## Omitted context\n\n");
        let mut diagnostics = String::new();
        for exclusion in &content.exclusions {
            match exclusion {
                Exclusion::SectionDisabled { section, omitted } => {
                    writeln!(
                        diagnostics,
                        "{}: selection disabled ({omitted} excluded)",
                        section_label(*section)
                    )
                    .unwrap();
                }
                Exclusion::Item {
                    section,
                    reason,
                    id,
                    path,
                } => {
                    let reason = match reason {
                        OmissionReason::Ignored => "ignored",
                        OmissionReason::Oversize => "oversize",
                        OmissionReason::ExcerptTooLarge => "excerpt exceeds byte limit",
                        OmissionReason::Stale => "stale location",
                        OmissionReason::Unavailable => "unavailable",
                    };
                    write!(diagnostics, "{}: {id} — {reason}", section_label(*section)).unwrap();
                    if let Some(path) = path {
                        write!(diagnostics, " ({})", path.display()).unwrap();
                    }
                    diagnostics.push('\n');
                }
            }
        }
        block(&mut out, &diagnostics);
    }
    out.pop();
    out
}

fn section_label(section: Section) -> &'static str {
    match section {
        Section::Instruction => "General instruction",
        Section::Pins => "Pins",
        Section::Directives => "Directives",
        Section::Accepted => "Accepted regions",
        Section::Protected => "Protected regions",
    }
}

fn location(out: &mut String, id: &str, location: &Location) {
    let side = match location.side {
        Side::Baseline => "baseline",
        Side::PreviousSnapshot => "previous snapshot",
        Side::Current => "current",
        Side::Revision => "historical target",
    };
    let mut info = format!(
        "ID: {id}\nPath: {}\nSide: {side}\n",
        location.path.display()
    );
    if let Some(range) = &location.range {
        writeln!(info, "Lines: {}–{}", range.start, range.end).unwrap();
    }
    if let Some(symbol) = &location.symbol {
        writeln!(info, "Symbol: {symbol}").unwrap();
    }
    writeln!(info, "Source generation: {}", location.source_generation).unwrap();
    if let Some(provenance) = location.provenance {
        if let Some(index) = provenance.index {
            writeln!(
                info,
                "Staged: {}\nUnstaged: {}",
                index.staged, index.unstaged
            )
            .unwrap();
        }
        if let Some(untracked) = provenance.untracked {
            writeln!(info, "Untracked: {untracked}").unwrap();
        }
        writeln!(info, "Comparison incomplete: {}", provenance.incomplete).unwrap();
    }
    block(out, &info);
}

fn excerpt(out: &mut String, location: &Location) {
    if let Some(text) = &location.excerpt {
        out.push_str("Source excerpt:\n\n");
        block(out, text);
    }
}

fn block(out: &mut String, text: &str) {
    // A longer fence keeps Markdown inside a source excerpt within its block.
    let max_run = text.split(|ch| ch != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(3.max(max_run + 1));
    out.push_str(&fence);
    out.push('\n');
    for ch in text.chars() {
        if (ch.is_control() && !matches!(ch, '\n' | '\t'))
            || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            out.extend(ch.escape_default());
        } else {
            out.push(ch);
        }
    }
    if !text.ends_with('\n') {
        out.push('\n');
    }
    writeln!(out, "{fence}\n").unwrap();
}
