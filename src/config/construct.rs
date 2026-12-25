// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value as Json};
use starlark::{
    collections::SmallMap,
    environment::GlobalsBuilder,
    eval::Evaluator,
    starlark_module,
    values::{
        Heap, Value,
        dict::{AllocDict, DictRef},
        list::ListRef,
        tuple::TupleRef,
    },
};

use super::{
    keys::KeymapPatch,
    schema::{
        Adapter, Backend, CommandProfile, Declaration, LanguageServer, Layer, SCHEMA_VERSION,
        StoragePatch, relative, split_declaration, unique, validate_module,
    },
    theme::{ThemePatch, ThemeVariant},
};

const MAX_NODES: usize = 8192;
const MAX_STRING_BYTES: usize = 256 * 1024;
const MAX_DEPTH: usize = 32;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tagged {
    kind: String,
    fields: Json,
    #[serde(default)]
    location: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct LayerFields {
    version: Option<i32>,
    theme: Option<Json>,
    themes: Vec<Json>,
    storage: Option<Json>,
    risk: Option<super::schema::RiskPatch>,
    reading: Option<super::schema::ReadingPatch>,
    todo_markers: Option<Vec<String>>,
    keymap: Option<Json>,
    mouse_capture: Option<bool>,
    screen_reader: Option<bool>,
    mouse_scroll_lines: Option<u8>,
    language_servers: Vec<Json>,
    command_profiles: Vec<Json>,
    adapters: Vec<Json>,
    agent_defaults: Option<super::schema::AgentDefaults>,
    editor: Option<Json>,
    backends: Vec<Json>,
    start_page: Option<super::dashboard::DashboardPatch>,
    start_page_widgets: Vec<Json>,
}

#[starlark_module]
pub(super) fn constructors(builder: &mut GlobalsBuilder) {
    fn config<'v>(
        #[starlark(kwargs)] fields: SmallMap<String, Value<'v>>,
        heap: Heap<'v>,
    ) -> anyhow::Result<Value<'v>> {
        decode_layer(json_fields(&fields)?)?;
        Ok(tag(heap, "config", fields))
    }

    fn theme<'v>(
        #[starlark(kwargs)] fields: SmallMap<String, Value<'v>>,
        heap: Heap<'v>,
    ) -> anyhow::Result<Value<'v>> {
        theme_patch(json_fields(&fields)?)?;
        Ok(tag(heap, "theme", fields))
    }

    /// Use the look of another theme role.
    fn link<'v>(
        #[starlark(require = pos)] role: &str,
        heap: Heap<'v>,
    ) -> anyhow::Result<Value<'v>> {
        Ok(heap.alloc(AllocDict([("link", role)])))
    }

    /// Mix two theme roles. The fallback applies when their colors are unknown.
    fn mix<'v>(
        #[starlark(require = pos)] base: &str,
        #[starlark(require = pos)] with: &str,
        #[starlark(require = pos)] percent: i32,
        #[starlark(default = "none")] fallback: &str,
        heap: Heap<'v>,
    ) -> anyhow::Result<Value<'v>> {
        Ok(heap.alloc(AllocDict([
            ("mix", heap.alloc(vec![base, with])),
            ("percent", heap.alloc(percent)),
            ("fallback", heap.alloc(fallback)),
        ])))
    }

    /// Set the foreground, background and attributes of a theme role.
    fn style<'v>(
        #[starlark(kwargs)] fields: SmallMap<String, Value<'v>>,
        heap: Heap<'v>,
    ) -> anyhow::Result<Value<'v>> {
        Ok(heap.alloc(AllocDict([("style", heap.alloc(AllocDict(fields)))])))
    }

    fn theme_variant<'v>(
        #[starlark(kwargs)] fields: SmallMap<String, Value<'v>>,
        heap: Heap<'v>,
    ) -> anyhow::Result<Value<'v>> {
        declaration(json_fields(&fields)?, ThemeVariant::validate)?;
        Ok(tag(heap, "theme_variant", fields))
    }

    fn storage<'v>(
        #[starlark(kwargs)] fields: SmallMap<String, Value<'v>>,
        heap: Heap<'v>,
    ) -> anyhow::Result<Value<'v>> {
        storage_patch(json_fields(&fields)?)?;
        Ok(tag(heap, "storage", fields))
    }

    fn keymap<'v>(
        #[starlark(kwargs)] fields: SmallMap<String, Value<'v>>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> anyhow::Result<Value<'v>> {
        keymap_patch(json_fields(&fields)?)?;
        let heap = eval.heap();
        let location = eval.call_stack_top_location().map(|span| span.to_string());
        Ok(heap.alloc(AllocDict([
            ("kind", heap.alloc("keymap")),
            ("fields", heap.alloc(AllocDict(fields))),
            (
                "location",
                location
                    .as_deref()
                    .map_or_else(Value::new_none, |span| heap.alloc(span)),
            ),
        ])))
    }

    fn language_server<'v>(
        #[starlark(kwargs)] fields: SmallMap<String, Value<'v>>,
        heap: Heap<'v>,
    ) -> anyhow::Result<Value<'v>> {
        declaration(json_fields(&fields)?, LanguageServer::validate)?;
        Ok(tag(heap, "language_server", fields))
    }

    fn command_profile<'v>(
        #[starlark(kwargs)] fields: SmallMap<String, Value<'v>>,
        heap: Heap<'v>,
    ) -> anyhow::Result<Value<'v>> {
        declaration(json_fields(&fields)?, CommandProfile::validate)?;
        Ok(tag(heap, "command_profile", fields))
    }

    fn adapter<'v>(
        #[starlark(kwargs)] fields: SmallMap<String, Value<'v>>,
        heap: Heap<'v>,
    ) -> anyhow::Result<Value<'v>> {
        declaration(json_fields(&fields)?, validate_adapter)?;
        Ok(tag(heap, "adapter", fields))
    }

    fn editor<'v>(
        #[starlark(kwargs)] fields: SmallMap<String, Value<'v>>,
        heap: Heap<'v>,
    ) -> anyhow::Result<Value<'v>> {
        editor_adapter(json_fields(&fields)?)?;
        Ok(tag(heap, "editor", fields))
    }

    fn start_page_widget<'v>(
        #[starlark(kwargs)] fields: SmallMap<String, Value<'v>>,
        heap: Heap<'v>,
    ) -> anyhow::Result<Value<'v>> {
        declaration(json_fields(&fields)?, super::dashboard::Widget::validate)?;
        Ok(tag(heap, "start_page_widget", fields))
    }

    fn backend<'v>(
        #[starlark(kwargs)] fields: SmallMap<String, Value<'v>>,
        heap: Heap<'v>,
    ) -> anyhow::Result<Value<'v>> {
        declaration(json_fields(&fields)?, validate_backend)?;
        Ok(tag(heap, "backend", fields))
    }
}

