// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{path::PathBuf, sync::Arc};

use anyhow::{Context, Result, bail, ensure};
use tokio_util::sync::CancellationToken;

use super::{File, Hunk, Side};
use crate::{
    store::{DEFAULT_SESSION, ReviewState, Store},
    vcs::{
        Change, ChangeKind, Content, FileMode, FileVersion, Provenance, Revision, VcsBackend,
        Workspace, checkpoint,
        git::{
            GitBackend, IndexSource, apply_stage, check_stage_attributes, stage_patch, stage_source,
        },
        snapshot::SnapshotFile,
    },
};

const FILE_BYTES: u64 = 1024 * 1024;
const LINE_BUDGET: usize = 140_000;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Plan {
    workspace: Workspace,
    pub path: PathBuf,
    mark: String,
    head: Option<Revision>,
    expected: IndexSource,
    working: SnapshotFile,
    patch: Vec<u8>,
    pub preview: String,
    pub partly_staged: bool,
}

impl Plan {
    pub fn apply(&self, cancel: &CancellationToken) -> Result<()> {
        ensure!(!cancel.is_cancelled(), "Staging cancelled");
        verify_acceptance(&self.workspace, &self.mark)?;
        ensure!(
            GitBackend.resolve_base(&self.workspace, "HEAD")?.revision == self.head,
            "HEAD changed after the staging preview; refresh and select the hunk again"
        );
        let SnapshotFile::Regular { bytes, .. } = &self.working else {
            bail!("The reviewed file is no longer a regular file");
        };
        check_stage_attributes(&self.workspace, &self.path, bytes)?;
        ensure!(
            stage_source(&self.workspace, &self.path)? == self.expected,
            "Index changed after the staging preview; refresh and select the hunk again"
        );
        ensure!(
            checkpoint::observe_file(&self.workspace, &self.path, FILE_BYTES)? == self.working,
            "Source changed after the staging preview; review the new bytes first"
        );
        ensure!(!cancel.is_cancelled(), "Staging cancelled");
        apply_stage(&self.workspace, &self.patch)
    }
}

pub(crate) fn prepare(
    workspace: &Workspace,
    file: &File,
    hunk: usize,
    mark: String,
    cancel: &CancellationToken,
) -> Result<Plan> {
    ensure!(workspace.is_git(), "This workspace has no Git index");
    ensure!(
        file.kind == ChangeKind::Modified
            && file.renamed_from.is_none()
            && !file.provenance.incomplete,
        "Staging supports existing regular text files with complete observations"
    );
    let accepted = file.hunks.get(hunk).context("Select an accepted hunk")?;
    verify_acceptance(workspace, &mark)?;
    let head = GitBackend.resolve_base(workspace, "HEAD")?.revision;
    let expected = stage_source(workspace, &file.path)?;
    let working = checkpoint::observe_file(workspace, &file.path, FILE_BYTES)?;
    let SnapshotFile::Regular { permissions, bytes } = &working else {
        bail!("The reviewed file is no longer a regular file");
    };
    check_stage_attributes(workspace, &file.path, bytes)?;
    let Content::Text(index_bytes) = &expected.version.content else {
        bail!("The index source is not text")
    };
    ensure!(
        !index_bytes.is_empty(),
        "An empty index entry may be intent-to-add; use Git to stage it"
    );
    ensure!(
        file.source_text(Side::Current)
            .is_some_and(|text| text.as_bytes() == bytes.as_ref()),
        "Source changed since this hunk was accepted; refresh review first"
    );
    let mode = if permissions & 0o100 != 0 {
        FileMode::Executable
    } else {
        FileMode::Regular
    };
    ensure!(
        expected.version.mode == Some(mode),
        "The index and working copy have different file modes"
    );
    ensure!(bytes != index_bytes, "The file content is already staged");

    let index_view = File::build(
        &Change {
            path: file.path.clone(),
            renamed_from: None,
            kind: ChangeKind::Modified,
            base: Some(expected.version.clone()),
            index: None,
            working: Some(FileVersion {
                mode: Some(mode),
                content: Content::Text(Arc::clone(bytes)),
            }),
            provenance: Provenance::default(),
        },
        LINE_BUDGET,
    );
    let mut candidates = index_view
        .hunks
        .iter()
        .filter(|candidate| changes(&index_view, candidate).eq(changes(file, accepted)));
    let matched = candidates.next().context(
        "No exact index hunk matches this acceptance; inspect existing staged or overlapping edits",
    )?;
    ensure!(
        candidates.next().is_none(),
        "Index hunk identity is ambiguous"
    );
    let left = index_view
        .source_offsets(Side::Base, &matched.base)
        .context("Missing index preimage")?;
    let right = index_view
        .source_offsets(Side::Current, &matched.current)
        .context("Missing reviewed postimage")?;
    let mut staged = index_bytes.to_vec();
    staged.splice(left, bytes[right].iter().copied());
    ensure!(
        staged.as_slice() != index_bytes.as_ref(),
        "The selected text is already staged"
    );
    ensure!(!cancel.is_cancelled(), "Staging cancelled");
    let (patch, preview) = stage_patch(&file.path, &expected, &staged)?;
    let partly_staged = file.provenance.staged
        || head
            .as_ref()
            .map(|head| GitBackend.read_revision_file(workspace, head, &file.path))
            .transpose()?
            .flatten()
            .as_ref()
            != Some(&expected.version);
    Ok(Plan {
        workspace: workspace.clone(),
        path: file.path.clone(),
        mark,
        head,
        expected,
        working,
        patch,
        preview,
        partly_staged,
    })
}

