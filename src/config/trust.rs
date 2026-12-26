// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Remembered trust for the checked-in `.remeow` directory. A decision applies
//! to exact file contents and lives outside the repository.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

const DIRECTORY: &str = ".remeow";
const MAX_FILES: usize = 512;
const MAX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_DEPTH: usize = 8;
const MAX_VERSIONS: usize = 32;
const MAX_RECORD: u64 = 4 * 1024 * 1024;

type Files = BTreeMap<String, String>;

/// Exact trusted contents that must still be present before a program runs.
#[derive(Clone, Debug)]
pub(crate) struct Guard {
    root: PathBuf,
    fingerprint: String,
}

impl Guard {
    #[cfg(test)]
    pub(crate) fn current(root: &Path) -> Self {
        Self {
            root: root.into(),
            fingerprint: fingerprint(&files(root).unwrap()),
        }
    }

    pub(crate) fn verify(&self) -> Result<()> {
        ensure!(
            fingerprint(&files(&self.root)?) == self.fingerprint,
            "workspace config changed after it was trusted; review it with remeow config trust, then use :reload"
        );
        Ok(())
    }
}

// The guard is evidence about an origin, not part of its identity.
impl PartialEq for Guard {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for Guard {}

#[derive(Debug)]
pub(super) enum Decision {
    Trusted(Guard),
    Declined,
    Unknown,
}

#[derive(Default, Deserialize, Serialize)]
struct Record {
    #[serde(default)]
    trusted: Vec<Files>,
    #[serde(default)]
    declined: Option<String>,
}

pub(super) struct Store {
    root: PathBuf,
    project: PathBuf,
    key: String,
}

impl Store {
    pub(super) fn new(root: PathBuf, project: PathBuf, key: String) -> Self {
        Self { root, project, key }
    }

    fn path(&self, create: bool) -> Result<PathBuf> {
        crate::store::workspace_trust_path(&self.root, &self.project, &self.key, create)
    }

    fn record(&self) -> Result<Record> {
        let path = self.path(false)?;
        match fs::symlink_metadata(&path) {
            Ok(metadata) => ensure!(metadata.is_file(), "expected a regular trust record"),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Record::default()),
            Err(error) => return Err(error.into()),
        }
        let file = File::open(path)?;
        crate::store::verify_private_file(&file)?;
        let mut bytes = Vec::new();
        file.take(MAX_RECORD).read_to_end(&mut bytes)?;
        // An unreadable record grants nothing.
        Ok(serde_json::from_slice(&bytes).unwrap_or_default())
    }

    fn save(&self, record: &Record) -> Result<()> {
        let path = self.path(true)?;
        let mut file = tempfile::NamedTempFile::new_in(path.parent().expect("trust directory"))?;
        file.write_all(&serde_json::to_vec(record)?)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }

    pub(super) fn decision(&self) -> Result<Decision> {
        let record = self.record()?;
        if record.trusted.is_empty() && record.declined.is_none() {
            return Ok(Decision::Unknown);
        }
        let files = files(&self.root)?;
        let fingerprint = fingerprint(&files);
        Ok(if record.trusted.contains(&files) {
            Decision::Trusted(Guard {
                root: self.root.clone(),
                fingerprint,
            })
        } else if record.declined.as_ref() == Some(&fingerprint) {
            Decision::Declined
        } else {
            Decision::Unknown
        })
    }

    /// Return current contents and the names that differ from the last trusted version.
    pub(super) fn compare(&self) -> Result<(Files, Option<Vec<String>>)> {
        let current = files(&self.root)?;
        let changed = self.record()?.trusted.last().map(|previous| {
            current
                .keys()
                .chain(previous.keys())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .filter(|name| current.get(*name) != previous.get(*name))
                .cloned()
                .collect()
        });
        Ok((current, changed))
    }

    /// Remember a decision only for the contents that were presented.
    pub(super) fn decide(&self, reviewed: Files, trust: bool) -> Result<()> {
        ensure!(
            files(&self.root)? == reviewed,
            "workspace config changed during review; try again"
        );
        let mut record = self.record()?;
        record.trusted.retain(|version| version != &reviewed);
        record.declined = None;
        if trust {
            record.trusted.push(reviewed);
            let excess = record.trusted.len().saturating_sub(MAX_VERSIONS);
            record.trusted.drain(..excess);
        } else {
            record.declined = Some(fingerprint(&reviewed));
        }
        self.save(&record)
    }

