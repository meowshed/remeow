// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

mod flash;
mod selection;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::{App, Pane, Update, explore::MajorMode};
use crate::{
    config::{Command, invocation::Invocation},
    review::{Cursor, Side},
};
use std::{ops::Range, path::PathBuf};

/// A preferred terminal column. Source positions are derived from grapheme
/// boundaries, so moving through a short line retains the desired column.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Caret {
    column: usize,
}

impl Caret {
    pub(crate) fn byte(self, text: &str) -> usize {
        let mut column = 0;
        let mut last = 0;
        for (byte, cluster) in line_text(text).grapheme_indices(true) {
            last = byte;
            column += cell_width(cluster);
            if column > self.column {
                return byte;
            }
        }
        last
    }

    pub(crate) fn set_byte(&mut self, text: &str, byte: usize) {
        let text = line_text(text);
        self.column = text
            .grapheme_indices(true)
            .take_while(|(start, cluster)| *start + cluster.len() <= byte)
            .map(|(_, cluster)| cell_width(cluster))
            .sum();
    }

    pub(crate) fn set_column(&mut self, column: usize) {
        self.column = column;
    }

    pub(crate) fn actual_column(self, text: &str) -> usize {
        cell_column(text, self.byte(text))
    }
}

pub(crate) fn line_text(text: &str) -> &str {
    text.strip_suffix('\n').unwrap_or(text)
}

pub(crate) fn cell_width(cluster: &str) -> usize {
    if cluster == "\t" {
        return 4;
    }
    if cluster.chars().any(|ch| {
        ch.is_control() || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }) {
        return cluster
            .chars()
            .map(|ch| {
                if ch == '\r' {
                    2
                } else {
                    ch.escape_default().count()
                }
            })
            .sum();
    }
    UnicodeWidthStr::width(cluster).max(1)
}

pub(crate) fn cell_column(text: &str, byte: usize) -> usize {
    line_text(text)
        .grapheme_indices(true)
        .take_while(|(start, _)| *start < byte)
        .map(|(_, cluster)| cell_width(cluster))
        .sum()
}

#[derive(Clone, Copy)]
struct Find {
    backwards: bool,
    till: bool,
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) review: Caret,
    pub(crate) explore: Caret,
    pub(crate) context: Caret,
    pub(super) count: Option<usize>,
    /// Shift started the current selection.
    pub(super) extending: bool,
    pending: Option<(Find, usize)>,
    last_find: Option<(Find, char)>,
    pub(super) selection: Option<Selection>,
    pub(super) flash: Option<Flash>,
    pub(super) remote: Option<Address>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SourceRow {
    Explore(usize),
    Review(Cursor),
    Context(usize),
}

#[derive(Clone, Copy)]
enum Word {
    Next,
    Previous,
    End,
}

pub(super) fn is_motion(command: Command) -> bool {
    matches!(
        command,
        Command::CaretLeft
            | Command::CaretRight
            | Command::CaretWordNext
            | Command::CaretWordPrevious
            | Command::CaretWordEnd
            | Command::CaretBigWordNext
            | Command::CaretBigWordPrevious
            | Command::CaretBigWordEnd
            | Command::CaretStart
            | Command::CaretFirstNonblank
            | Command::CaretEnd
            | Command::CaretFind
            | Command::CaretFindBack
            | Command::CaretTill
            | Command::CaretTillBack
            | Command::CaretRepeatFind
            | Command::CaretReverseFind
            | Command::CaretPageUp
            | Command::CaretPageDown
            | Command::CaretScreenTop
            | Command::CaretScreenMiddle
            | Command::CaretScreenBottom
            | Command::CaretParagraphNext
            | Command::CaretParagraphPrevious
            | Command::CaretColumn
            | Command::CaretWordEndPrevious
            | Command::CaretBigWordEndPrevious
            | Command::CaretMatch
            | Command::CaretSearchWord
            | Command::CaretSearchWordBack
            | Command::VisualCharacter
            | Command::VisualBlock
            | Command::VisualSwap
            | Command::VisualYank
            | Command::CopyLine
            | Command::SelectLeft
            | Command::SelectRight
            | Command::SelectUp
            | Command::SelectDown
            | Command::SelectStart
            | Command::SelectEnd
            | Command::SelectAll
            | Command::FlashJump
            | Command::FlashAll
            | Command::FlashSyntax
            | Command::FlashRemote
    )
}

/// Motions that also work without a selection.
fn plain_motion(command: Command) -> bool {
    matches!(
        command,
        Command::CaretLeft
            | Command::CaretRight
            | Command::CaretStart
            | Command::CaretEnd
            | Command::CaretWordNext
            | Command::CaretWordPrevious
            | Command::CaretPageUp
            | Command::CaretPageDown
            | Command::ReviewUp
            | Command::ReviewDown
            | Command::ReviewFirst
            | Command::ReviewLast
    )
}

