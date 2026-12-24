# ReMeow

A local Vim-like terminal workbench for verifying changes made by coding agents.
Read source, review worktree changes and send precise feedback through tools you
choose.

Read the [user manual](docs/README.md) for installation, the first review,
daily workflows, configuration, troubleshooting, and offline CLI/man reference.
The [native OpenCode walkthrough](GETTING_STARTED.md) covers a first agent handoff.

Run `cargo run --locked` in an interactive terminal to open the shell.
To use the checked-in Rust language-server profile when reviewing this project,
run `mise exec -- cargo run --locked -- --trust-workspace-config`.
With rust-analyzer installed, open a Rust file, enter `:lsp_start` and
confirm the preview. The checked-in configuration also enables Nerd Fonts
icons. With a Nerd Font Mono selected in your terminal, set
`theme = theme(nerd_fonts = True)` in a Starlark `config()` to enable icons
in other projects. The built-in setting is `False`.
The main workbench uses shared pane separators. Popup frames use rounded
corners by default. Change popup glyphs through
`theme(border_style = "ascii")`, or select `single`, `double`, `bold`,
`hidden` or a custom set of characters in the Starlark theme.
Press `?` or F1 for the searchable action palette and `q` to exit from
the main pane. Type `/` in the palette to search; Enter runs an action or
opens its argument prompt. Optional extra hints can be disabled with
`keymap(context_hints = False)`.
In a Git worktree, use `:base REV` to pick a base, `:refresh` to update the
comparison, and `:worktrees` to switch between existing worktrees.
Use `:compare_commit` to search recent commits or `:compare_commit REV [PARENT]`
to inspect one directly. Choose `:compare_range BASE TARGET` or
`:compare_merge_base BASE TARGET` for immutable historical comparisons. Tab
returns to the previous live review. Historical review uses committed bytes
and protects the index and working copy from review mutations.
In the unified review stream, use `]c` / `[c` to move between hunks, `Leader d f` to
focus the current file, and `za` to fold or unfold. Use `zw` for soft wrap,
`zn` for relative line numbers, `zh` / `zl` for horizontal scrolling and
`zz` to recenter the source. Use `zo` / `zc` on a hidden-context gap to
expand or collapse it, `zO` to reveal the whole gap and `Leader d c` to
inspect the full source at the caret. Reading margins are configurable in Starlark. See the
[review keymap](project/specs/SPC-0006-unified-review.md).
Use `remeow state review` for a plain-text comparison summary and
`remeow state review --thread ID` to inspect exact anchors and recent messages
without the full-screen interface. Add `--json` for structured output.
`theme(preset = "high_contrast")`, `NO_COLOR` and `ascii_glyphs = True`
provide alternative terminal presentations.
Use `:dashboard` to browse workspace and task actions. `:review_round`
records an explicit local review outcome tied to the reviewed comparison.
Use Leader `z` for the structural summary, Leader `Z` for evidence at
the cursor and `]r` / `[r` to visit findings. See
[risk-focused review](project/specs/SPC-0030-risk-evidence.md).
Press `Leader d v` to switch to [side-by-side](project/specs/SPC-0025-review-panes.md)
at the same source location. Use `Leader e` for the file list and
`:context_file PATH` to read another file beside the review.
Press `x` on a text hunk to preview its reverse patch. Use
`:reject_patch PATH` to save it to a new file, or `u` to inspect recovery
history. See [reverse patches](project/specs/SPC-0023-reverse-patch.md).
Use Leader `L` to protect selected source and Leader `P` to inspect
changes to [protected regions](project/specs/SPC-0024-protected-regions.md).
Use `Alt-s` on an accepted hunk to preview
[staging it in Git](project/specs/SPC-0026-accepted-staging.md).

