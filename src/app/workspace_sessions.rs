// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::{
    App, HitMap, Modal, RepositoryRequest, Update,
    worktree_navigation::{Bookmark, History, git_backend_name},
};
use crate::{
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    domain::Ticket,
    store::{Store, WorkspaceSessionEntry, decode_path},
    vcs::{BackendId, Workspace, WorkspaceId, display_path, display_text},
};

const MEMBER_LIMIT: usize = 32;

#[derive(Debug, Eq, PartialEq)]
pub enum Dialog {
    Tree {
        selected: usize,
    },
    Sessions {
        selected: usize,
        entries: Vec<WorkspaceSessionEntry>,
    },
}

#[derive(Default)]
pub(crate) struct State {
    pub ticket: Option<Ticket>,
    pub notice: Option<String>,
    entry: Option<WorkspaceSessionEntry>,
    manifest: Manifest,
    pub(super) pending: Option<Loaded>,
    pub(super) detached: bool,
    pub(super) attaching: bool,
}

#[derive(Default, Deserialize, Serialize)]
pub(crate) struct Manifest {
    members: Vec<Member>,
    history: History,
    active: Option<Vec<u8>>,
    collapsed: BTreeSet<Vec<u8>>,
    tree_open: bool,
}

#[derive(Deserialize, Serialize)]
struct Member {
    root: Vec<u8>,
    identity: Vec<u8>,
    #[serde(default = "git_backend_name")]
    backend: String,
    project: Vec<u8>,
    branch: Option<String>,
    context: String,
    #[serde(skip)]
    unavailable: bool,
}

impl Member {
    fn workspace(&self) -> Result<Workspace> {
        Ok(Workspace {
            id: WorkspaceId {
                backend: BackendId(self.backend.clone()),
                identity: decode_path(self.identity.clone())?.into(),
            },
            root: decode_path(self.root.clone())?.into(),
            script: None,
        })
    }

    fn from_bookmark(saved: &Bookmark) -> Self {
        Self {
            root: saved.root.clone(),
            identity: saved.identity.clone(),
            backend: saved.backend.clone(),
            project: if saved.project.is_empty() {
                saved.root.clone()
            } else {
                saved.project.clone()
            },
            branch: saved.branch.clone(),
            context: saved.context_label.clone(),
            unavailable: false,
        }
    }

    fn label(&self, active: bool, badge: Option<&str>) -> String {
        let marker = if active { "* " } else { "  " };
        let Ok(workspace) = self.workspace() else {
            return format!("{marker}Invalid checkout path");
        };
        let root = path_label(&workspace.root, badge);
        let branch = self
            .branch
            .as_deref()
            .map_or_else(String::new, |branch| format!("{} · ", display_text(branch)));
        let status = if self.unavailable {
            "unavailable · "
        } else {
            ""
        };
        let cache = if self.context.is_empty() {
            String::new()
        } else if active {
            format!(" · {}", display_text(&self.context))
        } else {
            format!(" · last seen {}", display_text(&self.context))
        };
        format!("{marker}{status}{branch}{root}{cache}")
    }
}

#[derive(Clone, Copy)]
enum Node<'a> {
    Group(&'a [u8]),
    Member(usize),
}

