// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use starlark::{
    PrintHandler,
    environment::{FrozenModule, Globals, GlobalsBuilder, LibraryExtension, Module},
    eval::{Evaluator, FileLoader},
    syntax::{AstModule, Dialect},
    values::{Heap, Value, dict::AllocDict},
};
use tokio_util::sync::CancellationToken;

use super::{
    construct,
    schema::{Layer, relative},
};

const MAX_SOURCE_BYTES: u64 = 64 * 1024;
const MAX_MODULES: usize = 24;
const MAX_DEPTH: usize = 10;

pub(super) fn evaluate(
    root: &Path,
    entry: &Path,
    cancel: &CancellationToken,
) -> Result<Option<Layer>> {
    let text = match read_source(root, entry) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("read {}", root.join(entry).display()));
        }
    };
    let globals = GlobalsBuilder::standard()
        .with(construct::constructors)
        .build();
    let loader = Loader::new(root, cancel, globals, false);
    let module = loader.evaluate(entry, text)?;
    let settings = module
        .get("settings")
        .context("export settings = config(...)")?;
    construct::decode_settings(settings.value()).map(Some)
}

pub(super) fn builtin_themes(cancel: &CancellationToken) -> Result<Layer> {
    static CATALOG: std::sync::OnceLock<Layer> = std::sync::OnceLock::new();
    ensure!(!cancel.is_cancelled(), "configuration loading cancelled");
    if let Some(layer) = CATALOG.get() {
        return Ok(layer.clone());
    }
    let globals = GlobalsBuilder::standard()
        .with(construct::constructors)
        .build();
    let loader = Loader::new(Path::new("."), cancel, globals, false);
    let module = loader.evaluate(
        Path::new("embedded-themes.star"),
        include_str!("../../themes/catalog.star").to_owned(),
    )?;
    let layer = construct::decode_settings(
        module
            .get("settings")
            .context("embedded theme catalog")?
            .value(),
    )?;
    let _ = CATALOG.set(layer.clone());
    Ok(layer)
}

pub(crate) fn prepare_adapter(
    source: &Path,
    entry: &Path,
    function: &str,
    packet: &serde_json::Value,
    context: &serde_json::Value,
    cancel: &CancellationToken,
) -> Result<(serde_json::Value, BTreeMap<PathBuf, String>)> {
    let root = source.parent().context("adapter origin has no directory")?;
    let globals = GlobalsBuilder::extended_by(&[LibraryExtension::Json]).build();
    let loader = Loader::new(root, cancel, globals, true);
    let module = loader.evaluate(entry, read_source(root, entry)?)?;
    ensure!(
        module
            .get("api_version")
            .ok()
            .and_then(|value| value.value().unpack_i32())
            == Some(crate::adapter::API_VERSION),
        "adapter must export api_version = 1"
    );
    let prepare = module
        .get(function)
        .with_context(|| format!("adapter must export {function}"))?;
    let result = Module::with_temp_heap(|call| {
        let heap = call.heap();
        let packet = allocate(heap, packet)?;
        let context = allocate(heap, context)?;
        let mut evaluator = Evaluator::new(&call);
        loader.configure(&mut evaluator)?;
        let output = evaluator
            .eval_function(
                heap.access_owned_frozen_value(&prepare),
                &[packet, context],
                &[],
            )
            .map_err(report)?;
        construct::adapter_output(output)
    })?;
    Ok((result, loader.sources.into_inner()))
}

fn allocate<'v>(heap: Heap<'v>, input: &serde_json::Value) -> Result<Value<'v>> {
    use serde_json::Value as Json;
    Ok(match input {
        Json::Null => Value::new_none(),
        Json::Bool(value) => heap.alloc(*value),
        Json::String(value) => heap.alloc(value.as_str()),
        Json::Number(value) => {
            if let Some(value) = value.as_i64() {
                heap.alloc(value)
            } else if let Some(value) = value.as_u64() {
                heap.alloc(value)
            } else {
                heap.alloc(value.as_f64().context("invalid adapter input number")?)
            }
        }
        Json::Array(values) => heap.alloc(
            values
                .iter()
                .map(|value| allocate(heap, value))
                .collect::<Result<Vec<_>>>()?,
        ),
        Json::Object(values) => heap.alloc(AllocDict(
            values
                .iter()
                .map(|(key, value)| Ok((key.as_str(), allocate(heap, value)?)))
                .collect::<Result<Vec<_>>>()?,
        )),
    })
}

struct NoPrint;

impl PrintHandler for NoPrint {
    fn println(&self, _text: &str) -> starlark::Result<()> {
        Err(starlark::Error::new_other(anyhow::anyhow!(
            "adapter output must be returned in its delivery plan"
        )))
    }
}

struct Loader<'a> {
    root: &'a Path,
    globals: Globals,
    stack: RefCell<Vec<PathBuf>>,
    modules: Cell<usize>,
    cancel: &'a CancellationToken,
    adapter: bool,
    sources: RefCell<BTreeMap<PathBuf, String>>,
}

