// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use tokio_util::sync::CancellationToken;

use super::{
    BackendId, Baseline, Capabilities, Change, ChangeKind, Comparison, Content, FileMode,
    FileVersion, Provenance, Revision, Unavailable, VcsBackend, Workspace, WorkspaceId,
    WorkspaceLocation,
    checkpoint::{self, CaptureScope},
    git::{
        self,
        plumbing::{ObjectEntry, Objects, object_id, os_string},
        worktree::WorkingTree,
    },
    snapshot::{CaptureRequest, Manifest},
};

pub(crate) const ID: &str = "jj";
const MAX_PATHS: usize = 100_000;
const COMMIT_TEMPLATE: &str = r#"commit_id ++ "\0" ++ change_id ++ "\0" ++ parents.map(|parent| parent.commit_id()).join(",") ++ "\0""#;
const TREE_TEMPLATE: &str = r#"path.display() ++ "\0" ++ file_type ++ "\0" ++ executable ++ "\0" ++ if(normal_value, normal_value, "") ++ "\0""#;
const WORKSPACE_TEMPLATE: &str =
    r#"name ++ "\0" ++ if(root, root, "") ++ "\0" ++ current_workspace ++ "\0""#;

pub struct JujutsuBackend;

#[derive(Clone)]
struct Commit {
    id: String,
    parents: Vec<String>,
}

enum Entry {
    Object(ObjectEntry),
    Conflict,
}

type Tree = BTreeMap<PathBuf, Entry>;

impl VcsBackend for JujutsuBackend {
    fn id(&self) -> BackendId {
        BackendId(ID.into())
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::Compare
    }

    fn discover(&self, directory: &Path) -> io::Result<Option<Workspace>> {
        let path = directory.canonicalize()?;
        let Some(root) = path
            .ancestors()
            .find(|ancestor| ancestor.join(".jj").is_dir())
        else {
            return Ok(None);
        };
        Ok(Some(Workspace {
            id: WorkspaceId {
                backend: self.id(),
                identity: root.join(".jj").canonicalize()?,
            },
            root: root.to_owned(),
            script: None,
        }))
    }

    fn workspaces(&self, workspace: &Workspace) -> io::Result<Vec<WorkspaceLocation>> {
        self.verify(workspace)?;
        let bytes = read(
            &workspace.root,
            &["workspace", "list", "-T", WORKSPACE_TEMPLATE],
        )?;
        records::<3>(&bytes)?
            .into_iter()
            .filter_map(|[name, path, active]| {
                if path.is_empty() && active != b"true" {
                    return None;
                }
                let root = if active == b"true" {
                    Ok(workspace.root.clone())
                } else {
                    os_string(path).map(PathBuf::from)
                };
                Some(root.and_then(|root| {
                    if !root.is_absolute() {
                        return Err(io::Error::other(
                            "Jujutsu returned a non-absolute workspace root",
                        ));
                    }
                    let available = root.join(".jj").is_dir();
                    Ok(WorkspaceLocation {
                        root,
                        branch: Some(String::from_utf8_lossy(name).into_owned()),
                        locked: false,
                        available,
                    })
                }))
            })
            .collect()
    }

    fn resolve_base(&self, workspace: &Workspace, selector: &str) -> io::Result<Baseline> {
        self.verify(workspace)?;
        if selector == "HEAD" {
            let working_copy = commit(&workspace.root, "@")?;
            let [parent] = working_copy.parents.as_slice() else {
                return Err(io::Error::other(format!(
                    "Jujutsu working copy has {} parents; choose one revision with :base REVSET",
                    working_copy.parents.len()
                )));
            };
            return Ok(Baseline {
                label: "@-".into(),
                revision: Some(revision(parent.clone())),
            });
        }
        let base = commit(&workspace.root, selector)?;
        Ok(Baseline {
            label: selector.into(),
            revision: Some(revision(base.id)),
        })
    }

    fn head_revision(&self, workspace: &Workspace) -> io::Result<Option<Revision>> {
        self.verify(workspace)?;
        Ok(Some(revision(commit(&workspace.root, "@")?.id)))
    }

