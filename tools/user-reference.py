#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

"""Generate and verify offline reference material using the built CLI."""

import argparse
import difflib
import json
import os
import re
import shutil
from pathlib import Path
import subprocess
import tempfile
import textwrap


ROOT = Path(__file__).resolve().parents[1]
DATE = "2026-12-24"


def run(binary, env, cwd, *args):
    return subprocess.run(
        [str(binary), *args], cwd=cwd, env=env, check=True,
        capture_output=True, text=True, encoding="utf-8",
    ).stdout.rstrip()


def normalize_help(text):
    # Clap uses the actual invocation filename in the synopsis. The
    # portable reference describes the same command on Unix and Windows.
    return "\n".join(
        re.sub(r"^Usage: remeow\.exe(?=\s|$)", "Usage: remeow", line.rstrip())
        for line in text.splitlines()
    )


def help_tree(binary, env, cwd, path=()):
    """Follow visible Clap commands recursively; hidden commands stay hidden."""
    help_text = normalize_help(run(binary, env, cwd, *path, "--help"))
    pages = [(path, help_text)]
    lines = help_text.splitlines()
    if "Commands:" in lines:
        for line in lines[lines.index("Commands:") + 1:]:
            if not line.startswith("  "):
                break
            command = line.strip().split()[0]
            if command != "help":
                pages.extend(help_tree(binary, env, cwd, (*path, command)))
    return pages


def roff(text):
    # Escape arbitrary help text before emitting it in a literal roff block.
    return "\n".join(
        (r"\&" if line.startswith((".", "'")) else "")
        + line.replace("\\", r"\e").replace("-", r"\-")
        for line in text.splitlines()
    )


def literal(text):
    return f".nf\n{roff(text)}\n.fi\n"


def man_page(name, version, pages):
    help_text = pages[0][1]
    synopsis = next(line.removeprefix("Usage: ") for line in help_text.splitlines() if line.startswith("Usage: "))
    description = help_text.split("\n\n", 1)[0]
    sections = [
        r'.\" SPDX-FileCopyrightText: 2026 ReMeow contributors',
        r'.\" SPDX-License-Identifier: Apache-2.0',
        f'.TH "{name.upper()}" "1" "{DATE}" "ReMeow {version}" "User Commands"',
        ".SH NAME", f"{name} \\- {roff(description)}",
        ".SH SYNOPSIS", literal(synopsis).rstrip(),
        ".SH DESCRIPTION", "ReMeow provides a local workbench for reviewing source and corresponding with a bound interactive coding agent.",
        ".SH OPTIONS", literal(help_text).rstrip(),
        ".SH COMMANDS",
    ]
    for path, text in pages[1:]:
        sections.extend([f'.SS "{roff("remeow " + " ".join(path))}"', literal(text).rstrip()])
    if len(pages) == 1:
        sections.append("Use the command synopsis and options above.")
    sections.extend([
        ".SH FILES",
        ".TP", r".I $XDG_CONFIG_HOME/remeow/config.star", "User configuration; defaults to ~/.config/remeow/config.star.",
        ".TP", r".I .remeow/config.star", "Repository configuration, loaded with explicit workspace trust.",
        ".TP", r".I $XDG_CONFIG_HOME/remeow/projects/", "User-owned project overlays. Use remeow config project-path.",
        ".TP", r".I $XDG_STATE_HOME/remeow/", "Private review state and shared services. See the offline user manual for platform fallbacks.",
        ".SH ENVIRONMENT", "REMEOW_VCS selects the backend. XDG_CONFIG_HOME and XDG_STATE_HOME override configuration and state locations. NO_COLOR and COLORTERM control automatic terminal styling. VISUAL and EDITOR select the default external editor.",
        ".SH EXIT STATUS", "0 indicates success; 1 reports an operation failure; 2 reports CLI syntax errors. Versioned comment cursor failures may return 3 and require a new cursor.",
        ".SH EXAMPLES", literal("remeow --workspace /path/to/checkout\nremeow config check\nremeow state review --json").rstrip(),
        ".SH SEE ALSO", r".BR remeow (1),", r".BR git (1)", "The offline docs/README.md indexes workflows and configuration.",
    ])
    return '\n'.join(textwrap.fill(section, width=78, break_long_words=False, break_on_hyphens=False) if not section.startswith('.') and '\n' not in section else section for section in sections) + '\n'


