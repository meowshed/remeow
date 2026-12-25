---
id: SPC-0060
artifact: spec
status: live
revised: 2026-12-25
states: [REQ-0080, REQ-0075]
---

# Named color schemes

The [embedded Starlark catalog](../../themes/catalog.star) provides 29
variants across eight families, with source attribution retained in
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

`:themes` opens a filterable list. Changing the selected row previews the
scheme immediately. Enter selects it for this run, Escape restores the exact
prior palette. `:theme ID` selects by stable ID. A configuration reload
applies the configured default again. `config show` exposes declared IDs,
metadata, origins and selected colors. The candidate package carries the
catalog and upstream notices.