    fn read_revision_file(
        &self,
        workspace: &Workspace,
        revision: &Revision,
        path: &Path,
    ) -> io::Result<Option<FileVersion>> {
        self.verify(workspace)?;
        verify_revision(revision)?;
        validate_path(path)?;
        let native = path
            .to_str()
            .ok_or_else(|| io::Error::other("Jujutsu paths must be UTF-8"))?;
        let entries = tree_items(
            &workspace.root,
            &revision.id,
            Some(&format!("root-file:{}", serde_json::to_string(native)?)),
        )?;
        let Some(entry) = entries.get(path) else {
            return Ok(None);
        };
        let mut objects = objects(&workspace.root)?;
        read_entry(&mut objects, Some(entry))
    }

    fn capture_snapshot(
        &self,
        workspace: &Workspace,
        request: &CaptureRequest<'_>,
        cancel: &CancellationToken,
    ) -> io::Result<Manifest> {
        Ok(
            checkpoint::capture(workspace, &CaptureScope::default(), request.limits, cancel)?
                .manifest,
        )
    }

    fn compare(
        &self,
        workspace: &Workspace,
        base: &Baseline,
        cancel: &CancellationToken,
    ) -> io::Result<Comparison> {
        self.verify(workspace)?;
        let base = base.clone();
        let working_copy = commit(&workspace.root, "@")?;
        let snapshot_tree = tree_items(&workspace.root, &working_copy.id, None)?;
        let base_tree = base
            .revision
            .as_ref()
            .map(|base| {
                verify_revision(base)?;
                tree_items(&workspace.root, &base.id, None)
            })
            .transpose()?
            .unwrap_or_default();
        let disk_paths = live_paths(&workspace.root, cancel)?;
        let paths = base_tree
            .keys()
            .chain(snapshot_tree.keys())
            .chain(disk_paths.iter())
            .collect::<BTreeSet<_>>();
        let mut changes = Vec::new();
        let working = WorkingTree::open(&workspace.root)?;
        let mut objects = objects(&workspace.root)?;
        let mut bytes = 0;
        for path in paths {
            if cancel.is_cancelled() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let base_entry = base_tree.get(path);
            let snapshot_entry = snapshot_tree.get(path);
            let previous = read_entry(&mut objects, base_entry)?;
            let mode = snapshot_entry.or(base_entry).and_then(|entry| match entry {
                Entry::Object(object) => Some(object.mode),
                Entry::Conflict => None,
            });
            let live = working.read(path, mode, false, true);
            let conflict = matches!(base_entry, Some(Entry::Conflict))
                || matches!(snapshot_entry, Some(Entry::Conflict));
            let base_diff = git::differs(previous.as_ref(), live.as_ref());
            let kind = if conflict {
                ChangeKind::Conflict
            } else {
                match (base_diff, previous.is_some(), live.is_some()) {
                    (None, _, _) => ChangeKind::Unavailable,
                    (Some(true), false, _) => ChangeKind::Added,
                    (Some(true), true, false) => ChangeKind::Deleted,
                    (Some(true), true, true) => ChangeKind::Modified,
                    (Some(false), _, _) => continue,
                }
            };
            let untracked = !conflict && snapshot_entry.is_none() && base_entry.is_none();
            let historical = read_entry(&mut objects, snapshot_entry)?;
            let live_diff = git::differs(historical.as_ref(), live.as_ref());
            let provenance = Provenance {
                untracked,
                unstaged: !untracked && live_diff == Some(true),
                incomplete: base_diff.is_none() || live_diff.is_none(),
                ..Provenance::default()
            };
            bytes += [&previous, &live]
                .into_iter()
                .flatten()
                .map(git::version_bytes)
                .sum::<usize>();
            if bytes > git::MAX_COMPARISON_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::FileTooLarge,
                    "Jujutsu comparison exceeds its content budget",
                ));
            }
            changes.push(Change {
                path: path.clone(),
                renamed_from: None,
                kind,
                base: previous,
                index: None,
                working: live,
                provenance,
            });
        }
        git::exact_renames(&mut changes);
        Ok(Comparison {
            workspace: workspace.clone(),
            base,
            head: Some(revision(working_copy.id)),
            target: None,
            changes,
            ignored: Vec::new(),
        })
    }
}

