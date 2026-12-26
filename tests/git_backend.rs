// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use std::{
    ffi::OsString,
    fs,
    os::unix::{
        ffi::OsStringExt,
        fs::{PermissionsExt, symlink},
    },
    path::{Path, PathBuf},
    process::{Command, Output},
};

use remeow::vcs::{
    Change, ChangeKind, Comparison, Content, FileMode, Unavailable, VcsBackend, display_path,
    git::GitBackend,
};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

struct Repo {
    dir: TempDir,
}

impl Repo {
    fn new(format: &str) -> Self {
        let repo = Self {
            dir: TempDir::new().unwrap(),
        };
        repo.git(&["init", "--initial-branch=main", "--object-format", format]);
        repo
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn command(&self, args: &[&str]) -> Output {
        let mut command = Command::new("git");
        for (name, _) in std::env::vars_os() {
            if name.as_encoded_bytes().starts_with(b"GIT_") {
                command.env_remove(name);
            }
        }
        command
            .current_dir(self.root())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args([
                "-c",
                "user.name=Remeow Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .output()
            .unwrap()
    }

    fn git(&self, args: &[&str]) -> String {
        let result = self.command(args);
        assert!(
            result.status.success(),
            "Git {args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout)
            .unwrap()
            .trim_end()
            .to_owned()
    }

    fn write(&self, path: impl AsRef<Path>, content: impl AsRef<[u8]>) {
        let path = self.root().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn commit_all(&self, message: &str) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "-m", message]);
    }

    fn compare(&self) -> Comparison {
        let git = GitBackend;
        let workspace = git.discover(self.root()).unwrap().unwrap();
        let base = git.resolve_base(&workspace, "HEAD").unwrap();
        git.compare(&workspace, &base, &CancellationToken::new())
            .unwrap()
    }
}

fn change(comparison: &Comparison, path: impl AsRef<Path>) -> &Change {
    comparison
        .changes
        .iter()
        .find(|file| file.path == path.as_ref())
        .unwrap_or_else(|| panic!("missing change for {:?}", path.as_ref()))
}

fn text(version: &Content) -> &[u8] {
    match version {
        Content::Text(bytes) => bytes,
        other => panic!("expected text, got {other:?}"),
    }
}

#[test]
fn read_scan_exposes_index_only_changes_and_never_runs_filters() {
    let repo = Repo::new("sha1");
    repo.write(".gitignore", "cache/\n");
    repo.write(".gitattributes", "*.filtered filter=fixture\n");
    repo.write("index-only", "base\n");
    repo.write("both.filtered", "before\n");
    repo.commit_all("base");
    repo.write("index-only", "staged\n");
    repo.write("both.filtered", "index\n");
    repo.git(&["add", "index-only", "both.filtered"]);
    repo.write("index-only", "base\n");
    repo.write("both.filtered", b"worktree\r\n");
    repo.write("cache/private", "ignored\n");
    let raw = PathBuf::from(OsString::from_vec(b"untracked\n\xff".to_vec()));
    assert_eq!(display_path(&raw), "untracked\\n\\xff");
    let unusual = if cfg!(target_os = "linux") {
        raw
    } else {
        PathBuf::from("untracked\nname")
    };
    repo.write(&unusual, "new\n");
    repo.git(&["config", "filter.fixture.clean", "touch filter-ran; cat"]);

    let index = fs::read(repo.root().join(".git/index")).unwrap();
    let refs = repo.git(&["show-ref"]);
    let comparison = repo.compare();
    assert_eq!(fs::read(repo.root().join(".git/index")).unwrap(), index);
    assert_eq!(repo.git(&["show-ref"]), refs);
    assert!(!repo.root().join("filter-ran").exists());
    assert_eq!(
        fs::read(repo.root().join("both.filtered")).unwrap(),
        b"worktree\r\n"
    );

    let only = change(&comparison, "index-only");
    assert_eq!(only.kind, ChangeKind::IndexOnly);
    assert!(only.provenance.staged && only.provenance.unstaged);
    assert_eq!(text(&only.index.as_ref().unwrap().content), b"staged\n");
    let both = change(&comparison, "both.filtered");
    assert_eq!(both.kind, ChangeKind::Modified);
    assert!(both.provenance.staged && both.provenance.unstaged);
    assert_eq!(
        text(&both.working.as_ref().unwrap().content),
        b"worktree\r\n"
    );
    assert!(change(&comparison, &unusual).provenance.untracked);
    assert!(
        comparison
            .ignored
            .iter()
            .any(|path| path.starts_with("cache"))
    );
    assert!(
        !comparison
            .changes
            .iter()
            .any(|file| file.path.starts_with("cache"))
    );
}

#[test]
fn a_pinned_base_survives_branch_movement_and_linked_worktrees_are_distinct() {
    let repo = Repo::new("sha1");
    repo.write("data/one", "before\n");
    repo.commit_all("base");
    let git = GitBackend;
    let primary = git.discover(&repo.root().join("data")).unwrap().unwrap();
    let base = git.resolve_base(&primary, "main").unwrap();
    repo.write("data/one", "after\n");
    repo.commit_all("advance main");

    let extra = TempDir::new().unwrap();
    let linked_path = extra.path().join("linked\nworktree");
    repo.git(&[
        "worktree",
        "add",
        "-b",
        "linked",
        linked_path.to_str().unwrap(),
        "HEAD",
    ]);
    let linked = git.discover(&linked_path).unwrap().unwrap();
    assert_ne!(linked.id, primary.id);
    assert!(
        git.workspaces(&primary)
            .unwrap()
            .iter()
            .any(|item| item.root == linked.root)
    );

    let comparison = git
        .compare(&primary, &base, &CancellationToken::new())
        .unwrap();
    assert_ne!(comparison.head, base.revision);
    assert_eq!(comparison.base, base);
    let historical = git
        .read_revision_file(
            &primary,
            base.revision.as_ref().unwrap(),
            Path::new("data/one"),
        )
        .unwrap()
        .unwrap();
    assert_eq!(text(&historical.content), b"before\n");
    assert_eq!(
        text(
            &change(&comparison, "data/one")
                .base
                .as_ref()
                .unwrap()
                .content
        ),
        b"before\n"
    );
    fs::write(linked_path.join("data/one"), "in linked\n").unwrap();
    let linked_base = git.resolve_base(&linked, "HEAD").unwrap();
    let linked_comparison = git
        .compare(&linked, &linked_base, &CancellationToken::new())
        .unwrap();
    assert_eq!(
        text(
            &change(&linked_comparison, "data/one")
                .working
                .as_ref()
                .unwrap()
                .content
        ),
        b"in linked\n"
    );
    assert_eq!(fs::read(repo.root().join("data/one")).unwrap(), b"after\n");
}

#[test]
fn nested_repositories_have_independent_detection_and_are_not_traversed() {
    let repo = Repo::new("sha1");
    repo.write("outer", "outer\n");
    repo.commit_all("outer");
    let nested = repo.root().join("nested");
    repo.git(&["init", "nested"]);
    repo.write("nested/child", "inside nested workspace\n");
    let git = GitBackend;
    let outer = git.discover(repo.root()).unwrap().unwrap();
    let inner = git.discover(&nested).unwrap().unwrap();
    assert_eq!(inner.root, nested.canonicalize().unwrap());
    assert_ne!(outer.id, inner.id);
    let comparison = repo.compare();
    assert!(
        !comparison
            .changes
            .iter()
            .any(|change| change.path == Path::new("nested/child"))
    );
}

#[test]
fn repeated_git_blob_preserves_each_path_mode_and_live_bytes() {
    let repo = Repo::new("sha1");
    repo.write("a-regular", "target");
    repo.write("b-executable", "target");
    fs::set_permissions(
        repo.root().join("b-executable"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    symlink("target", repo.root().join("c-symlink")).unwrap();
    repo.commit_all("shared blob");
    repo.write("a-regular", "edited");
    repo.write("b-executable", "edited");
    fs::remove_file(repo.root().join("c-symlink")).unwrap();

    let comparison = repo.compare();
    for (name, mode) in [
        ("a-regular", FileMode::Regular),
        ("b-executable", FileMode::Executable),
    ] {
        let changed = change(&comparison, name);
        let before = changed.base.as_ref().unwrap();
        let after = changed.working.as_ref().unwrap();
        assert_eq!(before.mode, Some(mode));
        assert_eq!(after.mode, Some(mode));
        assert!(matches!(&before.content, Content::Text(bytes) if bytes.as_ref() == b"target"));
        assert!(matches!(&after.content, Content::Text(bytes) if bytes.as_ref() == b"edited"));
    }
    let link = change(&comparison, "c-symlink");
    assert_eq!(
        link.base.as_ref().unwrap().content,
        Content::Symlink("target".into())
    );
    assert!(link.working.is_none());
}

#[test]
fn reads_renames_modes_links_and_bounded_binary_content() {
    let repo = Repo::new("sha1");
    repo.write("rename-me", "unique\n");
    repo.write("delete-me", "delete\n");
    repo.write("executable", "mode only\n");
    repo.write("nested/child", "tracked\n");
    repo.commit_all("base");
    repo.git(&["mv", "rename-me", "renamed"]);
    fs::remove_file(repo.root().join("delete-me")).unwrap();
    fs::set_permissions(
        repo.root().join("executable"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    repo.write("binary", [0, 0xff]);
    repo.write("large", vec![0; 1024 * 1024 + 1]);
    symlink("executable", repo.root().join("link")).unwrap();

    let outside = TempDir::new().unwrap();
    fs::write(outside.path().join("child"), "outside the workspace").unwrap();
    fs::rename(repo.root().join("nested"), repo.root().join("moved")).unwrap();
    symlink(outside.path(), repo.root().join("nested")).unwrap();

    let oid = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("160000,{oid},gitlink"),
    ]);
    let comparison = repo.compare();
    let renamed = change(&comparison, "renamed");
    assert_eq!(renamed.kind, ChangeKind::Renamed);
    assert_eq!(
        renamed.renamed_from.as_deref(),
        Some(Path::new("rename-me"))
    );
    assert_eq!(change(&comparison, "delete-me").kind, ChangeKind::Deleted);
    assert_eq!(
        change(&comparison, "executable")
            .working
            .as_ref()
            .unwrap()
            .mode,
        Some(FileMode::Executable)
    );
    assert!(matches!(
        change(&comparison, "binary")
            .working
            .as_ref()
            .unwrap()
            .content,
        Content::Binary(_)
    ));
    assert!(matches!(
        change(&comparison, "large")
            .working
            .as_ref()
            .unwrap()
            .content,
        Content::Oversized { .. }
    ));
    assert_eq!(
        change(&comparison, "link")
            .working
            .as_ref()
            .unwrap()
            .content,
        Content::Symlink("executable".into())
    );
    assert_eq!(
        change(&comparison, "nested/child")
            .working
            .as_ref()
            .unwrap()
            .content,
        Content::Unavailable(Unavailable::Obstructed)
    );
    assert_eq!(
        change(&comparison, "gitlink")
            .index
            .as_ref()
            .unwrap()
            .content,
        Content::Gitlink {
            object_id: Some(oid)
        }
    );
}

#[test]
fn labels_index_conflicts_and_sparse_files() {
    let repo = Repo::new("sha1");
    repo.write("in/one", "first\n");
    repo.write("other/two", "outside cone\n");
    repo.commit_all("base");
    repo.git(&["switch", "-c", "side"]);
    repo.write("in/one", "on side\n");
    repo.commit_all("side");
    repo.git(&["switch", "main"]);
    repo.write("in/one", "on main\n");
    repo.commit_all("main");
    assert!(!repo.command(&["merge", "side"]).status.success());
    assert_eq!(change(&repo.compare(), "in/one").kind, ChangeKind::Conflict);
    repo.git(&["merge", "--abort"]);
    repo.git(&["sparse-checkout", "set", "in"]);
    let sparse = repo.compare();
    assert_eq!(
        change(&sparse, "other/two")
            .working
            .as_ref()
            .unwrap()
            .content,
        Content::Unavailable(Unavailable::Sparse)
    );
}

#[test]
fn empty_and_sha256_git_worktrees_have_explicit_compare_endpoints() {
    let repo = Repo::new("sha256");
    repo.write("new", "one\n");
    let unborn = repo.compare();
    assert!(unborn.base.revision.is_none());
    assert!(unborn.head.is_none());
    assert!(change(&unborn, "new").provenance.untracked);
    repo.commit_all("first");
    let initialized = repo.compare();
    assert_eq!(initialized.base.revision.unwrap().id.len(), 64);
    assert!(initialized.changes.is_empty());
}

#[test]
fn worktree_preview_rejects_reserved_and_expanded_branch_names() {
    let area = tempfile::tempdir().unwrap();
    let repo = Repo::new("sha1");
    repo.write("base.txt", "original\n");
    repo.commit_all("base");
    repo.git(&["switch", "-c", "previous-branch"]);
    repo.git(&["switch", "main"]);

    let backend = GitBackend;
    let source = backend.discover(repo.root()).unwrap().unwrap();
    let before = backend.workspaces(&source).unwrap();
    let target = area.path().join("checkout");
    for branch in ["HEAD", "@{-1}"] {
        assert!(
            backend
                .preview_worktree(&source, &target, branch, "HEAD")
                .is_err(),
            "preview accepted an invalid literal branch name {branch}"
        );
    }
    assert!(!target.exists());
    assert_eq!(backend.workspaces(&source).unwrap(), before);
}

#[test]
fn worktree_creation_pins_its_commit_and_rejects_branch_or_path_collisions() {
    let area = tempfile::tempdir().unwrap();
    let repo = Repo::new("sha1");
    repo.write("base.txt", "original\n");
    repo.commit_all("base");
    let backend = GitBackend;
    let source = backend.discover(repo.root()).unwrap().unwrap();
    let target = area.path().join("checkout with spaces");
    let occupied = area.path().join("already present");
    fs::create_dir(&occupied).unwrap();
    assert!(
        backend
            .preview_worktree(&source, &occupied, "topic/preview", "HEAD")
            .is_err()
    );
    assert!(
        backend
            .preview_worktree(&source, &target, "main", "HEAD")
            .is_err()
    );
    assert!(
        backend
            .preview_worktree(&source, &target, "not a valid branch", "HEAD")
            .is_err()
    );
    let plan = backend
        .preview_worktree(&source, &target, "topic/approved", "HEAD")
        .unwrap();
    let base = repo.git(&["rev-parse", "HEAD"]);
    assert!(!target.exists());
    repo.write("base.txt", "moved head\n");
    repo.commit_all("later commit");
    repo.write("staged.txt", "staged fixture\n");
    repo.git(&["add", "staged.txt"]);
    let index = repo.git(&["diff", "--cached", "--raw"]);
    let created = backend.create_worktree(&plan).unwrap();
    assert_eq!(
        fs::read(created.root.join("base.txt")).unwrap(),
        b"original\n"
    );
    assert_eq!(
        backend
            .resolve_base(&created, "HEAD")
            .unwrap()
            .revision
            .unwrap()
            .id,
        base
    );
    assert_eq!(repo.git(&["diff", "--cached", "--raw"]), index);
    assert!(backend.create_worktree(&plan).is_err());
    let worktrees = backend.workspaces(&source).unwrap();
    assert_eq!(
        worktrees
            .iter()
            .filter(|entry| entry.root == created.root)
            .count(),
        1
    );
}

#[test]
fn historical_commit_ranges_use_immutable_endpoints_and_leave_disk_and_index_intact() {
    use remeow::vcs::git::HistoricalSelection;
    let repo = Repo::new("sha1");
    repo.write("source.rs", "old\n");
    repo.commit_all("root");
    let root = repo.git(&["rev-parse", "HEAD"]);
    repo.write("source.rs", "new\n");
    repo.commit_all("change");
    let changed = repo.git(&["rev-parse", "HEAD"]);
    repo.write("unrelated.txt", "committed\n");
    repo.commit_all("another commit");
    repo.write("unrelated.txt", "staged\n");
    repo.git(&["add", "unrelated.txt"]);
    repo.write("source.rs", "working\n");
    repo.write("untracked.txt", "untracked\n");
    let status = repo.git(&["status", "--porcelain=v1"]);
    let index = repo.git(&["ls-files", "--stage"]);
    let git = GitBackend;
    let workspace = git.discover(repo.root()).unwrap().unwrap();
    let token = CancellationToken::new();
    let compare = |selection| git.historical(&workspace, &selection, &token);
    let selected = compare(HistoricalSelection::Commit {
        revision: changed.clone(),
        parent: 1,
    })
    .unwrap();
    assert_eq!(selected.base.revision.as_ref().unwrap().id, root);
    assert_eq!(selected.target.as_ref().unwrap().id, changed);
    assert!(selected.historical());
    assert_eq!(selected.changes.len(), 1);
    let file = &selected.changes[0];
    assert_eq!(file.path, PathBuf::from("source.rs"));
    assert_eq!(text(&file.base.as_ref().unwrap().content), b"old\n");
    assert_eq!(text(&file.working.as_ref().unwrap().content), b"new\n");
    assert!(file.index.is_none());
    assert!(!file.provenance.staged && !file.provenance.unstaged);
    let initial = compare(HistoricalSelection::Commit {
        revision: root.clone(),
        parent: 1,
    })
    .unwrap();
    assert!(initial.base.revision.is_none());
    assert_eq!(initial.changes[0].kind, ChangeKind::Added);
    let range = compare(HistoricalSelection::Range {
        base: root.clone(),
        target: changed.clone(),
        merge_base: true,
    })
    .unwrap();
    assert_eq!(range.changes, selected.changes);
    let tree = repo.git(&["rev-parse", &format!("{changed}^{{tree}}")]);
    let merge = repo.git(&[
        "commit-tree",
        &tree,
        "-p",
        &root,
        "-p",
        &changed,
        "-m",
        "merge",
    ]);
    let merge_parent_two = compare(HistoricalSelection::Commit {
        revision: merge.clone(),
        parent: 2,
    })
    .unwrap();
    assert!(merge_parent_two.changes.is_empty());
    assert!(
        compare(HistoricalSelection::Commit {
            revision: merge,
            parent: 3
        })
        .is_err()
    );
    let disconnected = repo.git(&["commit-tree", &tree, "-m", "disconnected"]);
    assert!(
        compare(HistoricalSelection::Range {
            base: root,
            target: disconnected,
            merge_base: true
        })
        .is_err()
    );
    assert!(
        compare(HistoricalSelection::Commit {
            revision: "missing-commit".into(),
            parent: 1
        })
        .is_err()
    );
    assert_eq!(repo.git(&["status", "--porcelain=v1"]), status);
    assert_eq!(repo.git(&["ls-files", "--stage"]), index);
    assert_eq!(
        fs::read(repo.root().join("source.rs")).unwrap(),
        b"working\n"
    );
}

#[test]
fn unchanged_files_are_skipped_only_when_nothing_can_differ() {
    let repo = Repo::new("sha1");
    repo.write(".gitattributes", "*.rot filter=rot\n*.crlf text eol=crlf\n");
    repo.git(&["config", "filter.rot.clean", "tr a-z b-za"]);
    for name in [
        "plain",
        "touched",
        "same-size",
        "mode",
        "assumed",
        "old-time",
    ] {
        repo.write(name, "base\n");
    }
    repo.write("secret.rot", "base\n");
    repo.write("lines.crlf", "base\r\n");
    repo.commit_all("base");
    // Later than every file, so that the times in the index can be trusted.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    repo.git(&["update-index", "--refresh", "--really-refresh"]);
    repo.git(&["update-index", "--assume-unchanged", "assumed"]);

    let time = fs::metadata(repo.root().join("old-time"))
        .unwrap()
        .modified()
        .unwrap();
    repo.write("touched", "base\n");
    repo.write("same-size", "edit\n");
    repo.write("assumed", "edit\n");
    repo.write("old-time", "edit\n");
    // The size and the modification time say nothing here.
    let file = fs::File::options()
        .write(true)
        .open(repo.root().join("old-time"))
        .unwrap();
    file.set_modified(time).unwrap();
    fs::set_permissions(repo.root().join("mode"), fs::Permissions::from_mode(0o755)).unwrap();

    let comparison = repo.compare();
    let names: Vec<_> = comparison
        .changes
        .iter()
        .map(|file| file.path.to_str().unwrap())
        .collect();
    // A converted file differs in its raw bytes although Git calls it clean.
    assert_eq!(
        names,
        [
            "assumed",
            "lines.crlf",
            "mode",
            "old-time",
            "same-size",
            "secret.rot"
        ]
    );
}

#[test]
fn an_unchanged_file_is_not_read() {
    let repo = Repo::new("sha1");
    let noise: Vec<u8> = (0_u32..4000)
        .map(|n| b'a' + (blake3::hash(&n.to_le_bytes()).as_bytes()[0] % 26))
        .collect();
    repo.write("same", &noise);
    repo.commit_all("base");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    repo.write("other", "new\n");
    repo.git(&["add", "other"]);
    // Git still knows the size of the object, but nobody can read all of it.
    let id = repo.git(&["rev-parse", "HEAD:same"]);
    let id = id.trim();
    let object = repo
        .root()
        .join(".git/objects")
        .join(&id[..2])
        .join(&id[2..]);
    let bytes = fs::read(&object).unwrap();
    fs::remove_file(&object).unwrap();
    fs::write(&object, &bytes[..bytes.len() / 2]).unwrap();
    let comparison = repo.compare();
    assert_eq!(comparison.changes.len(), 1);
    assert_eq!(comparison.changes[0].path, Path::new("other"));
}
