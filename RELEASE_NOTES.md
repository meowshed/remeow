# ReMeow 0.1.0-alpha

ReMeow is a local Vim-like TUI for reviewing changes from coding agents.
Read source, leave directives in shared threads, send feedback to a bound
interactive agent, and check the filesystem changes since your last handoff.
The checkpoint comparison includes edits the agent already committed.

## Install and try a review

Choose the archive for your operating system and CPU. Use `aarch64` for
Apple Silicon or ARM64 and `x86_64` for Intel and AMD x64. On Linux, choose
`-linux-gnu` for glibc or `-linux-musl` for Alpine and other musl systems.
On Windows, unpack the ZIP and run `bin\remeow.exe` with Git for Windows on
PATH. On macOS and Linux, unpack the tarball and put `bin/remeow` on PATH.
Each archive has a matching CycloneDX SBOM and checksum. [Installation and first review](https://github.com/meowshed/remeow/blob/v0.1.0-alpha/GETTING_STARTED.md) · [Verify the downloaded archive](https://github.com/meowshed/remeow/blob/v0.1.0-alpha/project/specs/SPC-0053-candidate-integrity.md)

Start in a disposable Git worktree. The walkthrough uses OpenCode 2.5 in a
normal interactive session on macOS or Linux. `S` queues a handoff, `Tab`
shows the checkpoint delta, and `Space t` opens General and code threads.
The walkthrough also covers unavailable receivers, native permission
prompts and comments whose original lines moved. [First review and recovery](https://github.com/meowshed/remeow/blob/v0.1.0-alpha/GETTING_STARTED.md#recover-a-paused-review)

## Compatibility

The artifact matrix covers both CPU architectures on macOS, Windows, Linux
glibc and Linux musl. The Windows archive has a native packaging smoke test.
The OpenCode walkthrough uses Unix shell helpers. Use the release evidence
to check which terminal and agent combinations were exercised interactively.
Other presets may require their native CLI, login and local configuration.
[Alpha verification record](https://github.com/meowshed/remeow/issues/182) · [Agent setup](https://github.com/meowshed/remeow/blob/v0.1.0-alpha/project/specs/SPC-0046-agent-setup.md)

ReMeow is released under Apache-2.0. The archive includes the third-party
notice inventory. Report getting-started and compatibility problems with
your OS, terminal, agent and ReMeow versions. [Issues](https://github.com/meowshed/remeow/issues)