impl JujutsuBackend {
    fn verify(&self, workspace: &Workspace) -> io::Result<()> {
        if self.discover(&workspace.root)?.as_ref() == Some(workspace) {
            Ok(())
        } else {
            Err(io::Error::other("Jujutsu workspace identity changed"))
        }
    }

    pub(super) fn source_paths(&self, workspace: &Workspace) -> io::Result<Vec<PathBuf>> {
        self.verify(workspace)?;
        let tracked = tree_items(&workspace.root, "@", None)?;
        let mut paths = live_paths(&workspace.root, &CancellationToken::new())?;
        paths.extend(
            tracked
                .into_keys()
                .filter(|path| workspace.root.join(path).is_file()),
        );
        Ok(paths.into_iter().collect())
    }

    pub(crate) fn completion_revisions(&self, workspace: &Workspace) -> io::Result<Vec<String>> {
        self.verify(workspace)?;
        let rows = read(
            &workspace.root,
            &[
                "log",
                "--no-graph",
                "-n",
                "32",
                "-T",
                r#"change_id ++ "\0" ++ commit_id ++ "\0""#,
            ],
        )?;
        let mut revisions = vec!["@".into(), "@-".into()];
        for [change, commit] in records::<2>(&rows)? {
            if !change.is_empty() && change.iter().all(u8::is_ascii_lowercase) {
                revisions.push(String::from_utf8_lossy(change).into_owned());
            }
            revisions.push(object_id(commit)?);
        }
        Ok(revisions)
    }

    pub(crate) fn project_root(&self, workspace: &Workspace) -> io::Result<PathBuf> {
        self.verify(workspace)?;
        backing_store(&workspace.root)
    }

    pub(crate) fn checkout_notice(
        &self,
        workspace: &Workspace,
        head: Option<&Revision>,
    ) -> Option<String> {
        let head = head?;
        let details = read(&workspace.root, &["debug", "local-working-copy"]).ok()?;
        let operation = std::str::from_utf8(&details)
            .ok()?
            .lines()
            .find_map(|line| line.strip_prefix("Current operation: OperationId(\""))?
            .strip_suffix("\")")?;
        if operation.len() != 128 || !operation.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let local = commit_at(&workspace.root, "@", operation).ok()?;
        (local.id != head.id).then(|| {
            "Jujutsu workspace is stale. Reviewing current disk bytes. Update it with jj workspace update-stale."
                .into()
        })
    }
}

fn read(root: &Path, args: &[&str]) -> io::Result<Vec<u8>> {
    read_at(root, args, "@")
}

fn read_at(root: &Path, args: &[&str], operation: &str) -> io::Result<Vec<u8>> {
    let output = Command::new("jj")
        .current_dir(root)
        .stdin(Stdio::null())
        .arg(format!("--at-operation={operation}"))
        .args(["--ignore-working-copy", "--no-pager", "--color=never"])
        .args(args)
        .output()?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr);
        return Err(io::Error::other(format!("Jujutsu: {}", message.trim())));
    }
    if output.stdout.len() > 32 * 1024 * 1024 {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "Jujutsu metadata exceeds its size limit",
        ));
    }
    Ok(output.stdout)
}

fn records<const N: usize>(bytes: &[u8]) -> io::Result<Vec<[&[u8]; N]>> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let bytes = bytes
        .strip_suffix(b"\0")
        .ok_or_else(|| io::Error::other("incomplete Jujutsu record"))?;
    let fields = bytes.split(|byte| *byte == 0).collect::<Vec<_>>();
    if fields.len() % N != 0 || fields.len() / N > MAX_PATHS {
        return Err(io::Error::other("invalid or oversized Jujutsu inventory"));
    }
    Ok(fields.as_chunks::<N>().0.to_vec())
}

fn commit(root: &Path, selector: &str) -> io::Result<Commit> {
    commit_at(root, selector, "@")
}

fn commit_at(root: &Path, selector: &str, operation: &str) -> io::Result<Commit> {
    if selector.is_empty() || selector.len() > 1024 || selector.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a Jujutsu revset",
        ));
    }
    let input = format!("--revisions={selector}");
    let metadata = read_at(
        root,
        &[
            "log",
            "--no-graph",
            "-n",
            "2",
            "-T",
            COMMIT_TEMPLATE,
            &input,
        ],
        operation,
    )?;
    let [row] = records::<3>(&metadata)?
        .try_into()
        .map_err(|_: Vec<[&[u8]; 3]>| {
            io::Error::other("Jujutsu revset must select exactly one revision")
        })?;
    let [id, _change_id, parents] = row;
    let parents = if parents.is_empty() {
        Vec::new()
    } else {
        parents
            .split(|byte| *byte == b',')
            .map(object_id)
            .collect::<io::Result<_>>()?
    };
    Ok(Commit {
        id: object_id(id)?,
        parents,
    })
}