fn tag<'v>(heap: Heap<'v>, kind: &str, fields: SmallMap<String, Value<'v>>) -> Value<'v> {
    heap.alloc(AllocDict([
        ("kind", heap.alloc(kind)),
        ("fields", heap.alloc(AllocDict(fields))),
    ]))
}

fn theme_patch(value: Json) -> Result<ThemePatch> {
    let patch: ThemePatch = serde_json::from_value(value)?;
    patch.validate()?;
    Ok(patch)
}

fn storage_patch(value: Json) -> Result<StoragePatch> {
    let patch: StoragePatch = serde_json::from_value(value)?;
    patch.validate()?;
    Ok(patch)
}

fn keymap_patch(value: Json) -> Result<KeymapPatch> {
    let patch: KeymapPatch = serde_json::from_value(value)?;
    patch.validate()?;
    Ok(patch)
}

fn validate_adapter(adapter: &Adapter) -> Result<()> {
    validate_module(&adapter.module, &adapter.profiles)?;
    validate_entry(&adapter.entry)?;
    for capability in [&adapter.tracker, &adapter.checks].into_iter().flatten() {
        validate_module(&adapter.module, &capability.profiles)?;
        validate_entry(&capability.prepare)?;
        validate_entry(&capability.decode)?;
        ensure!(
            !capability.profiles.is_empty(),
            "read capability requires a profile"
        );
    }
    ensure!(adapter.agents.len() <= 32, "too many registered agents");
    for (id, agent) in &adapter.agents {
        super::schema::identifier(id)?;
        super::schema::identifier(&agent.provider)?;
        let mut models = std::collections::BTreeSet::new();
        ensure!(agent.models.len() <= 64, "too many models for agent {id:?}");
        for model in &agent.models {
            ensure!(
                !model.is_empty()
                    && model.len() <= 256
                    && !model.starts_with('-')
                    && !model
                        .chars()
                        .any(|ch| ch.is_control() || ch.is_whitespace()),
                "invalid model ID for agent {id:?}"
            );
            ensure!(
                models.insert(model),
                "duplicate model {model:?} for agent {id:?}"
            );
        }
        if let Some(model) = &agent.default_model {
            ensure!(
                agent.models.contains(model),
                "unknown default model {model:?} for {id:?}"
            );
        }
    }
    if let Some(lifecycle) = &adapter.lifecycle {
        validate_module(&adapter.module, &lifecycle.profiles)?;
        for entry in [&lifecycle.discover, &lifecycle.launch]
            .into_iter()
            .flatten()
        {
            validate_entry(entry)?;
        }
        for profile in [
            &lifecycle.focus_profile,
            &lifecycle.chat_wake_profile,
            &lifecycle.review_wake_profile,
        ]
        .into_iter()
        .flatten()
        {
            super::schema::identifier(profile)?;
        }
        ensure!(
            !lifecycle.focus_from_binding || lifecycle.focus_profile.is_some(),
            "focus_from_binding requires an explicit focus_profile"
        );
        ensure!(
            !lifecycle.wake_from_binding
                || lifecycle.chat_wake_profile.is_some()
                || lifecycle.review_wake_profile.is_some(),
            "wake_from_binding requires an explicit chat_wake_profile or review_wake_profile"
        );
        ensure!(
            lifecycle.launch.is_none() || !adapter.agents.is_empty(),
            "a launch adapter must declare its agents"
        );
    }
    Ok(())
}

