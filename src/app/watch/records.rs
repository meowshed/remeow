// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Git writes its records for many reasons. Only a new commit, another branch or
//! other staged content changes what a review shows.

use std::{
    io,
    sync::{Arc, mpsc},
    thread,
};

use super::Signal;
use crate::vcs::{Workspace, git::GitBackend};

pub(super) struct Records {
    // The worker ends when the last watch owner drops this sender. Hints
    // coalesce, because a rebase writes the records hundreds of times.
    pub(super) hint: mpsc::SyncSender<()>,
}

impl Records {
    pub(super) fn start(
        workspace: Workspace,
        receive: Arc<impl Fn(Signal) + Send + Sync + 'static>,
    ) -> io::Result<Self> {
        let mut known = GitBackend.records(&workspace)?;
        let (hint, pending) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("remeow-watch-records".into())
            .spawn(move || {
                while pending.recv().is_ok() {
                    let signal = match GitBackend.records(&workspace) {
                        Ok(current) if current == known => Signal::Lists { restart: false },
                        Ok(current) => {
                            known = current;
                            Signal::Records
                        }
                        Err(_) => Signal::Unknown { restart: false },
                    };
                    receive(signal);
                }
            })?;
        Ok(Self { hint })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcs::{BackendChoice, discover_workspace_with};
    use std::{fs, path::Path, process::Command, time::Duration};

    fn git(root: &Path, args: &[&str]) {
        let output = Command::new("git")
            .current_dir(root)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
    }

    #[test]
    fn only_another_commit_branch_or_index_changes_the_records() {
        let area = tempfile::tempdir().unwrap();
        let root = area.path().join("worktree");
        fs::create_dir(&root).unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        fs::write(root.join("a.txt"), "first").unwrap();
        let workspace = discover_workspace_with(&root, Some(&root), BackendChoice::Auto).unwrap();
        let (tx, rx) = mpsc::channel();
        let send = Arc::new(move |signal| drop(tx.send(signal)));
        let records = Records::start(workspace, send).unwrap();
        let after = |args: &[&str]| {
            git(&root, args);
            records.hint.send(()).unwrap();
            rx.recv_timeout(Duration::from_secs(10)).unwrap()
        };
        assert!(matches!(after(&["add", "."]), Signal::Records));
        assert!(matches!(after(&["commit", "-qm", "one"]), Signal::Records));
        for same in [
            &["branch", "side"][..],
            &["worktree", "add", "-q", "../other", "side"],
            &["update-index", "--force-write-index"],
            &["pack-refs", "--all"],
        ] {
            assert!(matches!(after(same), Signal::Lists { .. }), "{same:?}");
        }
        assert!(matches!(after(&["switch", "-qc", "next"]), Signal::Records));
    }
}