def documents(binary):
    # A disposable working directory and config ensure private overrides and
    # environment-dependent help defaults never enter generated material.
    with tempfile.TemporaryDirectory(prefix="remeow-reference-") as temporary:
        cwd = Path(temporary)
        env = dict(os.environ, XDG_CONFIG_HOME=str(cwd / "config"), XDG_STATE_HOME=str(cwd / "state"), NO_COLOR="1", TERM="dumb", COLUMNS="100")
        env.pop("REMEOW_VCS", None)
        version = run(binary, env, cwd, "--version").split()[-1]
        pages = help_tree(binary, env, cwd)
        keymaps = {
            keys: json.loads(run(binary, env, cwd, "--directory", str(cwd), "--keys", keys, "config", "show"))["keymap"]["bindings"]
            for keys in ("classic", "vim")
        }
    result = {}
    cli = ["# CLI reference", "", f"Generated from ReMeow {version}. Use `--help` for the installed version.", "", "Each section includes the exact public arguments and flags.", ""]
    for path, text in pages:
        name = "remeow" + (" " + " ".join(path) if path else "")
        cli.extend([f"## `{name}`", "", "```text", text, "```", ""])
    result["cli.md"] = "\n".join(cli)
    mapping = ["# Default key reference", "", f"Generated from ReMeow {version} with built-in settings. `config show` reports the effective keymap for your workspace. `?` displays available actions in the current mode and pane.", "", "The default Leader is Space. The Vim set is the default. Choose the other one with `keymap(keys = \"classic\")` or `--keys classic`. Alt is Option on macOS.", ""]
    shared = keymaps["classic"].items() & keymaps["vim"].items()
    for title, bindings in (
        ("Both sets", shared),
        ("Vim set", keymaps["vim"].items() - shared),
        ("Classic set", keymaps["classic"].items() - shared),
    ):
        mapping.extend([f"## {title}", "", "```text"])
        mapping.extend(f"{key:<24} {command}" for key, command in sorted(bindings))
        mapping.extend(["```", ""])
    result["keys.md"] = "\n".join(mapping)
    result["man/man1/remeow.1"] = man_page("remeow", version, pages)
    for path, _ in pages:
        if len(path) == 1:
            name = "remeow-" + path[0]
            result[f"man/man1/{name}.1"] = man_page(name, version, [(p, h) for p, h in pages if p[:1] == path])
    return result


def validate_manual(binary, output):
    for path in output.glob("*.md"):
        text = path.read_text(encoding="utf-8")
        for link in re.findall(r"\]\(([^ )]+)\)", text):
            target = link.split("#", 1)[0]
            if target and "://" not in target and not (path.parent / target).exists():
                raise SystemExit(f"Missing manual link in {path.name}: {link}")
    with tempfile.TemporaryDirectory(prefix="remeow-example-") as temporary:
        cwd = Path(temporary)
        env = dict(os.environ, XDG_CONFIG_HOME=str(cwd / "config"), XDG_STATE_HOME=str(cwd / "state"))
        example = cwd / "example.star"
        text = (output / "configuration.md").read_text(encoding="utf-8")
        snippet = re.search(r"```python\n(.*?)\n```", text, re.DOTALL)
        if snippet is None:
            raise SystemExit("The manual's first configuration example is missing")
        example.write_text(snippet[1] + "\n", encoding="utf-8")
        examples = output.parent / "examples"
        configs = [example, examples / "config.star", *sorted((examples / "adapters").glob("*-config.star")), *sorted((examples / "editors").glob("*-config.star"))]
        for config in configs:
            run(binary, env, cwd, "--config", str(config), "--directory", str(cwd), "config", "check")
    if shutil.which("man") and os.name != "nt":
        env = dict(os.environ, MANPAGER="cat", PAGER="cat", MANWIDTH="80")
        for page in sorted((output / "man/man1").glob("*.1")):
            rendered = subprocess.run(["man", "-M", str((output / "man").resolve()), page.stem], env=env, check=True, capture_output=True, text=True, encoding="utf-8").stdout
            if shutil.which("mandoc"):
                subprocess.run(["mandoc", "-Tlint", str(page)], check=True)
            if "remeow" not in rendered.lower():
                raise SystemExit(f"man did not render {page.name}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    target = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "debug" / ("remeow.exe" if os.name == "nt" else "remeow")
    parser.add_argument("binary", type=Path, nargs="?", default=target)
    parser.add_argument("--check", action="store_true", help="compare generated reference with tracked files")
    parser.add_argument("--output", type=Path, default=ROOT / "docs")
    options = parser.parse_args()
    generated = documents(options.binary.resolve())
    stale = []
    for relative, content in generated.items():
        path = options.output / relative
        if options.check:
            actual = path.read_text(encoding="utf-8") if path.is_file() else ""
            if actual != content:
                stale.append(relative)
                if len(stale) == 1:
                    difference = list(difflib.unified_diff(actual.splitlines(), content.splitlines(), fromfile=relative, tofile="generated", n=1))
                    print("\n".join(difference[:30]))
        else:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content, encoding="utf-8", newline="\n")
    unexpected = {path.relative_to(options.output).as_posix() for path in (options.output / "man").rglob("*.1")} - set(generated)
    if stale or unexpected:
        parser.exit(1, "Regenerate the user reference; stale or obsolete files: " + ", ".join(sorted(set(stale) | unexpected)) + "\n")
    if options.check:
        validate_manual(options.binary.resolve(), options.output.resolve())
    print(f"Verified {len(generated)} reference files" if options.check else f"Generated {len(generated)} reference files")


if __name__ == "__main__":
    main()
