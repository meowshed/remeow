// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Hierarchy navigation modeled on the owner's meow.yarn.nvim workflow.

use std::{collections::VecDeque, io};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{
    App, Modal, Pane, Update,
    composer::Composer,
    language::Origin,
    search::{Hit, Location, Preview, Work},
};
use crate::{
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    domain::{Ticket, WorkspaceVersion},
    lsp::{
        self,
        hierarchy::{Direction, Item, ResultSet, Site},
    },
};

const MAX_NODES: usize = 512;
const MAX_DEPTH: usize = 8;
const EXPAND_DEPTH: usize = 3;
const EXPAND_LIMIT: usize = 32;
const HISTORY_LIMIT: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct RequestId {
    epoch: u64,
    node: Option<usize>,
}

pub(crate) enum Children {
    Unloaded,
    Loading,
    Loaded(Vec<usize>),
    Failed(String),
}

pub(crate) struct Node {
    pub item: Item,
    pub parent: Option<usize>,
    pub depth: usize,
    pub children: Children,
    pub expanded: bool,
    pub cycle: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) enum Sort {
    #[default]
    Server,
    Name,
    File,
}
impl Sort {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Server => "LSP order",
            Self::Name => "name",
            Self::File => "file",
        }
    }
    fn next(self) -> Self {
        match self {
            Self::Server => Self::Name,
            Self::Name => Self::File,
            Self::File => Self::Server,
        }
    }
}

pub(crate) struct Tree {
    pub direction: Direction,
    pub nodes: Vec<Node>,
    roots: Vec<usize>,
    pub selected: Option<usize>,
    pub marked: Vec<usize>,
    pub filter: String,
    pub filter_editor: Composer,
    pub filtering: bool,
    filter_before: String,
    filter_selected_before: Option<usize>,
    pub sort: Sort,
    pub notice: Option<String>,
    pub partial: bool,
    pub site_index: usize,
    pub preview_offset: isize,
    prepare: bool,
    queue: VecDeque<usize>,
    auto_remaining: usize,
}

impl Tree {
    fn new(direction: Direction) -> Self {
        Self {
            direction,
            nodes: Vec::new(),
            roots: Vec::new(),
            selected: None,
            marked: Vec::new(),
            filter: String::new(),
            filter_editor: Composer::default(),
            filtering: false,
            filter_before: String::new(),
            filter_selected_before: None,
            sort: Sort::default(),
            notice: None,
            partial: false,
            site_index: 0,
            preview_offset: 0,
            prepare: true,
            queue: VecDeque::new(),
            auto_remaining: 0,
        }
    }

    fn insert(&mut self, item: Item, parent: Option<usize>) -> Option<usize> {
        if self.nodes.len() >= MAX_NODES {
            self.partial = true;
            return None;
        }
        let depth = parent.map_or(0, |id| self.nodes[id].depth + 1);
        let mut ancestor = parent;
        let mut cycle = false;
        while let Some(id) = ancestor {
            if self.nodes[id].item.key == item.key {
                cycle = true;
                break;
            }
            ancestor = self.nodes[id].parent;
        }
        let id = self.nodes.len();
        self.nodes.push(Node {
            item,
            parent,
            depth,
            children: if cycle || depth >= MAX_DEPTH {
                Children::Loaded(Vec::new())
            } else {
                Children::Unloaded
            },
            expanded: false,
            cycle,
        });
        Some(id)
    }

    fn insert_items(&mut self, items: Vec<Item>, parent: Option<usize>) -> Vec<usize> {
        let mut ids: Vec<usize> = Vec::new();
        for item in items {
            if let Some(id) = ids
                .iter()
                .copied()
                .find(|&id| self.nodes[id].item.key == item.key)
            {
                let stored = &mut self.nodes[id].item;
                stored.call_count = stored.call_count.max(item.call_count);
                for site in item.call_sites {
                    if !stored.call_sites.contains(&site) {
                        stored.call_sites.push(site);
                    }
                }
                stored.call_count = stored.call_count.max(stored.call_sites.len());
            } else if let Some(id) = self.insert(item, parent) {
                ids.push(id);
            }
        }
        ids
    }