Press `R` to switch to Explore. Open a file with Leader `f` or `:open PATH`,
pin it with `p`, or select lines with `V` and pin the selection. Leader `p`
opens your saved pins. See the [Explore guide](project/specs/SPC-0009-explore-source.md).
Rust and Markdown have [syntax context](project/specs/SPC-0027-source-syntax.md).
In Visual mode use `if` or `af` to select a function or section.
In Markdown use Leader `o` for the outline, `:pin_section` to keep a
section in the next handoff and Leader `A` to preview section acceptance.
See [Markdown review](project/specs/SPC-0031-markdown-review.md).
Use Leader `/` for live grep and `Ctrl-s` to switch between source, changed
files, diff lines, directives and threads. Alt-c toggles case sensitivity,
Alt-r toggles literal search, and Tab toggles preview. Ctrl-x marks results,
Alt-a marks all received results, and Ctrl-q sends the marked subset (or all
received results) to the [Quickfix drawer](project/specs/SPC-0028-search-and-quickfix.md).
Use `:lsp_start` on a current file to approve a configured language server.
`gd` opens definitions, `gD` opens them in Context, and Leader `s` finds
workspace symbols. See [language servers](project/specs/SPC-0029-language-server.md).

Press `c` on source or a diff to write a directive. Leader `c` opens the
checklist. See [review directives](project/specs/SPC-0011-review-directives.md).

Use Leader `a` or `:agent_connect` to bind a running agent from a target
document. Leader `g` shows the saved agent for the current worktree. The
`remeow agent` CLI shares that state. See [agent binding](project/specs/SPC-0012-agent-binding.md).

Bound agents can read incremental thread updates and post replies with
`remeow comments`. See the [comments CLI](project/specs/SPC-0014-comments-cli.md).

Use `:references` to inspect requirements, specifications, task links and
check evidence saved by an [external workflow](project/specs/SPC-0041-embedded-workflows.md).

Use Leader `t` for General and code threads, `gc` for threads at the source
caret and `]t` / `[t` to visit open threads. `]T` / `[T` visit unread threads.
Press `c` to write a message
for the bound agent. Replies appear in the open TUI. Leader `T` can focus
the agent terminal through a configured host profile. See
[worktree conversations](project/specs/SPC-0017-worktree-conversations.md).

Directives, replies and task goals use a shared multiline composer. Move and
select with arrows and Shift-arrows, insert a newline with Alt-Enter, undo
with Ctrl-z, and use Ctrl-e to edit the draft externally. Ctrl-s saves or
previews the current action. Closing a modified draft offers local retention.
See [multiline composer](project/specs/SPC-0056-multiline-composer.md).

Use `remeow adapter list` or Leader `I` to inspect configured agent and model
choices. Discover or launch through a configured adapter using its preview
and approval. See [agent integration lifecycle](project/specs/SPC-0018-agent-integration-lifecycle.md).

Use Leader `n` or `:new_agent` to select an agent and model, approve the
launch and confirm the new binding. See
[New agent session](project/specs/SPC-0019-agent-launch-picker.md).

Press `Leader E` to open the current source location in your editor. You can route
it to a separate Rex tab or another host. See
[external editor destinations](project/specs/SPC-0020-editor-destinations.md).

Open `:worktrees` to create a checkout or send a task in an existing one.
Use `:new_worktree` for manual creation or `:new_issue_worktree` to pick a
GitHub issue. `:link_issue` attaches a task to the current worktree.
Use `:worktree_issue` to read the saved task and choose what to send to an
agent. See [worktree issues](project/specs/SPC-0033-worktree-issues.md) and
the [worktree task workflow](project/specs/SPC-0021-worktree-task-workflow.md).

Use Leader `D` or `:dashboard` to open a recent worktree, resume a saved
session, or return to review. See the [workspace dashboard](project/specs/SPC-0038-workspace-dashboard.md)
for profiles and Starlark widgets.

Use Leader `k` or `:checks` to see which commit or checkpoint a CI run
checked. See [revision checks](project/specs/SPC-0040-revision-checks.md).

Press `S` to preview and queue a task or review for the bound agent.
Leader `h` shows queue receipts. See [durable handoff](project/specs/SPC-0015-durable-handoff.md).

Use Leader `da` or `:activity` to inspect review progress, workspace
freshness, unread threads, pending deliveries, failed notifications, and
recent workbench notices. Leader `di` shows the exact comparison endpoints.
See [live worktree status](project/specs/SPC-0039-live-worktree-status.md).

