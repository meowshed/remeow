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
pub mod snapshot;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BackendId(pub String);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkspaceId {
    pub backend: BackendId,
    pub identity: PathBuf,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub root: PathBuf,
}

impl Workspace {
    pub fn is_git(&self) -> bool {
        self.id.backend.0 == "git"
    }

    pub fn backend(&self) -> &'static dyn VcsBackend {
        if self.id.backend.0 == directory::ID {
            &directory::DirectoryBackend
        } else {
            &git::GitBackend
        }
    }

    pub(crate) fn source_text(&self, path: &Path) -> io::Result<Arc<[u8]>> {
        if self.backend().discover(&self.root)?.as_ref() != Some(self) {
            return Err(io::Error::other("source workspace identity changed"));
        }
        git::read_worktree_text(self, path)
    }

    pub(crate) fn source_paths(&self) -> io::Result<Vec<PathBuf>> {
        if self.id.backend.0 == directory::ID {
            directory::DirectoryBackend.source_paths(self)
        } else {
            git::GitBackend.source_paths(self)
        }
    }
}

pub fn discover_workspace(cwd: &Path, plain: Option<&Path>) -> io::Result<Workspace> {
    let found = if let Some(directory) = plain {
        directory::DirectoryBackend.discover(directory)?
    } else {
        git::GitBackend.discover(cwd)?
    };
    found.ok_or_else(|| {
        io::Error::other("No Git worktree found; use --directory PATH for filesystem review")
    })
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChangeKind {
    Added,
    Deleted,
    Modified,
    Renamed,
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
    pub changes: Vec<Change>,
    pub ignored: Vec<PathBuf>,
}

/// Backend-native metadata access and raw working-copy comparison.
pub trait VcsBackend: Send + Sync {
    fn id(&self) -> BackendId;
    fn capabilities(&self) -> Capabilities;
    fn discover(&self, directory: &Path) -> io::Result<Option<Workspace>>;
    fn workspaces(&self, workspace: &Workspace) -> io::Result<Vec<WorkspaceLocation>>;
    fn resolve_base(&self, workspace: &Workspace, selector: &str) -> io::Result<Baseline>;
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

pub fn display_text(text: &str) -> String {
    let mut result = String::new();
    append_display(&mut result, text);
    result
}