impl Manifest {
    fn rows(&self) -> Vec<Node<'_>> {
        let mut groups = BTreeMap::<&[u8], Vec<usize>>::new();
        for (index, member) in self.members.iter().enumerate() {
            groups.entry(&member.project).or_default().push(index);
        }
        let mut rows = Vec::new();
        for (group, members) in groups {
            rows.push(Node::Group(group));
            if !self.collapsed.contains(group) {
                rows.extend(members.into_iter().map(Node::Member));
            }
        }
        rows
    }

    fn target(&mut self) -> Result<Option<Workspace>> {
        ensure!(
            self.members.len() <= MEMBER_LIMIT,
            "saved workspace session has invalid membership"
        );
        for member in &mut self.members {
            member.unavailable = member
                .workspace()
                .ok()
                .is_none_or(|workspace| !workspace.root.is_absolute() || !workspace.root.is_dir());
        }
        let mut order = (0..self.members.len()).collect::<Vec<_>>();
        order.sort_by_key(|&index| {
            let member = &self.members[index];
            (
                self.active.as_ref() != Some(&member.identity),
                self.history
                    .entries
                    .iter()
                    .position(|saved| saved.identity == member.identity)
                    .unwrap_or(usize::MAX),
                index,
            )
        });
        for index in order {
            let member = &mut self.members[index];
            if member.unavailable {
                continue;
            }
            if let Ok(expected) = member.workspace()
                && expected
                    .backend()
                    .discover(&expected.root)
                    .ok()
                    .flatten()
                    .as_ref()
                    == Some(&expected)
            {
                return Ok(Some(expected));
            }
            member.unavailable = true;
        }
        Ok(None)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Work {
    List(Workspace),
    Save {
        origin: Workspace,
        previous: Option<Saved>,
        name: Option<String>,
        manifest: Vec<u8>,
        update: Option<WorkspaceSessionEntry>,
    },
    Resume {
        origin: Workspace,
        previous: Option<Saved>,
        selector: Option<String>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Saved {
    pub(crate) origin: Workspace,
    entry: WorkspaceSessionEntry,
    bytes: Vec<u8>,
}

impl Saved {
    pub(crate) fn save(self) -> Result<()> {
        Store::open(&self.origin)?.save_workspace_session(
            Some(self.entry.id),
            self.entry.name,
            &self.bytes,
        )?;
        Ok(())
    }
}

pub(crate) enum ResultView {
    List(Vec<WorkspaceSessionEntry>),
    Saved(WorkspaceSessionEntry),
    Loaded(Box<Loaded>),
}

pub(crate) struct Loaded {
    entry: WorkspaceSessionEntry,
    pub(super) manifest: Manifest,
    target: Option<Workspace>,
}

impl Work {
    pub(crate) fn run(self) -> Result<ResultView> {
        match self {
            Self::List(origin) => Ok(ResultView::List(
                Store::open(&origin)?.workspace_sessions()?,
            )),
            Self::Save {
                origin,
                previous,
                name,
                manifest,
                update,
            } => {
                if let Some(previous) = previous {
                    previous.save()?;
                }
                let mut store = Store::open(&origin)?;
                let (id, name) = update.map_or((None, name), |entry| (Some(entry.id), entry.name));
                Ok(ResultView::Saved(
                    store.save_workspace_session(id, name, &manifest)?,
                ))
            }
            Self::Resume {
                origin,
                previous,
                selector,
            } => {
                let store = Store::open(&origin)?;
                let entries = store.workspace_sessions()?;
                let entry = if let Some(selector) = selector.as_deref() {
                    if let Some(id) = selector.strip_prefix('#') {
                        entries.iter().find(|entry| entry.id.to_string() == id)
                    } else {
                        entries
                            .iter()
                            .find(|entry| entry.name.as_deref() == Some(selector))
                            .or_else(|| {
                                entries
                                    .iter()
                                    .find(|entry| entry.id.to_string() == selector)
                            })
                    }
                } else {
                    entries.first()
                }
                .context("saved workspace session was not found")?;
                if let Some(previous) = previous {
                    previous.save()?;
                }
                let (entry, state) = store.workspace_session(entry.id)?;
                let mut manifest: Manifest = serde_json::from_slice(&state)?;
                let target = manifest.target()?;
                store.touch_workspace_session(entry.id)?;
                Ok(ResultView::Loaded(Box::new(Loaded {
                    entry,
                    manifest,
                    target,
                })))
            }
        }
    }
}

impl State {
    pub(super) fn visit(&mut self, saved: &Bookmark) {
        let member = Member::from_bookmark(saved);
        if let Some(index) = self
            .manifest
            .members
            .iter()
            .position(|item| item.identity == member.identity)
        {
            self.manifest.members[index] = member;
        } else {
            if self.manifest.members.len() == MEMBER_LIMIT {
                self.notice =
                    Some("Workspace holds 32 worktrees · detach a row to attach another".into());
                return;
            }
            self.manifest.members.push(member);
        }
        self.manifest.active = Some(saved.identity.clone());
    }

    pub(crate) fn seed(&mut self, history: &History) {
        for saved in history.entries.iter().rev() {
            self.visit(saved);
        }
    }

    pub(crate) fn attached_workspaces(&self) -> Vec<Workspace> {
        self.manifest
            .members
            .iter()
            .filter_map(|member| member.workspace().ok())
            .collect()
    }

    pub(super) fn retained(&self) -> Option<Vec<super::worktree_navigation::Bookmark>> {
        self.pending
            .as_ref()
            .map(|loaded| loaded.manifest.history.retained_views(false))
    }
}

impl App {
    pub(super) fn workspace_session_available(&self, command: Command) -> Option<bool> {
        if let Some(Modal::WorkspaceSession(dialog)) = &self.modal {
            let selectable = match dialog {
                Dialog::Tree { .. } => !self.sessions.manifest.rows().is_empty(),
                Dialog::Sessions { entries, .. } => !entries.is_empty(),
            };
            return Some(match command {
                Command::Choose | Command::WorkspaceSessionRow => {
                    selectable && self.sessions.ticket.is_none()
                }
                Command::WorkspaceDetach => self.detachable_member().is_some(),
                Command::ReviewUp
                | Command::ReviewDown
                | Command::ReviewHalfUp
                | Command::ReviewHalfDown
                | Command::Close
                | Command::Help => true,
                _ => false,
            });
        }
        if self.modal.is_some() && !matches!(self.modal, Some(Modal::Prompt(_))) {
            return None;
        }
        let ready = self.navigation.origin().is_some()
            && self.sessions.ticket.is_none()
            && self.sessions.pending.is_none();
        let in_repository = self.repository.as_ref().is_some_and(|view| {
            !view.comparison.workspace.is_directory() && view.comparison.workspace.script.is_none()
        });
        match command {
            Command::WorkspaceTree => Some(in_repository),
            Command::WorkspaceSessions | Command::ResumeWorkspace => Some(ready),
            Command::SaveWorkspace => Some(ready && in_repository),
            Command::WorkspaceAttach => {
                Some(ready && self.sessions.entry.is_some() && in_repository)
            }
            Command::WorkspaceSessionRow | Command::WorkspaceDetach => Some(false),
            _ => None,
        }
    }

    fn detachable_member(&self) -> Option<usize> {
        let Some(Modal::WorkspaceSession(Dialog::Tree { selected })) = &self.modal else {
            return None;
        };
        let Node::Member(index) = *self.sessions.manifest.rows().get(*selected)? else {
            return None;
        };
        let member = &self.sessions.manifest.members[index];
        (self.sessions.detached || self.sessions.manifest.active.as_ref() != Some(&member.identity))
            .then_some(index)
    }

    pub(super) fn workspace_session_action(&mut self, action: &Invocation) -> Option<Update> {
        let command = action.command;
        let argument = match &action.argument {
            Argument::Text(value) => Some(value.trim().to_owned()),
            _ => None,
        };
        if let Some(Modal::WorkspaceSession(dialog)) = &mut self.modal {
            let (selected, count) = match dialog {
                Dialog::Tree { selected } => (selected, self.sessions.manifest.rows().len()),
                Dialog::Sessions { selected, entries } => (selected, entries.len()),
            };
            let step = match command {
                Command::ReviewUp => -1,
                Command::ReviewDown => 1,
                Command::ReviewHalfUp => -5,
                Command::ReviewHalfDown => 5,
                _ => 0,
            };
            if step != 0 {
                *selected = selected
                    .saturating_add_signed(step)
                    .min(count.saturating_sub(1));
                return Some(Update::Redraw);
            }
            if matches!(command, Command::Choose | Command::WorkspaceSessionRow) {
                let row = match action.argument {
                    Argument::Number(number) => number.checked_sub(1)?,
                    _ => *selected,
                };
                if row >= count {
                    return Some(Update::Unchanged);
                }
                *selected = row;
                return Some(self.choose_workspace_row(row));
            }
            if command == Command::WorkspaceDetach {
                let index = self.detachable_member()?;
                let removed = self.sessions.manifest.members.remove(index);
                self.navigation
                    .entries
                    .retain(|view| view.identity != removed.identity);
                if let Some(Modal::WorkspaceSession(Dialog::Tree { selected })) = &mut self.modal {
                    *selected =
                        (*selected).min(self.sessions.manifest.rows().len().saturating_sub(1));
                }
                return Some(Update::Redraw);
            }
        }
        match command {
            Command::WorkspaceTree => {
                self.remember_worktree();
                self.open_workspace_tree();
                Some(Update::Redraw)
            }
            Command::WorkspaceAttach => {
                let Some(path) = argument else {
                    return Some(Update::Unchanged);
                };
                self.modal = None;
                Some(Update::Repository(RepositoryRequest::OpenWorktree(
                    path.into(),
                )))
            }
            Command::SaveWorkspace | Command::ResumeWorkspace | Command::WorkspaceSessions => {
                self.modal = None;
                let origin = self.navigation.origin()?.clone();
                self.remember_worktree();
                let result = match command {
                    Command::WorkspaceSessions => Ok(Work::List(origin)),
                    Command::SaveWorkspace => self.prepare_workspace_save(origin, argument),
                    Command::ResumeWorkspace => self.prepare_workspace_resume(origin, argument),
                    _ => unreachable!(),
                };
                Some(match result {
                    Ok(work) => Update::WorkspaceSession(Box::new(work)),
                    Err(error) => {
                        self.sessions.notice = Some(error.to_string());
                        Update::Redraw
                    }
                })
            }
            _ => None,
        }
    }

    fn choose_workspace_row(&mut self, row: usize) -> Update {
        if let Some(Modal::WorkspaceSession(Dialog::Sessions { entries, .. })) = &self.modal {
            let selector = format!("#{}", entries[row].id);
            let Some(origin) = self.navigation.origin().cloned() else {
                return Update::Unchanged;
            };
            self.modal = None;
            self.remember_worktree();
            return match self.prepare_workspace_resume(origin, Some(selector)) {
                Ok(work) => Update::WorkspaceSession(Box::new(work)),
                Err(error) => {
                    self.sessions.notice = Some(error.to_string());
                    Update::Redraw
                }
            };
        }
        match self.sessions.manifest.rows()[row] {
            Node::Group(group) => {
                let group = group.to_owned();
                if !self.sessions.manifest.collapsed.remove(&group) {
                    self.sessions.manifest.collapsed.insert(group);
                }
                Update::Redraw
            }
            Node::Member(index) => {
                let member = &self.sessions.manifest.members[index];
                if self.sessions.manifest.active.as_ref() == Some(&member.identity) {
                    self.modal = None;
                    return Update::Redraw;
                }
                if member.unavailable {
                    self.sessions.notice =
                        Some("Worktree unavailable · detach it or attach its new path".into());
                    return Update::Redraw;
                }
                match member.workspace() {
                    Ok(workspace) => {
                        self.modal = None;
                        Update::Repository(RepositoryRequest::CreatedWorktree(Box::new(workspace)))
                    }
                    Err(error) => {
                        self.sessions.notice = Some(error.to_string());
                        Update::Redraw
                    }
                }
            }
        }
    }

    fn prepare_workspace_save(&mut self, origin: Workspace, name: Option<String>) -> Result<Work> {
        let bytes = self.workspace_bytes()?;
        let (previous, update) = if name.is_some() {
            (self.saved_workspace_session()?, None)
        } else {
            (None, self.sessions.entry.clone())
        };
        Ok(Work::Save {
            origin,
            previous,
            name,
            manifest: bytes,
            update,
        })
    }

    fn prepare_workspace_resume(
        &mut self,
        origin: Workspace,
        selector: Option<String>,
    ) -> Result<Work> {
        Ok(Work::Resume {
            origin,
            selector,
            previous: self.saved_workspace_session()?,
        })
    }

    fn workspace_bytes(&mut self) -> Result<Vec<u8>> {
        self.sessions.manifest.history = self.navigation.snapshot();
        self.sessions.manifest.tree_open = matches!(
            self.modal,
            Some(Modal::WorkspaceSession(Dialog::Tree { .. }))
        );
        Ok(serde_json::to_vec(&self.sessions.manifest)?)
    }

    pub(crate) fn saved_workspace_session(&mut self) -> Result<Option<Saved>> {
        let Some(entry) = self.sessions.entry.clone() else {
            return Ok(None);
        };
        let origin = self
            .navigation
            .origin()
            .context("missing workspace session registry")?
            .clone();
        Ok(Some(Saved {
            origin,
            entry,
            bytes: self.workspace_bytes()?,
        }))
    }

    pub(crate) fn finished_workspace_session(
        &mut self,
        ticket: Ticket,
        result: std::io::Result<ResultView>,
    ) -> Option<RepositoryRequest> {
        if ticket.workspace.session != self.repository_version.session {
            self.sessions.notice = None;
            return None;
        }
        match result {
            Ok(ResultView::List(entries)) => {
                self.modal = Some(Modal::WorkspaceSession(Dialog::Sessions {
                    selected: 0,
                    entries,
                }));
                self.sessions.notice = None;
            }
            Ok(ResultView::Saved(entry)) => {
                self.sessions.notice = Some(format!("Workspace saved · {}", entry_label(&entry)));
                self.sessions.entry = Some(entry);
            }
            Ok(ResultView::Loaded(loaded)) => {
                if let Some(target) = loaded.target.clone() {
                    self.sessions.pending = Some(*loaded);
                    return Some(RepositoryRequest::ResumeWorkspace(Box::new(target)));
                }
                self.apply_workspace_session(*loaded);
                self.sessions.detached = true;
                self.sessions.notice = Some(
                    "All saved worktrees are unavailable · attach a new path to resume review"
                        .into(),
                );
                self.open_workspace_tree();
            }
            Err(error) => self.sessions.notice = Some(error.to_string()),
        }
        self.hits = HitMap::default();
        None
    }

    pub(super) fn install_workspace_session(&mut self, workspace: &Workspace) -> bool {
        let Some(loaded) = self.sessions.pending.take() else {
            return false;
        };
        if loaded.target.as_ref() != Some(workspace) {
            return false;
        }
        self.apply_workspace_session(loaded);
        true
    }

    fn apply_workspace_session(&mut self, loaded: Loaded) {
        self.sessions.detached = false;
        self.sessions.notice = Some(format!(
            "Workspace resumed · {}",
            entry_label(&loaded.entry)
        ));
        self.sessions.entry = Some(loaded.entry);
        self.sessions.manifest = loaded.manifest;
        self.navigation.apply(&self.sessions.manifest.history);
    }

    pub(super) fn restore_workspace_tree(&mut self) {
        if self.sessions.manifest.tree_open && self.modal.is_none() {
            self.open_workspace_tree();
        }
    }

    fn open_workspace_tree(&mut self) {
        let rows = self.sessions.manifest.rows();
        let selected = rows
            .iter()
            .position(|node| match node {
                Node::Member(index) => {
                    self.sessions.manifest.active.as_ref()
                        == Some(&self.sessions.manifest.members[*index].identity)
                }
                Node::Group(_) => false,
            })
            .unwrap_or_default();
        self.modal = Some(Modal::WorkspaceSession(Dialog::Tree { selected }));
    }

    pub(crate) fn workspace_dialog_rows(
        &self,
        dialog: &Dialog,
    ) -> (String, usize, Vec<String>, Option<&'static str>) {
        match dialog {
            Dialog::Sessions { selected, entries } => (
                "Saved workspaces".into(),
                *selected,
                entries
                    .iter()
                    .enumerate()
                    .map(|(index, entry)| {
                        let label = entry_label(entry);
                        if index == 0 {
                            format!("Resume last · {label}")
                        } else {
                            label
                        }
                    })
                    .collect(),
                None,
            ),
            Dialog::Tree { selected } => {
                let title = self.sessions.entry.as_ref().map_or_else(
                    || "Workspace tree".into(),
                    |entry| format!("Workspace tree · {}", entry_label(entry)),
                );
                let rows = self
                    .sessions
                    .manifest
                    .rows()
                    .into_iter()
                    .map(|row| match row {
                        Node::Group(group) => {
                            let path =
                                PathBuf::from(decode_path(group.to_vec()).unwrap_or_default());
                            let label = if path.file_name().is_some_and(|name| name == ".git") {
                                path.parent().unwrap_or(&path)
                            } else {
                                &path
                            };
                            let sign = if self.sessions.manifest.collapsed.contains(group) {
                                "+"
                            } else {
                                "−"
                            };
                            let workspaces = self
                                .sessions
                                .manifest
                                .members
                                .iter()
                                .filter(|member| member.project == group)
                                .filter_map(|member| member.workspace().ok());
                            let totals = self.live_status.totals(workspaces);
                            format!("{sign} {}", path_label(label, totals.as_deref()))
                        }
                        Node::Member(index) => {
                            let member = &self.sessions.manifest.members[index];
                            let badge = member
                                .workspace()
                                .ok()
                                .and_then(|workspace| self.workspace_badge(&workspace));
                            member.label(
                                !self.sessions.detached
                                    && self.sessions.manifest.active.as_ref()
                                        == Some(&member.identity),
                                badge.as_deref(),
                            )
                        }
                    })
                    .collect();
                (
                    title,
                    *selected,
                    rows,
                    self.detachable_member().map(|_| "Detach selected worktree"),
                )
            }
        }
    }
}

fn entry_label(entry: &WorkspaceSessionEntry) -> String {
    entry.name.as_ref().map_or_else(
        || format!("Workspace #{}", entry.id),
        |name| format!("{} · #{}", display_text(name), entry.id),
    )
}

fn path_label(path: &std::path::Path, badge: Option<&str>) -> String {
    let path_text = display_path(path);
    let badge = badge.map_or_else(String::new, |badge| format!(" · {badge}"));
    path.file_name().map_or_else(
        || format!("{path_text}{badge}"),
        |name| {
            format!(
                "{}{badge} · {path_text}",
                display_path(std::path::Path::new(name))
            )
        },
    )
}
