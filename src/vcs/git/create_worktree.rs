// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
};

use super::{
    GitBackend,
    plumbing::{checked, line, run},
};
use crate::vcs::{Baseline, VcsBackend, Workspace, display_path};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorktreePlan {
    source: Workspace,
    pub path: PathBuf,
    pub branch: String,
    pub base: Baseline,
}

impl WorktreePlan {
    pub(crate) fn source(&self) -> &Workspace {
        &self.source
    }
}

impl GitBackend {
    pub fn preview_worktree(
        &self,
        source: &Workspace,
        destination: &Path,
        branch: &str,
        base: &str,
    ) -> io::Result<WorktreePlan> {
        self.verify_workspace(source)?;
        let base = self.resolve_base(source, base)?;
        if base.revision.is_none() {
            return Err(io::Error::other("a worktree needs a base commit"));
        }
        let destination = source.root.join(destination);
        let name = destination
            .file_name()
            .ok_or_else(|| io::Error::other("choose a new worktree directory"))?;
        let parent = destination
            .parent()
            .ok_or_else(|| io::Error::other("worktree needs a parent directory"))?;
        let path = parent.canonicalize()?.join(name);
        let plan = WorktreePlan {
            source: source.clone(),
            path,
            branch: branch.into(),
            base,
        };
        self.check_worktree_destination(&plan)?;
        Ok(plan)
    }

    pub fn create_worktree(&self, plan: &WorktreePlan) -> io::Result<Workspace> {
        self.verify_workspace(&plan.source)?;
        self.check_worktree_destination(plan)?;
        let revision = plan
            .base
            .revision
            .as_ref()
            .ok_or_else(|| io::Error::other("a worktree needs a base commit"))?;
        checked(run(
            &plan.source.root,
            [
                OsStr::new("worktree"),
                OsStr::new("add"),
                OsStr::new("--no-track"),
                OsStr::new("-b"),
                OsStr::new(&plan.branch),
                OsStr::new("--"),
                plan.path.as_os_str(),
                OsStr::new(&revision.id),
            ],
        )?)?;
        let workspace = self.discover(&plan.path)?.ok_or_else(|| {
            io::Error::other("Git created the checkout but its worktree is unavailable")
        })?;
        if workspace.root != plan.path
            || self.common_dir(&workspace)? != self.common_dir(&plan.source)?
        {
            return Err(io::Error::other(
                "Git returned an unexpected worktree identity",
            ));
        }
        Ok(workspace)
    }

    fn check_worktree_destination(&self, plan: &WorktreePlan) -> io::Result<()> {
        let parent = plan
            .path
            .parent()
            .ok_or_else(|| io::Error::other("worktree needs a parent directory"))?;
        if !parent.is_dir() || parent.canonicalize()? != parent {
            return Err(io::Error::other(
                "the destination parent changed; preview the worktree again",
            ));
        }
        if plan.path.starts_with(self.common_dir(&plan.source)?) {
            return Err(io::Error::other(
                "choose a worktree path outside the Git data directory",
            ));
        }
        match fs::symlink_metadata(&plan.path) {
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("worktree path already exists: {}", display_path(&plan.path)),
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        if self
            .workspaces(&plan.source)?
            .iter()
            .any(|workspace| workspace.root == plan.path)
        {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Git already has a worktree registration for this path",
            ));
        }
        if plan.branch.is_empty() || plan.branch.starts_with('-') || plan.branch.len() > 255 {
            return Err(io::Error::other("enter a valid new Git branch"));
        }
        let validated = checked(run(
            &plan.source.root,
            ["check-ref-format", "--branch", plan.branch.as_str()],
        )?)?;
        if line(&validated) != plan.branch.as_bytes() {
            return Err(io::Error::other("enter a literal Git branch name"));
        }
        let reference = format!("refs/heads/{}", plan.branch);
        let exists = run(
            &plan.source.root,
            ["show-ref", "--verify", "--quiet", reference.as_str()],
        )?;
        match exists.status.code() {
            Some(0) => Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Git branch already exists",
            )),
            Some(1) => Ok(()),
            _ => checked(exists).map(|_| ()),
        }
    }
}