fn tree_items(root: &Path, revision: &str, path: Option<&str>) -> io::Result<Tree> {
    let mut args = vec!["file", "list", "-r", revision, "-T", TREE_TEMPLATE];
    if let Some(path) = path {
        args.extend(["--", path]);
    }
    let listing = read(root, &args)?;
    records::<4>(&listing)?
        .into_iter()
        .map(|[path, kind, executable, oid]| {
            let path = PathBuf::from(os_string(path)?);
            validate_path(&path)?;
            let mode = match kind {
                b"file" if executable == b"true" => FileMode::Executable,
                b"file" => FileMode::Regular,
                b"symlink" => FileMode::Symlink,
                b"git-submodule" => FileMode::Gitlink,
                b"conflict" => return Ok((path, Entry::Conflict)),
                _ => return Err(io::Error::other("unsupported Jujutsu tree entry")),
            };
            Ok((
                path,
                Entry::Object(ObjectEntry {
                    mode,
                    oid: object_id(oid)?,
                }),
            ))
        })
        .collect()
}

fn backing_store(root: &Path) -> io::Result<PathBuf> {
    let output = read(root, &["git", "root"])?;
    let path = output.strip_suffix(b"\n").unwrap_or(&output);
    PathBuf::from(os_string(path)?).canonicalize()
}

fn objects(root: &Path) -> io::Result<Objects> {
    Objects::open_store(root, &backing_store(root)?)
}

fn read_entry(objects: &mut Objects, entry: Option<&Entry>) -> io::Result<Option<FileVersion>> {
    match entry {
        Some(Entry::Object(entry)) => objects.read(entry).map(Some),
        Some(Entry::Conflict) => Ok(Some(FileVersion {
            mode: None,
            content: Content::Unavailable(Unavailable::Unsupported),
        })),
        None => Ok(None),
    }
}

fn live_paths(root: &Path, cancel: &CancellationToken) -> io::Result<BTreeSet<PathBuf>> {
    let mut walker = ignore::WalkBuilder::new(root);
    walker
        .require_git(false)
        .hidden(false)
        .ignore(false)
        .follow_links(false)
        .max_depth(Some(64))
        .filter_entry(|entry| {
            !matches!(entry.file_name().to_str(), Some(".git" | ".jj"))
                && (entry.depth() == 0
                    || !entry.file_type().is_some_and(|kind| kind.is_dir())
                    || (!entry.path().join(".git").exists() && !entry.path().join(".jj").exists()))
        });
    let mut paths = BTreeSet::new();
    for entry in walker.build() {
        if cancel.is_cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let entry = entry.map_err(io::Error::other)?;
        if entry
            .file_type()
            .is_some_and(|kind| kind.is_file() || kind.is_symlink())
        {
            let path = entry.path().strip_prefix(root).map_err(io::Error::other)?;
            validate_path(path)?;
            paths.insert(path.to_owned());
            if paths.len() > MAX_PATHS {
                return Err(io::Error::new(
                    io::ErrorKind::FileTooLarge,
                    "Jujutsu workspace exceeds its inventory limit",
                ));
            }
        }
    }
    Ok(paths)
}

fn validate_path(path: &Path) -> io::Result<()> {
    git::plumbing::validate_path(path)?;
    if path.components().any(|part| part.as_os_str() == ".jj") {
        return Err(io::Error::other(
            "Jujutsu control data is outside review scope",
        ));
    }
    Ok(())
}

fn revision(id: String) -> Revision {
    Revision {
        backend: BackendId(ID.into()),
        id,
    }
}

fn verify_revision(revision: &Revision) -> io::Result<()> {
    if revision.backend.0 != ID {
        return Err(io::Error::other("revision belongs to another backend"));
    }
    object_id(revision.id.as_bytes()).map(|_| ())
}
