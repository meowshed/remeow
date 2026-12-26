// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use super::*;
use tokio_util::sync::CancellationToken;

impl App {
    pub(super) fn begin_flash(&mut self, scope: Command) {
        // A jump can also start on a file or change header, which has no source.
        let start = self.current_address().or_else(|| {
            matches!(scope, Command::FlashJump | Command::FlashAll)
                .then(|| self.visible_addresses(true).into_iter().next())
                .flatten()
                .map(|(address, _)| address)
        });
        let Some(origin) = start else {
            self.key_notice = Some("No source line here to jump from.".into());
            return;
        };
        self.carets.flash = Some(Flash {
            origin,
            version: self.repository_version,
            query: String::new(),
            targets: vec![],
            scope,
            character: None,
            selected: 0,
        });
        if scope == Command::FlashSyntax {
            self.update_flash();
            if self
                .carets
                .flash
                .as_ref()
                .is_some_and(|flash| flash.targets.is_empty())
            {
                self.carets.flash = None;
                self.explore.notice = Some("No selectable syntax node at the caret".into());
            }
        }
    }

    fn visible_addresses(&self, all: bool) -> Vec<(Address, &str)> {
        let mut rows = Vec::new();
        if self.pane_visible(Pane::Main) && (all || self.focus == Pane::Main) {
            if self.explore.mode == MajorMode::Explore {
                rows.extend(
                    self.explore
                        .visible_lines(self.explore_height())
                        .filter_map(|line| self.address(SourceRow::Explore(line), None, 0)),
                );
            } else {
                for (cursor, _) in self.review.rows(self.review_height()) {
                    if let Some(pair) = self.review.paired_cursors(cursor) {
                        rows.extend(
                            pair.into_iter()
                                .zip([Side::Base, Side::Current])
                                .filter_map(|(cursor, side)| {
                                    self.address(SourceRow::Review(cursor?), Some(side), 0)
                                }),
                        );
                    } else if let Some(row) = self.address(SourceRow::Review(cursor), None, 0) {
                        rows.push(row);
                    }
                }
            }
        }
        if self.pane_visible(Pane::Context)
            && (all || self.focus == Pane::Context)
            && let Some(source) = &self.auxiliary.context
        {
            let height = usize::from(
                self.layout()
                    .content(Pane::Context)
                    .height
                    .saturating_sub(2),
            );
            let start = self.context_top();
            rows.extend(
                (start..source.len().min(start + height))
                    .filter_map(|line| self.address(SourceRow::Context(line), None, 0)),
            );
        }
        rows
    }

    fn update_flash(&mut self) {
        let Some(flash) = &self.carets.flash else {
            return;
        };
        let query = flash.query.clone();
        if flash.scope == Command::FlashSyntax {
            let targets = self.syntax_targets(&flash.origin);
            if let Some(flash) = &mut self.carets.flash {
                flash.targets = targets;
                flash.selected = 0;
            }
            return;
        }
        let mut targets = Vec::new();
        if !query.is_empty() {
            for (row, text) in self.visible_addresses(matches!(
                flash.scope,
                Command::FlashAll | Command::FlashRemote
            )) {
                let offsets = text
                    .match_indices(&query)
                    .map(|(byte, matched)| (byte, byte + matched.len()));
                for (byte, end) in offsets {
                    if let Some((address, _)) = self.address(row.row, Some(row.key.side), byte)
                        && self
                            .hits
                            .visible_source(address.row, address.key.side, address.column)
                            .unwrap_or(true)
                        && !targets
                            .iter()
                            .any(|target: &Target| target.address == address)
                    {
                        targets.push(Target {
                            address,
                            matched: byte..end,
                            label: ' ',
                            selection: None,
                            description: None,
                        });
                    }
                }
            }
        }
        // Keep labels distinct from characters that can extend the search.
        let labels = LABELS.chars().filter(|label| {
            !targets.iter().any(|target| {
                self.address(target.address.row, Some(target.address.key.side), 0)
                    .and_then(|(_, text)| text.get(target.matched.end..))
                    .is_some_and(|tail| tail.starts_with(*label))
            })
        });
        let labels: Vec<_> = labels.collect();
        for (target, label) in targets.iter_mut().zip(labels) {
            target.label = label;
        }
        if let Some(flash) = &mut self.carets.flash {
            flash.targets = targets;
        }
    }

