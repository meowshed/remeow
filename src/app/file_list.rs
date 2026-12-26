// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! The rows of the file list: changed files or all files, as a tree or a list.

use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::Arc,
};

use super::{App, Pane, Update, explore::Navigation};
use crate::{config::Command, vcs::display_path};

#[derive(Default)]
pub(crate) struct FileList {
    /// All files of the workspace and not only the changed ones.
    pub all: bool,
    /// Full paths without folders.
    pub flat: bool,
    pub selected: PathBuf,
    /// What the user did with folders. Other folders have their default.
    opened: BTreeSet<PathBuf>,
    closed: BTreeSet<PathBuf>,
    folds: usize,
    cache: RefCell<Option<(Key, Arc<[FileRow]>)>>,
}

/// Everything the rows depend on.
#[derive(Clone, Eq, PartialEq)]
struct Key {
    review: usize,
    generation: crate::domain::WorkspaceVersion,
    files: usize,
    all: bool,
    flat: bool,
    folds: usize,
    current: Option<PathBuf>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct FileRow {
    pub path: PathBuf,
    pub label: String,
    pub depth: usize,
    /// The place in the review of a changed file.
    pub file: Option<usize>,
    /// Whether this folder is open. A file has none.
    pub open: Option<bool>,
    /// The changed files in this row.
    pub changed: usize,
}

type Item<'a> = (&'a Path, Option<usize>);

