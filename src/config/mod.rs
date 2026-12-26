// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Validated, declarative Starlark settings. Loading settings does not launch
//! servers, command profiles, or extension modules.

mod construct;
pub(crate) mod dashboard;
pub(crate) mod invocation;
pub(crate) mod keys;
pub(crate) mod load;
mod project;
mod remembered;
mod schema;
pub(crate) mod theme;
pub use keys::KeySet;
pub use remembered::Remembered;
pub(crate) mod trust;

use std::{
    collections::BTreeMap,
    env, fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

pub use crate::review::risk::{Preferences as RiskPreferences, Rule as RiskRule};
pub use keys::{Command, Keymap};
pub use schema::{
    Adapter, AgentDefaults, AgentDefinition, Backend, BorderGlyphs, BorderPreset, BorderStyle,
    ColorDepth, ColorMode, CommandProfile, EditorAdapter, LanguageServer, Lifecycle, Mouse,
    Parameter, Purpose, ReadingPreferences, SCHEMA_VERSION, Storage, ThemePreset,
};
pub(crate) use theme::relative_luminance;
pub use theme::{Look, Theme, ThemeColor, ThemePair, ThemeRole, ThemeVariant};

use schema::{Declaration, Layer};

const OVERLAY: &str = ".remeow/config.star";
pub const KEPT_NOTICE: &str = "The settings from before are still used";
pub const UNTRUSTED_NOTICE: &str =
    ".remeow/config.star is not trusted and was not loaded; review it with remeow config trust";

#[derive(Clone, Debug, Default)]
pub struct Options {
    pub view: Option<String>,
    pub explicit_workspace: bool,
    pub user_config: Option<PathBuf>,
    pub directory: Option<PathBuf>,
    pub backend: crate::vcs::BackendChoice,
    pub trust_workspace_config: bool,
    pub leader: Option<String>,
    pub keys: Option<KeySet>,
    /// What was chosen earlier in the interface.
    pub remembered: Remembered,
    pub no_mouse: bool,
}

/// What the terminal said about its background color. It is asked once, when
/// the configuration has a dark and a light scheme or true color can be shown.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Background {
    #[default]
    NotAsked,
    Unknown,
    Dark,
    Light,
}

#[derive(Clone, Debug)]
pub struct Sources {
    user: Option<PathBuf>,
    explicit: bool,
    trusted_workspace: Option<PathBuf>,
    config_dir: Option<PathBuf>,
    explicit_directory: Option<PathBuf>,
    leader: Option<String>,
    keys: Option<KeySet>,
    pub(crate) remembered: Remembered,
    pub(crate) background: Background,
    no_mouse: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Origin {
    pub layer: &'static str,
    pub source: Option<PathBuf>,
    pub location: Option<String>,
    pub(crate) guard: Option<trust::Guard>,
}

impl Origin {
    fn remembered() -> Self {
        Self {
            layer: "remembered",
            source: None,
            location: None,
            guard: None,
        }
    }

    /// Confirm that remembered trust still covers the declaring files.
    pub(crate) fn verify(&self) -> Result<()> {
        self.guard.as_ref().map_or(Ok(()), trust::Guard::verify)
    }
}

impl Serialize for Origin {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Diagnostic<'a> {
            layer: &'a str,
            source: Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            location: Option<&'a str>,
        }
        Diagnostic {
            layer: self.layer,
            source: self.source.as_deref().map(crate::vcs::display_path),
            location: self.location.as_deref(),
        }
        .serialize(serializer)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry<T> {
    pub value: T,
    pub origin: Origin,
}

#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub theme: Theme,
    pub themes: BTreeMap<String, Entry<ThemeVariant>>,
    pub keymap: Keymap,
    pub mouse: Mouse,
    /// One pane or window at a time, without borders, and facts in words.
    pub screen_reader: bool,
    pub storage: Storage,
    pub risk: RiskPreferences,
    pub reading: ReadingPreferences,
    pub todo_markers: Option<Vec<String>>,
    pub dashboard: dashboard::DashboardSettings,
    pub start_page_widgets: BTreeMap<String, Entry<dashboard::Widget>>,
    pub language_servers: BTreeMap<String, Entry<LanguageServer>>,
    pub command_profiles: BTreeMap<String, Entry<CommandProfile>>,
    pub adapters: BTreeMap<String, Entry<Adapter>>,
    pub agent_defaults: AgentDefaults,
    pub editor: Option<Entry<EditorAdapter>>,
    pub backends: BTreeMap<String, Entry<Backend>>,
    pub provenance: BTreeMap<String, Origin>,
}

pub(crate) struct Loaded {
    pub user: Settings,
    pub effective: Settings,
    pub project_path: Option<PathBuf>,
    /// The workspace has a config that still needs a trust decision.
    pub undecided: bool,
}

/// A checked-in configuration presented for a trust decision.
pub struct TrustReview {
    store: trust::Store,
    files: BTreeMap<String, String>,
    pub path: PathBuf,
    /// File names that differ from the last trusted version.
    pub changed: Option<Vec<String>>,
    /// Programs declared by the configuration, with their purpose.
    pub programs: Vec<String>,
}

impl TrustReview {
    pub fn decide(self, trust: bool) -> Result<()> {
        self.store.decide(self.files, trust)
    }
}

