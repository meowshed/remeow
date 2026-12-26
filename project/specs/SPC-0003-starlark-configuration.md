---
id: SPC-0003
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0003, REQ-0030, REQ-0062, REQ-0066, REQ-0067, REQ-0093]
---

# Starlark configuration

## Scope

Remeow reads declarative `config.star` files through its Starlark evaluator.
The CLI and terminal shell share validated settings. See
[examples/config.star](../../examples/config.star) for a complete example.

## Boundary

A file exports `settings = config(...)`. The configuration schema has version 1.
The evaluator exposes ordinary Starlark operations plus typed constructors for
themes, theme variants, keymaps, storage limits, language servers, command
profiles, adapters, editors, start page widgets and VCS backends. Loading
settings registers declarations as data. The host evaluates registered delivery
modules when it prepares an adapter.

Language server definitions include argument vectors, filetypes and globs, root
markers, priority, JSON initialization options and settings, names of permitted
environment variables, and absolute workspace opt-in paths. An explicitly
trusted worktree overlay may use `"."` as an opt-in to its own canonical root.
Other relative paths and relative opt-ins in user or external project settings
are rejected. A command profile whose executable starts with `./` uses the file
beside the `config.star` that declares it. The resolved file must stay inside
that directory. Other executables are absolute paths or command names. A name is
looked up in the absolute entries of PATH only. Any other path with a slash is
refused when the profile is used. Opt-in determines eligibility for a separately
authorized [language server launch](SPC-0029-language-server.md). Profiles
declare an argument vector, environment allowance, and a purpose. The process
starts with an empty environment. It gets the variables named in `env_allow` and
the literal values in `env_set`. A profile has at most 128 arguments and 16
parameters. Adapter and backend declarations reference delivery and VCS-read
profiles respectively. Worktree conversation host actions use focus and wake
profiles. See [SPC-0017](SPC-0017-worktree-conversations.md). Delivery profiles
declare a recipient kind and optional typed arguments as described in
[SPC-0007](SPC-0007-delivery-adapters.md).

## Behaviour

- Built-in defaults apply without any configuration file. The user file is
  `$XDG_CONFIG_HOME/remeow/config.star` or `~/.config/remeow/config.star`.
  `--config PATH` chooses an explicit user file.
- `.remeow/config.star` is used after a trust decision. The TUI asks before it
  opens and lists the declared programs, and the files that changed since the
  last trusted version. `y` trusts, `n` refuses this version and Enter leaves it
  undecided. `remeow config trust` prints the same review and records trust for
  the current contents without a question. `remeow config check` and
  `remeow config show` report an undecided config on stderr.
  `remeow config untrust` removes all decisions for the project. Commands
  without a terminal never ask.
- Remembered trust is stored in the private state directory, keyed by the
  project ID below, and shared by linked worktrees. It matches the names,
  contents and executable bits of every file in `.remeow`. Up to 32 trusted
  versions are kept. The contents are compared at every load and again before
  a profile or adapter module from that config is used. A mismatch leaves the
  config unused and shows how to review it.
- `--trust-workspace-config` trusts the invocation's current workspace without
  remembering it. Switching worktrees removes that trust until the workspace
  is selected again.
- The external project overlay is
  `$XDG_CONFIG_HOME/remeow/projects/<project-id>/config.star` or the same path
  under `~/.config`. Run `remeow config project-path` from the project to find
  the file to create or edit. It works before the overlay has been created
  and while a configuration file contains errors. `--config PATH` chooses
  the global file and the external project overlay still uses the usual
  user configuration directory.
- Linked Git worktrees share the project ID derived from the canonical
  Git common directory. Separate repositories have separate IDs, including
  repositories with the same basename. A plain directory uses its canonical
  root. Moving the canonical project identity changes its ID.
- The load order is built-ins, the remembered choices, global user file, trusted
  worktree file, external project overlay, then `--leader KEY`, `--keys SET` and
  `--no-mouse`. The external overlay applies even when the checked-in overlay is
  untrusted. Theme roles replace individual colors. The optional
  `theme(nerd_fonts = True)` setting follows the same per-field precedence.
  `keymap(keys = "vim")` selects the [key set](SPC-0008-command-ergonomics.md).
  Keymap bindings use one to eight strokes and can use `<Leader>`.
  `keymap(context_hints = False)` hides additional first-use and idle action
  hints while retaining key help and chord discovery. Risk settings control
  which [review evidence](SPC-0030-risk-evidence.md) appears and when to offer
  the structural summary. The mapped invocation can include typed command
  arguments. Set a mapping to `None` to remove it. ID-based declarations replace
  the entire lower-layer value. A declaration with `enabled = False` and an ID
  removes that value.
- The remembered choices are the key set, the color scheme, the mouse and the
  screen reader mode. They are private files in the state directory. A file that
  cannot be read counts as no choice. A remembered color scheme applies only
  when no layer selects a scheme, a pair or a preset.
- `todo_markers = ["TODO", "FIXME", "REVISIT"]` configures the whole-word
  markers for the [TODO search scope](SPC-0028-search-and-quickfix.md). The list
  has one to 32 case-sensitive word markers, each at most 64 bytes. Higher
  configuration layers replace the list. The default is `TODO`, `FIXME`, `HACK`,
  `BUG` and `NOTE`.