/// Add the rows below a folder. The items are sorted, so that the contents of
/// every folder are neighbors.
fn add_rows(
    rows: &mut Vec<FileRow>,
    items: &[Item<'_>],
    parent: &Path,
    depth: usize,
    open: &dyn Fn(&Path) -> bool,
) {
    let skip = parent.components().count();
    let name = |path: &Path, at: usize| {
        path.components()
            .nth(at)
            .map(|part| part.as_os_str().to_owned())
    };
    let is_file = |item: &Item<'_>| item.0.components().nth(skip + 1).is_none();
    let groups = || items.chunk_by(|a, b| name(a.0, skip) == name(b.0, skip));
    for group in groups().filter(|group| !is_file(&group[0])) {
        // A folder that has only one folder in it shares its row.
        let (first, last) = (group[0].0, group[group.len() - 1].0);
        let mut length = skip + 1;
        while first.components().nth(length + 1).is_some()
            && last.components().nth(length + 1).is_some()
            && name(first, length) == name(last, length)
        {
            length += 1;
        }
        let path: PathBuf = first.components().take(length).collect();
        let label = display_path(path.strip_prefix(parent).unwrap_or(&path));
        let is_open = open(&path);
        rows.push(FileRow {
            label: format!("{label}/"),
            depth,
            file: None,
            open: Some(is_open),
            changed: group.iter().filter(|item| item.1.is_some()).count(),
            path: path.clone(),
        });
        if is_open {
            add_rows(rows, group, &path, depth + 1, open);
        }
    }
    for item in groups().flatten().filter(|item| is_file(item)) {
        rows.push(file_row(*item, parent, depth));
    }
}

fn file_row((path, file): Item<'_>, parent: &Path, depth: usize) -> FileRow {
    FileRow {
        label: display_path(path.strip_prefix(parent).unwrap_or(path)),
        path: path.to_owned(),
        depth,
        file,
        open: None,
        changed: usize::from(file.is_some()),
    }
}

impl FileList {
    /// A tree of changed files is short and starts open. The tree of all files
    /// starts closed, except for the way to the current file.
    fn is_open(&self, folder: &Path, current: Option<&Path>) -> bool {
        !self.closed.contains(folder)
            && (!self.all
                || self.opened.contains(folder)
                || current.is_some_and(|path| path.starts_with(folder)))
    }

    fn set_open(&mut self, folder: &Path, open: bool) {
        let (add, remove) = if open {
            (&mut self.opened, &mut self.closed)
        } else {
            (&mut self.closed, &mut self.opened)
        };
        add.insert(folder.to_owned());
        remove.remove(folder);
        self.folds += 1;
    }
}

impl App {
    /// The path of the file in the main pane.
    fn current_path(&self) -> Option<PathBuf> {
        if self.explore.mode == super::explore::MajorMode::Explore {
            return Some(self.explore.document.as_ref()?.path.clone());
        }
        let files = &self.repository.as_ref()?.review.files;
        let index = self.review.cursor().file.min(files.len().checked_sub(1)?);
        Some(files[index].path.clone())
    }

    pub(crate) fn file_rows(&self) -> Arc<[FileRow]> {
        let Some(view) = &self.repository else {
            return Arc::default();
        };
        let list = &self.auxiliary.files;
        let current = self.current_path();
        let key = Key {
            review: Arc::as_ptr(&view.review).addr(),
            generation: view.review.generation,
            files: view.files.as_ptr().addr(),
            all: list.all,
            flat: list.flat,
            folds: list.folds,
            // Only the tree of all files opens with it.
            current: current.clone().filter(|_| list.all && !list.flat),
        };
        if let Some((cached, rows)) = &*list.cache.borrow()
            && *cached == key
        {
            return Arc::clone(rows);
        }
        let review = view
            .review
            .files
            .iter()
            .enumerate()
            .map(|(index, file)| (file.path.as_path(), Some(index)));
        let mut items: Vec<Item<'_>> = if list.all {
            let mut changed: HashMap<_, _> = review.collect();
            let mut items: Vec<_> = view
                .files
                .iter()
                .map(|path| (path.as_path(), changed.remove(path.as_path()).flatten()))
                .collect();
            // Deleted files are only in the review.
            items.extend(changed);
            items
        } else {
            review.collect()
        };
        let mut rows = Vec::new();
        if list.flat {
            // Changed files keep the order of the review.
            if list.all {
                items.sort_unstable();
            }
            rows.extend(
                items
                    .into_iter()
                    .map(|item| file_row(item, Path::new(""), 0)),
            );
        } else {
            items.sort_unstable();
            let open = |folder: &Path| list.is_open(folder, current.as_deref());
            add_rows(&mut rows, &items, Path::new(""), 0, &open);
        }
        let rows: Arc<[FileRow]> = rows.into();
        *list.cache.borrow_mut() = Some((key, Arc::clone(&rows)));
        rows
    }

    /// The marked row: the current file until the list has the focus. A file in
    /// a closed folder is represented by that folder.
    pub(crate) fn sidebar_row(&self) -> Option<usize> {
        let rows = self.file_rows();
        let focused = self.focus == Pane::Sidebar;
        let path = if focused {
            self.auxiliary.files.selected.clone()
        } else {
            self.current_path()?
        };
        path.ancestors()
            .take_while(|path| !path.as_os_str().is_empty())
            .find_map(|path| rows.iter().position(|row| row.path == path))
            .or_else(|| (focused && !rows.is_empty()).then_some(0))
    }

    pub(super) fn select_current_file(&mut self) {
        if let Some(path) = self.current_path() {
            self.auxiliary.files.selected = path;
            self.auxiliary.sidebar_scroll = None;
        }
    }

    pub(super) fn select_file_row(&mut self, row: usize) {
        let rows = self.file_rows();
        if let Some(row) = rows.get(row.min(rows.len().saturating_sub(1))) {
            self.auxiliary.files.selected.clone_from(&row.path);
        }
    }

    /// Open the file of a row, or open and close a folder.
    pub(super) fn choose_file_row(&mut self, index: usize) -> Option<Update> {
        let row = self.file_rows().get(index)?.clone();
        self.auxiliary.files.selected.clone_from(&row.path);
        if let Some(open) = row.open {
            self.auxiliary.files.set_open(&row.path, !open);
            return Some(Update::Redraw);
        }
        match row.file {
            Some(file) => self.open_review_file(file),
            None => Some(self.open_source(row.path, 0, Navigation::New)),
        }
    }

    pub(super) fn file_list_command(&mut self, command: Command) -> Option<Update> {
        match command {
            Command::AllFiles | Command::FileTree => {
                let list = &mut self.auxiliary.files;
                if command == Command::AllFiles {
                    list.all = !list.all;
                } else {
                    list.flat = !list.flat;
                }
                self.auxiliary.sidebar_scroll = None;
                let selected = &self.auxiliary.files.selected;
                if !self.file_rows().iter().any(|row| row.path == *selected) {
                    self.select_current_file();
                }
                if !self.sidebar {
                    self.sidebar = true;
                    return Some(self.focus_pane(Pane::Sidebar));
                }
                Some(Update::Redraw)
            }
            _ if self.focus != Pane::Sidebar => None,
            Command::ReviewFoldAll | Command::ReviewUnfoldAll => {
                let open = command == Command::ReviewUnfoldAll;
                // Folders inside of closed ones follow when these are opened.
                loop {
                    let folders: Vec<_> = self
                        .file_rows()
                        .iter()
                        .filter(|row| row.open == Some(!open))
                        .map(|row| row.path.clone())
                        .collect();
                    for folder in &folders {
                        self.auxiliary.files.set_open(folder, open);
                    }
                    if folders.is_empty() {
                        break;
                    }
                }
                Some(Update::Redraw)
            }
            Command::CaretLeft | Command::CaretRight | Command::ReviewToggleFold => {
                let rows = self.file_rows();
                let index = self.sidebar_row()?;
                let row = &rows[index];
                let parent = || {
                    rows[..index]
                        .iter()
                        .rposition(|other| other.depth < row.depth)
                };
                match (command, row.open) {
                    (Command::CaretRight, Some(true)) => self.select_file_row(index + 1),
                    (Command::CaretRight, _)
                    | (Command::CaretLeft, Some(true))
                    | (Command::ReviewToggleFold, Some(_)) => {
                        return self.choose_file_row(index);
                    }
                    // Anything else concerns the folder around this row.
                    _ => {
                        let parent = parent()?;
                        self.select_file_row(parent);
                        if command == Command::ReviewToggleFold {
                            return self.choose_file_row(parent);
                        }
                    }
                }
                Some(Update::Redraw)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_come_first_and_single_folders_share_a_row() {
        let paths = [
            "README.md",
            "src/app/mod.rs",
            "src/app/ui/list.rs",
            "tests/a/b/deep.rs",
        ];
        let mut items: Vec<Item<'_>> = paths.iter().map(|path| (Path::new(*path), None)).collect();
        items.sort_unstable();
        let rows = |closed: &str| {
            let mut rows = Vec::new();
            add_rows(&mut rows, &items, Path::new(""), 0, &|path| {
                path != Path::new(closed)
            });
            rows.into_iter()
                .map(|row| format!("{}{}", " ".repeat(row.depth), row.label))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            rows(""),
            [
                "src/app/",
                " ui/",
                "  list.rs",
                " mod.rs",
                "tests/a/b/",
                " deep.rs",
                "README.md"
            ]
        );
        assert_eq!(
            rows("src/app"),
            ["src/app/", "tests/a/b/", " deep.rs", "README.md"]
        );
    }
}
