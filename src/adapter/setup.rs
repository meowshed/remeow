// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Installation of the local ReMeow pieces of an agent integration.

use std::{
    collections::BTreeMap,
    env,
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{Outcome, effects::run_bounded, profile::named_command};

const VERSION: u32 = 1;
const MANIFEST: &str = ".remeow-installation.json";
const LOCK: &str = ".remeow-installation.lock";
const MAX_FILE: u64 = 512 * 1024;
const RECEIVER: &[u8] = include_bytes!("../../examples/agents/remeow-receiver.sh");
const CODEX: &[u8] = include_bytes!("../../examples/agents/remeow-codex");
const TERMINAL_REGISTRY: &[u8] = include_bytes!("../../examples/agents/remeow_terminal.py");
const CODEX_HOOKS: &str = include_str!("../../examples/agents/codex-hooks.json");
const OPENCODE: &[u8] = include_bytes!("../../examples/agents/remeow-opencode");
const OPENCODE_PLUGIN: &[u8] = include_bytes!("../../examples/agents/opencode-plugin/index.js");
const OPENCODE_PACKAGE: &[u8] =
    include_bytes!("../../examples/agents/opencode-plugin/package.json");

#[derive(Clone, Copy, Debug, Serialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    Codex,
    Opencode,
}

#[derive(Clone, Copy, Debug, Serialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    User,
    Project,
}

type Inventory = BTreeMap<PathBuf, String>;

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Manifest {
    version: u32,
    files: Inventory,
    pending: Option<Pending>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Pending {
    after: Inventory,
    operation: Operation,
}

#[derive(Clone, Copy, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Operation {
    Install,
    Uninstall,
}

struct Asset {
    path: PathBuf,
    bytes: Vec<u8>,
    executable: bool,
}

struct Plan {
    steps: Vec<Step>,
    after: Inventory,
    conflict: bool,
}

#[derive(Serialize)]
struct Step {
    path: PathBuf,
    action: StepAction,
    #[serde(skip)]
    expected: Option<String>,
}

#[derive(Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum StepAction {
    Create,
    Update,
    Remove,
    Unchanged,
    Conflict,
}

pub struct Setup {
    preset: Preset,
    scope: Scope,
    root: PathBuf,
    source: PathBuf,
}

impl Preset {
    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Opencode => "opencode",
        }
    }

    fn helper(self) -> &'static str {
        match self {
            Self::Codex => "remeow-codex",
            Self::Opencode => "remeow-opencode",
        }
    }

    fn version_supported(self, text: &str) -> bool {
        let version = text.trim().strip_prefix(match self {
            Self::Codex => "codex-cli 0.174.",
            Self::Opencode => "opencode v2.5.",
        });
        version.is_some_and(|patch| {
            !patch.is_empty() && patch.bytes().all(|byte| byte.is_ascii_digit())
        })
    }
}

impl Setup {
    pub fn new(preset: Preset, scope: Scope, cwd: &Path) -> Result<Self> {
        let source = cwd.canonicalize()?;
        let root = match scope {
            Scope::User => match preset {
                Preset::Codex => env::var_os("CODEX_HOME")
                    .map(PathBuf::from)
                    .map_or_else(|| Ok::<_, anyhow::Error>(home()?.join(".codex")), Ok)?,
                Preset::Opencode => absolute_env("XDG_CONFIG_HOME").map_or_else(
                    || Ok(home()?.join(".config/opencode")),
                    |base| Ok::<_, anyhow::Error>(base.join("opencode")),
                )?,
            },
            Scope::Project => {
                let root = crate::config::workspace_root(cwd)?;
                root.join(match preset {
                    Preset::Codex => ".codex",
                    Preset::Opencode => ".opencode",
                })
            }
        };
        let root = absolute_destination(&root)?;
        Ok(Self {
            preset,
            scope,
            root,
            source,
        })
    }

    pub fn installed(&self) -> Result<Value> {
        let manifest = self.load()?;
        Ok(json!({
            "preset": self.preset, "scope": self.scope, "root": self.root,
            "installed": !manifest.files.is_empty(), "pending": manifest.pending.is_some(),
            "preset_version": VERSION,
        }))
    }

    pub fn install(&self, server: &str, dry_run: bool) -> Result<(Value, bool)> {
        let assets = self.assets(server)?;
        self.apply(Operation::Install, &assets, dry_run)
    }

    pub fn uninstall(&self, dry_run: bool) -> Result<(Value, bool)> {
        self.apply(Operation::Uninstall, &[], dry_run)
    }

