# Remeow

A local Vim-like terminal workbench for exploring code, reviewing agent changes
across version control systems and sending precise feedback through your own tools.

Run `cargo run --locked` in an interactive terminal to open the shell.
Press `?` for key help and `q` to exit from the main pane.
In a Git worktree, use `:base REV` to pick a base, `:refresh` to update the
comparison, and `:worktrees` to switch between existing worktrees.

For Starlark settings, start with [examples/config.star](examples/config.star).
Use `remeow config check` to validate settings, `remeow config show` to inspect
their redacted values, and `:reload` in the shell to apply changes.

- [Vision](project/vision.md)
- [Project record](project/README.md)
- [Development workflow](WORKFLOW.md)
- [Testing guidelines](TESTING_GUIDELINES.md)
- [Roadmap](roadmap.md)
- [GitHub Issues](https://github.com/meowshed/remeow/issues)
