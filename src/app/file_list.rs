// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! The rows of the file list: changed files or all files, as a tree or a list,
//! of this worktree or of all of them.

use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use tokio_util::sync::CancellationToken;

use super::{
    App, Pane, Update,
    explore::{MajorMode, Navigation, Request},
    repository::{Found, RepositoryRequest},
};
use crate::{
    config::Command,
    domain::Ticket,
    vcs::{ChangeKind, Workspace, WorkspaceLocation, display_path, display_text},
};

/// Open worktrees are read again after this time, or later when it is slow.
const READ_AGAIN: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(crate) struct FileList {
    /// All files of the workspace and not only the changed ones.
    pub all: bool,
    /// Full paths without folders.
    pub flat: bool,
    /// Every worktree of the repository and not only this one.
    pub worktrees: bool,
    /// Files of other worktrees have absolute paths.
    pub selected: PathBuf,
    /// What the user did with folders. Other folders have their default.
    opened: BTreeSet<PathBuf>,
    closed: BTreeSet<PathBuf>,
    folds: usize,
    cache: RefCell<Option<(Key, Arc<[FileRow]>)>>,
    others: HashMap<PathBuf, Result<Files, String>>,
    /// Changes with every reading of the other worktrees.
    reading: usize,
    pub ticket: Option<Ticket>,
    next: Option<Instant>,
    target: Option<Target>,
}

/// The files of another worktree.
pub(crate) struct Files {
    changed: Vec<(PathBuf, ChangeKind)>,
    /// Only read when the list shows all files.
    all: Option<Vec<PathBuf>>,
}

/// The file to open when its worktree is there.
struct Target {
    root: PathBuf,
    path: PathBuf,
    whole: bool,
}

pub(crate) struct Job {
    active: Workspace,
    roots: Vec<PathBuf>,
    all: bool,
}

pub(crate) struct Reading {
    worktrees: Vec<(PathBuf, Result<Files, String>)>,
    took: Duration,
}

impl Job {
    pub(crate) fn run(self, cancel: &CancellationToken) -> io::Result<Reading> {
        let start = Instant::now();
        let mut worktrees = Vec::new();
        for root in self.roots {
            if cancel.is_cancelled() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let files = read(&self.active, &root, self.all, cancel);
            worktrees.push((root, files.map_err(|error| error.to_string())));
        }
        Ok(Reading {
            worktrees,
            took: start.elapsed(),
        })
    }
}

fn read(
    active: &Workspace,
    root: &Path,
    all: bool,
    cancel: &CancellationToken,
) -> io::Result<Files> {
    let backend = active.backend();
    let workspace = backend
        .discover(root)?
        .ok_or_else(|| io::Error::other("The worktree is gone."))?;
    let base = backend.resolve_base(&workspace, "HEAD")?;
    let changed = backend.compare(&workspace, &base, cancel)?.changes;
    Ok(Files {
        changed: changed
            .into_iter()
            .map(|change| (change.path, change.kind))
            .collect(),
        all: all.then(|| workspace.source_paths()).transpose()?,
    })
}

/// Everything the rows depend on.
#[derive(Clone, Eq, PartialEq)]
struct Key {
    review: usize,
    marks: usize,
    generation: crate::domain::WorkspaceVersion,
    files: usize,
    all: bool,
    flat: bool,
    worktrees: Option<usize>,
    folds: usize,
    reading: usize,
    current: Option<PathBuf>,
}

/// What a file has changed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Mark {
    /// The place in the review.
    Review(usize),
    /// A change in another worktree.
    Other(ChangeKind),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct FileRow {
    pub path: PathBuf,
    pub label: String,
    pub depth: usize,
    pub mark: Option<Mark>,
    /// The number of the worktree of this row, when it is another one.
    pub other: Option<usize>,
    /// This row is a worktree and not a folder.
    pub root: bool,
    /// A message in the place of the files of a worktree.
    pub note: bool,
    /// Whether this folder is open. A file has none.
    pub open: Option<bool>,
    /// The changed files in this row.
    pub changed: usize,
}

type Item<'a> = (&'a Path, Option<Mark>);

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
            mark: None,
            other: None,
            root: false,
            note: false,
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

