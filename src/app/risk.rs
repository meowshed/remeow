// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
};

use super::{App, HitMap, Modal, Mode, Pane, Update, explore::MajorMode};
use crate::{
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    domain::WorkspaceVersion,
    review::{
        Cursor, File, RiskFilter, Row, Side,
        risk::{ChangedSymbol, Evidence, Preferences, Symbol},
    },
    vcs::{display_path, display_text},
};

const SUMMARY_LIMIT: usize = 512;

#[derive(Debug, Eq, PartialEq)]
pub struct Panel {
    pub rows: Vec<PanelRow>,
    pub selected: usize,
    /// Only what is under the cursor.
    pub details: bool,
    pub summary: String,
    generation: WorkspaceVersion,
}

#[derive(Debug, Eq, PartialEq)]
pub struct PanelRow {
    pub label: String,
    target: Target,
}

#[derive(Debug, Eq, PartialEq)]
enum Target {
    Source { cursor: Cursor, side: Side },
    Directive(String),
    Filter,
    Full,
}

#[derive(Default)]
pub(crate) struct State {
    sorted: bool,
    offered_summary: bool,
    blast: BTreeMap<BlastKey, BlastResult>,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct BlastKey {
    pub client: u64,
    pub path: PathBuf,
    pub line: usize,
    pub byte: usize,
}

enum BlastResult {
    Pending,
    Measured { count: usize, partial: bool },
    Unavailable(String),
}

impl App {
    pub(super) fn risk_available(&self, command: Command) -> Option<bool> {
        if matches!(self.modal, Some(Modal::Risk(_))) {
            return Some(matches!(
                command,
                Command::Close
                    | Command::Help
                    | Command::ReviewUp
                    | Command::ReviewDown
                    | Command::ReviewHalfUp
                    | Command::ReviewHalfDown
                    | Command::Choose
                    | Command::RiskBlast
            ));
        }
        if self.modal.is_some() && !matches!(self.modal, Some(Modal::Prompt(_))) {
            return None;
        }
        match command {
            Command::RiskSummary
            | Command::RiskDetails
            | Command::InlineDiff
            | Command::CursorLine
            | Command::RiskFilter
            | Command::RiskFull
            | Command::RiskResort
            | Command::RiskBlast
            | Command::RiskFoldNoise
            | Command::RiskNext
            | Command::RiskPrevious => {
                Some(self.repository.is_some() && self.explore.mode == MajorMode::Review)
            }
            _ => None,
        }
    }

    pub(super) fn risk_action(&mut self, command: Command) -> Option<Update> {
        if let Some(Modal::Risk(panel)) = &mut self.modal {
            let step = match command {
                Command::ReviewUp => -1,
                Command::ReviewDown => 1,
                Command::ReviewHalfUp => -5,
                Command::ReviewHalfDown => 5,
                _ => 0,
            };
            if step != 0 {
                panel.selected = panel
                    .selected
                    .saturating_add_signed(step)
                    .min(panel.rows.len().saturating_sub(1));
                return Some(Update::Redraw);
            }
            if command == Command::Choose {
                let Some(Modal::Risk(mut panel)) = self.modal.take() else {
                    unreachable!()
                };
                if self
                    .repository
                    .as_ref()
                    .is_none_or(|view| view.review.generation != panel.generation)
                {
                    self.explore.notice =
                        Some("The files changed. Open the findings again.".into());
                    return Some(Update::Redraw);
                }
                if panel.rows.is_empty() {
                    return Some(Update::Redraw);
                }
                return Some(self.open_risk_target(panel.rows.swap_remove(panel.selected).target));
            }
        }
        match command {
            Command::RiskBlast => return Some(self.start_blast()),
            Command::InlineDiff => {
                self.settings.reading.intraline = !self.settings.reading.intraline;
                self.explore.notice = Some(
                    if self.settings.reading.intraline {
                        "Intra-line emphasis enabled"
                    } else {
                        "Intra-line emphasis disabled"
                    }
                    .into(),
                );
            }
            Command::CursorLine => {
                let reading = &mut self.settings.reading;
                reading.cursor_line = !reading.cursor_line;
                self.explore.notice = Some(
                    if reading.cursor_line {
                        "The line of the cursor is highlighted."
                    } else {
                        "The line of the cursor is not highlighted."
                    }
                    .into(),
                );
            }
            Command::RiskFoldNoise => self.fold_risk_noise(),
            Command::RiskSummary => self.open_risk_panel(false),
            Command::RiskDetails => self.open_risk_panel(true),
            Command::RiskFilter => {
                self.set_risk_filter(true);
            }
            Command::RiskFull => {
                self.set_risk_filter(false);
            }
            Command::RiskResort => {
                self.risk.sorted = !self.risk.sorted;
                self.set_risk_filter(true);
            }
            Command::RiskNext | Command::RiskPrevious => {
                self.risk_jump(command == Command::RiskPrevious)
            }
            _ => return None,
        }
        self.hits = HitMap::default();
        Some(Update::Redraw)
    }