impl std::fmt::Display for TrustReview {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            output,
            "Workspace config: {}",
            crate::vcs::display_path(&self.path)
        )?;
        if let Some(changed) = &self.changed {
            writeln!(output, "Changed since you last trusted it:")?;
            for name in changed {
                writeln!(output, "  {}", name.escape_debug())?;
            }
        }
        if self.programs.is_empty() {
            return writeln!(output, "It declares no programs.");
        }
        writeln!(output, "It can run these programs:")?;
        for program in &self.programs {
            writeln!(output, "  {program}")?;
        }
        Ok(())
    }
}

impl Sources {
    pub(crate) fn needs_background(&self, settings: &Settings, truecolor: bool) -> bool {
        self.background == Background::NotAsked && (settings.theme.pair.is_some() || truecolor)
    }

    pub fn session_workspace(
        options: Options,
        cwd: &Path,
        cancel: &CancellationToken,
    ) -> Result<(crate::vcs::Workspace, Settings)> {
        let choice = options.backend.clone();
        let plain = options.directory.clone();
        let sources = Self::new(options, cwd)?;
        if let Some(directory) = &plain {
            let workspace = crate::vcs::discover_workspace_with(cwd, Some(directory), choice)?;
            let settings = sources.load(&workspace.root, cancel)?;
            return Ok((workspace, settings));
        }
        let initial = workspace_root(cwd).unwrap_or_else(|_| cwd.to_owned());
        let settings = sources.load(&initial, cancel)?;
        let workspace = crate::vcs::configured_repository(cwd, choice.clone(), &settings)?
            .context("No VCS workspace found; use --directory PATH for filesystem review")?;
        if workspace.root == initial {
            return Ok((workspace, settings));
        }
        let settings = sources.load(&workspace.root, cancel)?;
        let workspace = crate::vcs::configured_repository(cwd, choice, &settings)?
            .context("VCS backend changed after loading repository configuration")?;
        Ok((workspace, settings))
    }

