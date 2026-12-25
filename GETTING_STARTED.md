# First review with ReMeow

Use a Git worktree you can edit and an installed OpenCode 2.5 CLI. The
agent keeps its normal model and permission settings. ReMeow supplies
the review session, filesystem checkpoint and shared threads.

## Install and open a worktree

Unpack the archive for your platform. Add the executable and bundled
agent helpers to your PATH.
Candidate builds cover macOS, Linux and Windows on x86_64 and ARM64. Choose the
`-linux-gnu` archive on glibc distributions and the `-linux-musl` archive
on Alpine Linux. The CI builds use Debian 12 (Bookworm) for glibc and
Alpine for static musl. Both glibc architectures are checked on Ubuntu 22.04.

On Windows, unpack the ZIP and use `bin\remeow.exe` from PowerShell or a
terminal with Git for Windows on PATH. The OpenCode walkthrough below uses
Unix shell commands and helper launchers.

```sh
release=/absolute/path/to/unpacked/remeow
export PATH="$release/bin:$release/examples/agents:$PATH"
remeow --version
cd /absolute/path/to/your/worktree
remeow
```

From a source checkout, use `cargo install --locked --path .` and add
the checkout's `examples/agents` directory to PATH for the remaining
steps.

ReMeow asks once whether you want Vim or classic keys. The keys below
belong to the Vim set. Press `Space x` to alternate between whole files and
the review. `Space f` finds a file and `Space /` searches the text of all
files. Press `p` to pin useful context and `c` to start a directive. In the
review, `]c` and `[c` move between hunks, `a` marks the displayed hunk
reviewed, and `Space b` changes the diff layout.

## Set up one native OpenCode session

Preview and install the local plugin with the same loopback URL you
will use for OpenCode. The user scope keeps integration files outside
the worktree you will review.

```sh
server=http://127.0.0.1:4096
remeow agents install opencode --scope user --server "$server" --dry-run
remeow agents install opencode --scope user --server "$server"
remeow agents doctor opencode --scope user
```

Create a private file for the loopback server password and export its
absolute path. Keep this variable in the shell that starts ReMeow.

```sh
REMEOW_OPENCODE_PASSWORD_FILE=$(mktemp)
export REMEOW_OPENCODE_PASSWORD_FILE
python3 -c 'import secrets; print(secrets.token_urlsafe(24))' > "$REMEOW_OPENCODE_PASSWORD_FILE"
printf 'Password file %s\n' "$REMEOW_OPENCODE_PASSWORD_FILE"
OPENCODE_PASSWORD="$(cat "$REMEOW_OPENCODE_PASSWORD_FILE")" \
    opencode serve --hostname 127.0.0.1 --port 4096
```

Keep the server running. In your ReMeow terminal, export
`REMEOW_OPENCODE_PASSWORD_FILE` with that same private path. Copy the
[OpenCode example](examples/adapters/opencode-config.star) and
[adapter module](examples/adapters/opencode.star) together into a
directory outside the worktree.

Set `server` to the loopback URL. For Rex, enter the local socket and
the full session ID from `rex ls --json`. Set `notify = True` to request
pickup in the bound OpenCode session after publication. Leave it off
for explicit pickup through `/remeow` in the native agent terminal.

```sh
remeow --config /absolute/path/to/opencode-config.star
```

Use `:new_agent` to choose the agent and model. Approve the launch
and confirm the displayed session binding. If OpenCode already runs
in this same worktree, use the agent picker or the
[discovery CLI](project/specs/SPC-0018-agent-integration-lifecycle.md).

## Review and follow up

1. Open a file in Explore. Leave a directive near the relevant code.
   Press `S` to open the handoff. Ask for a small change, a commit, and
   a reply in the directive thread. Press Enter to preview the worktree,
   recipient and captured context, then confirm publication.
2. With notification enabled, the existing OpenCode session receives a
   pickup request. Otherwise open that session and invoke `/remeow`.
3. Return to Review with `R`, refresh with `r`, and use `Tab` to
   view changes since the handoff checkpoint. The edit is available
   even if the agent has committed it. Open the checklist with
   `:directives` to read the reply. After inspecting the result, select
   the directive and press Alt-r to resolve it.
4. Press `Space t` and choose General. Press `c` to write a follow-up
   message in the same bound session. Replies and unread markers
   appear in the TUI.

## Recover a paused review

Use `Space h` to check the packet receipt. A queued item remains
available to its original recipient. A pickup request leaves the
receipt awaiting the agent's acknowledgement. Reopen or focus the
bound session to answer a native tool permission prompt. After an
ambiguous rewrite, open the directive checklist, select the directive,
and press Alt-t. Select the intended source range and press `c` to
reattach it.

See [handoff](project/specs/SPC-0015-durable-handoff.md),
[worktree conversations](project/specs/SPC-0017-worktree-conversations.md)
and [OpenCode setup](project/specs/SPC-0034-opencode-integration.md).
