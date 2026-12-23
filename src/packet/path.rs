// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

const MAX_PATH_BYTES: usize = 4096;
const MAX_COMPONENTS: usize = 256;

/// Repository-relative path encoded as an ordered array of native components.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RepoPath(pub Vec<PathComponent>);

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "encoding",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum PathComponent {
    Utf8(String),
    UnixHex(String),
    WindowsUtf16Hex(String),
}

impl RepoPath {
    pub fn from_relative(path: &Path) -> Result<Self> {
        let parts = path.components().map(|component| {
            let Component::Normal(value) = component else {
                bail!("expected a repository-relative path without parent components");
            };
            if let Some(value) = value.to_str() {
                return Ok(PathComponent::Utf8(value.to_owned()));
            }
            #[cfg(unix)]
            {
                use std::os::unix::ffi::OsStrExt;
                Ok(PathComponent::UnixHex(hex_encode(value.as_bytes())))
            }
            #[cfg(windows)]
            {
                use std::os::windows::ffi::OsStrExt;
                let bytes: Vec<_> = value.encode_wide().flat_map(u16::to_be_bytes).collect();
                Ok(PathComponent::WindowsUtf16Hex(hex_encode(&bytes)))
            }
            #[cfg(not(any(unix, windows)))]
            bail!("native path cannot be encoded on this platform");
        });
        let path = Self(parts.collect::<Result<_>>()?);
        path.validate()?;
        Ok(path)
    }

    pub(crate) fn to_native(&self) -> Result<PathBuf> {
        self.validate()?;
        let mut path = PathBuf::new();
        for part in &self.0 {
            let name = match part {
                PathComponent::Utf8(value) => std::ffi::OsString::from(value),
                #[cfg(unix)]
                PathComponent::UnixHex(value) => {
                    use std::os::unix::ffi::OsStringExt as _;
                    std::ffi::OsString::from_vec(decode_hex(value)?)
                }
                #[cfg(windows)]
                PathComponent::WindowsUtf16Hex(value) => {
                    use std::os::windows::ffi::OsStringExt as _;
                    let bytes = decode_hex(value)?;
                    let (pairs, _) = bytes.as_chunks::<2>();
                    let units: Vec<_> = pairs.iter().copied().map(u16::from_be_bytes).collect();
                    std::ffi::OsString::from_wide(&units)
                }
                _ => bail!("path uses another platform's native encoding"),
            };
            let mut components = Path::new(&name).components();
            ensure!(
                components.next() == Some(Component::Normal(&name)) && components.next().is_none(),
                "invalid native path component"
            );
            path.push(name);
        }
        Ok(path)
    }

    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            !self.0.is_empty() && self.0.len() <= MAX_COMPONENTS,
            "path requires 1 to {MAX_COMPONENTS} components"
        );
        let mut size = self.0.len() - 1;
        for component in &self.0 {
            size += component.validate()?;
            ensure!(
                size <= MAX_PATH_BYTES,
                "path exceeds {MAX_PATH_BYTES} encoded component bytes"
            );
        }
        Ok(())
    }

    pub fn display(&self) -> String {
        self.0
            .iter()
            .map(|part| match part {
                PathComponent::Utf8(value) => crate::vcs::display_text(value),
                PathComponent::UnixHex(value) => match decode_hex(value) {
                    Ok(bytes) => crate::vcs::display_unix_path(&bytes),
                    Err(_) => "[invalid Unix path component]".into(),
                },
                PathComponent::WindowsUtf16Hex(value) => {
                    format!("\\w{{{}}}", crate::vcs::display_text(value))
                }
            })
            .collect::<Vec<_>>()
            .join("/")
    }
}

impl PathComponent {
    fn validate(&self) -> Result<usize> {
        match self {
            Self::Utf8(value) => {
                let bytes = value.as_bytes();
                ensure!(valid_component(bytes), "invalid UTF-8 path component");
                Ok(bytes.len())
            }
            Self::UnixHex(value) => {
                let bytes = decode_hex(value)?;
                ensure!(valid_component(&bytes), "invalid Unix path component");
                ensure!(
                    std::str::from_utf8(&bytes).is_err(),
                    "use utf8 encoding for a Unicode component"
                );
                Ok(bytes.len())
            }
            Self::WindowsUtf16Hex(value) => {
                let bytes = decode_hex(value)?;
                let (pairs, remainder) = bytes.as_chunks::<2>();
                ensure!(remainder.is_empty(), "invalid UTF-16 path length");
                let units: Vec<_> = pairs.iter().copied().map(u16::from_be_bytes).collect();
                ensure!(
                    !units.iter().any(|unit| matches!(*unit, 0 | 47 | 92)),
                    "invalid Windows path component"
                );
                ensure!(
                    String::from_utf16(&units).is_err(),
                    "use utf8 encoding for a Unicode component"
                );
                Ok(bytes.len())
            }
        }
    }
}

fn valid_component(bytes: &[u8]) -> bool {
    !matches!(bytes, b"" | b"." | b"..") && !bytes.iter().any(|byte| matches!(byte, 0 | b'/'))
}

#[cfg(any(unix, windows))]
fn hex_encode(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut value = String::new();
    for byte in bytes {
        write!(value, "{byte:02x}").expect("write to string");
    }
    value
}

fn decode_hex(value: &str) -> Result<Vec<u8>> {
    ensure!(
        !value.is_empty()
            && value.len() <= MAX_PATH_BYTES * 2
            && value.len().is_multiple_of(2)
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "path requires pairs of lowercase hexadecimal digits within the path limit"
    );
    (0..value.len())
        .step_by(2)
        .map(|position| {
            u8::from_str_radix(&value[position..position + 2], 16).context("invalid path byte")
        })
        .collect()
}