    pub(super) fn risk_scanned(&mut self, same_workspace: bool, filtered: bool) {
        self.risk.blast.clear();
        if !same_workspace {
            self.risk = State::default();
            if matches!(self.modal, Some(Modal::Risk(_))) {
                self.modal = None;
            }
        } else if filtered {
            self.set_risk_filter(true);
        }
        if !self.risk.offered_summary
            && self.settings.risk.summary_hunks != 0
            && !matches!(self.explore.mode, MajorMode::Explore)
            && self.modal.is_none()
            && self.repository.as_ref().is_some_and(|view| {
                view.review
                    .files
                    .iter()
                    .map(|file| file.hunks.len())
                    .sum::<usize>()
                    >= self.settings.risk.summary_hunks
            })
        {
            self.risk.offered_summary = true;
            self.open_risk_panel(false);
        }
    }

    pub(super) fn refresh_risk_filter(&mut self) {
        if self.review.risk_filter().is_some() {
            self.set_risk_filter(true);
        }
    }

    fn set_risk_filter(&mut self, enabled: bool) {
        if let Some(view) = &self.repository {
            let filter = enabled.then(|| self.risk_rows());
            self.mode = Mode::Normal;
            self.review
                .filter_risk(&view.review, filter, self.review_height());
            self.fit_review();
        }
    }

    fn risk_rows(&self) -> RiskFilter {
        let Some(view) = &self.repository else {
            return RiskFilter::default();
        };
        let mut rows = BTreeMap::<usize, BTreeSet<usize>>::new();
        let mut priorities = Vec::new();
        for (index, file) in view.review.files.iter().enumerate() {
            let active = evidence(file, &self.settings.risk);
            let first = active.clone().map(|item| item.rule).min();
            let related = self.has_open_directive(Cursor {
                file: index,
                row: Row::File,
            });
            if first.is_none() && !related {
                continue;
            }
            let noise = first.is_none() && file.risk.noise.is_some();
            priorities.push((first.is_none(), first, Reverse(related), noise, index));
            let hunks = rows.entry(index).or_default();
            for item in active {
                if let Some(hunk) = item.row.hunk() {
                    hunks.insert(hunk);
                } else {
                    hunks.extend(0..file.hunks.len());
                }
            }
            if related {
                hunks.extend((0..file.hunks.len()).filter(|&hunk| {
                    self.has_open_directive(Cursor {
                        file: index,
                        row: Row::Hunk(hunk),
                    })
                }));
            }
        }
        let order = self.risk.sorted.then(|| {
            priorities.sort_unstable();
            priorities
                .into_iter()
                .map(|(_, _, _, _, index)| index)
                .collect()
        });
        RiskFilter { rows, order }
    }