Use `Tab` to review changes since a handoff or a saved filesystem
checkpoint. Leader `b` chooses the comparison and Leader `C` creates a
named checkpoint. See [checkpoint comparison](project/specs/SPC-0016-checkpoint-comparison.md).

Run `remeow --directory PATH` or `:open_folder PATH` to review an ordinary
folder using filesystem checkpoints. See
[plain-directory review](project/specs/SPC-0022-directory-review.md).

Open ReMeow in a Jujutsu workspace to compare live files with its working-copy
parent. Use `:base REVSET` to choose another commit and `--vcs git` to open
the Git view in a colocated workspace. See
[Jujutsu review](project/specs/SPC-0043-jujutsu-review.md).

Add a local repository provider with a Starlark `backend()` declaration and
inspect it with `remeow vcs doctor ID`. See the
[provider contract](project/specs/SPC-0044-starlark-vcs.md).
For a native Sapling checkout, see the
[Sapling preset](project/specs/SPC-0045-sapling-review.md).

Wait after any chord prefix to see its available continuations. Press Tab
in `:` for command and argument completion, or use `:help QUERY` to search.
See the [terminal input guide](project/specs/SPC-0008-command-ergonomics.md).

For Starlark settings, start with [examples/config.star](examples/config.star).
Use `remeow config project-path` to locate your private project config,
`remeow config check` to validate settings, `remeow config show` to inspect
their redacted values and origins, and `:reload` in the shell to apply changes.

Use `remeow packet schema` to print the portable review packet schema.
`remeow packet check [FILE]` validates a JSON packet and
`remeow packet markdown [FILE]` renders it. Both read stdin if FILE is omitted.
See the [packet specification](project/specs/SPC-0004-review-packet.md) for
examples and integration details.

Use `remeow adapter preview` to resolve a recipient and inspect a delivery
planned by a Starlark script. `remeow adapter execute` verifies the approval
token before running the plan. See [the adapter API and examples](project/specs/SPC-0007-delivery-adapters.md)
and the [local multiplexer and receiver presets](project/specs/SPC-0032-local-multiplexer-presets.md).
The [OpenCode preset](project/specs/SPC-0034-opencode-integration.md) covers
session discovery, launch and pickup through the native `/remeow` command.
The [Codex CLI preset](project/specs/SPC-0035-codex-integration.md) covers
thread discovery, interactive terminal launch and native hooks.
The [Pi preset](project/specs/SPC-0047-pi-integration.md) opens a native
interactive Pi session with a `/remeow` command for queue pickup.
The [Copilot CLI preset](project/specs/SPC-0048-copilot-integration.md)
binds a native Copilot session and uses a local review pickup skill.
The [Antigravity CLI preset](project/specs/SPC-0049-agy-integration.md)
uses a native plugin to identify local conversations for review pickup.

Use `remeow agents list` to inspect installed integration pieces. Use
`remeow agents install PRESET --scope user --dry-run` to preview Codex or
OpenCode setup and `remeow agents doctor PRESET` to check a local installation.
See [agent integration setup](project/specs/SPC-0046-agent-setup.md).

Use `remeow state capture` in a Git worktree to save a local snapshot.
`remeow state status` lists history and storage use, and
`remeow state diff ID` compares a retained snapshot with the working tree.
See the [session storage specification](project/specs/SPC-0005-session-state.md).

- [Vision](project/vision.md)
- [Project record](project/README.md)
- [Development workflow](WORKFLOW.md)
- [Testing guidelines](TESTING_GUIDELINES.md)
- [Roadmap](roadmap.md)
- [GitHub Issues](https://github.com/meowshed/remeow/issues)

ReMeow is licensed under the [Apache License 2.0](LICENSE).

## Multiple reviewer instances

Run `remeow --workspace /path/to/worktree --view review` and
`remeow --workspace /path/to/worktree --view design` in separate terminals.
The local daemon shares worktree observation and matching approved language
servers. The named views retain their own reading positions. Use
`remeow daemon status` to see active shared resources, `remeow daemon start`
to keep the service running, and `remeow daemon stop` to shut it down.