    pub async fn doctor(&self, cancel: &CancellationToken) -> Result<(Value, bool)> {
        let manifest = self.load()?;
        let mut probes = Vec::new();
        let healthy = match named_command(self.preset.name()) {
            Ok(mut command) => {
                command.arg("--version");
                match run_bounded(command, String::new(), Duration::from_secs(3), 4096, cancel)
                    .await
                {
                    Ok(Outcome::ProcessExited { stdout, .. }) => {
                        let supported = self.preset.version_supported(&stdout);
                        probes.push(json!({"name":"native_cli", "status": if supported { "passed" } else { "unsupported" },
                            "version": crate::vcs::display_text(stdout.trim())}));
                        supported
                    }
                    Ok(_) => unreachable!("version command is a process"),
                    Err(error) => {
                        probes.push(json!({"name":"native_cli", "status":"failed", "detail":crate::vcs::display_text(&error.to_string())}));
                        false
                    }
                }
            }
            Err(_) => {
                probes.push(json!({"name":"native_cli", "status":"missing", "detail":"Install the provider CLI and put it on PATH"}));
                false
            }
        };
        let shell = ["python3", "bash"].into_iter().map(|name| json!({
            "name": name, "status": if super::profile::resolve_executable(name).is_ok() { "passed" } else { "missing" }
        })).collect::<Vec<_>>();
        let helper_tools = shell.iter().all(|probe| probe["status"] == "passed");
        probes.extend(shell);
        let mut valid = !manifest.files.is_empty() && manifest.pending.is_none();
        for (path, expected) in &manifest.files {
            let current = digest(&self.root.join(path))?;
            let status = if current.as_ref() == Some(expected) {
                "passed"
            } else if current.is_some() {
                "edited"
            } else {
                "missing"
            };
            valid &= status == "passed";
            probes.push(json!({"name":"owned_file", "path":path, "status":status}));
        }
        let binding = crate::vcs::discover_workspace(&self.source, None)
            .ok()
            .and_then(|workspace| {
                crate::store::Store::existing(&workspace)
                    .ok()
                    .flatten()
                    .and_then(|store| {
                        store
                            .active_agent(crate::store::DEFAULT_SESSION)
                            .ok()
                            .flatten()
                    })
            });
        probes.push(json!({"name":"binding", "status": if binding.is_some() { "observed" } else { "unknown" },
            "id":binding.map(|binding| binding.id)}));
        let next = match self.preset {
            Preset::Codex => "Open /hooks in a native Codex session to review hook trust",
            Preset::Opencode => {
                "Open the configured authenticated OpenCode session and invoke /remeow"
            }
        };
        let ok = healthy && valid && helper_tools;
        Ok((
            json!({
                "version": 1, "preset":self.preset, "scope":self.scope, "root":self.root,
                "result":if ok { "ready" } else { "needs_attention" }, "pending":manifest.pending.is_some(),
                "probes":probes, "next":next, "helper":self.root.join("remeow").join(self.preset.helper())
            }),
            ok,
        ))
    }