impl App {
    pub(crate) fn caret_for(&self, pane: Pane) -> Caret {
        match pane {
            Pane::Context => self.carets.context,
            Pane::Main if self.explore.mode == MajorMode::Explore => self.carets.explore,
            _ => self.carets.review,
        }
    }

    fn set_caret(&mut self, caret: Caret) {
        match self.focus {
            Pane::Context => self.carets.context = caret,
            Pane::Main if self.explore.mode == MajorMode::Explore => self.carets.explore = caret,
            Pane::Main => self.carets.review = caret,
            _ => {}
        }
    }

    pub(crate) fn source_line_in(&self, pane: Pane) -> Option<&str> {
        match pane {
            Pane::Context => self
                .auxiliary
                .context
                .as_ref()?
                .line(self.auxiliary.context_line),
            Pane::Main if self.explore.mode == MajorMode::Explore => {
                Some(self.explore.document.as_ref()?.line(self.explore.line))
            }
            Pane::Main => {
                let view = self.repository.as_ref()?;
                let cursor = self.review.cursor();
                let file = view.review.files.get(cursor.file)?;
                let line = file.row_line(cursor.row)?;
                let side = self.review.line_side(line);
                file.source_line(
                    side,
                    match side {
                        Side::Base => line.base?,
                        Side::Current => line.current?,
                    },
                )
            }
            _ => None,
        }
    }

    pub(super) fn thread_site(&self) -> Option<(LineKey, blake3::Hash, crate::packet::Side)> {
        let address = self.current_address()?;
        let identity = match address.row {
            SourceRow::Explore(_) => self.explore.document.as_ref()?.identity(),
            SourceRow::Context(_) => self.auxiliary.context.as_ref()?.identity()?,
            SourceRow::Review(cursor) => self
                .repository
                .as_ref()?
                .review
                .files
                .get(cursor.file)?
                .source_identity(address.key.side)?,
        };
        let side = match address.row {
            SourceRow::Explore(_) => crate::packet::Side::Current,
            SourceRow::Context(_) => self.context_packet_side(address.key.side),
            SourceRow::Review(_) => self.review_packet_side(address.key.side),
        };
        Some((address.key, identity, side))
    }

    pub(super) fn source_position(&self) -> Option<String> {
        let address = self.current_address()?;
        Some(format!("{}:{}", address.key.line + 1, address.column + 1))
    }

    pub(crate) fn caret_byte(&self, pane: Pane) -> usize {
        self.source_line_in(pane)
            .map_or(0, |line| self.caret_for(pane).byte(line))
    }

    pub(super) fn set_caret_byte(&mut self, byte: usize) {
        self.set_pane_caret_byte(self.focus, byte);
    }

    pub(super) fn set_pane_caret_byte(&mut self, pane: Pane, byte: usize) {
        let mut caret = self.caret_for(pane);
        if let Some(line) = self.source_line_in(pane) {
            caret.set_byte(line, byte);
        }
        match pane {
            Pane::Context => self.carets.context = caret,
            Pane::Main if self.explore.mode == MajorMode::Explore => self.carets.explore = caret,
            Pane::Main => self.carets.review = caret,
            _ => {}
        }
    }

    pub(super) fn caret_context(&self) -> bool {
        (self.modal.is_none() || matches!(self.modal, Some(super::Modal::Prompt(_))))
            && match self.focus {
                Pane::Main if self.explore.mode == MajorMode::Explore => {
                    self.explore.document.is_some()
                }
                Pane::Main => !self.review.is_empty(),
                Pane::Context => self.auxiliary.context.is_some(),
                _ => false,
            }
    }

    pub(super) fn source_row(&self) -> Option<SourceRow> {
        match self.focus {
            Pane::Context => Some(SourceRow::Context(self.auxiliary.context_line)),
            Pane::Main if self.explore.mode == MajorMode::Explore => {
                Some(SourceRow::Explore(self.explore.line))
            }
            Pane::Main => Some(SourceRow::Review(self.review.cursor())),
            _ => None,
        }
    }

    fn move_row(&mut self, backwards: bool) -> bool {
        let before = self.source_row();
        self.invoke_once(Invocation::plain(if backwards {
            Command::ReviewUp
        } else {
            Command::ReviewDown
        }));
        before != self.source_row()
    }

    fn select_review_file(&mut self) -> Update {
        if self.current_address().is_none() {
            self.move_text_row(false);
        }
        self.go_file_end(true);
        if self.current_address().is_none() {
            return Update::Unchanged;
        }
        self.begin_selection(SelectionKind::Line);
        self.go_file_end(false);
        self.sync_selection();
        self.carets.extending = true;
        Update::Redraw
    }