    fn queue_node(&mut self, id: usize) {
        let node = &mut self.nodes[id];
        if node.cycle || node.depth >= MAX_DEPTH {
            return;
        }
        node.expanded = true;
        if matches!(node.children, Children::Unloaded | Children::Failed(_))
            && !self.queue.contains(&id)
        {
            self.queue.push_back(id);
        }
    }

    fn sorted(&self, ids: &[usize]) -> Vec<usize> {
        let mut rows = ids.to_vec();
        match self.sort {
            Sort::Server => {}
            Sort::Name => rows.sort_by(|&a, &b| {
                self.nodes[a]
                    .item
                    .name
                    .to_lowercase()
                    .cmp(&self.nodes[b].item.name.to_lowercase())
                    .then(a.cmp(&b))
            }),
            Sort::File => rows.sort_by(|&a, &b| {
                self.nodes[a]
                    .item
                    .path_label
                    .cmp(&self.nodes[b].item.path_label)
                    .then(a.cmp(&b))
            }),
        }
        rows
    }

    pub(crate) fn rows(&self) -> Vec<usize> {
        let query = self.filter.to_lowercase();
        let mut rows = Vec::new();
        fn append(tree: &Tree, id: usize, query: &str, rows: &mut Vec<usize>) -> bool {
            let node = &tree.nodes[id];
            let start = rows.len();
            rows.push(id);
            let mut matching_child = false;
            if (node.expanded || !query.is_empty())
                && let Children::Loaded(children) = &node.children
            {
                for child in tree.sorted(children) {
                    matching_child |= append(tree, child, query, rows);
                }
            }
            let matches = query.is_empty()
                || matching_child
                || node.item.name.to_lowercase().contains(query)
                || node.item.path_label.to_lowercase().contains(query)
                || node.item.detail.to_lowercase().contains(query);
            if !matches {
                rows.truncate(start);
            }
            matches
        }
        for id in self.sorted(&self.roots) {
            append(self, id, &query, &mut rows);
        }
        rows
    }

    pub(crate) fn root_label(&self) -> String {
        match self.roots.as_slice() {
            [] => String::new(),
            [id] => self.nodes[*id].item.name.clone(),
            roots => format!("{} roots", roots.len()),
        }
    }

    fn normalize(&mut self) {
        let visible = self.rows();
        if self.selected.is_none_or(|id| !visible.contains(&id)) {
            let mut ancestor = self.selected;
            while let Some(id) = ancestor {
                if visible.contains(&id) {
                    break;
                }
                ancestor = self.nodes[id].parent;
            }
            self.selected = ancestor.or_else(|| visible.first().copied());
            self.site_index = 0;
            self.preview_offset = 0;
        }
    }

    fn move_by(&mut self, delta: isize) {
        let rows = self.rows();
        let index = self
            .selected
            .and_then(|selected| rows.iter().position(|id| *id == selected))
            .unwrap_or_default();
        self.selected = rows
            .get(
                index
                    .saturating_add_signed(delta)
                    .min(rows.len().saturating_sub(1)),
            )
            .copied();
        self.site_index = 0;
        self.preview_offset = 0;
        self.notice = None;
    }

    pub(crate) fn sites(&self, id: usize) -> Vec<&Site> {
        let item = &self.nodes[id].item;
        let mut sites = Vec::new();
        if self.direction == Direction::Callers {
            sites.extend(&item.call_sites);
            sites.extend(item.definition.iter());
        } else {
            sites.extend(item.definition.iter());
            sites.extend(&item.call_sites);
        }
        sites
    }

    pub(crate) fn site(&self) -> Option<&Site> {
        let id = self.selected?;
        self.sites(id).get(self.site_index).copied()
    }

    fn clear_loading(&mut self) {
        self.queue.clear();
        self.auto_remaining = 0;
        for node in &mut self.nodes {
            if matches!(node.children, Children::Loading) {
                node.children = Children::Unloaded;
            }
        }
    }