fn file_row((path, mark): Item<'_>, parent: &Path, depth: usize) -> FileRow {
    FileRow {
        label: display_path(path.strip_prefix(parent).unwrap_or(path)),
        path: path.to_owned(),
        depth,
        mark,
        other: None,
        root: false,
        note: false,
        open: None,
        changed: usize::from(mark.is_some()),
    }
}

/// The rows of one worktree.
fn file_rows(
    changed: Vec<Item<'_>>,
    all: Option<&[PathBuf]>,
    flat: bool,
    open: &dyn Fn(&Path) -> bool,
) -> Vec<FileRow> {
    let mut items = if let Some(files) = all {
        let mut changed: HashMap<_, _> = changed.into_iter().collect();
        let mut items: Vec<_> = files
            .iter()
            .map(|path| (path.as_path(), changed.remove(path.as_path()).flatten()))
            .collect();
        // Deleted files are only among the changes.
        items.extend(changed);
        items
    } else {
        changed
    };
    // A list of changed files keeps the order of the review.
    if !flat || all.is_some() {
        items.sort_unstable_by_key(|item| item.0);
    }
    if flat {
        return items
            .into_iter()
            .map(|item| file_row(item, Path::new(""), 0))
            .collect();
    }
    let mut rows = Vec::new();
    add_rows(&mut rows, &items, Path::new(""), 0, open);
    rows
}