    pub(super) fn forget(&self) -> Result<bool> {
        match fs::remove_file(self.path(false)?) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
}

fn fingerprint(files: &Files) -> String {
    let mut digest = blake3::Hasher::new();
    for (name, value) in files {
        for part in [name, value] {
            digest.update(&(part.len() as u64).to_be_bytes());
            digest.update(part.as_bytes());
        }
    }
    digest.finalize().to_hex().to_string()
}

fn files(root: &Path) -> Result<Files> {
    let mut found = Files::new();
    let mut bytes = 0;
    collect(&root.join(DIRECTORY), "", 0, &mut bytes, &mut found)
        .context("read the .remeow directory")?;
    Ok(found)
}

fn collect(
    directory: &Path,
    prefix: &str,
    depth: usize,
    bytes: &mut u64,
    found: &mut Files,
) -> Result<()> {
    ensure!(depth < MAX_DEPTH, "directories are nested too deeply");
    ensure!(
        fs::symlink_metadata(directory)?.is_dir(),
        "expected a real directory"
    );
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .ok()
            .context("file names must be UTF-8")?;
        let name = format!("{prefix}{name}");
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.is_dir() {
            collect(&path, &format!("{name}/"), depth + 1, bytes, found)?;
            continue;
        }
        ensure!(
            metadata.is_file(),
            "{name:?} must be a regular file to be trusted"
        );
        ensure!(found.len() < MAX_FILES, "too many files");
        let mut digest = blake3::Hasher::new();
        *bytes += io::copy(
            &mut File::open(&path)?.take(MAX_BYTES + 1 - *bytes),
            &mut digest,
        )?;
        ensure!(*bytes <= MAX_BYTES, "files exceed 8 MiB");
        #[cfg(unix)]
        let executable = {
            use std::os::unix::fs::PermissionsExt as _;
            metadata.permissions().mode() & 0o111 != 0
        };
        #[cfg(not(unix))]
        let executable = false;
        found.insert(
            name,
            format!(
                "{}{}",
                digest.finalize().to_hex(),
                if executable { "+x" } else { "" }
            ),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, PathBuf, Store) {
        let area = tempfile::tempdir().unwrap();
        let root = area.path().canonicalize().unwrap();
        let project = root.join(DIRECTORY);
        fs::create_dir(&project).unwrap();
        fs::write(project.join("config.star"), "settings = config()\n").unwrap();
        let store = Store::new(root, project.clone(), "key".into());
        (area, project, store)
    }

    fn trust(store: &Store) {
        let (files, _) = store.compare().unwrap();
        store.decide(files, true).unwrap();
        assert!(matches!(store.decision().unwrap(), Decision::Trusted(_)));
    }

    #[test]
    fn a_damaged_record_and_a_change_during_the_review_grant_nothing() {
        let (_area, project, store) = fixture();
        let (files, changed) = store.compare().unwrap();
        assert!(changed.is_none());
        fs::write(project.join("config.star"), "settings = config() # other\n").unwrap();
        let error = store.decide(files, true).unwrap_err().to_string();
        assert!(error.contains("changed during review"), "{error}");
        assert!(matches!(store.decision().unwrap(), Decision::Unknown));

        trust(&store);
        let record = store.path(false).unwrap();
        let bytes = fs::read(&record).unwrap();
        fs::write(&record, &bytes[..bytes.len() / 2]).unwrap();
        assert!(matches!(store.decision().unwrap(), Decision::Unknown));

        trust(&store);
        assert!(store.forget().unwrap());
        assert!(!store.forget().unwrap());
        assert!(matches!(store.decision().unwrap(), Decision::Unknown));
    }

    #[test]
    fn a_trusted_version_counts_again_and_a_refusal_holds_for_one() {
        let (_area, project, store) = fixture();
        let config = project.join("config.star");
        trust(&store);
        fs::write(&config, "settings = config() # other\n").unwrap();
        fs::write(project.join("module.star"), "").unwrap();
        let (files, changed) = store.compare().unwrap();
        assert_eq!(changed.unwrap(), ["config.star", "module.star"]);
        store.decide(files, false).unwrap();
        assert!(matches!(store.decision().unwrap(), Decision::Declined));
        fs::remove_file(project.join("module.star")).unwrap();
        assert!(matches!(store.decision().unwrap(), Decision::Unknown));
        fs::write(&config, "settings = config()\n").unwrap();
        assert!(matches!(store.decision().unwrap(), Decision::Trusted(_)));
    }

    #[test]
    fn what_cannot_be_reviewed_completely_cannot_be_trusted() {
        let refused = |change: fn(&Path), reason: &str| {
            let (_area, project, store) = fixture();
            trust(&store);
            change(&project);
            for error in [
                store.compare().map(|_| ()).unwrap_err(),
                store.decision().map(|_| ()).unwrap_err(),
            ] {
                let error = format!("{error:#}");
                assert!(error.contains(reason), "{error}");
            }
        };
        refused(
            |project| {
                fs::create_dir_all(project.join("a/b/c/d/e/f/g/h")).unwrap();
            },
            "nested too deeply",
        );
        refused(
            |project| {
                for index in 0..MAX_FILES {
                    fs::write(project.join(index.to_string()), "").unwrap();
                }
            },
            "too many files",
        );
        refused(
            |project| {
                let file = File::create(project.join("large")).unwrap();
                file.set_len(MAX_BYTES).unwrap();
            },
            "exceed 8 MiB",
        );
        #[cfg(unix)]
        refused(
            |project| {
                std::os::unix::fs::symlink("config.star", project.join("link")).unwrap();
            },
            "must be a regular file",
        );
    }
}
