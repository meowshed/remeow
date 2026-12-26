// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Read-only repository and working-copy models shared by VCS providers.

use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

pub mod checkpoint;
pub mod directory;
pub mod git;
pub mod jujutsu;
pub(crate) mod script;
pub mod snapshot;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BackendId(pub String);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkspaceId {
    pub backend: BackendId,
    pub identity: PathBuf,
}

#[derive(Clone, Debug)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub root: PathBuf,
    pub(crate) script: Option<Arc<script::ScriptBackend>>,
}

impl PartialEq for Workspace {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.root == other.root
    }
}

impl Eq for Workspace {}

impl Workspace {
    pub fn is_git(&self) -> bool {
        self.id.backend.0 == "git"
    }

    pub fn is_directory(&self) -> bool {
        self.id.backend.0 == directory::ID
    }

    pub fn backend(&self) -> &dyn VcsBackend {
        if let Some(script) = &self.script {
            return script.as_ref();
        }
        match self.id.backend.0.as_str() {
            directory::ID => &directory::DirectoryBackend,
            jujutsu::ID => &jujutsu::JujutsuBackend,
            _ => &git::GitBackend,
        }
    }

    pub(crate) fn source_text(&self, path: &Path) -> io::Result<Arc<[u8]>> {
        if path
            .components()
            .any(|part| self.is_control_name(part.as_os_str()))
        {
            return Err(io::Error::other("source path names repository metadata"));
        }
        if self.backend().discover(&self.root)?.as_ref() != Some(self) {
            return Err(io::Error::other("source workspace identity changed"));
        }
        git::read_worktree_text(self, path)
    }

    pub(crate) fn source_paths(&self) -> io::Result<Vec<PathBuf>> {
        if let Some(script) = &self.script {
            return script.source_paths(self);
        }
        match self.id.backend.0.as_str() {
            directory::ID => directory::DirectoryBackend.source_paths(self),
            jujutsu::ID => jujutsu::JujutsuBackend.source_paths(self),
            _ => git::GitBackend.source_paths(self),
        }
    }

    #[cfg(any(target_os = "macos", all(test, unix)))]
    pub(crate) fn source_fingerprints(
        &self,
    ) -> io::Result<std::collections::BTreeMap<PathBuf, Option<[i128; 8]>>> {
        let tree = git::worktree::WorkingTree::open(&self.root)?;
        self.source_paths()?
            .into_iter()
            .map(|path| tree.fingerprint(&path).map(|stamp| (path, stamp)))
            .collect()
    }

    pub(crate) fn is_control_name(&self, component: &std::ffi::OsStr) -> bool {
        is_repository_control_name(component)
            || self
                .script
                .as_ref()
                .is_some_and(|script| component == script.marker())
    }
}

fn is_repository_control_name(component: &std::ffi::OsStr) -> bool {
    #[cfg(windows)]
    return component
        .to_str()
        .is_some_and(|name| name.eq_ignore_ascii_case(".git") || name.eq_ignore_ascii_case(".jj"));
    #[cfg(not(windows))]
    matches!(component.to_str(), Some(".git" | ".jj"))
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum BackendChoice {
    #[default]
    Auto,
    Git,
    Jj,
    Script(String),
}

impl std::str::FromStr for BackendChoice {
    type Err = &'static str;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "auto" => Ok(Self::Auto),
            "git" => Ok(Self::Git),
            "jj" => Ok(Self::Jj),
            name if !name.is_empty()
                && name.len() <= 64
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')) =>
            {
                Ok(Self::Script(name.into()))
            }
            _ => Err("expected auto, git, jj, or a configured backend identifier"),
        }
    }
}

impl std::fmt::Display for BackendChoice {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::Auto => "auto",
            Self::Git => "git",
            Self::Jj => "jj",
            Self::Script(name) => name,
        })
    }
}

pub fn discover_workspace(cwd: &Path, plain: Option<&Path>) -> io::Result<Workspace> {
    discover_workspace_with(cwd, plain, BackendChoice::Auto)
}