fn validate_entry(entry: &str) -> Result<()> {
    let mut name = entry.bytes();
    ensure!(
        name.next()
            .is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
            && name.all(|ch| ch.is_ascii_alphanumeric() || ch == b'_'),
        "invalid adapter entry point"
    );
    Ok(())
}

fn editor_adapter(value: Json) -> Result<super::schema::EditorAdapter> {
    let editor: super::schema::EditorAdapter = serde_json::from_value(value)?;
    validate_module(&editor.module, &editor.profiles)?;
    validate_entry(&editor.entry)?;
    ensure!(
        !editor.profiles.is_empty(),
        "editor needs at least one command profile"
    );
    Ok(editor)
}

fn validate_backend(backend: &Backend) -> Result<()> {
    validate_module(&backend.module, &backend.profiles)?;
    if let Some(marker) = &backend.marker {
        ensure!(
            marker.components().count() == 1
                && marker.file_name().is_some()
                && !matches!(marker.to_str(), Some(".git" | ".jj")),
            "backend marker must be a distinct repository metadata directory name"
        );
        ensure!(
            !backend.profiles.is_empty(),
            "backend needs a command profile"
        );
    } else {
        ensure!(
            !backend.auto_discover && backend.absent_metadata.is_empty(),
            "backend discovery settings require a repository marker"
        );
    }
    ensure!(
        backend.absent_metadata.len() <= 16,
        "too many VCS metadata exclusions"
    );
    for path in &backend.absent_metadata {
        relative(path)?;
    }
    Ok(())
}

fn declaration<T: DeserializeOwned>(
    value: Json,
    validate: fn(&T) -> Result<()>,
) -> Result<Declaration<T>> {
    let Json::Object(fields) = value else {
        bail!("expected a declaration with named fields")
    };
    let (id, value) = split_declaration(fields)?;
    let value = value.map(serde_json::from_value).transpose()?;
    if let Some(value) = &value {
        validate(value)?;
    }
    Ok(Declaration { id, value })
}

fn tagged(value: Json, kind: &str) -> Result<Json> {
    Ok(envelope(value, kind)?.fields)
}

fn envelope(value: Json, kind: &str) -> Result<Tagged> {
    let wrapped: Tagged = serde_json::from_value(value)
        .map_err(|_| anyhow::anyhow!("expected a value from {kind}()"))?;
    ensure!(
        wrapped.kind == kind,
        "expected a value from {kind}(), found {}",
        wrapped.kind
    );
    Ok(wrapped)
}

fn declarations<T: DeserializeOwned>(
    fields: Vec<Json>,
    kind: &str,
    validate: fn(&T) -> Result<()>,
) -> Result<Vec<Declaration<T>>> {
    let result = fields
        .into_iter()
        .map(|value| declaration(tagged(value, kind)?, validate))
        .collect::<Result<Vec<_>>>()?;
    unique(&result)?;
    Ok(result)
}

pub(super) fn decode_settings(value: Value<'_>) -> Result<Layer> {
    let json = Budget::default().value(value, 0)?;
    decode_layer(tagged(json, "config")?)
}

