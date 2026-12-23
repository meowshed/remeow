// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::{BTreeMap, HashMap},
    env,
    ffi::{OsStr, OsString},
    io::{self, BufRead, BufReader, Read, Write},
    path::{Component, Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio},
    sync::Arc,
};

use super::{MAX_FILE_BYTES, file_bytes};
use crate::vcs::{Content, FileMode, FileVersion, Unavailable, WorkspaceLocation};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::vcs) struct ObjectEntry {
    pub mode: FileMode,
    pub oid: String,
}

#[derive(Default)]
pub(super) struct IndexEntry {
    pub object: Option<ObjectEntry>,
    pub conflicted: bool,
    pub sparse: bool,
}

pub(super) type Tree = BTreeMap<PathBuf, ObjectEntry>;
pub(super) type Index = BTreeMap<PathBuf, IndexEntry>;

pub(super) fn command(directory: &Path) -> Command {
    let mut command = Command::new("git");
    for (name, _) in env::vars_os() {
        if name.as_encoded_bytes().starts_with(b"GIT_") {
            command.env_remove(name);
        }
    }
    command
        .current_dir(directory)
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .args([
            "--no-pager",
            "--no-optional-locks",
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
        ])
        .stdin(Stdio::null());
    command
}

pub(super) fn run<I, S>(directory: &Path, args: I) -> io::Result<Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    command(directory).args(args).output()
}

pub(super) fn checked(output: Output) -> io::Result<Vec<u8>> {
    if output.status.success() {
        Ok(output.stdout)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(io::Error::other(format!(
            "Git exited with {}: {}",
            output.status,
            stderr.trim()
        )))
    }
}

pub(super) fn line(bytes: &[u8]) -> &[u8] {
    bytes.strip_suffix(b"\n").unwrap_or(bytes)
}

pub(in crate::vcs) fn object_id(bytes: &[u8]) -> io::Result<String> {
    if !matches!(bytes.len(), 40 | 64) || !bytes.iter().all(u8::is_ascii_hexdigit) {
        return Err(invalid("unexpected Git object ID"));
    }
    Ok(std::str::from_utf8(bytes)
        .expect("ASCII object ID")
        .to_owned())
}

pub(in crate::vcs) fn os_string(bytes: &[u8]) -> io::Result<OsString> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Ok(OsString::from_vec(bytes.to_vec()))
    }
    #[cfg(not(unix))]
    {
        let value = std::str::from_utf8(bytes).map_err(|_| invalid("invalid path encoding"))?;
        Ok(OsString::from(value))
    }
}

fn relative_path(bytes: &[u8]) -> io::Result<PathBuf> {
    let path = PathBuf::from(os_string(bytes)?);
    validate_path(&path)?;
    Ok(path)
}

pub(in crate::vcs) fn validate_path(path: &Path) -> io::Result<()> {
    if path.as_os_str().is_empty()
        || !path
            .components()
            .all(|part| matches!(part, Component::Normal(name) if name != ".git"))
    {
        return Err(invalid("invalid repository-relative Git path"));
    }
    Ok(())
}

fn nul_fields(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes
        .split(|byte| *byte == 0)
        .filter(|field| !field.is_empty())
}

pub(super) fn paths(bytes: &[u8]) -> io::Result<Vec<PathBuf>> {
    nul_fields(bytes).map(relative_path).collect()
}

pub(super) fn workspace_list(bytes: &[u8]) -> io::Result<Vec<WorkspaceLocation>> {
    let mut result = Vec::new();
    for field in nul_fields(bytes) {
        if let Some(path) = field.strip_prefix(b"worktree ") {
            let root = PathBuf::from(os_string(path)?);
            if !root.is_absolute() {
                return Err(invalid("Git returned a non-absolute worktree path"));
            }
            result.push(WorkspaceLocation {
                root,
                branch: None,
                locked: false,
                available: true,
            });
        } else if let Some(last) = result.last_mut() {
            if let Some(branch) = field.strip_prefix(b"branch ") {
                last.branch = Some(String::from_utf8_lossy(branch).into_owned());
            } else if field == b"locked" || field.starts_with(b"locked ") {
                last.locked = true;
            } else if field == b"bare" || field == b"prunable" || field.starts_with(b"prunable ") {
                last.available = false;
            }
        } else {
            return Err(invalid("Git worktree attributes precede the worktree path"));
        }
    }
    Ok(result)
}

fn mode(bytes: &[u8]) -> io::Result<FileMode> {
    match bytes {
        b"100644" => Ok(FileMode::Regular),
        b"100755" => Ok(FileMode::Executable),
        b"120000" => Ok(FileMode::Symlink),
        b"160000" => Ok(FileMode::Gitlink),
        _ => Err(invalid("unsupported Git tree entry mode")),
    }
}

fn entry_fields(record: &[u8]) -> io::Result<([&[u8]; 3], PathBuf)> {
    let tab = record
        .iter()
        .position(|byte| *byte == b'\t')
        .ok_or_else(|| invalid("Git entry has no path"))?;
    let path = relative_path(&record[tab + 1..])?;
    let [first, second, third] = record[..tab]
        .split(|byte| *byte == b' ')
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| invalid("invalid Git entry metadata"))?;
    Ok(([first, second, third], path))
}