- `agent_defaults` sets the preferred `adapter`, `agent` and `model` and the
  [worktree defaults](SPC-0021-worktree-task-workflow.md). A higher layer that
  changes the adapter clears the agent and the model of the lower layers. One
  that changes the agent clears the model.
- `theme(scheme = "catppuccin-mocha")` selects a named palette from the
  [theme catalog](SPC-0060-theme-catalog.md).
- `theme(preset = "dark")` selects a complete semantic palette. Presets
  are `adaptive` (terminal default), `dark`, `light`, `high_contrast`, `high_contrast_light` and
  `monochrome`. `colors` overrides individual roles of the preset or scheme.
- A role value is a color name, an RGB string, an RGB string with an ANSI
  fallback, `link(role)`, `mix(base, with, percent, fallback)` or
  `style(foreground, background, bold, underline, reverse)`. An unset role
  uses its default, which links or mixes the base roles `text`, `background`,
  `muted`, `accent`, `error`, `warning` and `success`. Links and mixes are
  resolved after all layers are merged, so a base role changed by a higher
  layer reaches every role that follows it. A circle is a configuration error
  that names its roles.
- A mixed background uses the strongest mix up to its percentage that keeps
  `text` at a contrast of 4.5:1. The fallback color or attribute applies when
  either color has no RGB value or the terminal has no true color. A caret,
  jump label or match without a foreground uses black or white, whichever
  contrasts with its background.
- `color_mode = "auto"` respects nonempty `NO_COLOR` and `TERM=dumb`;
  `always` or `never` explicitly override detection. `color_depth = "auto"`
  selects truecolor or 256 colors from terminal capability, with an ANSI-16
  fallback. Explicit depths are `ansi16`, `ansi256` and `truecolor`.
  `ascii_glyphs = True` selects ASCII source markers and pane separators
  and disables Nerd Font icons. Popup
  borders remain controlled by `border_style`.
- `theme(border_style = "rounded")` sets popup frame glyphs for dialogs
  and pickers. Main workbench separators are independent of this setting. The default is rounded, matching lazygit. Named alternatives
  are `single`, `double`, `bold`, `ascii` and `hidden`. A custom dictionary
  provides `top_left`, `top_right`, `bottom_left`, `bottom_right`,
  `horizontal_top`, `horizontal_bottom`, `vertical_left` and `vertical_right`.
  Every glyph must occupy one terminal cell and have no control characters.
  The existing border color roles continue to indicate focus; hidden borders
  reserve the same space so titles and pointer geometry remain stable. The
  setting replaces the earlier layer as a whole and is reported by
  `remeow config show` with its origin.
- The `reading` dictionary controls source viewport preferences. Its default
  values are `{"wrap": False, "relative_numbers": False, "position": True, "scrolloff": 2,
"sidescrolloff": 4, "intraline": True, "cursor_line": True, "semantic_tokens": True}`.
  Both margins accept integers from 0 to 100 and are
  bounded by the actual viewport size. Values merge independently through
  the same config layers and appear in `remeow config show` with their
  origins. Runtime reading toggles apply to the current TUI.
- The shell uses the configured colors and key bindings. Nerd Fonts expand the
  icon vocabulary when enabled; the default UI uses ordinary terminal glyphs and
  text. A Nerd Font Mono terminal font is needed for predictable single-cell
  icon widths. RGB roles may specify an ANSI fallback. The shell uses that
  fallback when `COLORTERM` does not indicate true color. Mouse capture is on by
  default, and `mouse_capture = False` or `--no-mouse` turns it off.
  `mouse_scroll_lines` is 3 by default and accepts 1 to 20. The schema also
  defines chord hint delay and optional ambiguity timeout. See
  [SPC-0008](SPC-0008-command-ergonomics.md) for input behavior.
- `remeow config check` validates the effective settings. `remeow config show`
  prints redacted JSON, including layer provenance and declaration IDs. External
  settings report the `project` layer and the source path. Switching worktrees
  reevaluates the eligible layers for the destination. `:reload_config`, or
  `:reload`, reevaluates settings off the terminal loop. On success it updates
  theme, bindings, capture, and registries as one configuration. A change to
  language server settings is reported for the next server start.

## Failure paths

An untrusted worktree overlay is evaluated only to list its programs for a trust
decision, within the limits below, and its settings are not applied. Symbolic
links, special files, more than 512 files, more than 8 MiB or directories nested
more than 8 deep in `.remeow` prevent remembered trust. An unreadable trust
record grants nothing. The external overlay directory belongs under the user
configuration directory and outside the worktree and Git data. Relative `load()`
imports stay under each defining source root. Parent paths, absolute imports and
symlink escapes are rejected. A source file has at most 64 KiB. One evaluation
loads at most 24 modules, 10 deep, and runs at most 250,000 ticks with 8 MiB of
heap. The converted configuration has at most 8192 values, 32 levels and 256 KiB
of text. These are limits for trusted scripts. Process execution permissions
belong to the consuming host feature.

Invalid versions, unknown fields and unresolved roles, unsupported keys,
duplicate or ambiguous bindings, invalid declarations and missing profile
references produce diagnostics. Evaluator errors include source spans. Invalid
reload keeps the last valid settings and opens **Problem in the settings**,
where `r` loads them again. If the trust review fails at the start, ReMeow says
so and continues without the worktree config. An invalid startup configuration
reports the error before entering raw mode.