    fn paths(&self) -> &'static [&'static str] {
        match self.preset {
            Preset::Codex => &[
                "remeow/remeow-codex",
                "remeow/remeow-receiver.sh",
                "remeow/remeow_terminal.py",
                "hooks.json",
            ],
            Preset::Opencode => &[
                "remeow/remeow-opencode",
                "remeow/remeow-receiver.sh",
                "plugins/remeow/index.js",
                "plugins/remeow/pickup.js",
                "plugins/remeow/package.json",
            ],
        }
    }

    fn assets(&self, server: &str) -> Result<Vec<Asset>> {
        let asset = |path: &str, bytes: &[u8], executable| Asset {
            path: path.into(),
            bytes: bytes.to_vec(),
            executable,
        };
        let mut assets = vec![asset("remeow/remeow-receiver.sh", RECEIVER, true)];
        let helper = self.root.join("remeow").join(self.preset.helper());
        let helper = helper.to_str().context("agent helper needs a UTF-8 path")?;
        match self.preset {
            Preset::Codex => {
                let shell_word = format!("'{}'", helper.replace('\'', "'\"'\"'"));
                let mut hooks: Value = serde_json::from_str(CODEX_HOOKS)?;
                for event in hooks["hooks"]
                    .as_object_mut()
                    .expect("bundled hooks")
                    .values_mut()
                {
                    event[0]["hooks"][0]["command"] = json!(format!("{shell_word} hook"));
                }
                assets.push(asset("remeow/remeow-codex", CODEX, true));
                assets.push(asset("remeow/remeow_terminal.py", TERMINAL_REGISTRY, false));
                assets.push(asset(
                    "hooks.json",
                    &serde_json::to_vec_pretty(&hooks)?,
                    false,
                ));
            }
            Preset::Opencode => {
                validate_endpoint(server)?;
                let launcher = format!(
                    "import plugin from './pickup.js'\nexport default {{ ...plugin, setup(ctx) {{\n  return plugin.setup({{ ...ctx, options: {{ ...ctx.options, server: {}, receiver: {} }} }})\n}} }}\n",
                    serde_json::to_string(server)?,
                    serde_json::to_string(helper)?,
                );
                assets.extend([
                    asset("remeow/remeow-opencode", OPENCODE, true),
                    asset("plugins/remeow/index.js", launcher.as_bytes(), false),
                    asset("plugins/remeow/pickup.js", OPENCODE_PLUGIN, false),
                    asset("plugins/remeow/package.json", OPENCODE_PACKAGE, false),
                ]);
            }
        }
        Ok(assets)
    }

    fn load(&self) -> Result<Manifest> {
        let file = self.root.join(MANIFEST);
        let Some(bytes) = read_regular(&file)? else {
            return Ok(Manifest {
                version: VERSION,
                ..Manifest::default()
            });
        };
        let manifest: Manifest =
            serde_json::from_slice(&bytes).context("invalid ReMeow agent ownership manifest")?;
        ensure!(
            manifest.version == VERSION,
            "unsupported agent installation manifest"
        );
        for (path, hash) in manifest
            .files
            .iter()
            .chain(manifest.pending.iter().flat_map(|pending| &pending.after))
        {
            ensure!(
                self.paths()
                    .iter()
                    .any(|allowed| path == Path::new(allowed))
                    && hash.len() == 64
                    && hash.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "invalid managed agent file"
            );
        }
        Ok(manifest)
    }

    fn plan(&self, manifest: &Manifest, assets: &[Asset], operation: Operation) -> Result<Plan> {
        let desired = assets
            .iter()
            .map(|asset| (asset.path.clone(), hash(&asset.bytes)))
            .collect::<Inventory>();
        let mut after = BTreeMap::new();
        let mut steps = Vec::new();
        let mut conflict = false;
        for path in self.paths().iter().map(PathBuf::from) {
            let owned = manifest.files.get(&path);
            let current = digest(&self.root.join(&path))?;
            let next = desired.get(&path);
            let pending = manifest
                .pending
                .as_ref()
                .and_then(|item| item.after.get(&path));
            // An interrupted setup leaves some files as before and some as planned.
            let ours =
                current.is_some() && (current.as_ref() == owned || current.as_ref() == pending);
            let known = owned.or(pending);
            let action = match (operation, &current, next) {
                (Operation::Install, Some(now), Some(want)) if ours && now == want => {
                    StepAction::Unchanged
                }
                (Operation::Install, None, Some(_)) => StepAction::Create,
                (Operation::Install, Some(_), Some(_)) if ours => StepAction::Update,
                (Operation::Install, _, Some(_)) => StepAction::Conflict,
                (Operation::Uninstall, Some(_), _) if ours => StepAction::Remove,
                (Operation::Uninstall, Some(_), _) if known.is_some() => StepAction::Conflict,
                _ => continue,
            };
            conflict |= action == StepAction::Conflict;
            if let Some(keep) = if action == StepAction::Conflict {
                known
            } else {
                next
            } {
                after.insert(path.clone(), keep.clone());
            }
            steps.push(Step {
                path,
                action,
                expected: current,
            });
        }
        Ok(Plan {
            steps,
            after,
            conflict,
        })
    }

    fn apply(
        &self,
        operation: Operation,
        assets: &[Asset],
        dry_run: bool,
    ) -> Result<(Value, bool)> {
        let absent = operation == Operation::Uninstall && !self.root.join(MANIFEST).try_exists()?;
        let _lock = if dry_run || absent {
            None
        } else {
            create_directory(&self.root)?;
            let path = self.root.join(LOCK);
            let file = regular_open()
                .create(true)
                .read(true)
                .write(true)
                .truncate(false)
                .open(path)?;
            ensure!(
                file.metadata()?.is_file(),
                "agent installation lock must be a regular file"
            );
            file.try_lock()
                .context("another agent installation is in progress")?;
            Some(file)
        };
        let mut manifest = self.load()?;
        let mut plan = self.plan(&manifest, assets, operation)?;
        if !dry_run && !absent && !(operation == Operation::Install && plan.conflict) {
            let path = self.root.join(MANIFEST);
            // The files that are ours now, also those of an interrupted setup.
            for step in &plan.steps {
                if step.action != StepAction::Conflict
                    && let Some(now) = &step.expected
                {
                    manifest.files.insert(step.path.clone(), now.clone());
                }
            }
            manifest.pending = Some(Pending {
                after: plan.after.clone(),
                operation,
            });
            write_atomic(&path, &serde_json::to_vec_pretty(&manifest)?, false, true)?;
            for step in &plan.steps {
                let path = self.root.join(&step.path);
                ensure!(
                    digest(&path)? == step.expected,
                    "managed path changed during setup: {}",
                    path.display()
                );
                match step.action {
                    StepAction::Create | StepAction::Update => {
                        let asset = assets
                            .iter()
                            .find(|asset| asset.path == step.path)
                            .context("missing planned asset")?;
                        write_atomic(
                            &path,
                            &asset.bytes,
                            asset.executable,
                            step.expected.is_some(),
                        )?;
                    }
                    StepAction::Remove => fs::remove_file(&path)?,
                    _ => {}
                }
            }
            manifest.files = std::mem::take(&mut plan.after);
            manifest.pending = None;
            write_atomic(&path, &serde_json::to_vec_pretty(&manifest)?, false, true)?;
        }
        Ok((
            json!({
                "version":1, "preset_version":VERSION, "preset":self.preset, "scope":self.scope,
                "root":self.root, "result": if plan.conflict { "conflict" } else if dry_run { "preview" } else { "applied" },
                "steps":plan.steps, "helper":self.root.join("remeow").join(self.preset.helper())
            }),
            !plan.conflict,
        ))
    }
}

