# Complete a first local review

Allow about 15 minutes. You need a terminal, Git, and an installed ReMeow
binary. For the optional native agent steps you also need a configured agent
login, its CLI on PATH, and a compatible terminal host.

## Install

Choose the archive matching your operating system and CPU architecture.
Mac Intel is `x86_64-apple-darwin`, Apple Silicon is `aarch64-apple-darwin`.
Linux targets cover x86_64 and ARM64, with `-linux-gnu` for glibc (including
Ubuntu 22.04 and newer) and `-linux-musl` for static musl builds. Windows
supports both architectures with ZIP archives. Release assets and platform
signatures become available when the alpha is published. Until then build
from a source checkout with the pinned Rust toolchain.

On Unix, unpack the archive and run:

```sh
release=/absolute/path/to/unpacked/remeow
export PATH="$release/bin:$release/examples/agents:$PATH"
remeow --version
remeow --help
```

On Windows in PowerShell, unzip the archive, set `$release` to its absolute
path, add its `bin` to the current PATH, and run `remeow.exe --version`.
Git for Windows must be on PATH for Git-backed review.

```powershell
$release = 'C:\path\to\unpacked\remeow'
$env:Path = "$release\bin;$env:Path"
remeow.exe --version
```

From the ReMeow source checkout, `cargo install --locked --path .` installs
the program. Add `examples/agents` to PATH for native agent helpers.
The helpers and Starlark examples are included in packaged archives.

## Create a disposable repository

Run these Unix shell commands in a directory you can write. The Git identity
is local to this new fixture repository.

```sh
review_demo=$(mktemp -d)
cd "$review_demo"
git init --initial-branch=main
git config user.name 'ReMeow tutorial'
git config user.email 'tutorial@example.invalid'
git config commit.gpgsign false
printf 'fn total(values: &[i32]) -> i32 {\n    values.iter().sum()\n}\n' > total.rs
printf '# Task\nPreserve empty-list behavior.\n' > plan.md
git add total.rs plan.md
git commit -m 'Initial fixture'
remeow
```

1. ReMeow asks once how you want to work. Press `v` for Vim keys. This tutorial
   uses them, and arrows work too. `:use_keys classic` changes the answer later.
   The clean workspace shows the pinned base and available actions. Press `?`
   to see the active bindings. Escape closes help.
2. Press `Space f`, type `total.rs`, and press Enter. Whole files opens the file
   at a read-only caret. Move with `j`, `k`, `w`, `b`, and `0`.
3. Press `p` to pin source context. Open `plan.md` through the same file picker.
   Use `c` on the requirement, write a short question, and save it with Enter
   or Ctrl-s. The directive is saved locally. `:directives` opens the checklist.
4. Return to Review with `Space x`. Quit with `Space q` or by pressing Ctrl-c twice. The terminal restores
   its normal mode.

## Review two rounds

In the same disposable repository, simulate a coding agent so you can test
review without a model service.

```sh
printf 'fn total(values: &[i32]) -> i32 {\n    values.iter().copied().sum()\n}\n' > total.rs
remeow
```

1. Review shows the working-file diff from HEAD. Press `]c` to move to a hunk.
   Press `Space b` to switch unified and paired projections. Your logical
   source coordinate survives the switch. `:review_info` shows comparison details.
2. Press `a` on the hunk to mark it reviewed and fold it. `:activity` reports
   progress. The Git index is untouched. Reopen the fold with `za`.
3. Run `:checkpoint first-round` to save a named checkpoint, or use `S` to publish a handoff
   once an agent is bound. Confirm capture for this simulated review. Quit the TUI.
4. Simulate an agent's next round and commit it.

   ```sh
   printf 'fn total(values: &[i32]) -> i32 {\n    values.iter().copied().sum::<i32>()\n}\n' > total.rs
   git add total.rs
   git commit -m 'Second iteration'
   remeow
   ```

5. Press `Space d` to select the saved checkpoint. Inspect the remaining
   disk changes. A clean `git status` does not erase the changes relative to
   the selected checkpoint. Read the new edit, then accept it if correct.
6. Open the saved directive and resolve it only after inspecting its source.
   Run `:review_round` to inspect the outcome and record your decision.

For a real second round, follow the [OpenCode walkthrough](../GETTING_STARTED.md).
Bind the existing native session, publish with `S`, receive a thread reply,
use `:compare` or the checkpoint picker to inspect the changes after publication,
then reply in General without changing terminal tabs. Use `:open_agent_terminal` if the
agent needs a native permission decision.

## Clean up

Quit ReMeow and remove the disposable repository when you no longer need it.
If you used a native agent, follow its usual exit procedure. See
[recover and uninstall](troubleshooting.md) for reviewing saved state and
removing ReMeow-owned integration files.
