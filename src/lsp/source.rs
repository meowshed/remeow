// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    io,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use lsp_types::{Position, Range};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Encoding {
    Utf8,
    #[default]
    Utf16,
    Utf32,
}

impl Encoding {
    pub(super) fn negotiated(value: Option<&str>) -> io::Result<Self> {
        match value {
            Some("utf-8") => Ok(Self::Utf8),
            None | Some("utf-16") => Ok(Self::Utf16),
            Some("utf-32") => Ok(Self::Utf32),
            _ => Err(io::Error::other("Unsupported LSP position encoding")),
        }
    }

    fn width(self, ch: char) -> usize {
        match self {
            Self::Utf8 => ch.len_utf8(),
            Self::Utf16 => ch.len_utf16(),
            Self::Utf32 => 1,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Source {
    pub path: PathBuf,
    pub text: Arc<str>,
    pub identity: blake3::Hash,
    starts: Arc<[usize]>,
}

impl Source {
    pub(crate) fn new(path: PathBuf, text: Arc<str>) -> Self {
        let identity = blake3::hash(text.as_bytes());
        Self::with_identity(path, text, identity)
    }

    pub(crate) fn with_identity(path: PathBuf, text: Arc<str>, identity: blake3::Hash) -> Self {
        let starts = std::iter::once(0)
            .chain(
                text.bytes()
                    .enumerate()
                    .filter_map(|(offset, ch)| (ch == b'\n').then_some(offset + 1)),
            )
            .collect();
        Self {
            path,
            text,
            identity,
            starts,
        }
    }

    pub(crate) fn line(&self, index: usize) -> Option<&str> {
        let start = *self.starts.get(index)?;
        let end = self
            .starts
            .get(index + 1)
            .copied()
            .unwrap_or(self.text.len());
        let raw = self.text.get(start..end)?;
        let raw = raw.strip_suffix('\n').unwrap_or(raw);
        Some(raw.strip_suffix('\r').unwrap_or(raw))
    }

    pub(super) fn position(
        &self,
        line: usize,
        byte: usize,
        encoding: Encoding,
    ) -> Option<Position> {
        let prefix = self.line(line)?.get(..byte)?;
        let units: usize = prefix.chars().map(|ch| encoding.width(ch)).sum();
        Some(Position {
            line: line.try_into().ok()?,
            character: units.try_into().ok()?,
        })
    }

    pub(super) fn byte_offset(&self, position: Position, encoding: Encoding) -> Option<usize> {
        let line = position.line as usize;
        let character = position.character as usize;
        let text = self.line(line)?;
        let mut units = 0;
        for (byte, ch) in text.char_indices() {
            if units == character {
                return Some(self.starts[line] + byte);
            }
            units += encoding.width(ch);
            if units > character {
                return None;
            }
        }
        // LSP positions beyond the line length refer to its end.
        Some(self.starts[line] + text.len())
    }

    pub(super) fn valid_range(&self, range: Range, encoding: Encoding) -> bool {
        self.byte_offset(range.start, encoding)
            .zip(self.byte_offset(range.end, encoding))
            .is_some_and(|(start, end)| start <= end)
    }

    pub(super) fn full_range(&self, encoding: Encoding) -> Range {
        let last = self.starts.len() - 1;
        Range::new(
            Position::new(0, 0),
            self.position(last, self.line(last).unwrap_or_default().len(), encoding)
                .expect("bounded source position"),
        )
    }
}

pub(super) fn file_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_encoded_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/' | b':') {
            uri.push(char::from(byte));
        } else {
            use std::fmt::Write;
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}

pub(super) fn relative_uri(root: &Path, uri: &str) -> Option<PathBuf> {
    let raw = uri.strip_prefix("file://")?;
    if !raw.starts_with('/') || raw.starts_with("//") || raw.contains(['#', '?']) {
        return None;
    }
    let mut output = Vec::with_capacity(raw.len());
    let mut bytes = raw.bytes();
    while let Some(byte) = bytes.next() {
        let byte = if byte == b'%' {
            let hi = char::from(bytes.next()?).to_digit(16)?;
            let lo = char::from(bytes.next()?).to_digit(16)?;
            let decoded = (hi * 16 + lo) as u8;
            if decoded == b'/' {
                return None;
            }
            decoded
        } else {
            byte
        };
        if byte == 0 {
            return None;
        }
        output.push(byte);
    }
    #[cfg(unix)]
    let path = {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt};
        PathBuf::from(OsString::from_vec(output))
    };
    #[cfg(not(unix))]
    let path = PathBuf::from(String::from_utf8(output).ok()?);
    let relative = path.strip_prefix(root).ok()?;
    (!relative.as_os_str().is_empty()
        && relative
            .components()
            .all(|part| matches!(part, Component::Normal(name) if name != ".git")))
    .then(|| relative.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoded_positions_preserve_unicode_boundaries_and_line_ends() {
        let source = Source::new("source.rs".into(), Arc::from("x💡é\r\nline\n"));
        assert_eq!(
            source.position(0, 5, Encoding::Utf8),
            Some(Position::new(0, 5))
        );
        assert_eq!(
            source.position(0, 5, Encoding::Utf16),
            Some(Position::new(0, 3))
        );
        assert_eq!(
            source.position(0, 5, Encoding::Utf32),
            Some(Position::new(0, 2))
        );
        assert_eq!(source.position(0, 2, Encoding::Utf8), None);
        assert_eq!(
            source.byte_offset(Position::new(0, 2), Encoding::Utf16),
            None
        );
        assert_eq!(
            source.byte_offset(Position::new(0, 4), Encoding::Utf16),
            Some(7)
        );
        assert_eq!(source.full_range(Encoding::Utf16).end, Position::new(2, 0));
    }

    #[test]
    fn local_uris_are_reversible_and_cannot_escape_the_workspace() {
        let root = Path::new("/repo one");
        let relative = Path::new("a# b?é.rs");
        assert_eq!(
            relative_uri(root, &file_uri(&root.join(relative))).as_deref(),
            Some(relative)
        );
        for invalid in [
            "file://other/repo%20one/a",
            "file:///repo%20one/%2e%2e/a",
            "file:///repo%20one/.git/config",
            "file:///repo%20one/a%2fb",
            "https://example.test/a",
        ] {
            assert_eq!(relative_uri(root, invalid), None, "{invalid}");
        }
    }
}