fn worktree_name(tree: &WorkspaceLocation) -> String {
    let name = tree.root.file_name().map_or_else(
        || display_path(&tree.root),
        |name| display_path(name.as_ref()),
    );
    let branch = tree
        .branch
        .as_deref()
        .map(|branch| display_text(branch.strip_prefix("refs/heads/").unwrap_or(branch)));
    match branch {
        Some(branch) if branch != name => format!("{name} · {branch}"),
        _ => name,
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

    /// This worktree starts open and the others start closed.
    fn root_open(&self, root: &Path, here: bool) -> bool {
        self.opened.contains(root) || here && !self.closed.contains(root)
    }

    /// Keep the choices and the folders when another worktree becomes the
    /// current one.
    pub(super) fn moved(self, from: &Path, to: &Path) -> Self {
        let turn = |folders: BTreeSet<PathBuf>| {
            folders
                .into_iter()
                .map(|path| {
                    if path.is_relative() {
                        return from.join(path);
                    }
                    match path.strip_prefix(to) {
                        Ok(inner) if !inner.as_os_str().is_empty() => inner.to_owned(),
                        _ => path,
                    }
                })
                .collect::<BTreeSet<_>>()
        };
        let (mut opened, closed) = (turn(self.opened), turn(self.closed));
        if self.worktrees && !closed.contains(from) {
            opened.insert(from.to_owned());
        }
        Self {
            all: self.all,
            flat: self.flat,
            worktrees: self.worktrees,
            opened,
            closed,
            others: self.others,
            target: self.target.filter(|target| target.root == to),
            ..Self::default()
        }
    }

    pub(crate) fn forget_target(&mut self) {
        self.target = None;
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
        let list = &self.auxiliary.files;
        let Some(view) = &self.repository else {
            let changed = self.found.iter().flat_map(|found| &found.files);
            let changed = changed
                .map(|(path, kind)| (path.as_path(), Some(Mark::Other(*kind))))
                .collect();
            let open = |folder: &Path| !list.closed.contains(folder);
            return file_rows(changed, None, list.flat, &open).into();
        };
        let current = self.current_path();
        let key = Key {
            review: Arc::as_ptr(&view.review).addr(),
            marks: self.review.version(),
            generation: view.review.generation,
            files: view.files.as_ptr().addr(),
            all: list.all,
            flat: list.flat,
            worktrees: list.worktrees.then(|| view.worktrees.as_ptr().addr()),
            folds: list.folds,
            reading: list.reading,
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
            .filter(|(index, _)| list.all || !self.review.hides(*index, None))
            .map(|(index, file)| (file.path.as_path(), Some(Mark::Review(index))))
            .collect();
        let open = |folder: &Path| list.is_open(folder, current.as_deref());
        let mut rows = file_rows(review, list.all.then_some(&*view.files), list.flat, &open);
        if list.worktrees {
            let here = &view.comparison.workspace.root;
            let mut own = Some(rows);
            rows = Vec::new();
            for (index, tree) in view.worktrees.iter().enumerate() {
                if !tree.available {
                    continue;
                }
                let is_here = tree.root == *here;
                let other = (!is_here).then_some(index);
                let is_open = list.root_open(&tree.root, is_here);
                let read = list.others.get(&tree.root);
                let row = |path: PathBuf, label: String| FileRow {
                    path,
                    label,
                    depth: 1,
                    mark: None,
                    other,
                    root: false,
                    note: false,
                    open: None,
                    changed: 0,
                };
                let changed = match read {
                    _ if is_here => Some(view.review.files.len()),
                    Some(Ok(files)) => Some(files.changed.len()),
                    _ => None,
                };
                let mut label = worktree_name(tree);
                if let Some(changed) = changed {
                    label.push_str(&format!(" · {changed}"));
                }
                rows.push(FileRow {
                    depth: 0,
                    root: true,
                    open: Some(is_open),
                    changed: changed.unwrap_or(0),
                    ..row(tree.root.clone(), label)
                });
                if !is_open {
                    continue;
                }
                let before = rows.len();
                let note = if is_here {
                    rows.extend(own.take().into_iter().flatten().map(|mut row| {
                        row.depth += 1;
                        row
                    }));
                    "No changed files"
                } else {
                    match read {
                        Some(Ok(files)) if !list.all || files.all.is_some() => {
                            let changed = files
                                .changed
                                .iter()
                                .map(|(path, kind)| (path.as_path(), Some(Mark::Other(*kind))))
                                .collect();
                            let open = |folder: &Path| list.is_open(&tree.root.join(folder), None);
                            let all = files.all.as_deref().filter(|_| list.all);
                            rows.extend(file_rows(changed, all, list.flat, &open).into_iter().map(
                                |mut row| {
                                    row.path = tree.root.join(&row.path);
                                    row.depth += 1;
                                    row.other = other;
                                    row
                                },
                            ));
                            "No changed files"
                        }
                        Some(Err(_)) => "Could not be read",
                        _ => "Reading…",
                    }
                };
                if rows.len() == before {
                    rows.push(FileRow {
                        note: true,
                        ..row(tree.root.join(note), note.into())
                    });
                }
            }
        }
        let rows: Arc<[FileRow]> = rows.into();
        *list.cache.borrow_mut() = Some((key, Arc::clone(&rows)));
        rows
    }

    /// The changed files are known, and their contents are not. A view that is
    /// already on the screen is better than this list.
    pub(crate) fn found(&mut self, found: Found) -> bool {
        let first = self.repository.is_none() && found.version == self.repository_version;
        if first {
            self.found = Some(found);
        }
        first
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
            // The worktree of this file is closed.
            .or_else(|| rows.iter().position(|row| row.root && row.other.is_none()))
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
        if row.note {
            return Some(Update::Redraw);
        }
        if let Some(open) = row.open {
            self.auxiliary.files.set_open(&row.path, !open);
            return Some(Update::Redraw);
        }
        if let Some(index) = row.other {
            let root = self.repository.as_ref()?.worktrees.get(index)?.root.clone();
            let path = row.path.strip_prefix(&root).ok()?.to_owned();
            let whole = self.explore.mode == MajorMode::Explore
                && row.mark != Some(Mark::Other(ChangeKind::Deleted));
            self.auxiliary.files.target = Some(Target { root, path, whole });
            return Some(Update::Repository(RepositoryRequest::Worktree(index + 1)));
        }
        if let Some(found) = self.found.as_ref().filter(|_| self.repository.is_none()) {
            self.auxiliary.files.target = Some(Target {
                root: found.root.clone(),
                path: row.path,
                whole: false,
            });
            self.key_notice = Some("This file opens as soon as it is read.".into());
            return Some(Update::Redraw);
        }
        match row.mark {
            Some(Mark::Review(file)) => self.open_review_file(file),
            _ => Some(self.open_source(row.path, 0, Navigation::New)),
        }
    }

    /// Open the file that was chosen in another worktree, now that this is the
    /// current one. The place from the last visit gives way to it.
    pub(crate) fn file_list_arrived(&mut self) -> Option<Request> {
        let target = self.auxiliary.files.target.take()?;
        let view = self.repository.as_ref()?;
        if view.comparison.workspace.root != target.root {
            return None;
        }
        let file = view
            .review
            .files
            .iter()
            .position(|file| file.path == target.path);
        self.navigation.source = None;
        self.sidebar = true;
        self.focus = Pane::Main;
        self.auxiliary.files.selected.clone_from(&target.path);
        let update = match file {
            Some(file) if !target.whole => {
                self.explore.mode = MajorMode::Review;
                self.open_review_file(file)?
            }
            _ => self.open_source(target.path, 0, Navigation::New),
        };
        match update {
            Update::Explore(request) => Some(request),
            _ => None,
        }
    }

    /// Only the open worktrees of a visible list are read.
    pub(crate) fn file_list_job(&mut self, now: Instant) -> Option<Job> {
        let list = &self.auxiliary.files;
        if !list.worktrees || list.ticket.is_some() || !self.pane_visible(Pane::Sidebar) {
            return None;
        }
        let view = self.repository.as_ref()?;
        let active = &view.comparison.workspace;
        let roots: Vec<_> = view
            .worktrees
            .iter()
            .filter(|tree| tree.available && tree.root != active.root)
            .filter(|tree| list.root_open(&tree.root, false))
            .map(|tree| tree.root.clone())
            .collect();
        let unread = |root: &PathBuf| match list.others.get(root) {
            Some(Ok(files)) => list.all && files.all.is_none(),
            Some(Err(_)) => false,
            None => true,
        };
        let due = list.next.is_none_or(|next| next <= now);
        let roots: Vec<_> = roots
            .into_iter()
            .filter(|root| due || unread(root))
            .collect();
        (!roots.is_empty()).then(|| Job {
            active: active.clone(),
            roots,
            all: list.all,
        })
    }

    pub(crate) fn file_list_read(&mut self, ticket: Ticket, result: io::Result<Reading>) -> bool {
        let list = &mut self.auxiliary.files;
        if list.ticket != Some(ticket) {
            return false;
        }
        list.ticket = None;
        let took = result.as_ref().map_or(Duration::ZERO, |read| read.took);
        list.next = Some(Instant::now() + READ_AGAIN.max(took * 20));
        let Ok(reading) = result else {
            return false;
        };
        list.others.extend(reading.worktrees);
        list.reading += 1;
        self.sidebar && list.worktrees
    }

    pub(super) fn file_list_command(&mut self, command: Command) -> Option<Update> {
        match command {
            Command::AllFiles | Command::FileTree | Command::AllWorktrees => {
                let list = &mut self.auxiliary.files;
                match command {
                    Command::AllFiles => list.all = !list.all,
                    Command::FileTree => list.flat = !list.flat,
                    _ => list.worktrees = !list.worktrees,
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
    fn a_file_can_be_chosen_before_anything_is_read() {
        let mut app = App::new("/demo", 100, 14);
        let found = |generation| Found {
            version: crate::domain::WorkspaceVersion {
                generation,
                ..Default::default()
            },
            root: PathBuf::from("/demo"),
            checked: true,
            files: vec![
                (PathBuf::from("src/new.rs"), ChangeKind::Added),
                (PathBuf::from("src/old.rs"), ChangeKind::Deleted),
            ],
        };
        // The list of another read comes too late.
        assert!(!app.found(found(app.repository_version.generation + 1)));
        assert!(app.found(found(app.repository_version.generation)));
        assert_eq!(app.file_rows().len(), 3);
        app.choose_file_row(0).unwrap();
        assert_eq!(app.file_rows().len(), 1);
        app.choose_file_row(0).unwrap();
        app.choose_file_row(2).unwrap();
        let target = app.auxiliary.files.target.as_ref().unwrap();
        assert_eq!(target.path, PathBuf::from("src/old.rs"));
        assert!(!app.command_available(Command::ReviewAcceptHunk));
        assert!(!app.command_available(Command::Send));
        app.scan(RepositoryRequest::Refresh).unwrap();
        assert_eq!(
            app.action_reason(Command::Send),
            Some("The files are still being read")
        );
        // A failure takes the list away.
        app.scanned(Err(io::ErrorKind::Other.into()));
        assert!(app.file_rows().is_empty());
    }

    #[test]
    fn folders_come_first_and_single_folders_share_a_row() {
        let paths = [
            "README.md",
            "src/app/mod.rs",
            "src/app/ui/list.rs",
            "tests/a/b/deep.rs",
        ];
        let mut items: Vec<Item<'_>> = paths.iter().map(|path| (Path::new(*path), None)).collect();
        items.sort_unstable_by_key(|item| item.0);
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
