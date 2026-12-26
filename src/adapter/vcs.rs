// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{
    Target,
    effects::run_bounded_bytes,
    profile::{Profile, resolve_executable, vcs_fingerprint},
};
use crate::{
    config::{CommandProfile, Entry, Purpose, Settings, load::prepare_adapter},
    store::backend_approval_path,
};

pub(crate) const METADATA_BYTES: usize = 2 * 1024 * 1024;
pub(crate) const FILE_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug)]
pub(crate) struct Provider {
    pub id: String,
    pub root: PathBuf,
    pub marker: PathBuf,
    source: PathBuf,
    origin: crate::config::Origin,
    module: PathBuf,
    profiles: BTreeMap<String, Entry<CommandProfile>>,
    absent_metadata: Vec<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    profile: String,
    #[serde(default)]
    args: BTreeMap<String, Value>,
    #[serde(default = "super::timeout")]
    timeout_ms: u32,
}

struct Approval {
    token: String,
    preview: Value,
    executables: BTreeMap<String, (PathBuf, String)>,
}

impl Provider {
    pub(crate) fn new(id: &str, root: &Path, settings: &Settings) -> Result<Self> {
        let entry = settings
            .backends
            .get(id)
            .context("unknown configured VCS backend")?;
        let source = entry
            .origin
            .source
            .clone()
            .context("VCS backend needs a config origin")?;
        let profiles = entry
            .value
            .profiles
            .iter()
            .map(|name| {
                let profile = settings
                    .command_profiles
                    .get(name)
                    .context("missing VCS read profile")?;
                ensure!(
                    profile.value.purpose == Purpose::VcsRead
                        && profile.value.target_kind.as_deref() == Some("vcs"),
                    "VCS profile must use purpose vcs-read and target kind vcs"
                );
                Ok((name.clone(), profile.clone()))
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            id: id.into(),
            root: root.into(),
            marker: entry
                .value
                .marker
                .clone()
                .context("configured backend has no repository marker")?,
            source,
            origin: entry.origin.clone(),
            module: entry.value.module.clone(),
            profiles,
            absent_metadata: entry.value.absent_metadata.clone(),
        })
    }

    fn context(&self) -> Result<Value> {
        self.origin.verify()?;
        let worktree = self
            .root
            .to_str()
            .context("VCS module requires a UTF-8 repository root")?;
        ensure!(
            self.root.canonicalize()? == self.root
                && fs::symlink_metadata(self.root.join(&self.marker))?.is_dir(),
            "VCS repository root or marker changed"
        );
        for path in &self.absent_metadata {
            let control_path = self.root.join(&self.marker).join(path);
            match fs::symlink_metadata(&control_path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
                Ok(_) => anyhow::bail!(
                    "the {:?} backend does not support repositories containing {}",
                    self.id,
                    crate::vcs::display_path(&self.marker.join(path))
                ),
            }
        }
        Ok(json!({ "backend": self.id, "worktree": worktree }))
    }

    fn approval(
        &self,
        sources: &BTreeMap<PathBuf, String>,
        cancel: &CancellationToken,
    ) -> Result<Approval> {
        let mut executables = BTreeMap::new();
        let mut plans = Vec::new();
        for (id, entry) in &self.profiles {
            let executable = resolve_executable(&entry.value.argv[0])?;
            let digest = vcs_fingerprint(&executable, cancel)?;
            plans.push(json!({
                "id": id, "executable": executable, "fingerprint": digest,
                "origin": entry.origin.source,
                "argv": entry.value.argv,
                "environment_names": entry.value.env_allow.iter().chain(entry.value.env_set.keys()).collect::<Vec<_>>(),
                "profile_digest": blake3::hash(&serde_json::to_vec(&entry.value)?).to_hex().to_string()
            }));
            executables.insert(id.clone(), (executable, digest));
        }
        let modules = sources
            .iter()
            .map(|(path, digest)| json!([path, digest]))
            .collect::<Vec<_>>();
        let preview = json!({
            "version": 1, "provider": self.id, "root": self.root, "marker": self.marker,
            "source": self.source, "module": self.module, "modules": modules, "profiles": plans,
            "absent_metadata": self.absent_metadata
        });
        let token = blake3::hash(&serde_json::to_vec(&preview)?)
            .to_hex()
            .to_string();
        Ok(Approval {
            token,
            preview,
            executables,
        })
    }