    /// The first or last row of this file that has text.
    fn go_file_end(&mut self, backwards: bool) {
        let file = self.review.cursor().file;
        let mut last = self.current_address();
        while self.move_text_row(backwards) && self.review.cursor().file == file {
            last = self.current_address();
        }
        if let Some(address) = last {
            self.go_address(&address);
        }
    }

    fn move_text_row(&mut self, backwards: bool) -> bool {
        while self.move_row(backwards) {
            if self.source_line_in(self.focus).is_some() {
                return true;
            }
        }
        false
    }

    pub(super) fn caret_key(&mut self, key: KeyEvent) -> Option<Update> {
        if self.modal.is_some() || !self.caret_context() || self.chord.is_some() {
            return None;
        }
        if key.code == KeyCode::Esc
            && (self.carets.count.is_some() || self.carets.pending.is_some())
        {
            self.carets.count = None;
            self.carets.pending = None;
            return Some(Update::Redraw);
        }
        if self.carets.flash.is_some() {
            return Some(self.flash_key(key));
        }
        if let Some((find, count)) = self.carets.pending.take() {
            if let KeyCode::Char(ch) = key.code
                && !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                && self.find_character(find, ch, count, false)
            {
                self.carets.last_find = Some((find, ch));
                self.sync_selection();
                self.character_labels(find, ch);
            }
            return Some(Update::Redraw);
        }
        if let KeyCode::Char(ch) = key.code
            && !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            && let Some(digit) = ch.to_digit(10)
            && ch.is_ascii_digit()
            && (digit != 0 || self.carets.count.is_some())
        {
            self.carets.count =
                Some((self.carets.count.unwrap_or(0) * 10 + digit as usize).min(10_000));
            return Some(Update::Redraw);
        }
        None
    }

