use std::{
    cell::{Cell, RefCell},
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use starlark::{
    environment::{FrozenModule, Globals, GlobalsBuilder, Module},
    eval::{Evaluator, FileLoader},
    syntax::{AstModule, Dialect},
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
    let loader = Loader {
        root,
        globals: GlobalsBuilder::standard()
            .with(construct::constructors)
            .build(),
        stack: RefCell::new(Vec::new()),
        modules: Cell::new(0),
        cancel,
    };
    let module = loader.evaluate(entry, text)?;
    let settings = module
        .get("settings")
        .context("export settings = config(...)")?;
    construct::decode_settings(settings.value()).map(Some)
}

struct Loader<'a> {
    root: &'a Path,
    globals: Globals,
    stack: RefCell<Vec<PathBuf>>,
    modules: Cell<usize>,
    cancel: &'a CancellationToken,
}

impl Loader<'_> {
    fn evaluate(&self, path: &Path, text: String) -> Result<FrozenModule> {
        ensure!(
            !self.cancel.is_cancelled(),
            "configuration evaluation cancelled"
        );
        ensure!(self.modules.get() < MAX_MODULES, "too many config modules");
        {
            let mut stack = self.stack.borrow_mut();
            ensure!(
                !stack.contains(&path.to_owned()),
                "cyclic config load: {}",
                path.display()
            );
            ensure!(stack.len() < MAX_DEPTH, "config import depth exceeded");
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
                evaluator.set_max_callstack_size(64)?;
                evaluator.set_max_tick_count(250_000)?;
                evaluator.set_max_heap_size(8 * 1024 * 1024)?;
                evaluator.set_check_cancelled(Box::new(|| self.cancel.is_cancelled()));
                evaluator.eval_module(ast, &self.globals).map_err(report)?;
            }
            module
                .freeze()
                .map_err(|error| anyhow::anyhow!("{error:?}"))
        })
    }

    fn import(&self, path: &str) -> Result<FrozenModule> {
        ensure!(
            !self.cancel.is_cancelled(),
            "configuration evaluation cancelled"
        );
        let path = Path::new(path);
        relative(path)?;
        ensure!(
            path.extension().is_some_and(|ext| ext == "star"),
            "config imports require a .star file"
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
