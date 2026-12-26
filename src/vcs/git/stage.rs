// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    ffi::OsStr,
    fs,
    io::{Seek as _, Write as _},
    path::Path,
    process::Command,
};

use anyhow::{Context, Result, bail, ensure};

use super::{
    GitBackend,
    plumbing::{Objects, checked, command, index, line, object_id, run},
};
use crate::vcs::{Content, FileMode, FileVersion, Workspace};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct IndexSource {
    pub version: FileVersion,
    oid: String,
}

pub(crate) fn stage_source(workspace: &Workspace, path: &Path) -> Result<IndexSource> {
    GitBackend.verify_workspace(workspace)?;
    let mut args = vec![
        OsStr::new("ls-files"),
        OsStr::new("-v"),
        OsStr::new("--stage"),
        OsStr::new("-z"),
        OsStr::new("--"),
    ];
    args.push(path.as_os_str());
    let bytes = checked(run(&workspace.root, args)?)?;
    ensure!(
        bytes.starts_with(b"H ") && bytes.iter().filter(|&&byte| byte == 0).count() == 1,
        "Staging needs a regular stage-zero index entry without sparse or assume-unchanged flags"
    );
    let entry = index(&bytes)?
        .remove(path)
        .context("The file is unavailable in the index")?;
    ensure!(
        !entry.conflicted && !entry.sparse,
        "Resolve the index conflict or sparse entry first"
    );
    let object = entry.object.context("The index entry has no blob")?;
    ensure!(
        matches!(object.mode, FileMode::Regular | FileMode::Executable),
        "Only regular tracked text is eligible"
    );
    let version = Objects::open(&workspace.root)?.read(&object)?;
    ensure!(
        matches!(version.content, Content::Text(_)),
        "Only bounded UTF-8 index contents are eligible"
    );
    Ok(IndexSource {
        version,
        oid: object.oid,
    })
}

/// Git must store the text as it is. `core.autocrlf=input` changes only CRLF.
pub(crate) fn check_stage_attributes(
    workspace: &Workspace,
    path: &Path,
    text: &[u8],
) -> Result<()> {
    let output = run(&workspace.root, ["config", "--get", "core.autocrlf"])?;
    // Git refuses to convert the value while a wider scope has `input`.
    if output.status.code() != Some(1) || !output.stderr.is_empty() {
        let value = checked(output).context("Staging requires core.autocrlf to be disabled")?;
        let value = line(&value).to_ascii_lowercase();
        if value == b"input" {
            ensure!(
                !text.windows(2).any(|pair| pair == b"\r\n"),
                "Staging requires core.autocrlf to be disabled for a file with CRLF"
            );
        } else {
            ensure!(
                matches!(value.as_slice(), b"false" | b"no" | b"off" | b"0"),
                "Staging requires core.autocrlf to be disabled"
            );
        }
    }
    let names = ["text", "eol", "filter", "working-tree-encoding", "ident"];
    let mut args = vec![OsStr::new("check-attr"), OsStr::new("-z")];
    args.extend(names.into_iter().map(OsStr::new));
    args.extend([OsStr::new("--"), path.as_os_str()]);
    let attributes = checked(run(&workspace.root, args)?)?;
    let fields = attributes
        .strip_suffix(b"\0")
        .context("Invalid Git attribute response")?;
    let fields: Vec<_> = fields.split(|&byte| byte == 0).collect();
    ensure!(
        fields.len() == names.len() * 3,
        "Incomplete Git attribute response"
    );
    for attr in fields.as_chunks::<3>().0 {
        ensure!(
            matches!(attr[2], b"unspecified" | b"unset"),
            "Staging requires raw text without Git content transformations ({})",
            String::from_utf8_lossy(attr[1])
        );
    }
    Ok(())
}