    fn syntax_targets(&self, origin: &Address) -> Vec<Target> {
        let site = match origin.row {
            SourceRow::Explore(line) => self
                .explore
                .document
                .as_ref()
                .map(|doc| (doc.syntax.clone(), doc.line_start(line))),
            SourceRow::Context(line) => self
                .auxiliary
                .context
                .as_ref()
                .map(|source| source.syntax_site(line)),
            SourceRow::Review(cursor) => self.repository.as_ref().and_then(|view| {
                let file = view.review.files.get(cursor.file)?;
                let line = u32::try_from(origin.key.line).ok()?;
                Some((
                    file.read_syntax(origin.key.side, &CancellationToken::new()),
                    file.source_offsets(origin.key.side, &(line..line + 1))?
                        .start,
                ))
            }),
        };
        let Some((Some(syntax), offset)) = site else {
            return Vec::new();
        };
        let byte = offset + origin.byte;
        let mut node = syntax.root().named_descendant_for_byte_range(byte, byte);
        let mut targets = Vec::new();
        let mut labels = LABELS.chars();
        while let Some(current) = node {
            node = current.parent();
            let start = current.start_position();
            let mut end = current.end_position();
            if end.column == 0 && end.row > start.row {
                end.row -= 1;
                end.column = usize::MAX;
            } else {
                end.column = end.column.saturating_sub(1);
            }
            let (Some(first), Some(last)) = (
                self.syntax_address(origin, start.row, start.column),
                self.syntax_address(origin, end.row, end.column),
            ) else {
                continue;
            };
            if targets.iter().any(|target: &Target| {
                target.selection.as_ref() == Some(&(first.clone(), last.clone()))
            }) {
                continue;
            }
            let Some(label) = labels.next() else {
                break;
            };
            let address = if self
                .hits
                .visible_source(first.row, first.key.side, first.column)
                .unwrap_or(true)
            {
                first.clone()
            } else {
                origin.clone()
            };
            targets.push(Target {
                matched: address.byte..address.byte + 1,
                address,
                label,
                selection: Some((first, last)),
                description: Some(current.kind().to_owned()),
            });
        }
        targets
    }

    fn syntax_address(&self, origin: &Address, line: usize, byte: usize) -> Option<Address> {
        let row = match origin.row {
            SourceRow::Explore(_) => SourceRow::Explore(line),
            SourceRow::Context(_) => SourceRow::Context(line),
            SourceRow::Review(cursor) => {
                let file = self.repository.as_ref()?.review.files.get(cursor.file)?;
                let row = file.row_for_source(origin.key.side, u32::try_from(line).ok()?)?;
                SourceRow::Review(Cursor {
                    file: cursor.file,
                    row,
                })
            }
        };
        self.address(row, Some(origin.key.side), byte)
            .map(|(address, _)| address)
    }

    fn choose_flash_target(&mut self, flash: &Flash, target: &Target) {
        if let Some((start, end)) = &target.selection {
            self.mouse_select(start.clone(), end);
        } else {
            if flash.scope == Command::FlashRemote {
                self.carets.remote = Some(flash.origin.clone());
            }
            self.jump_address(&target.address);
            self.sync_selection();
        }
    }