    fn expand_all(&mut self) {
        self.auto_remaining = EXPAND_LIMIT;
        for id in 0..self.nodes.len() {
            if self.nodes[id].depth < EXPAND_DEPTH {
                self.queue_node(id);
            }
        }
    }
}

pub(crate) struct Session {
    pub(super) client: u64,
    pub(super) document: lsp::Document,
    pub(super) origin: Origin,
    pub tree: Tree,
    pub history: Vec<Tree>,
    pending: Option<RequestId>,
}

#[derive(Default)]
pub(crate) struct State {
    pub session: Option<Session>,
    pub open: bool,
    epoch: u64,
    pub preview: Option<io::Result<Preview>>,
    pub preview_ticket: Option<Ticket>,
}

impl State {
    pub(super) fn start(
        &mut self,
        client: u64,
        document: lsp::Document,
        origin: Origin,
        direction: Direction,
    ) {
        self.epoch += 1;
        self.open = true;
        self.session = Some(Session {
            client,
            document,
            origin,
            tree: Tree::new(direction),
            history: Vec::new(),
            pending: None,
        });
        self.clear_preview();
    }

    fn clear_preview(&mut self) {
        self.preview = None;
        self.preview_ticket = None;
    }

    pub(super) fn valid(&self, id: RequestId, version: WorkspaceVersion) -> bool {
        self.open
            && self.epoch == id.epoch
            && self.session.as_ref().is_some_and(|session| {
                session.pending == Some(id) && session.origin.version == version
            })
    }

    pub(super) fn next(&mut self) -> Option<(RequestId, lsp::Action, Option<Box<Item>>)> {
        if !self.open {
            return None;
        }
        let session = self.session.as_mut()?;
        if session.pending.is_some() {
            return None;
        }
        let tree = &mut session.tree;
        let (node, action, item) = if tree.prepare {
            tree.prepare = false;
            (None, lsp::Action::HierarchyPrepare(tree.direction), None)
        } else {
            let id = loop {
                let Some(id) = tree.queue.pop_front() else {
                    tree.auto_remaining = 0;
                    return None;
                };
                if matches!(
                    tree.nodes[id].children,
                    Children::Unloaded | Children::Failed(_)
                ) {
                    break id;
                }
            };
            if tree.auto_remaining > 0 {
                tree.auto_remaining -= 1;
                if tree.auto_remaining == 0 {
                    tree.queue.clear();
                    tree.partial = true;
                }
            }
            tree.nodes[id].children = Children::Loading;
            (
                Some(id),
                lsp::Action::HierarchyChildren(tree.direction),
                Some(Box::new(tree.nodes[id].item.clone())),
            )
        };
        let id = RequestId {
            epoch: self.epoch,
            node,
        };
        session.pending = Some(id);
        Some((id, action, item))
    }

