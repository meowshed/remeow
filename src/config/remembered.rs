// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Choices made in the interface. They are kept in private files outside the
//! repository, and a value in the configuration or on the command line wins.

use std::io::Write as _;

use anyhow::{Context, Result};

use super::KeySet;

const KEYS: &str = "keys";
const SCHEME: &str = "scheme";
const MOUSE: &str = "mouse";
const SCREEN_READER: &str = "screen-reader";

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Remembered {
    pub keys: Option<KeySet>,
    pub scheme: Option<String>,
    pub mouse: Option<bool>,
    pub screen_reader: Option<bool>,
}

impl Remembered {
    /// Read the saved choices. An unreadable one counts as not made.
    pub fn load() -> Self {
        Self {
            keys: read(KEYS).and_then(|value| value.parse().ok()),
            scheme: read(SCHEME).filter(|id| !id.is_empty()),
            mouse: read_switch(MOUSE),
            screen_reader: read_switch(SCREEN_READER),
        }
    }

    pub(crate) fn keep_keys(&mut self, keys: KeySet) -> Result<()> {
        self.keys = Some(keys);
        write(KEYS, keys.name())
    }

    pub(crate) fn keep_scheme(&mut self, id: &str) -> Result<()> {
        self.scheme = Some(id.to_owned());
        write(SCHEME, id)
    }

    pub(crate) fn keep_mouse(&mut self, on: bool) -> Result<()> {
        self.mouse = Some(on);
        write_switch(MOUSE, on)
    }

    pub(crate) fn keep_screen_reader(&mut self, on: bool) -> Result<()> {
        self.screen_reader = Some(on);
        write_switch(SCREEN_READER, on)
    }
}

fn read(name: &str) -> Option<String> {
    let path = crate::store::choice_path(name, false).ok()?;
    Some(std::fs::read_to_string(path).ok()?.trim().to_owned())
}

fn read_switch(name: &str) -> Option<bool> {
    match read(name)?.as_str() {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

fn write_switch(name: &str, on: bool) -> Result<()> {
    write(name, if on { "on" } else { "off" })
}

fn write(name: &str, value: &str) -> Result<()> {
    let path = crate::store::choice_path(name, true)?;
    let directory = path.parent().context("state directory")?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    writeln!(file, "{value}")?;
    file.persist(path)?;
    Ok(())
}