    pub fn vcs_doctor(
        options: Options,
        cwd: &Path,
        id: &str,
        approval: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<Value> {
        let (_, settings) = Self::session_workspace(
            Options {
                backend: crate::vcs::BackendChoice::Script(id.into()),
                ..options.clone()
            },
            cwd,
            cancel,
        )?;
        let workspace = crate::vcs::configured_repository(
            cwd,
            crate::vcs::BackendChoice::Script(id.into()),
            &settings,
        )?
        .context("configured backend marker was not found")?;
        workspace
            .script
            .as_ref()
            .context("missing scripted backend")?
            .doctor(approval, cancel)
    }

    pub fn new(options: Options, directory: &Path) -> Result<Self> {
        let explicit = options.user_config.is_some();
        let config_dir = user_directory();
        let user = options.user_config.or_else(user_file);
        let explicit_directory = options
            .directory
            .as_deref()
            .map(Path::canonicalize)
            .transpose()?;
        let trusted_workspace = if options.trust_workspace_config {
            Some(if let Some(root) = &explicit_directory {
                root.clone()
            } else {
                workspace_root(directory)?
            })
        } else {
            None
        };
        Ok(Self {
            user,
            explicit,
            trusted_workspace,
            config_dir,
            explicit_directory,
            leader: options.leader,
            keys: options.keys,
            remembered: options.remembered,
            background: Background::NotAsked,
            no_mouse: options.no_mouse,
        })
    }

    pub fn load(&self, workspace: &Path, cancel: &CancellationToken) -> Result<Settings> {
        Ok(self.load_pair(workspace, cancel)?.effective)
    }

    pub(crate) fn load_for(
        &self,
        workspace: &Path,
        directory: bool,
        cancel: &CancellationToken,
    ) -> Result<Settings> {
        Ok(self.load_pair_for(workspace, directory, cancel)?.effective)
    }

    pub(crate) fn load_pair(&self, workspace: &Path, cancel: &CancellationToken) -> Result<Loaded> {
        self.load_pair_for(
            workspace,
            self.explicit_directory.as_deref() == Some(workspace),
            cancel,
        )
    }

    pub(crate) fn load_pair_for(
        &self,
        workspace: &Path,
        directory: bool,
        cancel: &CancellationToken,
    ) -> Result<Loaded> {
        let mut builder = self.user_layers(cancel)?;
        let user = self.finalize(builder.clone())?;
        let mut undecided = false;
        let mut guard = None;
        if !self.trusts(workspace) && has_overlay(workspace) {
            // Unreadable or unsupported files stay unused until a review explains them.
            match self
                .trust_store(workspace, directory)
                .and_then(|store| store.decision())
            {
                Ok(trust::Decision::Trusted(value)) => guard = Some(value),
                Ok(trust::Decision::Declined) => {}
                Ok(trust::Decision::Unknown) | Err(_) => undecided = true,
            }
        }
        if self.trusts(workspace) || guard.is_some() {
            let entry = Path::new(OVERLAY);
            let path = workspace.join(entry);
            if let Some(layer) = load::evaluate(workspace, entry, cancel)
                .with_context(|| format!("worktree config {}", path.display()))?
            {
                builder.apply(
                    layer,
                    Origin {
                        layer: "worktree",
                        source: Some(path),
                        location: None,
                        guard: guard.clone(),
                    },
                    Some(workspace),
                )?;
            }
            if let Some(guard) = &guard {
                guard.verify()?;
            }
        }
        let mut project_path = None;
        if workspace.try_exists()?
            && let Some(external) = self.project_config(workspace, directory)?
            && let Some((path, layer)) = external.load(cancel)?
        {
            builder.apply(
                layer,
                Origin {
                    layer: "project",
                    source: Some(path.clone()),
                    location: None,
                    guard: None,
                },
                None,
            )?;
            project_path = Some(path);
        }
        Ok(Loaded {
            effective: self.finalize(builder)?,
            user,
            project_path,
            undecided,
        })
    }

    fn trust_store(&self, workspace: &Path, plain: bool) -> Result<trust::Store> {
        Ok(project::External::new(Path::new(""), workspace, plain)?.trust())
    }

    /// Whether an interactive caller should ask about this workspace config.
    pub fn needs_trust(&self, workspace: &Path, plain: bool) -> bool {
        !self.trusts(workspace)
            && has_overlay(workspace)
            && matches!(
                self.trust_store(workspace, plain)
                    .and_then(|store| store.decision()),
                Ok(trust::Decision::Unknown) | Err(_)
            )
    }

    /// Read a checked-in config for review without applying it.
    pub fn review_trust(
        &self,
        workspace: &Path,
        plain: bool,
        cancel: &CancellationToken,
    ) -> Result<TrustReview> {
        let store = self.trust_store(workspace, plain)?;
        let (files, changed) = store.compare()?;
        let path = workspace.join(OVERLAY);
        let layer = load::evaluate(workspace, Path::new(OVERLAY), cancel)
            .with_context(|| format!("worktree config {}", crate::vcs::display_path(&path)))?
            .with_context(|| format!("{} was not found", crate::vcs::display_path(&path)))?;
        let line = |kind: &str, id: &str, argv: &[String]| {
            let argv = argv
                .iter()
                .map(|item| item.escape_debug().to_string())
                .collect::<Vec<_>>();
            format!("{kind} {}: {}", id.escape_debug(), argv.join(" "))
        };
        let programs = layer
            .command_profiles
            .iter()
            .filter_map(|entry| Some(line("profile", &entry.id, &entry.value.as_ref()?.argv)))
            .chain(layer.language_servers.iter().filter_map(|entry| {
                Some(line(
                    "language server",
                    &entry.id,
                    &entry.value.as_ref()?.argv,
                ))
            }))
            .collect();
        Ok(TrustReview {
            store,
            files,
            path,
            changed,
            programs,
        })
    }

    /// Remove every remembered decision for this project.
    pub fn forget_trust(&self, workspace: &Path, plain: bool) -> Result<bool> {
        self.trust_store(workspace, plain)?.forget()
    }

    fn project_config(&self, workspace: &Path, plain: bool) -> Result<Option<project::External>> {
        self.config_dir
            .as_ref()
            .map(|directory| project::External::new(directory, workspace, plain))
            .transpose()
    }

    pub fn project_config_path(&self, workspace: &Path) -> Result<Option<PathBuf>> {
        self.project_config(
            workspace,
            self.explicit_directory.as_deref() == Some(workspace),
        )
        .map(|config| config.map(|external| external.path()))
    }

    pub fn trusts(&self, workspace: &Path) -> bool {
        self.trusted_workspace.as_deref() == Some(workspace)
    }

    fn user_layers(&self, cancel: &CancellationToken) -> Result<Builder> {
        let mut builder = Builder {
            background: self.background,
            remembered_scheme: self.remembered.scheme.clone(),
            ..Builder::default()
        };
        builder.apply(
            load::builtin_themes(cancel)?,
            Origin {
                layer: "built-in",
                source: None,
                location: None,
                guard: None,
            },
            None,
        )?;
        if let Some(on) = self.remembered.mouse {
            builder.settings.mouse.capture = on;
            builder.origin("mouse.capture", &Origin::remembered());
        }
        if let Some(on) = self.remembered.screen_reader {
            builder.settings.screen_reader = on;
            builder.origin("screen_reader", &Origin::remembered());
        }
        if let Some(keys) = self.remembered.keys {
            builder.keys = keys;
            builder.origin("keymap.keys", &Origin::remembered());
        }
        if let Some(user) = &self.user {
            let resolved = match fs::canonicalize(user) {
                Ok(path) => Some(path),
                Err(error) if !self.explicit && error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => {
                    return Err(error)
                        .with_context(|| format!("open user config {}", user.display()));
                }
            };
            if let Some(path) = resolved {
                let root = path.parent().context("config path must have a parent")?;
                let name = Path::new(path.file_name().context("expected a config file")?);
                match load::evaluate(root, name, cancel)
                    .with_context(|| format!("user config {}", path.display()))?
                {
                    Some(layer) => builder.apply(
                        layer,
                        Origin {
                            layer: "user",
                            source: Some(path),
                            location: None,
                            guard: None,
                        },
                        None,
                    )?,
                    None if self.explicit => {
                        anyhow::bail!("explicit config disappeared: {}", path.display())
                    }
                    None => {}
                }
            }
        }
        Ok(builder)
    }

    fn finalize(&self, mut builder: Builder) -> Result<Settings> {
        if let Some(leader) = &self.leader {
            builder.leader = leader.clone();
            builder.origin("keymap.leader", &cli_origin());
        }
        if let Some(keys) = self.keys {
            builder.keys = keys;
            builder.origin("keymap.keys", &cli_origin());
        }
        if self.no_mouse {
            builder.settings.mouse.capture = false;
            builder.origin("mouse.capture", &cli_origin());
        }
        builder.finish()
    }
}

fn has_overlay(workspace: &Path) -> bool {
    fs::symlink_metadata(workspace.join(OVERLAY)).is_ok()
}

pub fn workspace_root(directory: &Path) -> Result<PathBuf> {
    match crate::vcs::discover_repository(directory, crate::vcs::BackendChoice::Auto) {
        Ok(Some(workspace)) => Ok(workspace.root),
        Ok(None) => directory.canonicalize().map_err(Into::into),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            directory.canonicalize().map_err(Into::into)
        }
        Err(error) => Err(error).context("discover the configuration workspace"),
    }
}