fn changes<'a>(file: &'a File, hunk: &'a Hunk) -> impl Iterator<Item = (u8, u32, &'a str)> {
    let mut current = hunk.current.start;
    hunk.lines.iter().filter_map(move |line| {
        let start = current;
        current += u32::from(line.current.is_some());
        match (line.base, line.current) {
            (Some(_), None) => Some((b'-', start, file.text(*line))),
            (None, Some(_)) => Some((b'+', start, file.text(*line))),
            _ => None,
        }
    })
}

fn verify_acceptance(workspace: &Workspace, mark: &str) -> Result<()> {
    let store = Store::existing(workspace)?.context("Accept the hunk before staging")?;
    let session = store
        .session(DEFAULT_SESSION)?
        .context("Accept the hunk before staging")?;
    ensure!(
        session
            .state
            .marks
            .iter()
            .any(|entry| entry.hunk_id == mark && entry.state == ReviewState::Accepted),
        "The hunk is no longer accepted"
    );
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{fs, path::Path, process::Command};

    use super::*;
    use crate::{review::Review, store::ReviewMark};

    pub(crate) struct Fixture {
        area: tempfile::TempDir,
        pub(crate) workspace: Workspace,
    }

    pub(crate) const BEFORE: &str = "one\n2\n3\n4\n5\n6\n7\n8\n9\nlast\n";

    impl Fixture {
        pub(crate) fn new() -> Self {
            let area = tempfile::tempdir().unwrap();
            let root = area.path().canonicalize().unwrap();
            git(&root, &["init", "--quiet", "--template="]);
            git(&root, &["config", "core.autocrlf", "false"]);
            fs::write(root.join("a.txt"), BEFORE).unwrap();
            git(&root, &["add", "."]);
            git(&root, &["commit", "--quiet", "-m", "base"]);
            let workspace = GitBackend.discover(&root).unwrap().unwrap();
            let fixture = Self { area, workspace };
            fixture.write(&BEFORE.replace("one", "ONE").replace("last", "LAST"));
            fixture.accept(true);
            fixture
        }

        pub(crate) fn write(&self, text: &str) {
            fs::write(self.workspace.root.join("a.txt"), text).unwrap();
        }

        pub(crate) fn git(&self, args: &[&str]) -> String {
            git(&self.workspace.root, args)
        }

        fn accept(&self, accepted: bool) {
            let base = GitBackend.resolve_base(&self.workspace, "HEAD").unwrap();
            let mut store = Store::open(&self.workspace).unwrap();
            store
                .edit_default(&base, |session| {
                    session.state.marks.clear();
                    session.state.marks.extend(accepted.then(|| ReviewMark {
                        hunk_id: "first".into(),
                        state: ReviewState::Accepted,
                    }));
                    Ok(())
                })
                .unwrap();
        }

        pub(crate) fn file(&self) -> File {
            let cancel = CancellationToken::new();
            let base = GitBackend.resolve_base(&self.workspace, "HEAD").unwrap();
            let comparison = GitBackend.compare(&self.workspace, &base, &cancel).unwrap();
            let review = Review::build(&comparison, Default::default(), &cancel).unwrap();
            let mut files = review.files.into_iter();
            let file = files.find(|file| file.path == Path::new("a.txt"));
            Arc::into_inner(file.unwrap()).unwrap()
        }

        fn plan(&self, file: &File) -> Result<Plan> {
            prepare(
                &self.workspace,
                file,
                0,
                "first".into(),
                &CancellationToken::new(),
            )
        }

        fn index(&self) -> String {
            self.git(&["show", ":a.txt"])
        }
    }

    pub(crate) fn git(root: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    pub(crate) fn refused(result: Result<impl std::fmt::Debug>, reason: &str) {
        let error = result.unwrap_err().to_string();
        assert!(error.contains(reason), "{error}");
    }

    #[test]
    fn only_the_accepted_hunk_goes_to_the_index() {
        let fixture = Fixture::new();
        let plan = fixture.plan(&fixture.file()).unwrap();
        assert!(!plan.partly_staged);
        assert_eq!(fixture.index(), BEFORE, "a preview changes nothing");
        plan.apply(&CancellationToken::new()).unwrap();
        assert_eq!(fixture.index(), BEFORE.replace("one", "ONE"));
        let working = fs::read_to_string(fixture.workspace.root.join("a.txt")).unwrap();
        assert!(working.contains("LAST"));
        assert!(fixture.area.path().exists());
    }

    #[test]
    fn nothing_is_staged_when_something_changed_after_the_preview() {
        type Change = fn(&Fixture);
        let changes: [(&str, Change); 5] = [
            ("no longer accepted", |fixture| fixture.accept(false)),
            ("HEAD changed", |fixture| {
                fixture.git(&["commit", "--quiet", "--allow-empty", "-m", "other"]);
            }),
            ("Index changed", |fixture| {
                fixture.git(&["add", "a.txt"]);
            }),
            ("Source changed", |fixture| fixture.write("other\n")),
            ("without Git content transformations", |fixture| {
                fs::write(
                    fixture.workspace.root.join(".gitattributes"),
                    "a.txt text\n",
                )
                .unwrap();
            }),
        ];
        for (reason, change) in changes {
            let fixture = Fixture::new();
            let plan = fixture.plan(&fixture.file()).unwrap();
            change(&fixture);
            let before = fixture.index();
            refused(plan.apply(&CancellationToken::new()), reason);
            assert_eq!(fixture.index(), before, "{reason}");
        }
        let fixture = Fixture::new();
        let plan = fixture.plan(&fixture.file()).unwrap();
        let cancel = CancellationToken::new();
        cancel.cancel();
        refused(plan.apply(&cancel), "cancelled");
        assert_eq!(fixture.index(), BEFORE);
    }

    #[test]
    fn a_preview_is_refused_when_the_index_cannot_take_the_hunk() {
        let fixture = Fixture::new();
        let file = fixture.file();
        fixture.write("other\n");
        refused(fixture.plan(&file), "Source changed since");

        let fixture = Fixture::new();
        let file = fixture.file();
        fixture.git(&["add", "a.txt"]);
        refused(fixture.plan(&file), "already staged");

        // Another edit of the same lines is in the index.
        let fixture = Fixture::new();
        let file = fixture.file();
        let reviewed = fs::read_to_string(fixture.workspace.root.join("a.txt")).unwrap();
        fixture.write(&BEFORE.replace("one", "Other"));
        fixture.git(&["add", "a.txt"]);
        fixture.write(&reviewed);
        refused(fixture.plan(&file), "No exact index hunk");

        let fixture = Fixture::new();
        fixture.git(&["config", "core.autocrlf", "true"]);
        refused(fixture.plan(&fixture.file()), "core.autocrlf");
        // `input` would only change CRLF, and this file has none.
        fixture.git(&["config", "core.autocrlf", "input"]);
        let plan = fixture.plan(&fixture.file()).unwrap();
        plan.apply(&CancellationToken::new()).unwrap();
        assert_eq!(fixture.index(), BEFORE.replace("one", "ONE"));
        let fixture = Fixture::new();
        fixture.write(&BEFORE.replace("one\n", "ONE\r\n"));
        fixture.git(&["config", "core.autocrlf", "input"]);
        refused(fixture.plan(&fixture.file()), "a file with CRLF");

        let fixture = Fixture::new();
        let mut file = fixture.file();
        file.kind = ChangeKind::Added;
        refused(fixture.plan(&file), "existing regular text files");
    }
}