    fn fold_risk_noise(&mut self) {
        let Some(view) = &self.repository else { return };
        let files = view
            .review
            .files
            .iter()
            .enumerate()
            .filter(|(index, file)| {
                file.risk.noise.is_some()
                    && evidence(file, &self.settings.risk).next().is_none()
                    && !self.has_open_directive(Cursor {
                        file: *index,
                        row: Row::File,
                    })
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        self.mode = Mode::Normal;
        self.review
            .fold_noise(&view.review, &files, self.review_height());
    }

    pub(crate) fn risk_labels(&self, file: &File, row: Row) -> Vec<&'static str> {
        if row == Row::Detail || row.gap().is_some() {
            return Vec::new();
        }
        evidence(file, &self.settings.risk)
            .filter(|item| row.hunk().is_none() || item.row.hunk() == row.hunk())
            .map(|item| item.rule.label())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    pub(crate) fn risk_lens(&self) -> Option<String> {
        let filter = self.review.risk_filter()?;
        let view = self.repository.as_ref()?;
        let (shown, all) = if self.review.single_file() {
            let current = self.review.cursor().file;
            (
                filter.rows.get(&current).map_or(0, BTreeSet::len),
                view.review
                    .files
                    .get(current)
                    .map_or(0, |file| file.hunks.len()),
            )
        } else {
            (
                filter.hunk_count(),
                view.review.files.iter().map(|file| file.hunks.len()).sum(),
            )
        };
        Some(format!(
            "Findings and open comments · {} shown · {} hidden",
            shown,
            all.saturating_sub(shown)
        ))
    }

    fn open_risk_target(&mut self, target: Target) -> Update {
        match target {
            Target::Source { cursor, side } => {
                let Some(view) = &self.repository else {
                    return Update::Unchanged;
                };
                let review = Arc::clone(&view.review);
                self.remember_search_jump(cursor, side, 0);
                self.focus = Pane::Main;
                self.mode = Mode::Normal;
                self.zoom = false;
                self.explore.mode = MajorMode::Review;
                self.review
                    .reveal(&review, cursor, side, self.review_height());
                self.fit_review();
                self.remember_jump(Pane::Main);
            }
            Target::Directive(id) => {
                return self.invoke(Invocation {
                    command: Command::DirectiveThread,
                    argument: Argument::Text(id),
                });
            }
            Target::Filter => self.set_risk_filter(true),
            Target::Full => self.set_risk_filter(false),
        }
        self.hits = HitMap::default();
        Update::Redraw
    }

    fn risk_jump(&mut self, backwards: bool) {
        let Some(view) = &self.repository else { return };
        let current = self.review.cursor();
        let files = self
            .review
            .risk_filter()
            .and_then(|filter| filter.order.clone())
            .unwrap_or_else(|| (0..view.review.files.len()).collect());
        let mut targets = Vec::new();
        for (position, index) in files.into_iter().enumerate() {
            if self.review.single_file() && index != current.file {
                continue;
            }
            let file = &view.review.files[index];
            for item in evidence(file, &self.settings.risk) {
                let cursor = risk_cursor(index, file, item);
                targets.push((
                    (position, index, cursor.row.hunk()),
                    Target::Source {
                        cursor,
                        side: item.side,
                    },
                ));
            }
        }
        targets.sort_by_key(|(key, _)| *key);
        targets.dedup_by_key(|(key, _)| *key);
        let file_position = if let Some(order) = self
            .review
            .risk_filter()
            .and_then(|filter| filter.order.as_ref())
        {
            order
                .iter()
                .position(|&index| index == current.file)
                .unwrap_or_default()
        } else {
            current.file
        };
        let start = (file_position, current.file, current.row.hunk());
        let target = if backwards {
            targets
                .iter()
                .rposition(|(key, _)| *key < start)
                .or_else(|| targets.len().checked_sub(1))
        } else {
            (!targets.is_empty()).then(|| {
                targets
                    .iter()
                    .position(|(key, _)| *key > start)
                    .unwrap_or(0)
            })
        };
        if let Some(index) = target {
            self.open_risk_target(targets.swap_remove(index).1);
        } else {
            self.explore.notice = Some("No findings here.".into());
        }
    }

    fn open_risk_panel(&mut self, details: bool) {
        let Some(view) = &self.repository else { return };
        let cursor = self.review.cursor();
        let mut coverage = BTreeMap::<&str, usize>::new();
        let mut report = Vec::new();
        let mut modules = BTreeMap::<PathBuf, (usize, usize, usize)>::new();
        for (index, file) in view.review.files.iter().enumerate() {
            if details && cursor.file != index {
                continue;
            }
            *coverage.entry(file.risk.coverage.label()).or_default() += 1;
            let module = file.path.parent().unwrap_or(&file.path).to_owned();
            let files = modules.entry(module).or_insert((index, 0, 0));
            files.1 += 1;
            files.2 += file.hunks.len();
            for item in evidence(file, &self.settings.risk) {
                if details
                    && cursor.row.hunk().is_some()
                    && item.row.hunk().is_some()
                    && cursor.row.hunk() != item.row.hunk()
                {
                    continue;
                }
                report.push((item.rule, index, item));
            }
        }
        report.sort_by_key(|(rule, index, item)| (*rule, *index, item.row.hunk()));
        let count = report.len();
        let mut rows = if details {
            Vec::new()
        } else {
            vec![
                PanelRow {
                    label: "Show only findings and open comments".into(),
                    target: Target::Filter,
                },
                PanelRow {
                    label: "Show all changes".into(),
                    target: Target::Full,
                },
            ]
        };
        for (rule, index, proof) in report
            .into_iter()
            .take(SUMMARY_LIMIT.saturating_sub(rows.len()))
        {
            let file = &view.review.files[index];
            let cursor = risk_cursor(index, file, proof);
            let location = if proof.lines.is_empty() {
                display_path(&file.path)
            } else {
                let path = if proof.side == Side::Base {
                    file.renamed_from.as_deref().unwrap_or(&file.path)
                } else {
                    &file.path
                };
                let line = if let Row::Line(hunk, line) = cursor.row {
                    let source = file.hunks[hunk].lines[line];
                    if proof.side == Side::Base {
                        source.base
                    } else {
                        source.current
                    }
                } else {
                    None
                }
                .unwrap_or(proof.lines.start);
                format!("{}:{}", display_path(path), line + 1)
            };
            let source = if proof.side == Side::Base {
                " (old)"
            } else {
                ""
            };
            let label = format!(
                "{:<16}  {location}{source} · {} · {}",
                rule.label(),
                proof.confidence.label(),
                display_text(&proof.explanation)
            );
            rows.push(PanelRow {
                label,
                target: Target::Source {
                    cursor,
                    side: proof.side,
                },
            });
        }
        if !details {
            for (key, result) in &self.risk.blast {
                if rows.len() >= SUMMARY_LIMIT {
                    break;
                }
                let BlastResult::Measured { count, partial } = result else {
                    continue;
                };
                if self.reference_client(&key.path) != Some(key.client) {
                    continue;
                }
                let Some(index) = view
                    .review
                    .files
                    .iter()
                    .position(|file| file.path == key.path)
                else {
                    continue;
                };
                let file = &view.review.files[index];
                let Some(symbol) = file.risk.symbols.iter().find(|symbol| {
                    symbol.symbol.line == key.line && symbol.symbol.byte == key.byte
                }) else {
                    continue;
                };
                let cursor = file
                    .hunks
                    .iter()
                    .enumerate()
                    .find_map(|(hunk, item)| {
                        item.lines
                            .iter()
                            .position(|line| {
                                line.base.is_none()
                                    && line
                                        .current
                                        .is_some_and(|line| symbol.lines.contains(&line))
                            })
                            .map(|line| Cursor {
                                file: index,
                                row: Row::Line(hunk, line),
                            })
                    })
                    .unwrap_or(Cursor {
                        file: index,
                        row: Row::File,
                    });
                let uses = format!("Used by {count}{}", if *partial { "+" } else { "" });
                rows.push(PanelRow {
                    label: format!(
                        "{uses:<16}  {}:{} · {}",
                        display_path(&file.path),
                        key.line + 1,
                        display_text(&symbol.symbol.name)
                    ),
                    target: Target::Source {
                        cursor,
                        side: Side::Current,
                    },
                });
            }
            for entry in self
                .directives
                .entries
                .iter()
                .filter(|entry| entry.actionable())
                .take(SUMMARY_LIMIT.saturating_sub(rows.len()))
            {
                let directive = &entry.saved.directive;
                let detail = directive.instruction.lines().next().unwrap_or_default();
                rows.push(PanelRow {
                    label: format!(
                        "Open comment      {} · {}",
                        directive.location.path.display(),
                        display_text(detail)
                    ),
                    target: Target::Directive(directive.id.clone()),
                });
            }
            for (path, (index, files, hunks)) in modules
                .into_iter()
                .take(SUMMARY_LIMIT.saturating_sub(rows.len()))
            {
                let name = if path.as_os_str().is_empty() {
                    ".".into()
                } else {
                    display_path(&path)
                };
                rows.push(PanelRow {
                    label: format!("Folder            {name} · {files} files · {hunks} changes"),
                    target: Target::Source {
                        cursor: Cursor {
                            file: index,
                            row: Row::File,
                        },
                        side: Side::Current,
                    },
                });
            }
        }
        let structural = &view.review.evidence;
        let (aligned, skipped, whitespace) = if details {
            let stats = structural.files.get(cursor.file);
            stats.map_or((0, 0, 0), |stats| {
                (stats.aligned, stats.skipped, stats.whitespace)
            })
        } else {
            structural.files.iter().fold((0, 0, 0), |(a, s, w), stats| {
                (a + stats.aligned, s + stats.skipped, w + stats.whitespace)
            })
        };
        if aligned + skipped > 0 && rows.len() < SUMMARY_LIMIT {
            rows.push(PanelRow {
                label: format!(
                    "Changed lines     {aligned} compared by word, {skipped} not, {whitespace} only in spaces"
                ),
                target: Target::Full,
            });
        }
        for movement in structural
            .moves
            .iter()
            .filter(|movement| {
                !details
                    || movement.before.file == cursor.file
                    || movement.after.file == cursor.file
            })
            .take(SUMMARY_LIMIT.saturating_sub(rows.len()))
        {
            let before = &view.review.files[movement.before.file];
            let after = &view.review.files[movement.after.file];
            let row = after
                .row_for_source(Side::Current, movement.after.lines.start)
                .unwrap_or(Row::File);
            rows.push(PanelRow {
                label: format!(
                    "Moved code        {}:{}-{} → {}:{}-{}",
                    display_path(before.renamed_from.as_deref().unwrap_or(&before.path)),
                    movement.before.lines.start + 1,
                    movement.before.lines.end,
                    display_path(&after.path),
                    movement.after.lines.start + 1,
                    movement.after.lines.end
                ),
                target: Target::Source {
                    cursor: Cursor {
                        file: movement.after.file,
                        row,
                    },
                    side: Side::Current,
                },
            });
        }
        if !details
            && structural.ambiguous_moves + structural.skipped_moves > 0
            && rows.len() < SUMMARY_LIMIT
        {
            rows.push(PanelRow {
                label: format!(
                    "Moved code        {} unclear, {} not checked",
                    structural.ambiguous_moves, structural.skipped_moves
                ),
                target: Target::Full,
            });
        }
        let coverage = coverage
            .into_iter()
            .map(|(label, count)| format!("{label}: {count}"))
            .collect::<Vec<_>>()
            .join(", ");
        self.modal = Some(Modal::Risk(Panel {
            rows,
            selected: 0,
            details,
            summary: match count {
                0 => format!("No findings. They are hints, not proof. {coverage}"),
                1 => format!("1 finding. {coverage}"),
                _ => format!("{count} findings. {coverage}"),
            },
            generation: view.review.generation,
        }));
    }
}

fn evidence<'a>(
    file: &'a File,
    settings: &'a Preferences,
) -> impl Iterator<Item = &'a Evidence> + Clone {
    file.risk
        .evidence
        .iter()
        .filter(|proof| settings.shows(proof))
}

fn places(count: usize) -> String {
    match count {
        1 => "1 other place".into(),
        _ => format!("{count} other places"),
    }
}

fn risk_cursor(file: usize, source: &File, proof: &Evidence) -> Cursor {
    let row = proof
        .row
        .hunk()
        .and_then(|hunk| {
            source.hunks[hunk]
                .lines
                .iter()
                .position(|line| match proof.side {
                    Side::Base => line
                        .base
                        .is_some_and(|n| line.current.is_none() && proof.lines.contains(&n)),
                    Side::Current => line
                        .current
                        .is_some_and(|n| line.base.is_none() && proof.lines.contains(&n)),
                })
                .map(|line| Row::Line(hunk, line))
        })
        .unwrap_or(proof.row);
    Cursor { file, row }
}

impl App {
    fn current_blast_symbol(&self) -> Result<(BlastKey, &ChangedSymbol), &'static str> {
        let view = self
            .repository
            .as_ref()
            .ok_or("Open a workspace comparison")?;
        let cursor = self.review.cursor();
        let file = view
            .review
            .files
            .get(cursor.file)
            .ok_or("Select a changed file")?;
        if self.focus != Pane::Main || self.explore.mode != MajorMode::Review {
            return Err("Select a changed symbol in the main review pane");
        }
        let mut lines = None;
        if let Some(hunk) = cursor.row.hunk() {
            let hunk = &file.hunks[hunk];
            lines = Some(hunk.current.clone());
            if let Row::Line(_, index) = cursor.row {
                let line = hunk.lines[index];
                if self.review.line_side(line) == Side::Base {
                    return Err("Historical source has no reference estimate");
                }
                if let Some(line) = line.current {
                    lines = Some(line..line + 1);
                }
            }
        }
        let mut symbols = file.risk.symbols.iter().filter(|symbol| {
            lines.as_ref().is_none_or(|lines| {
                symbol.lines.start < lines.end && lines.start < symbol.lines.end
            })
        });
        let symbol = symbols
            .next()
            .ok_or("No unique changed Rust symbol at this position")?;
        if symbols.next().is_some() {
            return Err("Several changed symbols match · move to a line in one symbol");
        }
        let client = self
            .reference_client(&file.path)
            .ok_or("Language server unavailable · :lsp_start")?;
        Ok((
            BlastKey {
                client,
                path: file.path.clone(),
                line: symbol.symbol.line,
                byte: symbol.symbol.byte,
            },
            symbol,
        ))
    }