    fn approved(&self, token: &str) -> Result<bool> {
        let path = backend_approval_path(&self.root, &self.marker, &self.id, false)?;
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.into()),
        };
        ensure!(metadata.is_file(), "expected a regular VCS approval record");
        let mut saved = String::new();
        File::open(path)?.take(65).read_to_string(&mut saved)?;
        Ok(saved == token)
    }

    pub(crate) fn doctor(
        &self,
        approve: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<Value> {
        let context = self.context()?;
        let request = json!({"operation": "probe"});
        let (_, sources) = prepare_adapter(
            &self.source,
            &self.module,
            "prepare",
            &request,
            &context,
            cancel,
        )?;
        let approval = self.approval(&sources, cancel)?;
        if let Some(token) = approve {
            ensure!(
                token == approval.token,
                "VCS approval changed; rerun doctor"
            );
            let path = backend_approval_path(&self.root, &self.marker, &self.id, true)?;
            let mut file =
                tempfile::NamedTempFile::new_in(path.parent().expect("approval directory"))?;
            file.write_all(token.as_bytes())?;
            file.as_file().sync_all()?;
            file.persist(path)?;
        }
        let approved = self.approved(&approval.token)?;
        let probe = if approved {
            Some(self.metadata(request, cancel)?)
        } else {
            None
        };
        Ok(json!({
            "status": if approved { "ready" } else { "approval_required" },
            "approval": approval.token, "plan": approval.preview, "probe": probe
        }))
    }

    pub(crate) fn metadata(&self, request: Value, cancel: &CancellationToken) -> Result<Value> {
        self.run(request, false, cancel).and_then(|output| {
            serde_json::from_slice(&output).context("invalid VCS provider metadata")
        })
    }

    pub(crate) fn file(&self, request: Value, cancel: &CancellationToken) -> Result<Vec<u8>> {
        self.run(request, true, cancel)
    }

    fn run(&self, request: Value, raw: bool, cancel: &CancellationToken) -> Result<Vec<u8>> {
        let context = self.context()?;
        let (recipe, sources) = prepare_adapter(
            &self.source,
            &self.module,
            "prepare",
            &request,
            &context,
            cancel,
        )?;
        let recipe: Recipe = serde_json::from_value(recipe).context("invalid VCS read recipe")?;
        let approval = self.approval(&sources, cancel)?;
        ensure!(
            self.approved(&approval.token)?,
            "VCS backend {:?} needs approval in this repository; run remeow vcs doctor {}",
            self.id,
            self.id
        );
        let entry = self
            .profiles
            .get(&recipe.profile)
            .context("VCS recipe uses a profile outside its allowlist")?;
        let (executable, identity) = &approval.executables[&recipe.profile];
        let target = Target {
            id: self.id.clone(),
            kind: "vcs".into(),
            fields: BTreeMap::from([("worktree".into(), self.root.to_string_lossy().into())]),
        };
        let profile = Profile::resolve(
            &recipe.profile,
            entry,
            &target,
            recipe.args,
            recipe.timeout_ms,
            &self.root,
            cancel,
        )?;
        ensure!(
            &profile.executable == executable && profile.executable_identity() == identity,
            "VCS profile executable changed after approval"
        );
        let limit = if raw { FILE_BYTES } else { METADATA_BYTES };
        let timeout = Duration::from_millis(u64::from(profile.timeout_ms));
        let transport = async {
            run_bounded_bytes(
                profile.command().into(),
                String::new(),
                timeout,
                limit,
                entry.value.allow_no_match && !raw,
                cancel,
            )
            .await
        };
        let (stdout, _) = if let Ok(handle) = tokio::runtime::Handle::try_current() {
            tokio::task::block_in_place(|| handle.block_on(transport))?
        } else {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(transport)?
        };
        if raw {
            return Ok(stdout);
        }
        let output = json!({ "request": request, "stdout": String::from_utf8(stdout)? });
        let (decoded, observed) = prepare_adapter(
            &self.source,
            &self.module,
            "decode",
            &output,
            &context,
            cancel,
        )?;
        ensure!(sources == observed, "VCS module changed during the read");
        Ok(serde_json::to_vec(&decoded)?)
    }
}
