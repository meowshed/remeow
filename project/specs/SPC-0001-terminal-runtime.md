---
id: SPC-0001
artifact: spec
status: live
revised: 2026-12-27
states: [REQ-0001]
---

# Terminal runtime

## Scope

The `remeow` binary opens an interactive terminal shell for the current
directory. It uses the library application loop to read terminal events,
reduce input into application state, and render with Ratatui.

## Boundary

The reducer owns pane focus, input mode and the active dialog. Terminal events,
render deadlines and Tokio worker completions share the application event
loop. Work carries a session identifier, a workspace generation and a request
identifier. Repository and integration features can consume the scheduler
through its typed result interface.

## Behaviour

- The main pane takes the available area. The sidebar, right context pane and
  bottom drawer occupy fixed regions when opened. Narrow terminals collapse the
  side panes and short terminals collapse the drawer. Focus returns to Main
  when the focused region collapses.
- `?` opens all actions and Leader starts the menu keys. Leader `e` toggles the
  sidebar. Tab and Shift-Tab walk the open panes. In the Vim set `Ctrl-w v` and
  `Ctrl-w s` toggle the context pane and the drawer, `Ctrl-w h/j/k/l` focuses a
  region, `Ctrl-w z` zooms it and `V` starts Visual mode. `:` opens the command
  prompt. It accepts `help`, `quit`, the repository commands in
  [SPC-0002](SPC-0002-git-comparison.md), the configuration reload in
  [SPC-0003](SPC-0003-starlark-configuration.md) and the review commands in
  [SPC-0006](SPC-0006-unified-review.md). See
  [SPC-0008](SPC-0008-command-ergonomics.md) for chords, completion and mouse input.
- `Esc` cancels a dialog. Without one it ends a selection, then closes a focused
  auxiliary pane, then ends the zoom. In the Vim set `q` does the same and exits
  when nothing is left to close. In the classic set `Ctrl-q` quits at once. `Ctrl-c`
  copies a selection. Without a selection, a second `Ctrl-c` within two seconds
  exits. The reducer distinguishes Tab from an enhanced Ctrl-i.
- Each frame goes to the terminal in one write as a synchronized update. The cursor
  is hidden until the frame is complete, so it does not follow the changed cells.
- Rendering occurs on invalidation at up to 60 frames per second. Blocking reads run
  away from the terminal loop. Each kind of read, such as a refresh, a search or a
  configuration reload, keeps one running and one pending job. A replacement cancels
  the running request cooperatively and replaces pending work. Workspace generation
  changes invalidate worktree reads, including live status and revision checks. A
  worktree switch also cancels the previous session's tracker requests. The
  configuration loader invalidates earlier worktree settings when a switch resolves
  to a new checkout.
- Effects run in FIFO order in a lane that holds eight. Each accepted effect reports
  an outcome even if the workspace changed in the meantime. Draining cancels reads
  and returns the outstanding effect results.
- The terminal owner restores raw mode, the alternate screen, cursor, bracketed
  paste and the keyboard protocol when it exits. A foreground operation can
  temporarily release terminal modes and resume them on return.

## Failure paths

Non-interactive invocation reports that a terminal is required. EOF or a
terminal hangup ends the loop. On Unix, loss of a PTY also ends the loop
when the process receives no hangup signal. The UI thread's panic hook
restores terminal modes before reporting the panic. A worker panic results in
a failed completion.

The scheduler rejects a new effect with `WouldBlock` when its lane is full.
Jobs use cooperative cancellation. A directly owned subprocess started through
the process helper is killed and reaped on cancellation or timeout. Consumers
provide finite effect jobs and own reconciliation of reported outcomes.