/// Where the settings of the user are, or would be.
pub(crate) fn user_file() -> Option<PathBuf> {
    user_directory().map(|directory| directory.join("config.star"))
}

fn user_directory() -> Option<PathBuf> {
    if let Some(root) = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        return Some(root.join("remeow"));
    }
    env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .map(|root| root.join(".config/remeow"))
}

fn cli_origin() -> Origin {
    Origin {
        layer: "cli",
        source: None,
        location: None,
        guard: None,
    }
}

#[derive(Clone)]
struct Builder {
    settings: Settings,
    leader: String,
    keys: KeySet,
    hint_delay_ms: u16,
    context_hints: bool,
    chord_timeout_ms: Option<u16>,
    /// In the order of the layers. The last one for a key applies.
    bindings: Vec<(Option<KeySet>, String, Option<String>)>,
    background: Background,
    /// Used when no layer selects a scheme.
    remembered_scheme: Option<String>,
}

impl Default for Builder {
    fn default() -> Self {
        let mut settings = Settings::default();
        for field in [
            "reading.wrap",
            "reading.intraline",
            "reading.cursor_line",
            "reading.semantic_tokens",
            "reading.relative_numbers",
            "reading.position",
            "reading.scrolloff",
            "reading.sidescrolloff",
            "theme.nerd_fonts",
            "theme.border_style",
            "keymap.leader",
            "keymap.keys",
            "keymap.hint_delay_ms",
            "keymap.context_hints",
            "keymap.chord_timeout_ms",
            "mouse.capture",
            "screen_reader",
            "mouse.scroll_lines",
            "storage",
        ] {
            settings.provenance.insert(
                field.into(),
                Origin {
                    layer: "built-in",
                    source: None,
                    location: None,
                    guard: None,
                },
            );
        }
        for role in ThemeRole::ALL {
            settings.provenance.insert(
                format!("theme.colors.{}", role.name()),
                Origin {
                    layer: "built-in",
                    source: None,
                    location: None,
                    guard: None,
                },
            );
        }
        Self {
            leader: settings.keymap.leader.clone(),
            keys: settings.keymap.keys,
            hint_delay_ms: settings.keymap.hint_delay_ms,
            context_hints: settings.keymap.context_hints,
            chord_timeout_ms: settings.keymap.chord_timeout_ms,
            settings,
            bindings: Vec::new(),
            background: Background::NotAsked,
            remembered_scheme: None,
        }
    }
}

/// Resolve a `./` executable beside the configuration file that declares it.
fn bundled_executable(source: &Path, name: &str) -> Result<String> {
    let source = source.canonicalize()?;
    let root = source
        .parent()
        .context("configuration file has no parent")?;
    let path = root
        .join(name)
        .canonicalize()
        .with_context(|| format!("resolve profile executable {name:?} beside its config"))?;
    anyhow::ensure!(
        path.starts_with(root),
        "profile executable {name:?} escapes its config directory"
    );
    path.into_os_string()
        .into_string()
        .ok()
        .context("profile executable path must be UTF-8")
}