pub fn discover_workspace_with(
    cwd: &Path,
    plain: Option<&Path>,
    choice: BackendChoice,
) -> io::Result<Workspace> {
    let found = if let Some(directory) = plain {
        directory::DirectoryBackend.discover(directory)?
    } else {
        discover_repository(cwd, choice)?
    };
    found.ok_or_else(|| {
        io::Error::other(
            "No Git or Jujutsu worktree found; use --directory PATH for filesystem review",
        )
    })
}

pub(crate) fn discover_repository(
    cwd: &Path,
    choice: BackendChoice,
) -> io::Result<Option<Workspace>> {
    match choice {
        BackendChoice::Git => git::GitBackend.discover(cwd),
        BackendChoice::Jj => jujutsu::JujutsuBackend.discover(cwd),
        BackendChoice::Script(_) => Err(io::Error::other(
            "scripted VCS selection needs loaded configuration",
        )),
        BackendChoice::Auto => {
            let path = cwd.canonicalize()?;
            for root in path.ancestors() {
                if root.join(".jj").is_dir() {
                    return jujutsu::JujutsuBackend.discover(root);
                }
                if root.join(".git").exists() {
                    break;
                }
            }
            git::GitBackend.discover(&path)
        }
    }
}

pub(crate) fn configured_repository(
    cwd: &Path,
    choice: BackendChoice,
    settings: &crate::config::Settings,
) -> anyhow::Result<Option<Workspace>> {
    if matches!(choice, BackendChoice::Git | BackendChoice::Jj) {
        return Ok(discover_repository(cwd, choice)?);
    }
    let path = cwd.canonicalize()?;
    if let BackendChoice::Script(id) = &choice
        && !settings.backends.contains_key(id)
    {
        anyhow::bail!("unknown VCS backend {id:?}; configure it in config.star");
    }
    let native = if choice == BackendChoice::Auto {
        discover_repository(&path, BackendChoice::Auto)?
    } else {
        None
    };
    for root in path.ancestors() {
        if native
            .as_ref()
            .is_some_and(|workspace| workspace.root == root)
        {
            return Ok(native);
        }
        let matches = settings
            .backends
            .iter()
            .filter(|(id, entry)| {
                (match &choice {
                    BackendChoice::Auto => entry.value.auto_discover,
                    BackendChoice::Script(name) => name == *id,
                    _ => false,
                }) && entry.value.marker.as_ref().is_some_and(|marker| {
                    std::fs::symlink_metadata(root.join(marker))
                        .is_ok_and(|metadata| metadata.is_dir())
                })
            })
            .collect::<Vec<_>>();
        match matches.as_slice() {
            [] => {}
            [(id, _)] => return Ok(script::ScriptBackend::at(root, id, settings)?.discover(root)?),
            _ => anyhow::bail!("more than one backend matches this root; select one with --vcs"),
        }
    }
    Ok(native)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkspaceLocation {
    pub root: PathBuf,
    pub branch: Option<String>,
    pub locked: bool,
    pub available: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    pub backend: BackendId,
    /// Opaque, immutable ID issued by the selected backend.
    pub id: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Baseline {
    pub label: String,
    /// None is the empty tree used by an unborn workspace.
    pub revision: Option<Revision>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Capabilities {
    Compare,
    CompareWithIndex,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileMode {
    Regular,
    Executable,
    Symlink,
    Gitlink,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unavailable {
    Sparse,
    Unsupported,
    OverBudget,
    Obstructed,
    Unreadable,
    ChangedDuringScan,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Content {
    Text(Arc<[u8]>),
    Binary(Arc<[u8]>),
    Symlink(PathBuf),
    Gitlink { object_id: Option<String> },
    Oversized { bytes: u64 },
    Unavailable(Unavailable),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileVersion {
    pub mode: Option<FileMode>,
    pub content: Content,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum ChangeKind {
    Added,
    Deleted,
    Modified,
    Renamed,
    Copied,
    Conflict,
    Unavailable,
    IndexOnly,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Provenance {
    /// Index differs from the observed HEAD tree.
    pub staged: bool,
    /// Observed working bytes or mode differ from the index.
    pub unstaged: bool,
    pub untracked: bool,
    /// At least one comparison against working bytes could not be decided.
    pub incomplete: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Change {
    pub path: PathBuf,
    pub renamed_from: Option<PathBuf>,
    pub kind: ChangeKind,
    pub base: Option<FileVersion>,
    pub index: Option<FileVersion>,
    pub working: Option<FileVersion>,
    pub provenance: Provenance,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Comparison {
    pub workspace: Workspace,
    pub base: Baseline,
    pub head: Option<Revision>,
    /// Immutable target for historical comparisons. With no target, working
    /// content comes from the live filesystem.
    pub target: Option<Revision>,
    pub changes: Vec<Change>,
    pub ignored: Vec<PathBuf>,
}

impl Comparison {
    pub fn historical(&self) -> bool {
        self.target.is_some()
    }

    pub fn current_revision(&self) -> Option<&Revision> {
        self.target.as_ref().or(self.head.as_ref())
    }
}

/// Backend-native metadata access and raw working-copy comparison.
pub trait VcsBackend: Send + Sync {
    fn id(&self) -> BackendId;
    fn capabilities(&self) -> Capabilities;
    fn discover(&self, directory: &Path) -> io::Result<Option<Workspace>>;
    fn workspaces(&self, workspace: &Workspace) -> io::Result<Vec<WorkspaceLocation>>;
    fn resolve_base(&self, workspace: &Workspace, selector: &str) -> io::Result<Baseline>;
    fn head_revision(&self, workspace: &Workspace) -> io::Result<Option<Revision>> {
        self.resolve_base(workspace, "HEAD")
            .map(|base| base.revision)
    }
    fn read_revision_file(
        &self,
        workspace: &Workspace,
        revision: &Revision,
        path: &Path,
    ) -> io::Result<Option<FileVersion>>;
    fn capture_snapshot(
        &self,
        _workspace: &Workspace,
        _request: &snapshot::CaptureRequest<'_>,
        _cancel: &CancellationToken,
    ) -> io::Result<snapshot::Manifest> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "backend cannot capture snapshots",
        ))
    }

    fn compare(
        &self,
        workspace: &Workspace,
        base: &Baseline,
        cancel: &CancellationToken,
    ) -> io::Result<Comparison>;
}

/// Terminal-safe presentation of a path. On Unix no path identity is lost
/// when a name contains an invalid UTF-8 byte.
pub fn display_path(path: &Path) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        display_unix_path(path.as_os_str().as_bytes())
    }
    #[cfg(not(unix))]
    {
        let mut result = String::new();
        append_display(&mut result, &path.to_string_lossy());
        result
    }
}

pub(crate) fn display_unix_path(mut bytes: &[u8]) -> String {
    let mut result = String::new();
    while let Err(error) = std::str::from_utf8(bytes) {
        let (valid, rest) = bytes.split_at(error.valid_up_to());
        append_display(
            &mut result,
            std::str::from_utf8(valid).expect("valid prefix"),
        );
        let (invalid, next) = rest.split_at(error.error_len().unwrap_or(rest.len()));
        for byte in invalid {
            use std::fmt::Write;
            let _ = write!(result, "\\x{byte:02x}");
        }
        bytes = next;
    }
    append_display(
        &mut result,
        std::str::from_utf8(bytes).expect("valid suffix"),
    );
    result
}

fn append_display(out: &mut String, text: &str) {
    for ch in text.chars() {
        if ch.is_control() || ch == '\\' {
            out.extend(ch.escape_default());
        } else {
            out.push(ch);
        }
    }
}

/// A number with its word, as in "1 file" and "2 files".
pub fn counted(count: usize, word: &str) -> String {
    let end = if count == 1 { "" } else { "s" };
    format!("{count} {word}{end}")
}

pub fn display_text(text: &str) -> String {
    let mut result = String::new();
    append_display(&mut result, text);
    result
}