    pub(super) fn invalidate(&mut self, id: RequestId, message: &str) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if session.pending != Some(id) {
            return;
        }
        session.pending = None;
        if let Some(node) = id.node {
            session.tree.nodes[node].children = Children::Failed(message.into());
        } else {
            session.tree.notice = Some(message.into());
        }
        session.tree.queue.clear();
        session.tree.auto_remaining = 0;
        self.clear_preview();
    }

    fn accept(&mut self, id: RequestId, result: io::Result<lsp::Answer>) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if session.pending != Some(id) {
            return;
        }
        session.pending = None;
        let tree = &mut session.tree;
        let previous_selection = tree.selected;
        let result = result.and_then(|answer| match answer {
            lsp::Answer::Hierarchy(result) => Ok(result),
            _ => Err(io::Error::other("Unexpected hierarchy reply")),
        });
        match result {
            Ok(ResultSet { items, partial }) => {
                tree.partial |= partial;
                let children = tree.insert_items(items, id.node);
                if let Some(parent) = id.node {
                    tree.nodes[parent].children = Children::Loaded(children.clone());
                    if tree.auto_remaining > 0 {
                        for child in children {
                            if tree.nodes[child].depth < EXPAND_DEPTH {
                                tree.queue_node(child);
                            }
                        }
                    }
                } else {
                    tree.roots = children;
                    tree.selected = tree.roots.first().copied();
                    if let Some(id) = tree.selected {
                        tree.queue_node(id);
                    } else {
                        tree.notice = Some("No hierarchy roots at the caret".into());
                    }
                }
            }
            Err(error) => {
                if let Some(node) = id.node {
                    tree.nodes[node].children = Children::Failed(error.to_string());
                } else {
                    tree.notice = Some(error.to_string());
                }
                tree.auto_remaining = 0;
                tree.queue.clear();
            }
        }
        tree.normalize();
        if tree.selected != previous_selection {
            self.clear_preview();
        }
    }

    fn cancel(&mut self) {
        self.epoch += 1;
        if let Some(session) = &mut self.session {
            if session
                .pending
                .is_some_and(|pending| pending.node.is_none())
                && session.tree.nodes.is_empty()
            {
                session.tree.prepare = true;
            }
            session.pending = None;
            session.tree.clear_loading();
        }
        self.clear_preview();
    }

    fn reroot(&mut self, direction: Direction) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let Some(mut item) = session
            .tree
            .selected
            .map(|id| session.tree.nodes[id].item.clone())
        else {
            return;
        };
        item.call_sites.clear();
        item.call_count = 0;
        self.cancel();
        let session = self.session.as_mut().expect("existing hierarchy session");
        let mut tree = Tree::new(direction);
        tree.prepare = false;
        let id = tree.insert(item, None).expect("new root fits");
        tree.roots = vec![id];
        tree.selected = Some(id);
        tree.queue_node(id);
        let previous = std::mem::replace(&mut session.tree, tree);
        session.history.push(previous);
        if session.history.len() > HISTORY_LIMIT {
            session.history.remove(0);
        }
    }

    fn back(&mut self) {
        if self
            .session
            .as_ref()
            .is_none_or(|session| session.history.is_empty())
        {
            return;
        }
        self.cancel();
        let session = self.session.as_mut().expect("existing hierarchy session");
        session.tree = session.history.pop().expect("nonempty history");
    }
}

fn hit(site: &Site, label: &str) -> Option<Hit> {
    Some(Hit {
        location: Location::Live {
            path: site.native_path()?,
            line: Some(site.line),
            byte: site.byte,
            identity: Some(blake3::Hash::from_bytes(site.identity)),
        },
        snippet: label.to_owned(),
    })
}

impl App {
    pub(super) fn hierarchy_available(&self, command: Command) -> Option<bool> {
        if matches!(self.modal, Some(Modal::Hierarchy)) {
            return Some(matches!(
                command,
                Command::Help
                    | Command::Quit
                    | Command::Close
                    | Command::Cancel
                    | Command::Choose
                    | Command::ReviewUp
                    | Command::ReviewDown
                    | Command::ReviewFirst
                    | Command::ReviewLast
                    | Command::ReviewHalfUp
                    | Command::ReviewHalfDown
                    | Command::CaretLeft
                    | Command::CaretRight
                    | Command::Compare
                    | Command::HierarchyRow
                    | Command::HierarchyMark
                    | Command::HierarchyQuickfix
                    | Command::HierarchySort
                    | Command::HierarchyFilter
                    | Command::HierarchyBack
                    | Command::HierarchySuper
                    | Command::HierarchySub
                    | Command::HierarchySite
                    | Command::HierarchyYank
                    | Command::HierarchyExpandAll
                    | Command::ReviewGapAll
                    | Command::HierarchyCollapseAll
                    | Command::HierarchyContext
            ));
        }
        match command {
            Command::HierarchyCallers
            | Command::HierarchyCallees
            | Command::HierarchySupertypes
            | Command::HierarchySubtypes => Some(
                !self.historical()
                    && self.repository.is_some()
                    && matches!(self.focus, Pane::Main | Pane::Context)
                    && self.source_line_in(self.focus).is_some()
                    && (self.modal.is_none() || matches!(self.modal, Some(Modal::Prompt(_)))),
            ),
            Command::HierarchyLast => Some(
                self.hierarchy.session.is_some()
                    && (self.modal.is_none() || matches!(self.modal, Some(Modal::Prompt(_)))),
            ),
            _ => None,
        }
    }