    pub(super) fn character_targets(&self, find: Find, ch: char, repeat: bool) -> Vec<Target> {
        let Some(origin) = self.current_address() else {
            return Vec::new();
        };
        let mut targets = Vec::new();
        for (row, text) in self.visible_addresses(false) {
            if !same_source(&row.key, &origin.key) {
                continue;
            }
            let clusters: Vec<_> = line_text(text).grapheme_indices(true).collect();
            for (index, (byte, cluster)) in clusters.iter().enumerate() {
                let position = (row.key.line, *byte);
                let current = (origin.key.line, origin.byte);
                if (if find.backwards {
                    position >= current
                } else {
                    position <= current
                }) || !cluster.starts_with(ch)
                {
                    continue;
                }
                let destination = if !find.till {
                    Some(index)
                } else if find.backwards {
                    Some(index + 1)
                } else {
                    index.checked_sub(1)
                };
                if let Some((address, _)) = destination
                    .and_then(|index| clusters.get(index))
                    .and_then(|(byte, _)| self.address(row.row, Some(row.key.side), *byte))
                    && (!repeat || address != origin)
                    && self
                        .hits
                        .visible_source(address.row, address.key.side, cell_column(text, *byte))
                        .unwrap_or(true)
                {
                    targets.push(Target {
                        address,
                        matched: *byte..*byte + cluster.len(),
                        label: ' ',
                        selection: None,
                        description: None,
                    });
                }
            }
        }
        targets.sort_by_key(|target| (target.address.key.line, target.address.byte));
        if find.backwards {
            targets.reverse();
        }
        targets
    }

    pub(super) fn character_labels(&mut self, find: Find, ch: char) {
        let Some(origin) = self.current_address() else {
            return;
        };
        let mut targets = self.character_targets(find, ch, true);
        let labels = LABELS.chars().filter(|label| !matches!(*label, 'f' | 't'));
        for (target, label) in targets.iter_mut().zip(labels) {
            target.label = label;
        }
        if !targets.is_empty() {
            self.carets.flash = Some(Flash {
                origin,
                version: self.repository_version,
                query: ch.to_string(),
                targets,
                scope: Command::FlashJump,
                character: Some((find, ch)),
                selected: 0,
            });
        }
    }

    pub(super) fn flash_key(&mut self, key: KeyEvent) -> Update {
        let Some(flash) = self.carets.flash.take() else {
            return Update::Unchanged;
        };
        if flash.version != self.repository_version {
            return Update::Redraw;
        }
        if key.code == KeyCode::Esc {
            return Update::Redraw;
        }
        if flash.scope == Command::FlashSyntax {
            if key.code == KeyCode::Enter {
                if let Some(target) = flash.targets.get(flash.selected) {
                    self.choose_flash_target(&flash, target);
                }
                return Update::Redraw;
            }
            if matches!(key.code, KeyCode::Char(';' | ',')) && !flash.targets.is_empty() {
                let mut flash = flash;
                flash.selected = if key.code == KeyCode::Char(';') {
                    (flash.selected + 1) % flash.targets.len()
                } else {
                    (flash.selected + flash.targets.len() - 1) % flash.targets.len()
                };
                self.carets.flash = Some(flash);
                return Update::Redraw;
            }
        }
        if key.code == KeyCode::Enter {
            return Update::Redraw;
        }
        if let KeyCode::Char(ch) = key.code
            && !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            if let Some(target) = flash
                .targets
                .iter()
                .find(|target| target.label != ' ' && target.label == ch)
            {
                self.choose_flash_target(&flash, target);
                return Update::Redraw;
            }
            if let Some((mut find, needle)) = flash.character {
                let motion = if find.till { 't' } else { 'f' };
                if ch.eq_ignore_ascii_case(&motion) || matches!(ch, ';' | ',') {
                    if ch == ','
                        || (ch.is_ascii_uppercase() != find.backwards && ch.is_ascii_alphabetic())
                    {
                        find.backwards = !find.backwards;
                    }
                    self.find_character(find, needle, 1, true);
                    self.sync_selection();
                    self.character_labels(find, needle);
                    return Update::Redraw;
                }
                // A regular command ends character mode and is still executed.
                return self.key(key, tokio::time::Instant::now());
            }
            let mut flash = flash;
            if flash.scope != Command::FlashSyntax && flash.query.len() < 128 {
                flash.query.push(ch);
            }
            self.carets.flash = Some(flash);
            self.update_flash();
        } else if key.code == KeyCode::Backspace {
            let mut flash = flash;
            flash.query.pop();
            self.carets.flash = Some(flash);
            self.update_flash();
        }
        Update::Redraw
    }
}
