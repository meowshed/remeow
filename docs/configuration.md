# Configure ReMeow

## Choose where settings live

The load order is built-in defaults, user file, trusted workspace file,
private user project overlay, and CLI overrides.

| Layer           | Location                                                                                                      |
| --------------- | ------------------------------------------------------------------------------------------------------------- |
| User            | `$XDG_CONFIG_HOME/remeow/config.star` or `~/.config/remeow/config.star`; override with `--config PATH`.       |
| Workspace       | `.remeow/config.star` at the selected workspace root. Loaded after you [trust it](#trust-a-workspace-config). |
| Private project | Run `remeow config project-path` from the project. Linked Git worktrees share its ID.                         |
| CLI             | `--leader KEY`, `--no-mouse`, and other invocation flags.                                                     |

Create a file using the following small configuration. Use `:reload` from
the TUI or run `remeow config check` and `remeow config show` in the shell.
The latter displays effective settings with sensitive process arguments and
environment values redacted.

```python
settings = config(
    theme = theme(preset = "dark", nerd_fonts = True, border_style = "rounded"),
    reading = {"wrap": True},
    keymap = keymap(context_hints = True),
)
```

Set `nerd_fonts = False` unless your terminal font contains the required
icons. Use `preset = "high_contrast"`, `"high_contrast_light"`,
`"monochrome"`, or `ascii_glyphs = True`
for limited terminal capabilities. `color_mode` accepts `auto`, `always`,
or `never`; `color_depth` accepts `auto`, `ansi16`, `ansi256`, or `truecolor`.
The popup `border_style` accepts `rounded`, `single`, `double`, `bold`, `ascii`,
`hidden` or a custom eight-glyph declaration. The workbench uses shared
internal separators using the Unicode or ASCII marker preference. See the
[theme schema](../project/specs/SPC-0003-starlark-configuration.md).

## Choose a color scheme

Run `:themes` to filter and preview the 59 bundled variants. Up and Down
preview a row, Enter uses it and saves it for the next start, and Escape
restores your previous palette. `:theme catppuccin-mocha` selects it directly.
`:mouse_toggle` is saved in the same way. A scheme or mouse setting in the
configuration wins over a saved one, and a choice in the interface then lasts
until you quit. `config show` lists every available ID.

```python
settings = config(theme = theme(scheme = "catppuccin-mocha"))
```

Set `dark` and `light` instead of `scheme` to follow the terminal. ReMeow asks
the terminal for its background color once. A terminal that does not answer
keeps its own colors, and so does every terminal on Windows.

```python
settings = config(theme = theme(
    dark = "catppuccin-mocha",
    light = "catppuccin-latte",
))
```

With red-green color blindness, use `github-dark-colorblind` and
`github-light-colorblind`. They show added code in blue and removed code in
orange.

`transparent = True` leaves the background to the terminal. ReMeow then cannot
check that text is readable on it. For a reversed cursor row in any scheme, set
`colors = {"cursor_line": style(reverse = True)}`.

Add a custom variant in any configuration layer. Its palette takes the same
roles and values as `colors`.

```python
settings = config(
    themes = [theme_variant(
        id = "my-theme", family = "Local", name = "My theme", dark = True,
        palette = {"background": "#182028", "syntax_function": "cyan"},
    )],
    theme = theme(scheme = "my-theme"),
)
```

### Color roles

A theme sets a few base roles: `text`, `background`, `muted`, `accent`,
`error`, `warning` and `success`. Every other role links to one of them until
a theme or your configuration sets it. For example, `comment_fix` and
`diff_removed` follow `error`. Override roles with `colors`:

```python
settings = config(theme = theme(
    scheme = "catppuccin-mocha",
    colors = {
        "comment_design": "#f5c2e7",
        "float_border": link("accent"),
        "selection": mix("background", "accent", 30, fallback = "reverse"),
        "match": style(background = link("warning"), bold = True),
    },
))
```

| Group    | Roles                                                                                                                                                                    |
| -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Meaning  | `info`, `disabled`, `line_number`, `comment_fix`, `comment_question`, `comment_design`, `comment_rule`                                                                   |
| Rows     | `cursor_line`, `selection`, `visual`, `match`, `match_current`                                                                                                           |
| Surfaces | `float_text`, `float_background`, `float_border`, `float_title`, `border`, `border_active`, `bar_text`, `bar_background`                                                 |
| Changes  | `diff_added`, `diff_removed`, `diff_changed`, and each with `_line` or `_word`, such as `diff_added_line`                                                                |
| Cursor   | `caret`, `jump_label`                                                                                                                                                    |
| Code     | `syntax_` followed by `keyword`, `string`, `comment`, `constant`, `type`, `function`, `heading`, `variable`, `parameter`, `property`, `namespace`, `operator` or `macro` |

A color is a terminal color name, an RGB value such as `"#82C8FF"`, or a list
with an RGB value and the name to use without true color. `mix` takes two
roles and the percentage of the second. ReMeow lowers the percentage when text
would become hard to read. The fallback is a color name, `reverse`,
`underline`, `bold` or `none`. It applies when the terminal does not show true
color or the theme uses terminal colors. `remeow config show` prints every
resolved role.

See the
[full palette catalog](../themes/README.md) for all families and variants.

## Use a screen reader

Run `:screen_reader`, or set it in the configuration:

```python
settings = config(screen_reader = True)
```

ReMeow then shows one pane or one window at a time, in one column and without
borders or previews. The title comes first and the keys last. Counts and times
that change all the time are left out, and the number of selected lines is in
the message line. `:describe_line` says in words what colors and marks show: the
kind of the change, the line number, comments, changed words and problems. You
can bind it to a key. The command `remeow state review` prints a review without
the interface.

## Trust a workspace config

A checked-in `.remeow/config.star` can declare programs, so ReMeow uses it only
after you trust it. On startup it lists those programs and asks. Answer `y` to
trust the config, `n` to refuse this version, or press Enter to decide later.

The answer is stored outside the repository and applies to all linked worktrees
of the project. ReMeow asks again when any file in `.remeow` is changed, added
or removed. Versions you already trusted stay trusted, so switching between
branches does not ask again. Trust does not cover programs on PATH or scripts
elsewhere in the repository.

Use these commands without the TUI:

```sh
remeow config trust
remeow config untrust
```

`config trust` prints the programs and trusts the current contents immediately.
In a running TUI, use `:reload` afterwards. `config untrust` forgets every
answer for the project. Pass `--trust-workspace-config` to trust the config for
one invocation without remembering it.

## Keep profile scripts beside the config

A command profile can run a script stored with its `config.star`. Start the
executable with `./`, for example `argv = ["./rex-focus.sh", "{target.block}"]`.
The path is relative to the directory of that file and cannot leave it.

This repository keeps its own agent setup in `.remeow/config.star`.
Put the `remeow-codex`, `remeow-claude`, `remeow-agy` and `remeow-pi` helpers on
PATH and run `remeow config trust` to use it. Settings in a private
project overlay take precedence over it.

## Add a language server and editor

Copy the relevant sections from [the complete example](../examples/config.star).
Configure the executable argv, filetypes and absolute workspace opt-in.
A trusted workspace config can use `workspace_opt_in = ["."]`. For Rust,
use the installed `rust-analyzer` and `filetypes = ["rust"]` as in the
example. On first opening a matching current source file, inspect the launch
preview. Enter connects and remembers the approval. `n` refuses and
remembers that choice. Escape asks again in the next run. ReMeow remembers each exact server profile and root
in the private worktree database; an approved unchanged profile reconnects
automatically when the worktree opens. Use `:lsp_start` to change the decision,
`:lsp_restart` (Leader `L`) to restart and `:lsp_stop` (Leader `X`) to stop the
servers. Stopped servers stay off in the next run too. The daemon shares approved
server connections for the same worktree, root and configuration. Configure
additional servers in the same list for other languages and roots. `gd`, `gD`, `gr`, `gi`, `K`, workspace symbols and diagnostics
become available according to server capabilities. See
[language-server configuration](../project/specs/SPC-0029-language-server.md).

Use `VISUAL` or `EDITOR` for the default editor. For an external Rex tab,
copy [the editor preset](../examples/editors/rex-config.star) and its module,
configure your host/session and use `:open_editor`. Foreground and detached
editor profiles expose the exact caret position and observed editor result.

## Connect native agents

Install and authenticate your preferred CLI independently. Keep the agent
and ReMeow helper files on PATH, and copy the linked config and adapter
module together into the user configuration directory. Set the helper,
worktree, allowed models and terminal host values to your installation.
The Claude Code, Codex and AGY presets use the current local Rex session.
For an explicit Rex target use its local socket and full session IDs. The presets below refer
to the supported/reference client versions for this alpha; use the native
terminal for login and tool permissions.

| Agent              | Reference client | Configuration and prerequisites                                                                                                                                                                                                                                                                                |
| ------------------ | ---------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| OpenCode           | 2.5.1            | [Config](../examples/adapters/opencode-config.star), [walkthrough](../GETTING_STARTED.md). Install the plugin with `remeow agents install opencode --scope user --server URL` after previewing `--dry-run`; start loopback server and attach the native TUI.                                                   |
| Claude Code        | 2.1.356          | [Config](../examples/adapters/claude-config.star), [native integration](../project/specs/SPC-0062-claude-code-integration.md). Put `remeow-claude`, `remeow_terminal.py`, `remeow_wake.py` and `remeow-receiver.sh` together on PATH. Scoped hooks are supplied on native launch.                              |
| Codex              | 0.174.0          | [Config](../examples/adapters/codex-config.star), [native integration](../project/specs/SPC-0035-codex-integration.md). Preview and install with `remeow agents install codex --scope user --dry-run`; install again without `--dry-run`. Use the usual interactive Codex session and configured native hooks. |
| Pi                 | 1.8 series       | [Config](../examples/adapters/pi-config.star), [native integration](../project/specs/SPC-0047-pi-integration.md). Keep the helper, extension and receiver together. Use `/remeow` in Pi or resume the exact session UUID.                                                                                      |
| GitHub Copilot CLI | 1.0.129          | [Config](../examples/adapters/copilot-config.star), [native integration](../project/specs/SPC-0048-copilot-integration.md). Keep its bundled plugin beside the helper; use `/remeow` in the ordinary session.                                                                                                  |
| Antigravity CLI    | 1.5.25 (1.5.22+) | [Config](../examples/adapters/agy-config.star), [native integration](../project/specs/SPC-0049-agy-integration.md). Install the bundled plugin and observe the root conversation.                                                                                                                              |

Use `remeow agents doctor codex --scope user` or the corresponding OpenCode
operation to inspect owned configuration pieces. On Windows the binary and
headless reading commands are available; bundled Unix scripts and host
presets require a compatible environment. Select `:new_agent` to launch a
new interactive session or `:agent_connect` to discover and bind an existing
one. See [the agent helper manual](../examples/agents/README.md) for receiver
commands and the [host presets](../examples/adapters/README.md) for Rex,
tmux (3.8a reference), Zellij (0.46.1 reference), clipboard and file export.

All external process launches and deliveries present their actual command
profile and target for approval. Supply argument vectors and scoped
recipient identities through validated Starlark values. For a terminal
without native integration, file and clipboard exporters remain usable.

## Configuration reference

The complete executable example [config.star](../examples/config.star),
[adapter examples](../examples/adapters/README.md), and
[editor example](../examples/editors/rex-config.star) define the available
constructors and typical values. A `settings = config(...)` file is Starlark;
fields are typed and invalid settings return source diagnostics. Use
`remeow config show` to inspect the effective keymap, theme and registry.

| API area                                                         | Details and signatures                                                                                                                                                                                                               |
| ---------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `config`, `theme`, `keymap`, `storage`, reading and mouse fields | [Schema, precedence, role values, key binding and storage options](../project/specs/SPC-0003-starlark-configuration.md)                                                                                                              |
| `language_server`                                                | [LSP launch, configuration and source versions](../project/specs/SPC-0029-language-server.md)                                                                                                                                        |
| `command_profile`, `adapter`                                     | [Delivery contract, typed parameters and process profiles](../project/specs/SPC-0007-delivery-adapters.md)                                                                                                                           |
| Agent lifecycle, editor, host                                    | [Agent lifecycle](../project/specs/SPC-0018-agent-integration-lifecycle.md), [editor destinations](../project/specs/SPC-0020-editor-destinations.md), [multiplexer profiles](../project/specs/SPC-0032-local-multiplexer-presets.md) |
| Backend and trackers                                             | [Starlark VCS profiles](../project/specs/SPC-0044-starlark-vcs.md), [GitHub and worktree tracker](../project/specs/SPC-0033-worktree-issues.md)                                                                                      |
| Start page                                                       | [Profiles and widgets](../project/specs/SPC-0038-workspace-dashboard.md)                                                                                                                                                             |
| Risk and source rendering                                        | [Risk evidence](../project/specs/SPC-0030-risk-evidence.md), [review panes](../project/specs/SPC-0025-review-panes.md), [accessible themes](../project/specs/SPC-0057-accessible-review.md)                                          |

Relative `load()` paths are resolved beneath their defining config source
root. A workspace-provided script requires explicit opt-in; use private
project overlays for personal host settings. Running `:reload` with invalid
configuration preserves the current valid configuration. Refer to the
[default keymap](keys.md) and [CLI reference](cli.md) for public commands.

For the TODO picker (`:search_todos`), set `todo_markers` at the top level of
`config()`. The default markers are TODO, FIXME, HACK, BUG and NOTE.
Markers match whole words in repository source lines and use case-sensitive
spelling. The picker query filters matching lines.

```python
settings = config(todo_markers = ["TODO", "FIXME", "REVISIT"])
```

### Reading, appearance and storage fields

The `reading` dictionary accepts `wrap` (false), `intraline` (true),
`cursor_line` (true), `semantic_tokens` (true),
`relative_numbers` (false), `position` (true), `scrolloff` (2) and
`sidescrolloff` (4). Both scroll margins accept integers 0–100.
`mouse_capture` and `mouse_scroll_lines` are fields of `config`. The mouse is
captured by default. Set `mouse_capture = False`, start with `--no-mouse` or press
`Space o` to select text with the terminal instead. `screen_reader` (false)
is described below.

`theme` accepts the preset, color mode and depth, Nerd Font preference,
ASCII glyph preference, popup border style and `colors` described above. A custom popup
border dictionary provides `top_left`, `top_right`, `bottom_left`,
`bottom_right`, `horizontal_top`, `horizontal_bottom`, `vertical_left` and
`vertical_right` as single-cell graphemes. Check exact values with
`config show`.

The `keymap` constructor accepts `keys` (`"vim"`, the default, or `"classic"`),
`leader`, `hint_delay_ms`, `context_hints`, `chord_timeout_ms`, and three
dictionaries from key sequences to command invocations: `bindings` for both key
sets, `vim` and `classic` for one of them. Set a key to `None` to remove it.

```python
keymap = keymap(
    keys = "vim",
    bindings = {"F6": "refresh"},
    vim = {"s": None, "g s": "flash_jump"},
    classic = {"Alt-Left": "jump_back", "Alt-Right": "jump_forward"},
)
```

[The key reference](keys.md) lists the default keys and command names. Terminals
do not pass Cmd to programs, so use Ctrl, Alt (Option on macOS) or a sequence.
On macOS a terminal may need its "Option as Alt" or "Option as Meta" setting.

The `storage` constructor accepts `include`, `exclude`, `observe_editor`,
`file_bytes`, `capture_bytes`, `capture_paths`, `retained_snapshots`,
`manifest_rows`, and `blob_bytes`. Limits apply to observations and retained
state; increase them explicitly when reviewing a larger repository. The
`risk` dictionary accepts `disabled` rule names, `summary_hunks`, and
`assertion_drop_min` (1–100).

### Extension declarations

Declarations with `id` can be replaced by a higher-precedence layer or
removed with `enabled = False`. Use `config(...)` to hold these lists.
The declaration schema and validated example modules describe each worker's
return value and approval preview.

| Constructor or field                 | Accepted fields                                                                                                                   |
| ------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------- |
| `language_server(id, ...)`           | `argv`, `filetypes`, `globs`, `root_markers`, `priority`, `initialization_options`, `settings`, `env_allow`, `workspace_opt_in`   |
| `command_profile(id, ...)`           | `argv`, `purpose`, `env_allow`, `env_set`, `allow_no_match` (VCS read only), `target_kind`, `parameters` (`token`, `text`, `u16`) |
| `adapter(id, ...)`                   | `module`, `entry` (defaults to `prepare`), `profiles`, `review_delivery`, `agents`, `lifecycle`, `tracker`, `checks`              |
| `agents` within an adapter           | Agent-name keys; each value contains `provider`, `models`, `default_model`                                                        |
| `lifecycle` within an adapter        | `discover`, `launch`, `profiles`, `focus_profile`, `chat_wake_profile`, `review_wake_profile`, `wake_from_binding`                |
| `tracker`/`checks` within an adapter | `prepare`, `decode`, `profiles`                                                                                                   |
| `agent_defaults`                     | `adapter`, `agent`, `model`, `worktree_base`, `worktree_prefix`, `worktree_directory`                                             |
| `editor`                             | `module`, `entry` (defaults to `open_editor`), `profiles`                                                                         |
| `backend(id, ...)`                   | `module`, `marker`, `auto_discover`, `absent_metadata`, `profiles`                                                                |
| `start_page`                         | `startup`, `profile`, `profiles`; each slot has `widget`, `rows`, `visible`, `hide_empty`, `default_action`                       |
| `start_page_widget(id, ...)`         | `title`, `module`, `inputs`                                                                                                       |

Command-profile `purpose` accepts `delivery`, `discover`, `launch`,
`editor`, `focus`, `wake`, `vcs_read`, `tracker_read`, `check_read` and
`artifact_open`. Only approved profiles run. The ordinary agent's own
configuration and tool permissions apply inside its native session.
Use `config show` to inspect the effective registry without disclosing
process arguments or literal environment values.