    pub(super) fn hierarchy_update(&mut self) -> Update {
        if let Some((id, action, item)) = self.hierarchy.next() {
            return self.queue_hierarchy(id, action, item);
        }
        if self.hierarchy.open
            && self
                .hierarchy
                .session
                .as_ref()
                .is_some_and(|session| session.tree.site().is_some())
            && self.hierarchy.preview.is_none()
            && self.hierarchy.preview_ticket.is_none()
        {
            return Update::Search(Work::Preview);
        }
        Update::Redraw
    }

    pub(super) fn hierarchy_reply(
        &mut self,
        id: RequestId,
        result: io::Result<lsp::Answer>,
    ) -> Update {
        self.hierarchy.accept(id, result);
        self.hierarchy_update()
    }

    pub(super) fn hierarchy_paste(&mut self, value: &str) -> Option<Update> {
        let session = self.hierarchy.session.as_mut()?;
        if !matches!(self.modal, Some(Modal::Hierarchy)) || !session.tree.filtering {
            return None;
        }
        let previous = session.tree.selected;
        session
            .tree
            .filter_editor
            .paste_single(&mut session.tree.filter, value, 256);
        session.tree.normalize();
        if session.tree.selected != previous {
            self.hierarchy.clear_preview();
        }
        Some(self.hierarchy_update())
    }

    pub(super) fn hierarchy_key(&mut self, key: KeyEvent) -> Option<Update> {
        if !matches!(self.modal, Some(Modal::Hierarchy)) {
            return None;
        }
        let tree = &mut self.hierarchy.session.as_mut()?.tree;
        if tree.filtering {
            let previous = tree.selected;
            match key.code {
                KeyCode::Enter => tree.filtering = false,
                KeyCode::Esc => {
                    tree.filtering = false;
                    tree.filter = std::mem::take(&mut tree.filter_before);
                    tree.selected = tree.filter_selected_before;
                    tree.normalize();
                }
                _ => {
                    if tree.filter_editor.edit_single(&mut tree.filter, key, 256) {
                        tree.normalize();
                    } else {
                        return None;
                    }
                }
            }
            if tree.selected != previous {
                self.hierarchy.clear_preview();
            }
            return Some(self.hierarchy_update());
        }
        let command = match (key.code, key.modifiers) {
            (KeyCode::Char(' '), KeyModifiers::NONE) => Command::HierarchyMark,
            (KeyCode::Backspace, _) => Command::HierarchyBack,
            (KeyCode::Char('/'), KeyModifiers::NONE) => Command::HierarchyFilter,
            (KeyCode::Char('s'), KeyModifiers::NONE) => Command::HierarchySort,
            (KeyCode::Char('K'), _) => Command::HierarchySuper,
            (KeyCode::Char('J'), _) => Command::HierarchySub,
            (KeyCode::Char('o'), KeyModifiers::NONE) => Command::HierarchySite,
            (KeyCode::Char('y'), KeyModifiers::NONE) => Command::HierarchyYank,
            (KeyCode::Char('q'), KeyModifiers::CONTROL) => Command::HierarchyQuickfix,
            (KeyCode::Char('v'), KeyModifiers::CONTROL) => Command::HierarchyContext,
            _ => return None,
        };
        Some(self.invoke(Invocation::plain(command)))
    }

    fn close_hierarchy(&mut self) {
        self.hierarchy.cancel();
        self.hierarchy.open = false;
        self.modal = None;
    }

