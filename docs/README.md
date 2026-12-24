# ReMeow user manual

Version 0.1.0-alpha. ReMeow is a local keyboard-first workbench for reading
source, shaping tasks, reviewing changes and discussing them with coding
agents. It runs in a terminal and uses your existing editor, Git and native
interactive agent sessions.

## Start here

- [Install and complete a first review](tutorial.md)
- [Connect OpenCode for the first native agent round](../GETTING_STARTED.md)
- [Daily workflows](workflows.md)
- [Configure ReMeow and supported agents](configuration.md)
- [Understand review and delivery state](concepts.md)
- [Recover and troubleshoot](troubleshooting.md)

## Reference

- [All public CLI commands and arguments](cli.md), generated from the binary.
- [Default keys and commands](keys.md), generated from effective built-in configuration.
- [Configuration and extension reference](configuration.md#configuration-reference).
- [Headless integration and environment reference](integrations.md).
- [Agent CLI contract](../project/specs/SPC-0014-comments-cli.md) and
  [handoff contract](../project/specs/SPC-0015-durable-handoff.md).
- [Man pages](man/man1/remeow.1), with a page per command group.

In an unpacked Unix archive run `man -M /absolute/path/to/remeow/share/man remeow`
or `man -M /absolute/path/to/remeow/share/man remeow-comments`.
The archived Markdown is readable on every platform, including Windows.
Use `remeow --version`, `remeow --help`, `remeow COMMAND --help`, and `?`
in the TUI to check the installed version and active commands.
