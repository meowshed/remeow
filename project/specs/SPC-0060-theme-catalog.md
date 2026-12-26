---
id: SPC-0060
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0080, REQ-0075]
---

# Named color schemes

The [embedded Starlark catalog](../../themes/catalog.star) provides 59
variants across 15 families, with source attribution retained in
[the theme record](../../themes/README.md). Every declared variant has an ID,
family, name, dark/light base and color-role dictionary. Theme variants use
the existing registry precedence and validation. Built-in preset IDs are
reserved. `theme(scheme = "catppuccin-mocha")` selects a scheme available in
the same or an earlier layer, followed by any explicit color overrides.
A higher layer replacing the selected palette reapplies that palette before
its own color overrides. Removing the active scheme requires a new selection.
`scheme` and `preset` are mutually exclusive. Palette declarations accept
the roles and values of `theme(colors = ...)`. A shipped palette sets the base
roles and its syntax colors, and the remaining roles link to them. Terminal capabilities,
Nerd Font options and popup frame shape remain independent.

`:themes` opens a list of the presets and schemes. Typing filters it, and the arrow
keys or Ctrl-j and Ctrl-k move. Changing the selected row previews the scheme
immediately. Enter uses it, Escape restores the exact prior palette. `:theme ID`
selects a preset or scheme by stable ID. The scheme and the mouse setting chosen
this way are saved in private files in the state directory, like the key set. A
value in the configuration wins, and the choice then lasts until ReMeow quits or
reloads the configuration. Configured color overrides apply on top of a saved
scheme, and a saved scheme that no longer exists is left out.

`theme(dark = ID, light = ID)` selects by the background of the terminal. ReMeow
asks for it with OSC 11 followed by a device question, only when a pair is
configured or the terminal has true color, and only once. The terminal color theme
uses the answer to tint added and removed lines. ReMeow waits at most 200 ms and
drops a later answer. Without an answer the pair uses the terminal colors.
`transparent = True` resets the main, popup and bar backgrounds after the mixes are
calculated. `config show` exposes declared IDs, metadata, origins and selected
colors. The candidate package carries the catalog and upstream notices.
