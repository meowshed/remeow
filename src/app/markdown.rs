// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use tokio_util::sync::CancellationToken;

use super::{
    App, HitMap, Modal, Pane, Update,
    auxiliary::ContextSource,
    explore::{Document, FollowRequest, MajorMode, Navigation, Place, Request},
};
use crate::{
    config::Command,
    domain::WorkspaceVersion,
    markdown::{self, Destination, Fragment, Heading, Link, Metadata},
    review::{Cursor, File, Row, Side},
    vcs::display_path,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Picker {
    origin: Origin,
    pub(crate) rows: Vec<Choice>,
    pub selected: usize,
    pub outline: bool,
    context: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Origin {
    path: PathBuf,
    identity: blake3::Hash,
    side: Side,
    version: WorkspaceVersion,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Choice {
    Heading(Heading),
    Link(Link),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Acceptance {
    pub title: String,
    pub hunks: Vec<String>,
    pub offset: usize,
    pub mixed: usize,
}

#[derive(Clone, Copy)]
enum Source<'a> {
    Document(&'a Document, usize),
    Diff(&'a Arc<File>, Side, usize),
}

impl Source<'_> {
    fn byte(self) -> usize {
        match self {
            Self::Document(doc, line) => doc.line_start(line),
            Self::Diff(file, side, line) => {
                let line = u32::try_from(line).unwrap_or_default();
                file.source_offsets(side, &(line..line + 1))
                    .map_or(0, |bytes| bytes.start)
            }
        }
    }

    fn line(self) -> usize {
        match self {
            Self::Document(_, line) | Self::Diff(_, _, line) => line,
        }
    }
}

impl<'a> Source<'a> {
    fn path(self) -> &'a Path {
        match self {
            Self::Document(doc, _) => &doc.path,
            Self::Diff(file, Side::Base, _) => file.renamed_from.as_deref().unwrap_or(&file.path),
            Self::Diff(file, Side::Current, _) => &file.path,
        }
    }

    fn metadata(self) -> Option<Arc<Metadata>> {
        match self {
            Self::Document(doc, _) => doc.syntax.as_ref()?.markdown.clone(),
            // The sections decide which commands apply, also before any worker has
            // read this file.
            Self::Diff(file, side, _) => crate::syntax::Syntax::is_markdown(self.path())
                .then(|| file.read_syntax(side, &CancellationToken::new()))??
                .markdown
                .clone(),
        }
    }

    fn origin(self, version: WorkspaceVersion) -> Option<Origin> {
        let (identity, side) = match self {
            Self::Document(doc, _) => (doc.identity(), Side::Current),
            Self::Diff(file, side, _) => (file.source_identity(side)?, side),
        };
        Some(Origin {
            path: self.path().to_owned(),
            identity,
            side,
            version,
        })
    }
}

impl App {
    fn markdown_source(&self) -> Option<Source<'_>> {
        let source = match self.focus {
            Pane::Context => match self.auxiliary.context.as_ref()? {
                ContextSource::Review { file, side } => {
                    Source::Diff(file, *side, self.auxiliary.context_line)
                }
                ContextSource::Explore(doc) => Source::Document(doc, self.auxiliary.context_line),
            },
            Pane::Main if self.explore.mode == MajorMode::Explore => {
                Source::Document(self.explore.document.as_deref()?, self.explore.line)
            }
            Pane::Main => {
                let view = self.repository.as_ref()?;
                let cursor = self.review.cursor();
                let file = view.review.files.get(cursor.file)?;
                let (side, line) = if let Some(line) = file.row_line(cursor.row) {
                    let side = self.review.line_side(line);
                    let number = if side == Side::Base {
                        line.base
                    } else {
                        line.current
                    };
                    (side, number.unwrap_or_default() as usize)
                } else if let Row::Hunk(hunk) = cursor.row {
                    let range = file.hunks.get(hunk)?;
                    range
                        .lines
                        .iter()
                        .find_map(|line| match (line.base, line.current) {
                            (None, Some(line)) => Some((Side::Current, line as usize)),
                            (Some(line), None) => Some((Side::Base, line as usize)),
                            _ => None,
                        })
                        .unwrap_or((Side::Current, range.current.start as usize))
                } else if file.source_line_count(Side::Current) == 0 {
                    (Side::Base, 0)
                } else {
                    (Side::Current, 0)
                };
                Source::Diff(file, side, line)
            }
            _ => return None,
        };
        source.metadata().is_some().then_some(source)
    }

    pub(super) fn markdown_available(&self, command: Command) -> Option<bool> {
        if matches!(self.modal, Some(Modal::Markdown(_))) {
            return Some(matches!(
                command,
                Command::Close
                    | Command::Help
                    | Command::Choose
                    | Command::ReviewUp
                    | Command::ReviewDown
                    | Command::ReviewHalfUp
                    | Command::ReviewHalfDown
            ));
        }
        if self.modal.is_some() && !matches!(self.modal, Some(Modal::Prompt(_))) {
            return None;
        }
        match command {
            Command::MarkdownOutline | Command::MarkdownPrevious | Command::MarkdownNext => {
                Some(self.markdown_source().is_some())
            }
            Command::MarkdownAccept => Some(
                self.focus == Pane::Main
                    && self.explore.mode == MajorMode::Review
                    && self.markdown_source().is_some(),
            ),
            Command::MarkdownPin => Some(matches!(
                self.markdown_source(),
                Some(Source::Document(_, _))
            )),
            Command::LanguageDefinition | Command::LanguageContext
                if self.markdown_source().is_some() =>
            {
                Some(true)
            }
            _ => None,
        }
    }

    pub(super) fn markdown_action(&mut self, command: Command) -> Option<Update> {
        if let Some(Modal::Markdown(picker)) = &mut self.modal {
            let step = match command {
                Command::ReviewUp => -1,
                Command::ReviewDown => 1,
                Command::ReviewHalfUp => -6,
                Command::ReviewHalfDown => 6,
                _ => 0,
            };
            if step != 0 {
                picker.selected = picker
                    .selected
                    .saturating_add_signed(step)
                    .min(picker.rows.len().saturating_sub(1));
                return Some(Update::Redraw);
            }
            if command == Command::Choose {
                let Some(Modal::Markdown(mut picker)) = self.modal.take() else {
                    unreachable!()
                };
                if picker.rows.is_empty() {
                    return Some(Update::Redraw);
                }
                let choice = picker.rows.swap_remove(picker.selected);
                return Some(self.markdown_choose(&picker.origin, choice, picker.context));
            }
        }
        let source = self.markdown_source()?;
        let metadata = source.metadata()?;
        let origin = source.origin(self.repository_version)?;
        let update = match command {
            Command::MarkdownOutline => {
                self.modal = Some(Modal::Markdown(Picker {
                    origin,
                    rows: metadata
                        .headings
                        .iter()
                        .cloned()
                        .map(Choice::Heading)
                        .collect(),
                    selected: 0,
                    outline: true,
                    context: self.focus == Pane::Context,
                }));
                Update::Redraw
            }
            Command::MarkdownNext | Command::MarkdownPrevious => {
                let backwards = command == Command::MarkdownPrevious;
                let line = source.line();
                let heading = if backwards {
                    metadata
                        .headings
                        .iter()
                        .rfind(|heading| heading.line < line)
                } else {
                    metadata.headings.iter().find(|heading| heading.line > line)
                };
                if let Some(heading) = heading {
                    self.markdown_choose(
                        &origin,
                        Choice::Heading(heading.clone()),
                        self.focus == Pane::Context,
                    )
                } else {
                    self.markdown_notice("No further heading in this direction")
                }
            }
            Command::LanguageDefinition | Command::LanguageContext => {
                let byte = source.byte() + self.caret_byte(self.focus);
                let choices: Vec<_> = metadata
                    .links(source.line())
                    .filter(|link| link.bytes.contains(&byte))
                    .cloned()
                    .map(Choice::Link)
                    .collect();
                let context = command == Command::LanguageContext;
                match choices.as_slice() {
                    [choice] => self.markdown_choose(&origin, choice.clone(), context),
                    [] => self.markdown_notice("Move the caret onto a repository reference"),
                    _ => {
                        self.modal = Some(Modal::Markdown(Picker {
                            origin,
                            rows: choices,
                            selected: 0,
                            outline: false,
                            context,
                        }));
                        Update::Redraw
                    }
                }
            }
            Command::MarkdownPin => {
                let Source::Document(document, _) = source else {
                    return None;
                };
                let view = self.repository.as_ref()?;
                let Some(heading) = metadata.at(source.byte()) else {
                    return Some(
                        self.markdown_notice("Choose a heading or a line inside a section"),
                    );
                };
                let range = document.lines_for_bytes(heading.section.clone());
                let location = document.location(
                    &view.comparison.workspace.id,
                    Some((range.start, range.end.saturating_sub(1))),
                );
                Update::Explore(Request::Toggle(location))
            }
            Command::MarkdownAccept => self.accept_markdown_section(),
            _ => return None,
        };
        self.hits = HitMap::default();
        Some(update)
    }

    fn markdown_notice(&mut self, message: impl Into<String>) -> Update {
        self.explore.notice = Some(message.into());
        Update::Redraw
    }

    fn markdown_choose(&mut self, origin: &Origin, choice: Choice, context: bool) -> Update {
        let Some(source) = self
            .markdown_source()
            .filter(|source| source.origin(self.repository_version).as_ref() == Some(origin))
        else {
            return self.markdown_notice("Source changed · reopen the Markdown picker");
        };
        if let (Choice::Heading(heading), Source::Document(_, _)) = (&choice, source) {
            if context && self.focus == Pane::Context {
                self.auxiliary.context_line = heading.line;
                self.explore.notice = None;
                self.hits = HitMap::default();
                return Update::Redraw;
            }
            if !context && self.explore.mode == MajorMode::Explore {
                return self.navigate(
                    Place::Source {
                        path: origin.path.clone(),
                        line: heading.line,
                        byte: 0,
                        identity: None,
                    },
                    Navigation::New,
                );
            }
        }
        let result = match choice {
            Choice::Heading(heading) => Ok(Destination {
                path: origin.path.clone(),
                fragment: Fragment::Line(heading.line),
            }),
            Choice::Link(link) => markdown::destination(&origin.path, &link.destination),
        };
        let destination = match result {
            Ok(value) => value,
            Err(error) => return self.markdown_notice(error),
        };
        if origin.side == Side::Base || self.historical() {
            if destination.path != origin.path {
                return self
                    .markdown_notice("Open the current document to follow a cross-file reference");
            }
            let Source::Diff(file, side, _) = source else {
                return Update::Unchanged;
            };
            let line = match destination.fragment {
                Fragment::Start => Some(0),
                Fragment::Line(line) => (line < file.source_line_count(side)).then_some(line),
                Fragment::Lines { start, end } => {
                    (end < file.source_line_count(side)).then_some(start)
                }
                Fragment::Name(fragment) => source
                    .metadata()
                    .and_then(|metadata| Some(metadata.fragment(&fragment)?.line)),
            };
            let Some(line) = line else {
                return self
                    .markdown_notice("Cannot locate the historical reference in this comparison");
            };
            let file = Arc::clone(file);
            if !context && self.explore.mode == MajorMode::Review && self.focus == Pane::Main {
                let view = self.repository.as_ref().expect("historical review");
                let file_index = self.review.cursor().file;
                if let Some(row) = u32::try_from(line)
                    .ok()
                    .and_then(|line| file.row_for_source(side, line))
                {
                    let cursor = Cursor {
                        file: file_index,
                        row,
                    };
                    let review = Arc::clone(&view.review);
                    self.remember_search_jump(cursor, side, 0);
                    self.review
                        .reveal(&review, cursor, side, self.review_height());
                    self.set_caret_byte(0);
                    self.remember_jump(Pane::Main);
                    return Update::Redraw;
                }
            }
            self.install_context(ContextSource::Review { file, side }, line);
            return Update::Redraw;
        }
        Update::Explore(Request::Follow(FollowRequest {
            origin: origin.path.clone(),
            identity: origin.identity,
            destination,
            navigation: if context {
                Navigation::Context
            } else {
                Navigation::New
            },
        }))
    }

    fn accept_markdown_section(&mut self) -> Update {
        let Some(source @ Source::Diff(file, side, _)) = self.markdown_source() else {
            return self.markdown_notice("Open a Markdown diff to accept section changes");
        };
        let metadata = source.metadata();
        let Some(heading) = metadata
            .as_ref()
            .and_then(|metadata| metadata.at(source.byte()))
        else {
            return self.markdown_notice("Choose a changed heading or a line inside a section");
        };
        let cursor = self.review.cursor();
        let other = if side == Side::Base {
            Side::Current
        } else {
            Side::Base
        };
        let unique = metadata.as_ref().is_some_and(|metadata| {
            metadata
                .headings
                .iter()
                .filter(|item| item.key == heading.key)
                .count()
                == 1
        });
        // Without the other side changes of this section would look foreign.
        let opposite = file.read_syntax(other, &CancellationToken::new());
        let alternate = opposite
            .as_ref()
            .filter(|_| unique)
            .and_then(|syntax| syntax.markdown.as_ref())
            .and_then(|metadata| {
                let mut matching = metadata
                    .headings
                    .iter()
                    .filter(|candidate| candidate.key == heading.key);
                let candidate = matching.next()?;
                matching.next().is_none().then_some(candidate)
            });
        let range = |side_lookup: Side| {
            let section = if side_lookup == side {
                Some(heading)
            } else {
                alternate
            }?;
            file.source_lines_for_bytes(side_lookup, section.section.clone())
        };
        let (old, new) = (range(Side::Base), range(Side::Current));
        let Some(view) = &self.repository else {
            return Update::Unchanged;
        };
        let mut ids = Vec::new();
        let mut hunks = Vec::new();
        let (mut skipped, mut mixed) = (0, 0);
        for (index, (hunk, id)) in file
            .hunks
            .iter()
            .zip(view.review.mark_ids(cursor.file))
            .enumerate()
        {
            let mut inside = false;
            let mut outside = false;
            for row in &hunk.lines {
                let covered = match (row.base, row.current) {
                    (Some(line), None) => old.as_ref().is_some_and(|range| range.contains(&line)),
                    (None, Some(line)) => new.as_ref().is_some_and(|range| range.contains(&line)),
                    _ => continue,
                };
                inside |= covered;
                outside |= !covered;
            }
            if !inside {
                continue;
            }
            if outside {
                mixed += 1;
                continue;
            }
            if self.needs_fix(Cursor {
                file: cursor.file,
                row: Row::Hunk(index),
            }) {
                skipped += 1;
                continue;
            }
            ids.push(id);
            let lines = |range: &std::ops::Range<u32>| {
                if range.is_empty() {
                    "∅".to_owned()
                } else {
                    format!("{}–{}", range.start + 1, range.end)
                }
            };
            hunks.push(format!(
                "Old {} · current {}",
                lines(&hunk.base),
                lines(&hunk.current)
            ));
        }
        self.modal = Some(Modal::AcceptSection {
            ids,
            skipped,
            generation: self.repository_version,
            path: file.path.clone(),
            section: Acceptance {
                title: heading.breadcrumb.clone(),
                hunks,
                offset: 0,
                mixed,
            },
        });
        Update::Redraw
    }

    pub(crate) fn markdown_path(&self) -> Option<String> {
        let source = self.markdown_source()?;
        Some(display_path(source.path()))
    }
}