impl<'a> Loader<'a> {
    fn new(root: &'a Path, cancel: &'a CancellationToken, globals: Globals, adapter: bool) -> Self {
        Self {
            root,
            cancel,
            adapter,
            globals,
            stack: RefCell::new(Vec::new()),
            modules: Cell::new(0),
            sources: RefCell::new(BTreeMap::new()),
        }
    }

    fn configure<'v>(&self, evaluator: &mut Evaluator<'v, '_, '_>) -> Result<()> {
        evaluator.set_max_callstack_size(64)?;
        evaluator.set_max_tick_count(250_000)?;
        evaluator.set_max_heap_size(8 * 1024 * 1024)?;
        let cancel = self.cancel.clone();
        evaluator.set_check_cancelled(Box::new(move || cancel.is_cancelled()));
        if self.adapter {
            evaluator.set_print_handler(&NoPrint);
        }
        Ok(())
    }

    fn evaluate(&self, path: &Path, text: String) -> Result<FrozenModule> {
        ensure!(!self.cancel.is_cancelled(), "Starlark evaluation cancelled");
        ensure!(
            self.modules.get() < MAX_MODULES,
            "too many Starlark modules"
        );
        {
            if self.adapter {
                let hash = blake3::hash(text.as_bytes()).to_hex().to_string();
                let previous = self
                    .sources
                    .borrow_mut()
                    .insert(path.to_owned(), hash.clone());
                ensure!(
                    previous.is_none_or(|value| value == hash),
                    "adapter source changed during evaluation"
                );
            }
            let mut stack = self.stack.borrow_mut();
            ensure!(
                !stack.contains(&path.to_owned()),
                "cyclic Starlark load: {}",
                path.display()
            );
            ensure!(stack.len() < MAX_DEPTH, "Starlark import depth exceeded");
            stack.push(path.to_owned());
        }
        self.modules.set(self.modules.get() + 1);
        let result = self.evaluate_module(path, text);
        self.stack.borrow_mut().pop();
        result
    }

    fn evaluate_module(&self, path: &Path, text: String) -> Result<FrozenModule> {
        let name = self.root.join(path);
        let ast =
            AstModule::parse(&name.to_string_lossy(), text, &Dialect::Standard).map_err(report)?;
        Module::with_temp_heap(|module| {
            {
                let mut evaluator = Evaluator::new(&module);
                evaluator.set_loader(self);
                self.configure(&mut evaluator)?;
                evaluator.eval_module(ast, &self.globals).map_err(report)?;
            }
            module
                .freeze()
                .map_err(|error| anyhow::anyhow!("{error:?}"))
        })
    }

    fn import(&self, path: &str) -> Result<FrozenModule> {
        ensure!(!self.cancel.is_cancelled(), "Starlark evaluation cancelled");
        let path = Path::new(path);
        relative(path)?;
        ensure!(
            path.extension().is_some_and(|ext| ext == "star"),
            "Starlark imports require a .star file"
        );
        let parent = self
            .stack
            .borrow()
            .last()
            .and_then(|path| path.parent())
            .unwrap_or(Path::new(""))
            .to_owned();
        let relative = parent.join(path);
        let text = read_source(self.root, &relative)
            .with_context(|| format!("load {}", self.root.join(&relative).display()))?;
        self.evaluate(&relative, text)
    }
}

fn report(error: starlark::Error) -> anyhow::Error {
    let message = error.without_diagnostic();
    if let Some(span) = error.span() {
        anyhow::anyhow!("{span}: {message}")
    } else {
        anyhow::anyhow!("{message}")
    }
}

impl FileLoader for Loader<'_> {
    fn load(&self, path: &str) -> starlark::Result<FrozenModule> {
        self.import(path).map_err(starlark::Error::new_other)
    }
}

fn read_source(root: &Path, entry: &Path) -> io::Result<String> {
    relative(entry).map_err(io::Error::other)?;
    let file = open_source(root, entry)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("expected a regular .star file"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_SOURCE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_SOURCE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "config source exceeds 64 KiB",
        ));
    }
    String::from_utf8(bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "config source must be UTF-8"))
}

#[cfg(unix)]
fn open_source(root: &Path, entry: &Path) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags, open, openat};
    use std::path::Component;

    let dir = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let mut parent = open(root, dir, Mode::empty())?;
    let mut parts = entry.components().peekable();
    while let Some(Component::Normal(part)) = parts.next() {
        if parts.peek().is_none() {
            return Ok(File::from(openat(&parent, part, flags, Mode::empty())?));
        }
        parent = openat(&parent, part, dir, Mode::empty())?;
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        "expected a relative config path",
    ))
}

#[cfg(not(unix))]
fn open_source(root: &Path, entry: &Path) -> io::Result<File> {
    let resolved = root.join(entry).canonicalize()?;
    if !resolved.starts_with(root) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "config path escapes its root",
        ));
    }
    File::open(resolved)
}
