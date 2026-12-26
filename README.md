# ReMeow

**A keyboard-first workbench for reviewing AI-generated code.**

ReMeow brings the human part of agentic development into a local terminal
interface. Read a codebase, give an agent a precise task, inspect its changes,
and work through feedback until the result is ready.

Use your existing terminal, editor, Git worktrees and interactive coding agents.
ReMeow owns the review state and feedback loop. Your agent keeps its own
models, permissions and tools.

**Status:** 0.1.0-alpha, under active development. The first signed release is
being prepared.

## The workflow

1. **Explore.** Find files, search text, navigate symbols with LSP, and pin
   relevant code or specification sections. Leave comments on existing code.
2. **Send.** Send a structured task to an interactive agent. ReMeow captures
   a filesystem checkpoint and publishes the selected threads.
3. **Review.** Read a continuous unified diff, switch to side-by-side when
   needed, inspect surrounding source, and accept or comment on changes.
4. **Iterate.** Read the agent's replies in the same threads. Compare the next
   filesystem state with the checkpoint, including changes the agent committed.
   Resolve threads after verifying their results.

```text
 shop · main · Review      1 of 2 files  [Codex · idle]  [Threads]
 src/parser.rs :: parse       Base HEAD (3f1c2a9d0b7e) → current
 ──────────────────────────────────────────────────────────────
 ✓ src/types.rs                           accepted
 ▼ src/parser.rs                          +12 -4
   @@ fn parse(input: &str) @@
   -    return Ok(default());
   +    return Err(ParseError::Invalid);
        ↑ Thread #3 · Agent: added an explicit error and test
 ──────────────────────────────────────────────────────────────
 1 new message. [! Open]                      NORMAL  Main:disk
 [c Comment] [a Accept]      [S Send 1] [Space Menu] [? Help]
```

## Getting started

ReMeow is written in Rust. It supports terminals on macOS, Linux and Windows.
Git is needed for Git-backed comparisons and worktrees. A coding agent and
language servers are optional.

Until the signed alpha archive is published, install from a source checkout
using the pinned Rust toolchain:

```sh
git clone https://github.com/meowshed/remeow.git
cd remeow
cargo install --locked --path .
cd /path/to/your/project
remeow
```

For installation from archives and a complete walkthrough using a disposable
repository, see [Complete a first local review](docs/tutorial.md).

Press Space for the menu keys, `?` for all actions and Enter for the actions on a
line. The first start asks whether you want Vim or classic keys.
Arrows and the mouse work with both. `:use_keys vim` and `:use_keys classic` change the answer.

| Action                             | Default key                          |
| ---------------------------------- | ------------------------------------ |
| Find files / live grep             | `Space f` / `Space /`                |
| Workspace / document symbols       | `Space s` / `:find_document_symbols` |
| Definition / references / hover    | `gd` / `gr` / `K`                    |
| Next or previous change            | `]c` / `[c`                          |
| Next or previous unreviewed change | `]u` / `[u`                          |
| Toggle unified / side-by-side      | `Space b`                            |
| Accept change / file, undo         | `a` / `A`, `u`                       |
| Comment / pin context              | `c` / `p`                            |
| Worktree threads                   | `Space t`                            |
| Send review                        | `S`                                  |
| Open your editor                   | `:open_editor`                       |

See the [complete keymap](docs/keys.md) for motions, visual selection,
Flash-style jumps, folds, pickers and pane controls.

## Review and navigation

- Review a live working tree, an individual commit, a commit range, or the
  filesystem changes since a checkpoint. Create and switch Git worktrees,
  including worktrees linked to GitHub issues.
- Follow definitions, declarations, type definitions, implementations and
  references at the caret. Explore call and type hierarchies with a lazy tree,
  source preview, exact call sites and Quickfix.
- Search repository text, changed lines, tracked files, open source panes,
  TODO markers and review threads. Use Tree-sitter for Rust and Markdown
  syntax-aware reading, with LSP semantic tokens where supported.
- Inspect accepted and unreviewed changes, review evidence and explicit risk
  signals. Reverse patch, stage and other file-changing actions show previews
  and checks before execution.
- Review Markdown specifications and plans using the same comments,
  context pins and iteration checkpoints as source code.

## Bring your own agent

ReMeow works with ordinary interactive agent sessions. The bundled presets
cover OpenCode, Claude Code, Codex CLI, Pi, Copilot CLI and Antigravity CLI, with configurable
local host and transport adapters. You can connect an existing session or
launch one from the workspace picker.

Agents use the same local `remeow comments` and handoff CLI contracts as the
TUI. They can read unread thread messages, reply to individual comments or
post a question in the worktree's general thread.

Start with the [native OpenCode walkthrough](GETTING_STARTED.md) or inspect
[all integration options](docs/integrations.md).

## Make it yours

Starlark configuration supports global settings, trusted checked-in project
settings, and private per-project overrides. Configure your editor destination,
agent adapters, language servers, themes and keymap.

For example, the following trusted project configuration selects a theme and
enables Rust navigation:

```python
settings = config(
    theme = theme(scheme = "catppuccin-mocha"),
    language_servers = [
        language_server(
            id = "rust",
            argv = ["rust-analyzer"],
            filetypes = ["rust"],
            root_markers = ["Cargo.toml"],
            workspace_opt_in = ["."],
        ),
    ],
)
```

Save it as `.remeow/config.star` in the project and start `remeow`. It lists
the programs in the config and asks whether to trust it, then remembers your
answer until a file in `.remeow` changes. When you first open a Rust file, approve
or refuse the proposed server, or press Escape to decide later. ReMeow remembers the choice for that
worktree and profile. Unchanged approved servers reconnect automatically.

Use `:themes` to preview the built-in color schemes. A local daemon shares
filesystem observations and each approved language-server connection across
ReMeow views of the same worktree.

See [configuration](docs/configuration.md) and the [complete example](examples/config.star).

## Documentation

- [User manual](docs/README.md)
- [Daily workflows](docs/workflows.md)
- [CLI reference](docs/cli.md) and [man pages](docs/man/man1/remeow.1)
- [Project vision and specifications](project/README.md)
- [Contributing](CONTRIBUTING.md) and [roadmap](roadmap.md)

ReMeow is released under the [Apache License 2.0](LICENSE).
See [NOTICE](NOTICE) for upstream attribution.