pub(crate) fn stage_patch(
    path: &Path,
    before: &IndexSource,
    after: &[u8],
) -> Result<(Vec<u8>, String)> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path();
    let isolated = || {
        let mut git = command(root);
        git.env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null");
        git
    };
    let format = match before.oid.len() {
        40 => "--object-format=sha1",
        64 => "--object-format=sha256",
        _ => bail!("Unsupported Git object format"),
    };
    checked(
        isolated()
            .args(["init", "--quiet", "--template=", format])
            .output()?,
    )?;
    fs::create_dir_all(root.join(".git/info"))?;
    fs::write(root.join(".git/info/attributes"), "* -diff\n")?;

    let Content::Text(bytes) = &before.version.content else {
        bail!("The index source is not text")
    };
    let mode = match before.version.mode {
        Some(FileMode::Regular) => "100644",
        Some(FileMode::Executable) => "100755",
        _ => bail!("The index mode is not eligible for staging"),
    };
    let tree = |content: &[u8]| -> Result<(String, String)> {
        let mut git = isolated();
        git.args(["hash-object", "-w", "--stdin", "--no-filters"]);
        let blob = object_id(line(&with_input(&mut git, content)?))?;
        checked(
            isolated()
                .args(["update-index", "--add", "--cacheinfo", mode, &blob])
                .arg(path)
                .output()?,
        )?;
        let tree = checked(isolated().arg("write-tree").output()?)?;
        Ok((blob, object_id(line(&tree))?))
    };
    let (observed, old) = tree(bytes)?;
    ensure!(
        observed == before.oid,
        "Index bytes disagree with the observed blob identity"
    );
    let (after_id, new) = tree(after)?;
    let patch = checked(
        isolated()
            .args([
                "diff",
                "--binary",
                "--full-index",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                &old,
                &new,
            ])
            .output()?,
    )?;
    let header = format!("index {}..{} {mode}", before.oid, after_id);
    let bare = format!("index {}..{}", before.oid, after_id);
    let mut output = Vec::new();
    let mut binary = false;
    let mut exact_identity = false;
    for line in patch.split_inclusive(|&byte| byte == b'\n') {
        if line.strip_suffix(b"\n") == Some(header.as_bytes()) {
            // Assert the old file type. With no new mode Git keeps the mode
            // from the real index, including a concurrent executable-bit change.
            writeln!(output, "old mode {mode}")?;
            output.extend_from_slice(bare.as_bytes());
            output.push(b'\n');
            exact_identity = true;
        } else {
            binary |= line == b"GIT binary patch\n";
            output.extend_from_slice(line);
        }
    }
    ensure!(
        binary && exact_identity,
        "Git did not produce an exact blob patch"
    );
    let preview = checked(
        isolated()
            .args([
                "diff",
                "--text",
                "--full-index",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                &old,
                &new,
            ])
            .output()?,
    )?;
    Ok((output, String::from_utf8(preview)?))
}

pub(crate) fn apply_stage(workspace: &Workspace, patch: &[u8]) -> Result<()> {
    GitBackend.verify_workspace(workspace)?;
    let mut git = command(&workspace.root);
    git.args([
        "-c",
        "apply.ignoreWhitespace=no",
        "-c",
        "apply.whitespace=nowarn",
        "apply",
        "--cached",
        "--binary",
        "-",
    ]);
    with_input(&mut git, patch)
        .context("Git refused the staged change; refresh the index preview")?;
    Ok(())
}

fn with_input(git: &mut Command, bytes: &[u8]) -> Result<Vec<u8>> {
    let mut input = tempfile::tempfile()?;
    input.write_all(bytes)?;
    input.rewind()?;
    Ok(checked(git.stdin(input).output()?)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcs::VcsBackend;

    #[test]
    fn native_stage_patch_rejects_a_replaced_blob_and_preserves_a_parallel_mode_change()
    -> Result<()> {
        for format in ["--object-format=sha1", "--object-format=sha256"] {
            let temporary = tempfile::tempdir()?;
            let root = temporary.path();
            checked(run(root, ["init", "--quiet", "--template=", format])?)?;
            let workspace = GitBackend.discover(root)?.context("fixture worktree")?;
            let path = Path::new("source name.txt");
            let file = root.join(path);
            fs::write(&file, "before\n")?;
            checked(run(root, ["add", "--", "source name.txt"])?)?;
            let source = stage_source(&workspace, path)?;
            let (patch, preview) = stage_patch(path, &source, b"reviewed\n")?;
            assert!(preview.contains("-before\n+reviewed\n"));

            fs::write(&file, "external\n")?;
            checked(run(root, ["add", "--", "source name.txt"])?)?;
            let other = stage_source(&workspace, path)?;
            assert!(apply_stage(&workspace, &patch).is_err());
            assert_eq!(stage_source(&workspace, path)?, other);

            checked(run(
                root,
                [
                    "update-index",
                    "--add",
                    "--cacheinfo",
                    "120000",
                    &source.oid,
                    "source name.txt",
                ],
            )?)?;
            let symlink = checked(run(root, ["ls-files", "--stage", "-z"])?)?;
            assert!(apply_stage(&workspace, &patch).is_err());
            assert_eq!(checked(run(root, ["ls-files", "--stage", "-z"])?)?, symlink);

            fs::write(&file, "before\n")?;
            checked(run(root, ["add", "--", "source name.txt"])?)?;
            checked(run(
                root,
                ["update-index", "--chmod=+x", "source name.txt"],
            )?)?;
            apply_stage(&workspace, &patch)?;
            let result = stage_source(&workspace, path)?;
            assert_eq!(result.version.mode, Some(FileMode::Executable));
            assert_eq!(
                result.version.content,
                Content::Text(b"reviewed\n".as_slice().into())
            );
            assert_eq!(fs::read(&file)?, b"before\n");
            assert!(!workspace.id.identity.join("index.lock").exists());
        }
        Ok(())
    }
}
