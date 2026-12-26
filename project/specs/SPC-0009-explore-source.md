---
id: SPC-0009
artifact: spec
status: live
revised: 2026-12-25
states: [REQ-0007]
---

# Explore source and context pins

## Scope

Explore reads source in the current Git worktree. It covers file discovery,
line navigation, local text search, jumps between source and review, context
pins, and access to an external editor.

## Boundary

The file picker lists tracked files and untracked files allowed by Git's
ignore rules. The reader opens regular UTF-8 files up to 1 MiB and checks
that paths stay inside the worktree without following links.

Each source document carries the observed HEAD revision and a fingerprint
of its working contents. A source location identifies the worktree, relative
path, comparison side and optional byte and line ranges. The location can
also carry a symbol when a language-aware provider supplies one.

The default worktree session stores pins in SQLite. A path and optional
line range identify a pin within its worktree. Each pin records the observed
revision and content fingerprint. Range pins carry an exact excerpt when it
fits the packet excerpt budget. A worktree can hold up to 256 context pins.

## Behaviour

- Leader `x` switches between Review and Explore at the same file and line. A
  removed line leads to the line after it, and a deleted file stays in Review.
  On the way back an unchanged line far from every change leads to the nearest
  change. A file outside the review leads to the last place in Review.
- Explore shows the current file without removed lines. `~` and a background mark
  changed lines, `+` and another background mark added lines, and `-` marks the
  line before which lines were removed. Changed words stand out like in Review.
  The title counts the changes. `] c` and `[ c` go to the next and previous
  change, and from the last one to the next changed file. The marks need the
  contents that the review has, so a comparison of old versions has none.
- A file from the file list opens in the view that is in use. In Explore it
  opens at its first change. A deleted file always opens in Review.
- Leader `f` opens the [fuzzy file
  picker](SPC-0028-search-and-quickfix.md). `:open PATH` takes a repository
  path and completes textual paths. Quote a path with spaces. Use `j/k`,
  `gg/G`, or `Ctrl-d/u` to move through a file. `/` and `g /` open
  [source search](SPC-0028-search-and-quickfix.md), with `n/N` to repeat.
- `Ctrl-o` and `Ctrl-i` traverse jump history across Review and Explore.
  `g b` and `g B` are alternatives that every terminal can send. A new jump from
  an older entry starts a new branch of history. A worktree switch resets
  the jump history.
- `p` toggles a whole-file pin in Normal mode. `V` starts a linewise
  selection and `p` toggles a pin for those lines. Leader `p` or `:pinned`
  opens the saved basket. Use `j/k` to select, Enter to open an active pin,
  and `x` to remove it. Pins survive a restart and stay isolated by worktree.
- `:open_editor` opens the current source location in `VISUAL`, `EDITOR`, or `vi`
  in that order. The editor receives the configured arguments, a source-position
  argument and the absolute file path. The TUI resumes and rereads the
  working source or comparison when the editor exits. From a historical
  review line, `:open_editor` asks to open the corresponding current source first.

## Failure paths

A missing, unreadable, unsupported, or oversized file produces a status
message and leaves the current view usable. A pin becomes inactive if its
source is unavailable or its contents differ from the captured document.
Inactive pins remain visible and can be removed. When the disk contents
changed after the current view loaded, refresh the source before pinning
it. An editor launch or exit error appears in the message line when the
terminal restores its previous interaction mode.