fn decode_layer(value: Json) -> Result<Layer> {
    let raw: LayerFields = serde_json::from_value(value)?;
    ensure!(
        raw.version.unwrap_or(SCHEMA_VERSION) == SCHEMA_VERSION,
        "unsupported config schema version"
    );
    if let Some(scroll) = raw.mouse_scroll_lines {
        ensure!(
            (1..=20).contains(&scroll),
            "mouse_scroll_lines must be between 1 and 20"
        );
    }
    if let Some(reading) = &raw.reading {
        reading.validate()?;
    }
    if let Some(risk) = &raw.risk {
        risk.validate()?;
    }
    if let Some(dashboard) = &raw.start_page {
        dashboard.validate()?;
    }
    let start_page_widgets: Vec<Declaration<super::dashboard::Widget>> = declarations(
        raw.start_page_widgets,
        "start_page_widget",
        super::dashboard::Widget::validate,
    )?;
    for widget in &start_page_widgets {
        ensure!(
            !super::dashboard::BUILT_INS.contains(&widget.id.as_str()),
            "start page widget ID {:?} is reserved",
            widget.id
        );
    }
    if let Some(markers) = &raw.todo_markers {
        ensure!(
            !markers.is_empty()
                && markers.len() <= 32
                && markers.iter().all(|marker| !marker.is_empty()
                    && marker.len() <= 64
                    && marker.chars().all(|ch| ch.is_alphanumeric() || ch == '_')),
            "todo_markers requires 1–32 nonempty word markers (max 64 bytes)"
        );
    }
    Ok(Layer {
        themes: declarations(raw.themes, "theme_variant", ThemeVariant::validate)?,
        start_page: raw.start_page,
        start_page_widgets,
        risk: raw.risk,
        reading: raw.reading,
        todo_markers: raw.todo_markers,
        storage: raw
            .storage
            .map(|value| storage_patch(tagged(value, "storage")?))
            .transpose()?,
        theme: raw
            .theme
            .map(|value| theme_patch(tagged(value, "theme")?))
            .transpose()?,
        keymap: raw
            .keymap
            .map(|value| {
                let encoded = envelope(value, "keymap")?;
                let mut patch = keymap_patch(encoded.fields)?;
                patch.location = encoded.location;
                Ok::<_, anyhow::Error>(patch)
            })
            .transpose()?,
        mouse_capture: raw.mouse_capture,
        screen_reader: raw.screen_reader,
        mouse_scroll_lines: raw.mouse_scroll_lines,
        language_servers: declarations(
            raw.language_servers,
            "language_server",
            LanguageServer::validate,
        )?,
        command_profiles: declarations(
            raw.command_profiles,
            "command_profile",
            CommandProfile::validate,
        )?,
        adapters: declarations(raw.adapters, "adapter", validate_adapter)?,
        agent_defaults: raw.agent_defaults,
        editor: raw
            .editor
            .map(|value| editor_adapter(tagged(value, "editor")?))
            .transpose()?,
        backends: declarations(raw.backends, "backend", validate_backend)?,
    })
}

fn json_fields(fields: &SmallMap<String, Value<'_>>) -> Result<Json> {
    let mut budget = Budget::default();
    let fields = fields
        .iter()
        .map(|(key, value)| {
            budget.string(key)?;
            Ok((key.clone(), budget.value(*value, 1)?))
        })
        .collect::<Result<Map<_, _>>>()?;
    Ok(Json::Object(fields))
}

pub(super) fn adapter_output(value: Value<'_>) -> Result<Json> {
    Budget::default().value(value, 0)
}

#[derive(Default)]
struct Budget {
    nodes: usize,
    bytes: usize,
}

impl Budget {
    fn string(&mut self, value: &str) -> Result<()> {
        self.bytes += value.len();
        ensure!(
            self.bytes <= MAX_STRING_BYTES,
            "config string budget exceeded"
        );
        Ok(())
    }

    fn value(&mut self, value: Value<'_>, depth: usize) -> Result<Json> {
        self.nodes += 1;
        ensure!(
            depth <= MAX_DEPTH && self.nodes <= MAX_NODES,
            "config nesting or value budget exceeded"
        );
        if let Some(text) = value.unpack_str() {
            self.string(text)?;
            return Ok(Json::String(text.to_owned()));
        }
        if let Some(dict) = DictRef::from_value(value) {
            let fields = dict
                .iter()
                .map(|(key, value)| {
                    let key = key
                        .unpack_str()
                        .ok_or_else(|| anyhow::anyhow!("config dict keys must be strings"))?;
                    self.string(key)?;
                    Ok((key.to_owned(), self.value(value, depth + 1)?))
                })
                .collect::<Result<Map<_, _>>>()?;
            return Ok(Json::Object(fields));
        }
        if let Some(list) = ListRef::from_value(value) {
            return list
                .iter()
                .map(|value| self.value(value, depth + 1))
                .collect::<Result<Vec<_>>>()
                .map(Json::Array);
        }
        if let Some(tuple) = TupleRef::from_value(value) {
            return tuple
                .iter()
                .map(|value| self.value(value, depth + 1))
                .collect::<Result<Vec<_>>>()
                .map(Json::Array);
        }
        match value.get_type() {
            "NoneType" | "bool" | "int" | "float" => value.to_json_value(),
            _ => bail!("expected configuration data, found {}", value.get_type()),
        }
    }
}