pub(super) fn tree(bytes: &[u8]) -> io::Result<Tree> {
    nul_fields(bytes)
        .map(|record| {
            let ([entry_mode, _, oid], path) = entry_fields(record)?;
            Ok((
                path,
                ObjectEntry {
                    mode: mode(entry_mode)?,
                    oid: object_id(oid)?,
                },
            ))
        })
        .collect()
}

pub(super) fn index(bytes: &[u8]) -> io::Result<Index> {
    let mut index = Index::new();
    for record in nul_fields(bytes) {
        if record.len() < 3 || record[1] != b' ' {
            return Err(invalid("Git index entry has no status tag"));
        }
        let ([entry_mode, oid, stage], path) = entry_fields(&record[2..])?;
        let entry = index.entry(path).or_default();
        entry.sparse |= record[0].eq_ignore_ascii_case(&b'S');
        match stage {
            b"0" => {
                entry.object = Some(ObjectEntry {
                    mode: mode(entry_mode)?,
                    oid: object_id(oid)?,
                });
            }
            b"1" | b"2" | b"3" => entry.conflicted = true,
            _ => return Err(invalid("invalid Git index stage")),
        }
    }
    Ok(index)
}

pub(in crate::vcs) struct Objects {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    cached_blobs: HashMap<String, Content>,
    cached_bytes: usize,
}

const BLOB_CACHE_ENTRIES: usize = 4096;
const BLOB_CACHE_BYTES: usize = 16 * 1024 * 1024;

impl Objects {
    pub(super) fn open(root: &Path) -> io::Result<Self> {
        Self::open_command(command(root))
    }

    pub(in crate::vcs) fn open_store(root: &Path, git_dir: &Path) -> io::Result<Self> {
        let mut process = command(root);
        process.env("GIT_DIR", git_dir);
        Self::open_command(process)
    }

    fn open_command(mut command: Command) -> io::Result<Self> {
        let mut child = command
            .args(["cat-file", "--batch-command"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child.stdin.take().expect("piped stdin");
        let output = BufReader::new(child.stdout.take().expect("piped stdout"));
        Ok(Self {
            child,
            input,
            output,
            cached_blobs: HashMap::new(),
            cached_bytes: 0,
        })
    }

    fn query(&mut self, command: &str, oid: &str) -> io::Result<Option<u64>> {
        writeln!(self.input, "{command} {oid}")?;
        let mut header = String::new();
        self.output.by_ref().take(256).read_line(&mut header)?;
        let mut fields = header.split_ascii_whitespace();
        if header.ends_with('\n') && fields.next() == Some(oid) {
            match (fields.next(), fields.next(), fields.next()) {
                (Some("missing"), None, None) => return Ok(None),
                (Some("blob"), Some(length), None) => {
                    return length
                        .parse()
                        .map(Some)
                        .map_err(|_| invalid("invalid Git blob length"));
                }
                _ => {}
            }
        }
        Err(invalid("unexpected response from git cat-file"))
    }

    pub(in crate::vcs) fn read(&mut self, entry: &ObjectEntry) -> io::Result<FileVersion> {
        let content = self.read_content(entry)?;
        Ok(FileVersion {
            mode: Some(entry.mode),
            content,
        })
    }

    fn read_content(&mut self, entry: &ObjectEntry) -> io::Result<Content> {
        let content = if entry.mode == FileMode::Gitlink {
            Content::Gitlink {
                object_id: Some(entry.oid.clone()),
            }
        } else if let Some(content) = self
            .cached_blobs
            .get(&entry.oid)
            .filter(|_| entry.mode != FileMode::Symlink)
        {
            content.clone()
        } else {
            match self.query("info", &entry.oid)? {
                None => Content::Unavailable(Unavailable::Unreadable),
                Some(bytes) if bytes > MAX_FILE_BYTES => Content::Oversized { bytes },
                Some(bytes) => {
                    let Some(length) = self.query("contents", &entry.oid)? else {
                        return Ok(Content::Unavailable(Unavailable::Unreadable));
                    };
                    if length != bytes {
                        return Err(invalid("Git blob length changed between requests"));
                    }
                    let mut data = vec![0; usize::try_from(length).expect("bounded blob")];
                    self.output.read_exact(&mut data)?;
                    let mut delimiter = [0];
                    self.output.read_exact(&mut delimiter)?;
                    if delimiter != *b"\n" {
                        return Err(invalid("missing Git blob delimiter"));
                    }
                    if entry.mode == FileMode::Symlink {
                        Content::Symlink(PathBuf::from(os_string(&data)?))
                    } else {
                        let bytes = data.len();
                        let content = file_bytes(Arc::from(data));
                        if self.cached_blobs.len() < BLOB_CACHE_ENTRIES
                            && self.cached_bytes + bytes <= BLOB_CACHE_BYTES
                        {
                            self.cached_blobs.insert(entry.oid.clone(), content.clone());
                            self.cached_bytes += bytes;
                        }
                        content
                    }
                }
            }
        };
        Ok(content)
    }
}

impl Drop for Objects {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(super) fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