fn home() -> Result<PathBuf> {
    absolute_env("HOME").context("HOME must be an absolute path")
}

fn absolute_env(key: &str) -> Option<PathBuf> {
    env::var_os(key)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

fn absolute_destination(path: &Path) -> Result<PathBuf> {
    ensure!(
        path.is_absolute() && !path.components().any(|part| part == Component::ParentDir),
        "integration directory must be absolute"
    );
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            ensure!(
                metadata.is_dir(),
                "integration directory must be a real directory"
            );
            Ok(path.canonicalize()?)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(absolute_destination(
            path.parent().context("invalid integration directory")?,
        )?
        .join(
            path.file_name()
                .context("invalid integration directory name")?,
        )),
        Err(error) => Err(error.into()),
    }
}

fn create_directory(directory: &Path) -> Result<()> {
    ensure!(
        absolute_destination(directory)? == directory,
        "configuration directory changed"
    );
    fs::create_dir_all(directory)?;
    ensure!(
        directory.canonicalize()? == directory,
        "configuration directory changed during setup"
    );
    Ok(())
}

fn read_regular(path: &Path) -> Result<Option<Vec<u8>>> {
    let Some(parent) = path.parent() else {
        return Ok(None);
    };
    ensure!(
        absolute_destination(parent)? == parent,
        "configuration parent changed"
    );
    match fs::symlink_metadata(path) {
        Ok(metadata) => ensure!(
            metadata.is_file() && metadata.len() <= MAX_FILE,
            "expected a small regular agent file at {}",
            path.display()
        ),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let mut bytes = Vec::new();
    let file = regular_open().read(true).open(path)?;
    ensure!(file.metadata()?.is_file(), "expected a regular agent file");
    file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_FILE,
        "agent file exceeds its byte budget"
    );
    Ok(Some(bytes))
}

fn regular_open() -> OpenOptions {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
            .mode(0o600);
    }
    options
}

fn digest(path: &Path) -> Result<Option<String>> {
    Ok(read_regular(path)?.map(|bytes| hash(&bytes)))
}

fn hash(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

fn write_atomic(path: &Path, bytes: &[u8], executable: bool, replace: bool) -> Result<()> {
    let parent = path
        .parent()
        .context("managed agent file needs a directory")?;
    create_directory(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    #[cfg(unix)]
    if executable {
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    let _ = executable;
    file.as_file().sync_all()?;
    if replace {
        file.persist(path)?;
    } else {
        file.persist_noclobber(path)?;
    }
    Ok(())
}

fn validate_endpoint(server: &str) -> Result<()> {
    let port = server
        .strip_prefix("http://127.0.0.1:")
        .or_else(|| server.strip_prefix("http://[::1]:"));
    ensure!(
        port.is_some_and(|port| port.parse::<u16>().is_ok_and(|value| value != 0)),
        "provide an HTTP loopback address and port for OpenCode"
    );
    Ok(())
}