impl Builder {
    fn reserved_theme(id: &str) -> bool {
        Settings::preset(id).is_some()
    }
    fn apply(
        &mut self,
        mut layer: Layer,
        origin: Origin,
        trusted_worktree: Option<&Path>,
    ) -> Result<()> {
        for server in layer
            .language_servers
            .iter_mut()
            .filter_map(|entry| entry.value.as_mut())
        {
            for root in &mut server.workspace_opt_in {
                if root.as_path() == Path::new(".") {
                    *root = trusted_worktree
                        .context("'.' language-server opt-in requires a trusted worktree config")?
                        .to_owned();
                }
            }
        }
        if let Some(source) = &origin.source {
            for profile in layer
                .command_profiles
                .iter_mut()
                .filter_map(|entry| entry.value.as_mut())
            {
                if profile.argv[0].starts_with("./") {
                    profile.argv[0] = bundled_executable(source, &profile.argv[0])?;
                }
            }
        }
        for entry in &layer.themes {
            anyhow::ensure!(
                !Self::reserved_theme(&entry.id),
                "theme ID {:?} is reserved",
                entry.id
            );
        }
        let replaced_scheme = self
            .settings
            .theme
            .scheme
            .as_ref()
            .filter(|id| layer.themes.iter().any(|entry| &entry.id == *id))
            .cloned();
        merge(&mut self.settings.themes, layer.themes, &origin);
        if let Some(id) = replaced_scheme
            && !layer.theme.as_ref().is_some_and(theme::ThemePatch::selects)
        {
            let pair = self.settings.theme.pair.take();
            self.settings.select_theme(&id)?;
            self.settings.theme.pair = pair;
        }
        if let Some(theme) = layer.theme {
            for role in theme.roles() {
                self.origin(&format!("theme.colors.{}", role.name()), &origin);
            }
            if theme.selects() {
                for field in THEME_SELECTION {
                    self.settings.provenance.remove(field);
                }
            }
            if let Some(pair) = theme.pair() {
                self.settings.select_pair(pair, self.background)?;
                self.origin("theme.dark", &origin);
                self.origin("theme.light", &origin);
            }
            if theme.transparent.is_some() {
                self.origin("theme.transparent", &origin);
            }
            if let Some(scheme) = &theme.scheme {
                self.settings.select_theme(scheme)?;
                self.origin("theme.scheme", &origin);
            }
            if theme.nerd_fonts.is_some() {
                self.origin("theme.nerd_fonts", &origin);
            }
            if theme.border_style.is_some() {
                self.origin("theme.border_style", &origin);
            }
            if theme.preset.is_some() {
                self.origin("theme.preset", &origin);
            }
            if theme.color_depth.is_some() {
                self.origin("theme.color_depth", &origin);
            }
            if theme.color_mode.is_some() {
                self.origin("theme.color_mode", &origin);
            }
            if theme.ascii_glyphs.is_some() {
                self.origin("theme.ascii_glyphs", &origin);
            }
            theme.apply(&mut self.settings.theme);
        }
        if let Some(keymap) = layer.keymap {
            let key_origin = Origin {
                location: keymap.location,
                ..origin.clone()
            };
            if let Some(keys) = keymap.keys {
                self.keys = keys;
                self.origin("keymap.keys", &key_origin);
            }
            if let Some(leader) = keymap.leader {
                self.leader = leader;
                self.origin("keymap.leader", &key_origin);
            }
            if let Some(delay) = keymap.hint_delay_ms {
                self.hint_delay_ms = delay;
                self.origin("keymap.hint_delay_ms", &key_origin);
            }
            if let Some(hints) = keymap.context_hints {
                self.context_hints = hints;
                self.origin("keymap.context_hints", &key_origin);
            }
            if let Some(timeout) = keymap.chord_timeout_ms {
                self.chord_timeout_ms = Some(timeout);
                self.origin("keymap.chord_timeout_ms", &key_origin);
            }
            for (field, set, bindings) in [
                ("bindings", None, keymap.bindings),
                ("classic", Some(KeySet::Classic), keymap.classic),
                ("vim", Some(KeySet::Vim), keymap.vim),
            ] {
                for (key, command) in bindings {
                    self.origin(&format!("keymap.{field}.{key}"), &key_origin);
                    self.bindings.push((set, key, command));
                }
            }
        }
        if let Some(capture) = layer.mouse_capture {
            self.settings.mouse.capture = capture;
            self.origin("mouse.capture", &origin);
        }
        if let Some(on) = layer.screen_reader {
            self.settings.screen_reader = on;
            self.origin("screen_reader", &origin);
        }
        if let Some(lines) = layer.mouse_scroll_lines {
            self.settings.mouse.scroll_lines = lines;
            self.origin("mouse.scroll_lines", &origin);
        }
        if let Some(storage) = layer.storage {
            storage.apply(&mut self.settings.storage);
            self.origin("storage", &origin);
        }
        if let Some(markers) = layer.todo_markers {
            self.settings.todo_markers = Some(markers);
            self.origin("todo_markers", &origin);
        }
        if let Some(reading) = layer.reading {
            if let Some(value) = reading.semantic_tokens {
                self.settings.reading.semantic_tokens = value;
                self.origin("reading.semantic_tokens", &origin);
            }
            if let Some(value) = reading.intraline {
                self.settings.reading.intraline = value;
                self.origin("reading.intraline", &origin);
            }
            if let Some(value) = reading.cursor_line {
                self.settings.reading.cursor_line = value;
                self.origin("reading.cursor_line", &origin);
            }
            if let Some(value) = reading.wrap {
                self.settings.reading.wrap = value;
                self.origin("reading.wrap", &origin);
            }
            if let Some(value) = reading.relative_numbers {
                self.settings.reading.relative_numbers = value;
                self.origin("reading.relative_numbers", &origin);
            }
            if let Some(value) = reading.position {
                self.settings.reading.position = value;
                self.origin("reading.position", &origin);
            }
            if let Some(value) = reading.scrolloff {
                self.settings.reading.scrolloff = value;
                self.origin("reading.scrolloff", &origin);
            }
            if let Some(value) = reading.sidescrolloff {
                self.settings.reading.sidescrolloff = value;
                self.origin("reading.sidescrolloff", &origin);
            }
        }
        if let Some(risk) = layer.risk {
            if let Some(value) = risk.disabled {
                self.settings.risk.disabled = value;
                self.origin("risk.disabled", &origin);
            }
            if let Some(value) = risk.summary_hunks {
                self.settings.risk.summary_hunks = value;
                self.origin("risk.summary_hunks", &origin);
            }
            if let Some(value) = risk.assertion_drop_min {
                self.settings.risk.assertion_drop_min = value;
                self.origin("risk.assertion_drop_min", &origin);
            }
        }
        if let Some(dashboard) = layer.start_page {
            dashboard.apply(&mut self.settings.dashboard);
            self.origin("start_page", &origin);
        }
        merge(
            &mut self.settings.start_page_widgets,
            layer.start_page_widgets,
            &origin,
        );
        merge(
            &mut self.settings.language_servers,
            layer.language_servers,
            &origin,
        );
        merge(
            &mut self.settings.command_profiles,
            layer.command_profiles,
            &origin,
        );
        merge(&mut self.settings.adapters, layer.adapters, &origin);
        if let Some(defaults) = layer.agent_defaults {
            let target = &mut self.settings.agent_defaults;
            let provenance = &mut self.settings.provenance;
            if defaults
                .adapter
                .as_ref()
                .is_some_and(|adapter| target.adapter.as_ref() != Some(adapter))
            {
                target.agent = None;
                target.model = None;
                provenance.remove("agent_defaults.agent");
                provenance.remove("agent_defaults.model");
            }
            if defaults
                .agent
                .as_ref()
                .is_some_and(|agent| target.agent.as_ref() != Some(agent))
            {
                target.model = None;
                provenance.remove("agent_defaults.model");
            }
            if let Some(directory) = defaults.worktree_directory {
                ensure!(
                    directory.is_absolute(),
                    "agent_defaults.worktree_directory must be absolute"
                );
                target.worktree_directory = Some(directory);
                provenance.insert("agent_defaults.worktree_directory".into(), origin.clone());
            }
            for (field, slot, value) in [
                ("adapter", &mut target.adapter, defaults.adapter),
                ("agent", &mut target.agent, defaults.agent),
                ("model", &mut target.model, defaults.model),
                (
                    "worktree_base",
                    &mut target.worktree_base,
                    defaults.worktree_base,
                ),
                (
                    "worktree_prefix",
                    &mut target.worktree_prefix,
                    defaults.worktree_prefix,
                ),
            ] {
                if let Some(value) = value {
                    *slot = Some(value);
                    provenance.insert(format!("agent_defaults.{field}"), origin.clone());
                }
            }
        }

        if let Some(editor) = layer.editor {
            self.settings.editor = Some(Entry {
                value: editor,
                origin: origin.clone(),
            });
            self.origin("editor", &origin);
        }
        merge(&mut self.settings.backends, layer.backends, &origin);
        Ok(())
    }