    fn start_blast(&mut self) -> Update {
        let (key, symbol) = match self.current_blast_symbol() {
            Ok((key, symbol)) => (key, symbol.symbol.clone()),
            Err(error) => {
                self.explore.notice = Some(error.into());
                return Update::Redraw;
            }
        };
        if matches!(
            self.risk.blast.get(&key),
            Some(BlastResult::Pending | BlastResult::Measured { .. })
        ) {
            self.open_risk_panel(true);
            return Update::Redraw;
        }
        let update = self.query_blast(key.clone(), symbol);
        if matches!(update, Update::Language(_)) {
            if self.risk.blast.len() >= 64
                && !self.risk.blast.contains_key(&key)
                && let Some(old) = self.risk.blast.keys().next().cloned()
            {
                self.risk.blast.remove(&old);
            }
            self.risk.blast.insert(key, BlastResult::Pending);
            self.open_risk_panel(true);
        }
        update
    }

    pub(super) fn forget_blast(&mut self, key: &BlastKey) {
        if matches!(self.risk.blast.get(key), Some(BlastResult::Pending)) {
            self.risk.blast.remove(key);
        }
    }

    pub(super) fn finish_blast(
        &mut self,
        key: BlastKey,
        symbol: &Symbol,
        result: std::io::Result<crate::lsp::Answer>,
    ) {
        let stale_workspace = matches!(
            self.watch_status(),
            Some(super::watch::Status::Changed(_) | super::watch::Status::Unknown)
        );
        let measurement = match result {
            Ok(crate::lsp::Answer::Locations(locations)) => {
                let sources = locations.items.into_iter().filter(|location| {
                    location.path != key.path
                        || !symbol.declaration.contains(&location.range.start.line)
                });
                let count = sources
                    .map(|location| {
                        let range = location.range;
                        (
                            location.path,
                            range.start.line,
                            range.start.character,
                            range.end.line,
                            range.end.character,
                        )
                    })
                    .collect::<BTreeSet<_>>()
                    .len();
                BlastResult::Measured {
                    count,
                    partial: locations.partial || stale_workspace,
                }
            }
            Ok(_) => BlastResult::Unavailable("missing reference data".into()),
            Err(error) => BlastResult::Unavailable(error.to_string()),
        };
        self.risk.blast.insert(key, measurement);
    }

