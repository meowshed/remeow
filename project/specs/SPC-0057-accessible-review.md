---
id: SPC-0057
artifact: spec
status: live
revised: 2026-12-24
states: [REQ-0075]
---

# Accessible review presentation

Use `theme(preset = "light")`, `dark`, `high_contrast`, `high_contrast_light`, `monochrome` or
`adaptive` and the color capabilities described in
[SPC-0003](SPC-0003-starlark-configuration.md). Color augments the explicit
change signs, review decisions, thread markers, diagnostic signs, visible
focus, caret and selection. The review remains usable in monochrome with
reverse video or bold attributes. Nerd Font icons are optional. Choose ASCII
markers and separators independently of the popup frame style.

The [named color schemes](SPC-0060-theme-catalog.md) provide additional
readable palettes. The shipped RGB palettes are tested against the WCAG relative-luminance
contrast calculation for a 4.5:1 text ratio against the intended background.
The caret and Flash label select a contrasting foreground by default. ANSI
palettes are controlled by the terminal and cannot be measured from the
application. Explicit custom colors can change the contrast. The automated
checks exercise a Ratatui buffer, a macOS PTY, and the repository's Linux CI
PTY suite, including keyboard navigation, terminal resize and restoration.
Actual screen-reader reading order and behavior vary by terminal. These
checks do not establish accessibility certification.

`:screen_reader` or `config(screen_reader = True)` turns on the screen reader mode. The
choice in the interface is saved, and the configuration wins. Every window fills the
screen without a border, with its title in the first row and its buttons in the last. The
panes are shown one at a time, menus have one column, and searches have no preview.
Counts during a search and running seconds are left out. The message line has the number
of selected lines. `:describe_line` works in and outside this mode and says the kind, line
number, comments, changed words and problem of the current line. No screen reader user has
tried the mode yet.

The headless command `remeow state review [--base REV | --checkpoint ID]`
prints a comparison summary, accepted files and changes, paths that cannot be shown,
open comments, thread IDs and unread counts. With `--thread ID`
it displays the first and the current place of the thread and the latest 128 messages,
including delivery receipts. Add `--json` for the versioned state envelope.
This path reads local reviewer data without requiring a bound agent or
changing a read cursor. It is suitable for line-oriented terminal reading,
redirecting output to a text file and other local assistive workflows.