    fn origin(&mut self, field: &str, origin: &Origin) {
        self.settings
            .provenance
            .insert(field.into(), origin.clone());
    }

    fn finish(mut self) -> Result<Settings> {
        if let Some(id) = self.remembered_scheme.take()
            && self.settings.scheme_origin().is_none()
            && self.settings.knows_theme(&id)
        {
            let overrides = self.settings.theme.take_overrides();
            self.settings.select_theme(&id)?;
            self.settings.theme.add_overrides(overrides);
            self.origin("theme.scheme", &Origin::remembered());
        }
        self.settings.theme.resolve()?;
        let bindings = self
            .bindings
            .into_iter()
            .filter(|(set, _, _)| set.is_none_or(|set| set == self.keys))
            .map(|(_, key, command)| (key, command))
            .collect();
        self.settings.keymap = Keymap::build(
            self.keys,
            self.leader,
            self.hint_delay_ms,
            self.chord_timeout_ms,
            &bindings,
        )
        .with_context(|| {
            let origins = self
                .settings
                .provenance
                .iter()
                .filter(|(field, _)| field.starts_with("keymap."))
                .filter_map(|(_, origin)| {
                    origin.location.clone().or_else(|| {
                        origin
                            .source
                            .as_ref()
                            .map(|path| path.display().to_string())
                    })
                })
                .collect::<std::collections::BTreeSet<_>>();
            if origins.is_empty() {
                "resolve effective keymap".into()
            } else {
                format!(
                    "resolve effective keymap from {}",
                    origins.into_iter().collect::<Vec<_>>().join(", ")
                )
            }
        })?;
        self.settings.check_profiles()?;
        self.settings.keymap.context_hints = self.context_hints;
        self.settings.theme.set_terminal(self.background);
        Ok(self.settings)
    }
}

fn merge<T>(map: &mut BTreeMap<String, Entry<T>>, items: Vec<Declaration<T>>, origin: &Origin) {
    for Declaration { id, value } in items {
        if let Some(value) = value {
            map.insert(
                id,
                Entry {
                    value,
                    origin: origin.clone(),
                },
            );
        } else {
            map.remove(&id);
        }
    }
}

const THEME_SELECTION: [&str; 4] = ["theme.scheme", "theme.preset", "theme.dark", "theme.light"];

impl Settings {
    fn knows_theme(&self, id: &str) -> bool {
        Self::preset(id).is_some() || self.themes.contains_key(id)
    }

    /// Where the color scheme was selected, if anywhere.
    fn scheme_origin(&self) -> Option<&Origin> {
        THEME_SELECTION
            .iter()
            .find_map(|field| self.provenance.get(*field))
    }

    /// Whether a configuration file selects the scheme.
    pub(crate) fn scheme_is_configured(&self) -> bool {
        self.scheme_origin()
            .is_some_and(|origin| origin.layer != "remembered")
    }

    /// Whether a configuration file or a flag sets this value.
    pub(crate) fn is_configured(&self, field: &str) -> bool {
        self.provenance
            .get(field)
            .is_some_and(|origin| !matches!(origin.layer, "built-in" | "remembered"))
    }

    /// Use the scheme for the background of the terminal. Without an answer
    /// the terminal keeps its own colors.
    fn select_pair(&mut self, pair: ThemePair, background: Background) -> Result<()> {
        for id in [&pair.dark, &pair.light] {
            ensure!(self.knows_theme(id), "unknown theme scheme {id:?}");
        }
        match background {
            Background::Dark => self.select_theme(&pair.dark)?,
            Background::Light => self.select_theme(&pair.light)?,
            Background::NotAsked | Background::Unknown => {
                self.theme.apply_preset(ThemePreset::Adaptive);
            }
        }
        self.theme.pair = Some(pair);
        Ok(())
    }

    fn preset(id: &str) -> Option<ThemePreset> {
        Some(match id {
            "adaptive" => ThemePreset::Adaptive,
            "dark" => ThemePreset::Dark,
            "light" => ThemePreset::Light,
            "high_contrast" => ThemePreset::HighContrast,
            "high_contrast_light" => ThemePreset::HighContrastLight,
            "monochrome" => ThemePreset::Monochrome,
            _ => return None,
        })
    }

    pub(crate) fn select_theme(&mut self, id: &str) -> Result<()> {
        if let Some(preset) = Self::preset(id) {
            self.theme.apply_preset(preset);
        } else {
            self.themes
                .get(id)
                .with_context(|| format!("unknown theme scheme {id:?}"))?
                .value
                .apply(&mut self.theme, id)?;
        }
        Ok(())
    }