    pub(crate) fn blast_status(&self) -> String {
        let (key, symbol) = match self.current_blast_symbol() {
            Ok(result) => result,
            Err(error) => return format!("Uses: {error}"),
        };
        let name = &symbol.symbol.name;
        match self.risk.blast.get(&key) {
            Some(BlastResult::Measured {
                count,
                partial: false,
            }) => format!("{name} is used in {}.", places(*count)),
            Some(BlastResult::Measured {
                count,
                partial: true,
            }) => format!("{name} is used in at least {}.", places(*count)),
            Some(BlastResult::Pending) => format!("Counting the uses of {name}…"),
            Some(BlastResult::Unavailable(error)) => {
                format!("The uses of {name} are not known: {}", display_text(error))
            }
            None => format!(":blast_radius counts the uses of {name}."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lsp::{Answer, Location, Locations};
    use lsp_types::{Position, Range};

    #[test]
    fn blast_removes_the_declaration_and_duplicate_locations_and_reports_partial() {
        let mut app = App::new("/demo", 100, 25);
        let key = BlastKey {
            client: 4,
            path: "api.rs".into(),
            line: 0,
            byte: 7,
        };
        let symbol = Symbol {
            name: "api".into(),
            line: 0,
            byte: 7,
            declaration: 0..1,
        };
        let location = |path: &str, line| Location {
            path: path.into(),
            range: Range::new(Position::new(line, 0), Position::new(line, 3)),
            label: String::new(),
            byte: 0,
            identity: None,
        };
        app.finish_blast(
            key.clone(),
            &symbol,
            Ok(Answer::Locations(Locations {
                items: vec![
                    location("api.rs", 0),
                    location("main.rs", 4),
                    location("main.rs", 4),
                    location("api.rs", 2),
                ],
                partial: true,
            })),
        );
        assert!(matches!(
            app.risk.blast.get(&key),
            Some(BlastResult::Measured {
                count: 2,
                partial: true
            })
        ));
        app.finish_blast(
            key.clone(),
            &symbol,
            Ok(Answer::Locations(Locations {
                items: Vec::new(),
                partial: false,
            })),
        );
        assert!(matches!(
            app.risk.blast.get(&key),
            Some(BlastResult::Measured {
                count: 0,
                partial: false
            })
        ));
    }
}