    pub(super) fn hierarchy_action(&mut self, action: &Invocation) -> Option<Update> {
        let direction = match action.command {
            Command::HierarchyCallers => Some(Direction::Callers),
            Command::HierarchyCallees => Some(Direction::Callees),
            Command::HierarchySupertypes => Some(Direction::Supertypes),
            Command::HierarchySubtypes => Some(Direction::Subtypes),
            _ => None,
        };
        if let Some(direction) = direction {
            return Some(self.begin_hierarchy(direction));
        }
        if action.command == Command::HierarchyLast {
            if self.hierarchy.session.as_ref().is_none_or(|session| {
                session.origin.version != self.repository_version
                    || !self.language_client_ids().any(|id| id == session.client)
            }) {
                self.explore.notice =
                    Some("Hierarchy source or server changed; open a new hierarchy".into());
                self.modal = None;
                return Some(Update::Redraw);
            }
            self.hierarchy.open = true;
            if let Some(session) = &mut self.hierarchy.session {
                for id in 0..session.tree.nodes.len() {
                    if session.tree.nodes[id].expanded
                        && matches!(session.tree.nodes[id].children, Children::Unloaded)
                    {
                        session.tree.queue_node(id);
                    }
                }
            }
            self.modal = Some(Modal::Hierarchy);
            return Some(self.hierarchy_update());
        }
        if !matches!(self.modal, Some(Modal::Hierarchy)) {
            return None;
        }
        let session = self.hierarchy.session.as_mut()?;
        let tree = &mut session.tree;
        let mut preview_changed = false;
        match action.command {
            Command::Close => {
                self.close_hierarchy();
                return Some(Update::Redraw);
            }
            Command::Cancel => {
                if !tree.marked.is_empty() {
                    tree.marked.clear();
                } else if !tree.filter.is_empty() {
                    tree.filter.clear();
                    tree.normalize();
                    preview_changed = true;
                } else {
                    self.close_hierarchy();
                    return Some(Update::Redraw);
                }
            }
            Command::ReviewUp
            | Command::ReviewDown
            | Command::ReviewFirst
            | Command::ReviewLast => {
                let delta = match action.command {
                    Command::ReviewUp => -1,
                    Command::ReviewDown => 1,
                    Command::ReviewFirst => isize::MIN,
                    _ => isize::MAX,
                };
                tree.move_by(delta);
                preview_changed = true;
            }
            Command::ReviewHalfUp | Command::ReviewHalfDown => {
                tree.preview_offset = tree.preview_offset.saturating_add(
                    if action.command == Command::ReviewHalfUp {
                        -6
                    } else {
                        6
                    },
                );
            }
            Command::HierarchyRow => {
                if let Argument::Number(id) = action.argument
                    && tree.rows().contains(&id)
                {
                    tree.selected = Some(id);
                    tree.site_index = 0;
                    tree.preview_offset = 0;
                    preview_changed = true;
                }
            }
            Command::Compare | Command::CaretRight | Command::CaretLeft => {
                if let Some(id) = tree.selected {
                    if action.command == Command::CaretLeft
                        || action.command == Command::Compare && tree.nodes[id].expanded
                    {
                        if tree.nodes[id].expanded {
                            tree.nodes[id].expanded = false;
                        } else if let Some(parent) = tree.nodes[id].parent {
                            tree.selected = Some(parent);
                            tree.site_index = 0;
                            preview_changed = true;
                        }
                    } else {
                        tree.queue_node(id);
                    }
                }
            }
            Command::HierarchyExpandAll | Command::ReviewGapAll => tree.expand_all(),
            Command::HierarchyCollapseAll => {
                tree.auto_remaining = 0;
                tree.queue.clear();
                for node in &mut tree.nodes {
                    node.expanded = false;
                }
                tree.normalize();
                preview_changed = true;
            }
            Command::HierarchyMark => {
                if let Some(id) = tree.selected {
                    if let Some(index) = tree.marked.iter().position(|marked| *marked == id) {
                        tree.marked.remove(index);
                    } else {
                        tree.marked.push(id);
                    }
                    tree.move_by(1);
                    preview_changed = true;
                }
            }
            Command::HierarchySort => tree.sort = tree.sort.next(),
            Command::HierarchyFilter => {
                tree.filter_before = tree.filter.clone();
                tree.filter_selected_before = tree.selected;
                tree.filtering = true;
                tree.filter_editor = Composer::default();
            }
            Command::HierarchySuper | Command::HierarchySub => {
                let direction = if action.command == Command::HierarchySuper {
                    tree.direction.super_direction()
                } else {
                    tree.direction.sub_direction()
                };
                self.hierarchy.reroot(direction);
                return Some(self.hierarchy_update());
            }
            Command::HierarchyBack => {
                self.hierarchy.back();
                return Some(self.hierarchy_update());
            }
            Command::HierarchySite => {
                if let Some(id) = tree.selected {
                    let count = tree.sites(id).len();
                    if count > 0 {
                        tree.site_index = (tree.site_index + 1) % count;
                        tree.preview_offset = 0;
                        preview_changed = true;
                    }
                }
            }
            Command::HierarchyYank => {
                let label = tree.site().map(Site::label).or_else(|| {
                    let item = &tree.nodes[tree.selected?].item;
                    let uri = item.raw.get("uri")?.as_str()?;
                    let line = item
                        .raw
                        .pointer("/selectionRange/start/line")?
                        .as_u64()?
                        .checked_add(1)?;
                    Some(format!("{uri}:{line}"))
                });
                return Some(label.map_or(Update::Unchanged, Update::Yank));
            }
            Command::Choose | Command::HierarchyContext | Command::HierarchyQuickfix => {
                let ids = if tree.marked.is_empty() || action.command == Command::HierarchyContext {
                    tree.selected.into_iter().collect::<Vec<_>>()
                } else {
                    tree.marked.clone()
                };
                let mut hits = Vec::new();
                for id in &ids {
                    let sites = tree.sites(*id);
                    let index = if Some(*id) == tree.selected {
                        tree.site_index
                    } else {
                        0
                    };
                    if let Some(site) = sites.get(index)
                        && let Some(hit) = hit(site, &tree.nodes[*id].item.name)
                    {
                        if !hits
                            .iter()
                            .any(|prior: &Hit| prior.location.identity() == hit.location.identity())
                        {
                            hits.push(hit);
                        }
                    }
                }
                if hits.is_empty() {
                    tree.notice = Some("No verified workspace source for selection".into());
                    return Some(Update::Redraw);
                }
                self.close_hierarchy();
                return Some(
                    if action.command == Command::HierarchyQuickfix || hits.len() > 1 {
                        self.install_quickfix(hits, 0)
                    } else {
                        self.open_search_hit(
                            hits.remove(0),
                            action.command == Command::HierarchyContext,
                        )
                    },
                );
            }
            _ => return None,
        }
        if preview_changed {
            self.hierarchy.clear_preview();
        }
        Some(self.hierarchy_update())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str, name: &str) -> Item {
        Item {
            key: key.into(),
            name: name.into(),
            detail: String::new(),
            path_label: "src/file.rs".into(),
            kind: 12,
            raw: serde_json::Value::Null,
            definition: None,
            call_sites: Vec::new(),
            call_count: 0,
        }
    }

    #[test]
    fn expanding_recursive_items_terminates_and_filter_retains_ancestors() {
        let mut tree = Tree::new(Direction::Callers);
        let root = tree.insert(item("root", "root"), None).unwrap();
        tree.roots = vec![root];
        let children = tree.insert_items(
            vec![item("b", "beta"), item("a", "alpha"), item("root", "root")],
            Some(root),
        );
        tree.nodes[root].children = Children::Loaded(children.clone());
        tree.nodes[root].expanded = true;
        assert!(tree.nodes[children[2]].cycle);
        tree.queue_node(children[2]);
        assert!(tree.queue.is_empty());
        tree.selected = Some(children[0]);
        tree.sort = Sort::Name;
        assert_eq!(tree.rows()[1], children[1]);
        assert_eq!(tree.selected, Some(children[0]));
        tree.nodes[root].expanded = false;
        tree.filter = "alpha".into();
        assert_eq!(tree.rows(), vec![root, children[1]]);
        tree.normalize();
        assert_eq!(tree.selected, Some(root));
    }
}