    fn check_profiles(&self) -> Result<()> {
        for (id, entry) in &self.adapters {
            self.check_profile_list(id, &entry.value.profiles, Purpose::Delivery, &entry.origin)?;
            if let Some(tracker) = &entry.value.tracker {
                self.check_profile_list(
                    id,
                    &tracker.profiles,
                    Purpose::TrackerRead,
                    &entry.origin,
                )?;
            }
            if let Some(checks) = &entry.value.checks {
                self.check_profile_list(id, &checks.profiles, Purpose::CheckRead, &entry.origin)?;
            }
            if let Some(lifecycle) = &entry.value.lifecycle {
                for profile in &lifecycle.profiles {
                    ensure!(
                        self.command_profiles
                            .get(profile)
                            .is_some_and(|entry| matches!(
                                entry.value.purpose,
                                Purpose::Discover | Purpose::Launch
                            )),
                        "adapter {id:?} references missing or incompatible lifecycle profile {profile:?}"
                    );
                }
                for (profile, purpose) in [
                    (&lifecycle.focus_profile, Purpose::Focus),
                    (&lifecycle.chat_wake_profile, Purpose::Wake),
                    (&lifecycle.review_wake_profile, Purpose::Wake),
                ] {
                    if let Some(profile) = profile {
                        self.check_profile_list(
                            id,
                            std::slice::from_ref(profile),
                            purpose,
                            &entry.origin,
                        )?;
                    }
                }
            }
        }
        for (id, entry) in &self.backends {
            ensure!(
                !matches!(id.as_str(), "auto" | "git" | "jj" | "directory"),
                "reserved VCS backend {id:?}"
            );
            self.check_profile_list(id, &entry.value.profiles, Purpose::VcsRead, &entry.origin)?;
        }
        if let Some(editor) = &self.editor {
            self.check_profile_list(
                "editor",
                &editor.value.profiles,
                Purpose::Editor,
                &editor.origin,
            )?;
        }
        let defaults = &self.agent_defaults;
        if let Some(adapter) = &defaults.adapter {
            let entry = self
                .adapters
                .get(adapter)
                .with_context(|| format!("unknown default adapter {adapter:?}"))?;
            if let Some(agent) = &defaults.agent {
                let definition =
                    entry.value.agents.get(agent).with_context(|| {
                        format!("unknown default agent {agent:?} for {adapter:?}")
                    })?;
                if let Some(model) = &defaults.model {
                    ensure!(
                        definition.models.contains(model),
                        "unknown default model {model:?} for {agent:?}"
                    );
                }
            }
        }
        ensure!(
            defaults.agent.is_none() || defaults.adapter.is_some(),
            "agent_defaults.agent requires an adapter"
        );
        ensure!(
            defaults.model.is_none() || defaults.agent.is_some(),
            "agent_defaults.model requires an agent"
        );
        Ok(())
    }

    fn check_profile_list(
        &self,
        id: &str,
        profiles: &[String],
        purpose: Purpose,
        origin: &Origin,
    ) -> Result<()> {
        for profile in profiles {
            ensure!(
                self.command_profiles
                    .get(profile)
                    .is_some_and(|entry| entry.value.purpose == purpose),
                "{} ({:?}): {id} needs a {purpose:?} command profile named {profile:?}",
                origin.layer,
                origin.source
            );
        }
        Ok(())
    }

    /// Produce a diagnostic view of settings without process arguments,
    /// environment declarations, LSP payloads or extension paths.
    pub fn redacted(&self) -> Value {
        json!({
            "schema_version": SCHEMA_VERSION,
            "themes": self.themes.iter().map(|(id, entry)| (id, json!({"family": entry.value.family, "name": entry.value.name, "dark": entry.value.dark, "origin": entry.origin}))).collect::<BTreeMap<_,_>>(),
            "theme": {
                "scheme": self.theme.scheme,
                "dark": self.theme.pair.as_ref().map(|pair| &pair.dark),
                "light": self.theme.pair.as_ref().map(|pair| &pair.light),
                "transparent": self.theme.transparent,
                "colors": self.theme.describe(),
                "nerd_fonts": self.theme.nerd_fonts,
                "preset": self.theme.preset, "color_mode": self.theme.color_mode, "color_depth": self.theme.color_depth, "ascii_glyphs": self.theme.ascii_glyphs,
                "border_style": self.theme.border_style,
            },
            "keymap": {
                "keys": self.keymap.keys,
                "leader": self.keymap.leader,
                "hint_delay_ms": self.keymap.hint_delay_ms,
                "context_hints": self.keymap.context_hints,
                "chord_timeout_ms": self.keymap.chord_timeout_ms,
                "bindings": self.keymap.invocations().map(|(key, command)| (key, command.to_string())).collect::<BTreeMap<_, _>>(),
            },
            "reading": self.reading,
            "todo_markers": self.todo_markers.as_deref().map_or_else(|| vec!["TODO", "FIXME", "HACK", "BUG", "NOTE"].into_iter().map(str::to_owned).collect(), |markers| markers.to_vec()),
            "screen_reader": self.screen_reader,
            "mouse": {"capture": self.mouse.capture, "scroll_lines": self.mouse.scroll_lines},
            "storage": {
                "include": self.storage.scope.include, "exclude": self.storage.scope.exclude,
                "observe_editor": self.storage.observe_editor,
                "file_bytes": self.storage.capture.file_bytes, "capture_bytes": self.storage.capture.total_bytes,
                "capture_paths": self.storage.capture.paths, "retained_snapshots": self.storage.retention.snapshots,
                "manifest_rows": self.storage.retention.manifest_rows, "blob_bytes": self.storage.retention.blob_bytes,
            },
            "language_servers": origins(&self.language_servers),
            "risk": self.risk,
            "command_profiles": origins(&self.command_profiles),
            "adapters": origins(&self.adapters),
            "agent_defaults": self.agent_defaults,
            "editor": self.editor.as_ref().map(|editor| editor.origin.clone()),
            "backends": origins(&self.backends),
            "start_page": self.dashboard,
            "start_page_widgets": origins(&self.start_page_widgets),
            "provenance": self.provenance,
        })
    }
}