    pub(crate) fn caret_hint(&self) -> Option<String> {
        if let Some(flash) = &self.carets.flash {
            if flash.scope == Command::FlashSyntax {
                return Some(
                    flash
                        .targets
                        .iter()
                        .enumerate()
                        .map(|(index, target)| {
                            format!(
                                "{}{} {}",
                                if index == flash.selected { "›" } else { "" },
                                target.label,
                                target.description.as_deref().unwrap_or("node")
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(" · "),
                );
            }
            return Some(format!(
                "Flash {} · {} targets · Enter/Esc finish",
                flash.query,
                flash.targets.len()
            ));
        }
        if let Some((find, _)) = self.carets.pending {
            return Some(
                if find.till {
                    "Till character…"
                } else {
                    "Find character…"
                }
                .into(),
            );
        }
        self.carets.count.map(|count| count.to_string())
    }

    pub(super) fn caret_action(
        &mut self,
        command: Command,
        count: Option<usize>,
    ) -> Option<Update> {
        if !self.caret_context() {
            return None;
        }
        let times = count.unwrap_or(1);
        let extend = match command {
            Command::SelectLeft => Some(Command::CaretLeft),
            Command::SelectRight => Some(Command::CaretRight),
            Command::SelectUp => Some(Command::ReviewUp),
            Command::SelectDown => Some(Command::ReviewDown),
            Command::SelectStart => Some(Command::CaretStart),
            Command::SelectEnd => Some(Command::CaretEnd),
            Command::SelectAll => Some(Command::ReviewLast),
            _ => None,
        };
        if let Some(motion) = extend {
            // A selection that `v` started stays one that Esc ends.
            let temporary = self.carets.extending || !self.exact_visual();
            if command == Command::SelectAll {
                self.clear_exact_selection();
                // A selection stays in one file, and a review can have several.
                if self.focus == Pane::Main && self.explore.mode == MajorMode::Review {
                    return Some(self.select_review_file());
                }
                self.invoke_once(Invocation::plain(Command::ReviewFirst));
                if self.current_address().is_none() {
                    self.move_text_row(false);
                }
            }
            if self.current_address().is_none() {
                return Some(Update::Unchanged);
            }
            if !self.exact_visual() {
                self.begin_selection(if command == Command::SelectAll {
                    SelectionKind::Line
                } else {
                    SelectionKind::Character
                });
            }
            self.carets.extending = false;
            if self.caret_action(motion, count).is_none() {
                self.invoke_once(Invocation::plain(motion));
            }
            self.carets.extending = temporary;
            return Some(Update::Redraw);
        }
        // Moving without Shift ends a selection that Shift started.
        if std::mem::take(&mut self.carets.extending)
            && self.exact_visual()
            && plain_motion(command)
        {
            self.clear_exact_selection();
        }
        match command {
            Command::VisualCharacter | Command::VisualBlock | Command::Visual
                if self.current_address().is_some() =>
            {
                self.begin_selection(match command {
                    Command::VisualBlock => SelectionKind::Block,
                    Command::Visual => SelectionKind::Line,
                    _ => SelectionKind::Character,
                });
                return Some(Update::Redraw);
            }
            Command::VisualSwap => {
                self.swap_selection();
                return Some(Update::Redraw);
            }
            Command::VisualYank => return Some(self.yank_selection()),
            Command::CopyLine => {
                if self.current_address().is_none() {
                    return Some(Update::Unchanged);
                }
                self.clear_exact_selection();
                self.begin_selection(SelectionKind::Line);
                return Some(self.yank_selection());
            }
            Command::FlashJump
            | Command::FlashAll
            | Command::FlashSyntax
            | Command::FlashRemote => {
                self.begin_flash(command);
                return Some(Update::Redraw);
            }
            Command::CaretSearchWord | Command::CaretSearchWordBack => {
                if let Some(text) = self.source_line_in(self.focus) {
                    let byte = self.caret_byte(self.focus);
                    if let Some(range) = keyword_range(text, byte) {
                        self.explore.query = text[range].to_owned();
                        self.explore.query_backwards = command == Command::CaretSearchWordBack;
                        self.explore.query_pattern =
                            super::source_search::compile(&self.explore.query, true, true, true)
                                .ok()
                                .flatten();
                        self.explore.highlight_search = true;
                        for _ in 0..times {
                            self.search_viewport(self.explore.query_backwards);
                        }
                    }
                }
                return Some(Update::Redraw);
            }
            Command::CaretWordEndPrevious | Command::CaretBigWordEndPrevious => {
                for _ in 0..times {
                    if !self.move_previous_end(command == Command::CaretBigWordEndPrevious) {
                        break;
                    }
                }
                return Some(Update::Redraw);
            }
            Command::CaretMatch => {
                self.match_delimiter();
                return Some(Update::Redraw);
            }
            _ => {}
        }
        let word = match command {
            Command::CaretWordNext | Command::CaretBigWordNext => Some(Word::Next),
            Command::CaretWordPrevious | Command::CaretBigWordPrevious => Some(Word::Previous),
            Command::CaretWordEnd | Command::CaretBigWordEnd => Some(Word::End),
            _ => None,
        };
        if let Some(word) = word {
            let big = matches!(
                command,
                Command::CaretBigWordNext
                    | Command::CaretBigWordPrevious
                    | Command::CaretBigWordEnd
            );
            for _ in 0..times {
                if !self.move_word(word, big) {
                    break;
                }
            }
            return Some(Update::Redraw);
        }
        match command {
            Command::ReviewFirst | Command::ReviewLast if count.is_some() => {
                self.goto_row(times - 1);
            }
            Command::CaretLeft | Command::CaretRight => {
                if let Some(text) = self.source_line_in(self.focus) {
                    let byte = self.caret_byte(self.focus);
                    let offsets: Vec<_> = line_text(text)
                        .grapheme_indices(true)
                        .map(|(byte, _)| byte)
                        .collect();
                    let index = offsets.partition_point(|offset| *offset < byte);
                    let next = if command == Command::CaretLeft {
                        index.saturating_sub(times)
                    } else {
                        index.saturating_add(times)
                    };
                    self.set_caret_byte(
                        offsets
                            .get(next.min(offsets.len().saturating_sub(1)))
                            .copied()
                            .unwrap_or(0),
                    );
                }
            }
            Command::CaretStart
            | Command::CaretFirstNonblank
            | Command::CaretEnd
            | Command::CaretColumn => {
                let mut caret = self.caret_for(self.focus);
                match command {
                    Command::CaretStart => caret.set_column(0),
                    Command::CaretEnd => caret.set_column(usize::MAX),
                    Command::CaretColumn => caret.set_column(times - 1),
                    _ => {
                        if let Some(text) = self.source_line_in(self.focus) {
                            caret.set_byte(
                                text,
                                line_text(text)
                                    .find(|ch: char| !ch.is_whitespace())
                                    .unwrap_or(0),
                            );
                        }
                    }
                }
                self.set_caret(caret);
            }
            Command::CaretFind
            | Command::CaretFindBack
            | Command::CaretTill
            | Command::CaretTillBack => {
                self.carets.pending = Some((
                    Find {
                        backwards: matches!(
                            command,
                            Command::CaretFindBack | Command::CaretTillBack
                        ),
                        till: matches!(command, Command::CaretTill | Command::CaretTillBack),
                    },
                    times,
                ));
            }
            Command::CaretRepeatFind | Command::CaretReverseFind => {
                if let Some((mut find, ch)) = self.carets.last_find {
                    if command == Command::CaretReverseFind {
                        find.backwards = !find.backwards;
                    }
                    self.find_character(find, ch, times, true);
                }
            }
            Command::CaretPageUp | Command::CaretPageDown => {
                let motion = if command == Command::CaretPageUp {
                    Command::ReviewHalfUp
                } else {
                    Command::ReviewHalfDown
                };
                for _ in 0..times.saturating_mul(2) {
                    self.invoke_once(Invocation::plain(motion));
                }
            }
            Command::CaretScreenTop | Command::CaretScreenMiddle | Command::CaretScreenBottom => {
                self.screen_row(command, times);
            }
            Command::CaretParagraphNext | Command::CaretParagraphPrevious => {
                let backwards = command == Command::CaretParagraphPrevious;
                for _ in 0..times {
                    while self.move_text_row(backwards) {
                        if self
                            .source_line_in(self.focus)
                            .is_some_and(|line| line.trim().is_empty())
                        {
                            break;
                        }
                    }
                }
                self.set_caret_byte(0);
            }
            _ => return None,
        }
        Some(Update::Redraw)
    }

    fn goto_row(&mut self, line: usize) {
        match self.focus {
            Pane::Main if self.explore.mode == MajorMode::Explore => {
                self.explore.set_line(line, self.explore_height())
            }
            Pane::Context => {
                if let Some(source) = &self.auxiliary.context {
                    self.auxiliary.context_line = line.min(source.len().saturating_sub(1));
                }
            }
            Pane::Main => {
                if self.review.contains_row(line + 1) {
                    self.review.select_row(line + 1);
                } else {
                    self.invoke_once(Invocation::plain(Command::ReviewLast));
                }
                self.fit_review();
            }
            _ => {}
        }
        self.set_caret_byte(0);
    }

    fn screen_row(&mut self, command: Command, count: usize) {
        let select = |len: usize| match command {
            Command::CaretScreenTop => count.saturating_sub(1).min(len.saturating_sub(1)),
            Command::CaretScreenMiddle => len / 2,
            _ => len.saturating_sub(count),
        };
        match self.focus {
            Pane::Main if self.explore.mode == MajorMode::Explore => {
                let rows: Vec<_> = self.explore.visible_lines(self.explore_height()).collect();
                if let Some(&line) = rows.get(select(rows.len())) {
                    self.explore.set_line(line, self.explore_height());
                }
            }
            Pane::Context => {
                if let Some(source) = &self.auxiliary.context {
                    let height = usize::from(
                        self.layout()
                            .content(Pane::Context)
                            .height
                            .saturating_sub(2),
                    )
                    .max(1);
                    let first = self
                        .auxiliary
                        .context_line
                        .saturating_sub(height / 2)
                        .min(source.len().saturating_sub(height));
                    self.auxiliary.context_line = (first
                        + select(source.len().saturating_sub(first).min(height)))
                    .min(source.len().saturating_sub(1));
                }
            }
            Pane::Main => {
                let rows: Vec<_> = self
                    .review
                    .rows(self.review_height())
                    .map(|(cursor, _)| cursor)
                    .collect();
                if let Some(&cursor) = rows.get(select(rows.len())) {
                    self.review.restore_cursor(cursor, self.review_height());
                }
            }
            _ => {}
        }
        self.set_caret_byte(0);
    }

    fn move_word(&mut self, motion: Word, big: bool) -> bool {
        if let Some(text) = self.source_line_in(self.focus)
            && let Some(byte) = word_target(text, self.caret_byte(self.focus), motion, big)
        {
            self.set_caret_byte(byte);
            return true;
        }
        while self.move_text_row(matches!(motion, Word::Previous)) {
            let Some(text) = self.source_line_in(self.focus) else {
                continue;
            };
            let text = line_text(text);
            if let Some(byte) = edge_word(text, motion, big) {
                self.set_caret_byte(byte);
                return true;
            }
        }
        false
    }

    fn find_character(&mut self, find: Find, ch: char, count: usize, repeat: bool) -> bool {
        let Some(target) = self
            .character_targets(find, ch, repeat)
            .into_iter()
            .nth(count.saturating_sub(1))
        else {
            return false;
        };
        self.go_address(&target.address);
        true
    }
}

fn word_class(cluster: &str, big: bool) -> u8 {
    if cluster.chars().all(char::is_whitespace) {
        0
    } else if big
        || cluster
            .chars()
            .next()
            .is_some_and(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-'))
    {
        1
    } else {
        2
    }
}

fn word_target(text: &str, byte: usize, motion: Word, big: bool) -> Option<usize> {
    let words: Vec<_> = line_text(text)
        .grapheme_indices(true)
        .map(|(byte, cluster)| (byte, word_class(cluster, big)))
        .collect();
    let mut index = words.partition_point(|(start, _)| *start < byte);
    match motion {
        Word::Next => {
            let class = words.get(index)?.1;
            if class != 0 {
                while words.get(index).is_some_and(|word| word.1 == class) {
                    index += 1;
                }
            }
            while words.get(index).is_some_and(|word| word.1 == 0) {
                index += 1;
            }
        }
        Word::Previous => {
            index = index.checked_sub(1)?;
            while words[index].1 == 0 {
                index = index.checked_sub(1)?;
            }
            let class = words[index].1;
            while index > 0 && words[index - 1].1 == class {
                index -= 1;
            }
        }
        Word::End => {
            index += 1;
            while words.get(index).is_some_and(|word| word.1 == 0) {
                index += 1;
            }
            let class = words.get(index)?.1;
            while words.get(index + 1).is_some_and(|word| word.1 == class) {
                index += 1;
            }
        }
    }
    words.get(index).map(|(start, _)| *start)
}

fn edge_word(text: &str, motion: Word, big: bool) -> Option<usize> {
    let words: Vec<_> = text
        .grapheme_indices(true)
        .map(|(byte, cluster)| (byte, word_class(cluster, big)))
        .collect();
    let mut index = match motion {
        Word::Previous => words.iter().rposition(|(_, class)| *class != 0)?,
        _ => words.iter().position(|(_, class)| *class != 0)?,
    };
    let class = words[index].1;
    match motion {
        Word::Previous => {
            while index > 0 && words[index - 1].1 == class {
                index -= 1;
            }
        }
        Word::End => {
            while words.get(index + 1).is_some_and(|word| word.1 == class) {
                index += 1;
            }
        }
        Word::Next => {}
    }
    Some(words[index].0)
}

/// Search from the caret, wrapping once across the document.
pub(crate) fn search_lines<'a>(
    len: usize,
    start: usize,
    byte: usize,
    query: &regex::Regex,
    backwards: bool,
    line: impl Fn(usize) -> Option<&'a str>,
) -> Option<(usize, usize)> {
    if len == 0 {
        return None;
    }
    for step in 0..=len {
        let index = if backwards {
            (start + len - step) % len
        } else {
            (start + step) % len
        };
        let Some(text) = line(index) else {
            continue;
        };
        let mut positions = crate::review::search_positions(query, text);
        let eligible = |position: &usize| {
            step != 0
                || if backwards {
                    *position < byte
                } else {
                    *position > byte
                }
        };
        let result = if backwards {
            positions.filter(eligible).last()
        } else {
            positions.find(eligible)
        };
        if let Some(byte) = result {
            return Some((index, byte));
        }
    }
    None
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct LineKey {
    pub pane: Pane,
    pub path: PathBuf,
    pub side: Side,
    pub line: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Address {
    row: SourceRow,
    key: LineKey,
    byte: usize,
    column: usize,
}

impl Address {
    pub(super) fn place(&self) -> (&std::path::Path, usize) {
        (&self.key.path, self.key.line)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SelectionKind {
    Character,
    Line,
    Block,
}

pub(super) struct Selection {
    kind: SelectionKind,
    anchor: Address,
}

#[derive(Clone)]
struct Target {
    address: Address,
    matched: Range<usize>,
    label: char,
    selection: Option<(Address, Address)>,
    description: Option<String>,
}

pub(super) struct Flash {
    origin: Address,
    version: crate::domain::WorkspaceVersion,
    query: String,
    targets: Vec<Target>,
    scope: Command,
    character: Option<(Find, char)>,
    selected: usize,
}

const LABELS: &str = "asdfghjklqwertyuiopzxcvbnm1234567890";

pub(crate) struct Paint {
    pub selection: Option<Range<usize>>,
    pub matches: Vec<(Range<usize>, char)>,
    pub backdrop: bool,
}

impl App {
    pub(super) fn address(
        &self,
        row: SourceRow,
        side: Option<Side>,
        byte: usize,
    ) -> Option<(Address, &str)> {
        let (key, text) = match row {
            SourceRow::Explore(line) => {
                let doc = self.explore.document.as_ref()?;
                (
                    LineKey {
                        pane: Pane::Main,
                        path: doc.path.clone(),
                        side: Side::Current,
                        line,
                    },
                    doc.line(line),
                )
            }
            SourceRow::Context(line) => {
                let context = self.auxiliary.context.as_ref()?;
                let side = match context {
                    super::auxiliary::ContextSource::Review { side, .. } => *side,
                    _ => Side::Current,
                };
                (
                    LineKey {
                        pane: Pane::Context,
                        path: context.path().to_owned(),
                        side,
                        line,
                    },
                    context.line(line)?,
                )
            }
            SourceRow::Review(cursor) => {
                let file = self.repository.as_ref()?.review.files.get(cursor.file)?;
                let entry = file.row_line(cursor.row)?;
                let side = side.unwrap_or_else(|| self.review.line_side(entry));
                let line = match side {
                    Side::Base => entry.base?,
                    Side::Current => entry.current?,
                };
                let path = if side == Side::Base {
                    file.renamed_from.as_ref().unwrap_or(&file.path)
                } else {
                    &file.path
                };
                (
                    LineKey {
                        pane: Pane::Main,
                        path: path.clone(),
                        side,
                        line: line as usize,
                    },
                    file.source_line(side, line)?,
                )
            }
        };
        let mut caret = Caret::default();
        caret.set_byte(text, byte);
        let byte = caret.byte(text);
        Some((
            Address {
                row,
                key,
                byte,
                column: caret.actual_column(text),
            },
            text,
        ))
    }

    pub(super) fn current_address(&self) -> Option<Address> {
        self.address(self.source_row()?, None, self.caret_byte(self.focus))
            .map(|(address, _)| address)
    }

    pub(super) fn mouse_address(
        &self,
        row: SourceRow,
        side: Option<Side>,
        column: usize,
    ) -> Option<Address> {
        let (_, text) = self.address(row, side, 0)?;
        let mut caret = Caret::default();
        caret.set_column(column);
        self.address(row, side, caret.byte(text))
            .map(|(address, _)| address)
    }

    pub(super) fn mouse_select(&mut self, anchor: Address, end: &Address) -> bool {
        if !same_source(&anchor.key, &end.key) && !selection::both_sides(&anchor, end) {
            return false;
        }
        self.carets.selection = Some(Selection {
            kind: SelectionKind::Character,
            anchor,
        });
        self.mode = super::Mode::Visual;
        self.go_address(end);
        self.sync_selection();
        true
    }

    pub(super) fn go_address(&mut self, address: &Address) {
        self.focus = address.key.pane;
        match address.row {
            SourceRow::Explore(line) => self.explore.set_line(line, self.explore_height()),
            SourceRow::Context(line) => self.auxiliary.context_line = line,
            SourceRow::Review(cursor) => {
                self.review.choose_column(address.key.side);
                let height = self.review_height();
                if self.review.row_number(cursor).is_none() {
                    if let Some(view) = &self.repository {
                        self.review
                            .reveal(&view.review, cursor, address.key.side, height);
                    }
                } else {
                    self.review.restore_cursor(cursor, height);
                }
            }
        }
        self.set_caret_byte(address.byte);
    }

    pub(super) fn jump_occurrence(&mut self, line: usize, byte: usize) -> Update {
        let Some(mut address) = self.current_address() else {
            return Update::Unchanged;
        };
        address.key.line = line;
        address.byte = byte;
        address.row = match address.row {
            SourceRow::Explore(_) => SourceRow::Explore(line),
            SourceRow::Context(_) => SourceRow::Context(line),
            SourceRow::Review(cursor) => {
                let Some(row) = self
                    .repository
                    .as_ref()
                    .and_then(|view| view.review.files.get(cursor.file))
                    .and_then(|file| {
                        file.row_for_source(address.key.side, u32::try_from(line).ok()?)
                    })
                else {
                    return Update::Unchanged;
                };
                SourceRow::Review(Cursor {
                    file: cursor.file,
                    row,
                })
            }
        };
        self.jump_address(&address);
        Update::Redraw
    }

    fn jump_address(&mut self, address: &Address) {
        use super::explore::{Navigation, Place};
        if self.focus == Pane::Main && address.key.pane == Pane::Main {
            let from = self.current_place();
            let target = match address.row {
                SourceRow::Explore(line) => Place::Source {
                    path: address.key.path.clone(),
                    line,
                    byte: address.byte,
                    identity: self.explore.document.as_ref().map(|doc| doc.identity()),
                },
                SourceRow::Review(cursor) => {
                    self.make_review_place(cursor, address.key.side, address.byte)
                }
                SourceRow::Context(_) => unreachable!(),
            };
            self.record_navigation(Navigation::New, from, &target);
        }
        self.go_address(address);
        self.remember_jump(address.key.pane);
    }

    fn move_previous_end(&mut self, big: bool) -> bool {
        let origin = self.current_address();
        if let Some(text) = self.source_line_in(self.focus) {
            let byte = self.caret_byte(self.focus);
            let clusters: Vec<_> = line_text(text).grapheme_indices(true).collect();
            let index = clusters.partition_point(|(offset, _)| *offset < byte);
            let class = clusters
                .get(index)
                .map_or(0, |(_, cluster)| word_class(cluster, big));
            let mut i = index;
            while i > 0 && word_class(clusters[i - 1].1, big) == class {
                i -= 1;
            }
            while i > 0 && word_class(clusters[i - 1].1, big) == 0 {
                i -= 1;
            }
            if i > 0 {
                self.set_caret_byte(clusters[i - 1].0);
                return true;
            }
        }
        // On an earlier row the last word itself is the destination. Starting
        // another intra-row backward motion there would skip that word.
        while self.move_text_row(true) {
            if let Some(text) = self.source_line_in(self.focus)
                && let Some((byte, _)) = line_text(text)
                    .grapheme_indices(true)
                    .rfind(|(_, cluster)| word_class(cluster, big) != 0)
            {
                self.set_caret_byte(byte);
                return true;
            }
        }
        if let Some(origin) = origin {
            self.go_address(&origin);
        }
        false
    }

    fn match_delimiter(&mut self) {
        let Some(origin) = self.current_address() else {
            return;
        };
        let Some(text) = self.source_line_in(self.focus) else {
            return;
        };
        let Some((start, delimiter)) = text[origin.byte..]
            .char_indices()
            .find(|(_, ch)| "()[]{}".contains(*ch))
        else {
            return;
        };
        let (other, back) = match delimiter {
            '(' => (')', false),
            '[' => (']', false),
            '{' => ('}', false),
            ')' => ('(', true),
            ']' => ('[', true),
            _ => ('{', true),
        };
        let mut depth = 0;
        let mut first = true;
        while let Some(text) = self.source_line_in(self.focus) {
            let chars: Vec<_> = text.char_indices().collect();
            let boundary = origin.byte + start;
            let iter: Box<dyn Iterator<Item = (usize, char)>> = if back {
                Box::new(chars.into_iter().rev())
            } else {
                Box::new(chars.into_iter())
            };
            for (byte, ch) in iter {
                if first
                    && (if back {
                        byte > boundary
                    } else {
                        byte < boundary
                    })
                {
                    continue;
                }
                if ch == delimiter {
                    depth += 1;
                }
                if ch == other && depth > 0 {
                    depth -= 1;
                    if depth == 0 {
                        self.set_caret_byte(byte);
                        return;
                    }
                }
            }
            first = false;
            if !self.move_text_row(back)
                || self
                    .current_address()
                    .is_none_or(|address| !same_source(&origin.key, &address.key))
            {
                break;
            }
        }
        self.go_address(&origin);
    }
}

fn same_source(a: &LineKey, b: &LineKey) -> bool {
    a.pane == b.pane && a.path == b.path && a.side == b.side
}

pub(super) fn keyword_range(text: &str, byte: usize) -> Option<Range<usize>> {
    let keyword = |ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '-');
    if !text.get(byte..)?.chars().next().is_some_and(keyword) {
        return None;
    }
    let start = text[..byte]
        .char_indices()
        .rev()
        .find(|(_, ch)| !keyword(*ch))
        .map_or(0, |(byte, ch)| byte + ch.len_utf8());
    let end = text[byte..]
        .find(|ch: char| !keyword(ch))
        .map_or(text.len(), |end| byte + end);
    Some(start..end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_columns_keep_grapheme_boundaries_and_preferred_column() {
        let mut caret = Caret::default();
        let text = "\t界e\u{301}x";
        caret.set_byte(text, 1);
        assert_eq!(caret.actual_column(text), 4);
        assert_eq!(caret.byte(text), 1);
        caret.set_byte(text, 5);
        assert_eq!(caret.byte(text), 4);
        caret.set_column(7);
        assert_eq!(caret.byte("a"), 0);
        assert_eq!(caret.byte(text), 7);
    }

    #[test]
    fn combining_matches_advance_by_grapheme_and_end_anchors_clamp() {
        let text = "e\u{301} x e\u{301}";
        let accents = regex::Regex::new("\u{301}").unwrap();
        let positions = crate::review::search_positions(&accents, text).collect::<Vec<_>>();
        assert_eq!(positions, vec![0, 6]);
        let end = regex::Regex::new("$").unwrap();
        assert_eq!(
            crate::review::search_positions(&end, text).collect::<Vec<_>>(),
            vec![6]
        );
    }

    #[test]
    fn literal_search_visits_same_line_before_wrapping() {
        let lines = ["one two one", "one"];
        let search = |line, byte, backwards| {
            search_lines(
                lines.len(),
                line,
                byte,
                &regex::Regex::new("one").unwrap(),
                backwards,
                |index| Some(lines[index]),
            )
        };
        assert_eq!(search(0, 0, false), Some((0, 8)));
        assert_eq!(search(0, 8, false), Some((1, 0)));
        assert_eq!(search(1, 0, true), Some((0, 8)));
    }
}