fn origins<T>(entries: &BTreeMap<String, Entry<T>>) -> BTreeMap<&str, &Origin> {
    entries
        .iter()
        .map(|(id, entry)| (id.as_str(), &entry.origin))
        .collect()
}

#[cfg(test)]
mod tests {
    use ratatui::style::Color;

    use super::*;

    fn sources(area: &Path, theme: &str) -> Sources {
        let path = area.join("config.star");
        fs::write(&path, format!("settings = config({theme})")).unwrap();
        Sources::new(
            Options {
                user_config: Some(path),
                ..Options::default()
            },
            area,
        )
        .unwrap()
    }

    fn load(sources: &Sources, area: &Path) -> Settings {
        sources.load(area, &CancellationToken::new()).unwrap()
    }

    #[test]
    fn a_scheme_pair_follows_the_terminal_background() {
        let area = tempfile::tempdir().unwrap();
        let mut sources = sources(
            area.path(),
            r##"theme = theme(dark = "catppuccin-mocha", light = "catppuccin-latte", colors = {"accent": "#ff00ff"})"##,
        );
        let settings = load(&sources, area.path());
        assert!(sources.needs_background(&settings, false));
        assert_eq!(settings.theme.preset, ThemePreset::Adaptive);
        for (background, scheme) in [
            (Background::Dark, Some("catppuccin-mocha")),
            (Background::Light, Some("catppuccin-latte")),
            (Background::Unknown, None),
        ] {
            sources.background = background;
            let settings = load(&sources, area.path());
            assert!(!sources.needs_background(&settings, true));
            assert_eq!(settings.theme.scheme.as_deref(), scheme);
            assert_eq!(
                settings.theme.color(ThemeRole::Accent).color,
                Color::Rgb(255, 0, 255)
            );
            assert!(settings.scheme_is_configured());
        }
    }

    #[test]
    fn a_scheme_pair_needs_two_known_schemes_and_nothing_else() {
        let area = tempfile::tempdir().unwrap();
        for theme in [
            r#"theme = theme(dark = "nord")"#,
            r#"theme = theme(dark = "nord", light = "missing")"#,
            r#"theme = theme(dark = "nord", light = "light", scheme = "nord")"#,
            r#"theme = theme(dark = "nord", light = "light", preset = "dark")"#,
        ] {
            let sources = sources(area.path(), theme);
            let result = sources.load(area.path(), &CancellationToken::new());
            assert!(result.is_err(), "{theme}");
        }
    }

    #[test]
    fn a_saved_scheme_applies_below_the_configured_one() {
        let area = tempfile::tempdir().unwrap();
        let mut open = sources(
            area.path(),
            r##"theme = theme(colors = {"accent": "#ff00ff"})"##,
        );
        open.remembered.scheme = Some("nord".into());
        open.remembered.mouse = Some(false);
        open.remembered.screen_reader = Some(true);
        let settings = load(&open, area.path());
        assert_eq!(settings.theme.scheme.as_deref(), Some("nord"));
        assert_eq!(
            settings.theme.color(ThemeRole::Accent).color,
            Color::Rgb(255, 0, 255)
        );
        assert!(!settings.mouse.capture && !settings.scheme_is_configured());
        assert!(settings.screen_reader && !settings.is_configured("screen_reader"));

        // A scheme that no longer exists is left out without an error.
        open.remembered.scheme = Some("removed".into());
        assert_eq!(load(&open, area.path()).theme.scheme, None);

        let mut fixed = sources(
            area.path(),
            r#"theme = theme(scheme = "dracula"), mouse_capture = True"#,
        );
        fixed.remembered = Remembered {
            scheme: Some("nord".into()),
            mouse: Some(false),
            keys: None,
            screen_reader: None,
        };
        let settings = load(&fixed, area.path());
        assert_eq!(settings.theme.scheme.as_deref(), Some("dracula"));
        assert!(settings.mouse.capture && settings.scheme_is_configured());
        assert!(settings.is_configured("mouse.capture"));
    }

    #[test]
    fn a_transparent_theme_leaves_the_background_and_keeps_its_mixes() {
        let area = tempfile::tempdir().unwrap();
        let solid = load(
            &sources(area.path(), r#"theme = theme(scheme = "nord")"#),
            area.path(),
        );
        let clear = load(
            &sources(
                area.path(),
                r#"theme = theme(scheme = "nord", transparent = True)"#,
            ),
            area.path(),
        );
        for role in [
            ThemeRole::Background,
            ThemeRole::FloatBackground,
            ThemeRole::BarBackground,
        ] {
            assert_eq!(clear.theme.color(role).color, Color::Reset);
        }
        for role in [ThemeRole::Selection, ThemeRole::DiffAddedLine] {
            assert_eq!(clear.theme.look(role), solid.theme.look(role));
        }
    }
}
