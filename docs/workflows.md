# Daily workflows

Open a specific worktree with `remeow --workspace PATH`; choose a named view
with `--view NAME`. Space is the default Leader key. With Vim keys it
waits for the next key and lists the choices in the lower right corner after a moment. With
classic keys it opens the menu.
Enter lists the actions for a line. The keys below with `g`, `]` or `[` belong
to the Vim keys, which are the default. `?` or F1 shows actions
that are available in your current context, including keys you changed.
The command prompt starts with `:` and completes named operations. In a popup,
`j` and `k` or arrows move the `›` selection and Enter activates it. The other
actions stand with their keys in the bottom border. Escape returns to where the popup was opened.

## Semantic navigation and search

`gd` and `gr` (F12 and Shift-F12 in the classic set) also work without a language
server: they go by the name at the cursor. With an eligible language server, `gd` jumps to a definition, `gD` opens
it in Context, `:lsp_declaration` jumps to a declaration, and `:lsp_type_definition` follows a
type definition. Multiple targets open Quickfix. `]w` / `[w` visit semantic
occurrences of the symbol under the caret. ReMeow highlights text, read and
write occurrences when the server supports them, and uses whole-word matches
when that provider is unavailable.

| Key                      | Search                                                       |
| ------------------------ | ------------------------------------------------------------ |
| `Space s`                | Workspace symbols, with local text fallback                  |
| `:find_document_symbols` | Focused document symbols, with Rust/Markdown syntax fallback |
| `:search_tracked`        | Tracked files (repository source on other backends)          |
| `:search_open`           | Main and Context source panes                                |
| `:search_todos`          | TODO, FIXME, HACK, BUG and NOTE markers                      |

The new text scopes are also available through Ctrl-s in the live-grep picker.
For TODO markers customize `config(todo_markers = ["TODO", "FIXME", "REVISIT"])`.
The initial picker lists marker locations. Type additional words to filter
matching lines. Enter opens a location. After Tab, `v` opens Context, `p` pins
current source and `l` creates a Quickfix list. Historical document symbols
use the inspected syntax snapshot.

## Read and navigate the workspace

1. Use `Space x` to read the file under the cursor as a whole, and again to go
   back to its diff at the same line. Changed and added lines have a background,
   `-` marks where lines were removed, and `]c` and `[c` go through the changes
   of all files. `Space f` searches file names
   with fresh workspace paths and basename-first fuzzy ranking. Ctrl-r refreshes
   the catalog while the file picker is open.
   `Space /` starts live grep; `Space s` searches workspace symbols when the
   configured language server provides them, falling back to local text
   search otherwise. Use Enter to open a result or
   Ctrl-v to inspect it in Context.
2. Move using Vim motions, including `w/b/e`, `f/F/t/T`, `gg/G`, `0/^/$`,
   and counts. In Review, `]f` and `[f` jump between pending files, while
   `]u` and `[u` jump between unreviewed changes. Use `s` for labelled visible-source jumps, or
   `:flash_all` to jump across panes. Use `v`, `V`, and Ctrl-v for character,
   line, and rectangular selection. Press `y` to copy through the terminal.
3. Use `gd` for the symbol under the caret, `gD` for Context, `gr` for
   references, `gi` for implementations when supported, `K` for hover.
   An active language server also colors semantic tokens on the matching
   current source, subject to server capability and `reading.semantic_tokens`.
   Use Ctrl-o and `gB`, the forward key that every terminal sends,
   to return. `:jumps` opens recent locations and named marks.
   Set `:mark parser` and use `:jump_mark parser` to return to the exact
   source address. A changed location reports an error.
4. In a picker, Tab goes from the text field to the results. There Space marks
   rows, `p` pins them and `l` keeps them as a list. `]q` and `[q` visit the
   list. Ctrl-s changes where a text search looks, Alt-c matches case and Alt-r
   switches regular expressions.
   Use `/` or `g /` for forward or backward search in the focused source.
   Type to highlight matches, Enter to jump, Escape to restore the previous
   query. Repeat with `n`/`N`, search a whole word with `*`/`#`, and clear
   highlighting with `:nohlsearch`.
5. Run `:open_editor` to open the focused live source in your configured editor.
   The external editor gets the exact line and byte column. ReMeow refreshes
   when a foreground editor returns, or observes subsequent disk changes.

## Explore a call or type hierarchy

With an active server, use `:hierarchy_callers` / `:hierarchy_callees` for callers or callees
and `:hierarchy_subtypes` / `:hierarchy_supertypes` for subtypes or supertypes. `:hierarchy_last` reopens
the last hierarchy. Select a node with `j/k`; Tab or `h/l` folds or expands it.
`K/J` changes the root and direction, Backspace returns to the preceding
root, `/` filters loaded nodes, and `s` changes their order. The preview
shows the selected source location; `o` cycles definitions and call sites.
Enter jumps, Ctrl-v opens Context, Space marks nodes and Ctrl-q sends them to
Quickfix. `zO/zC` expand or collapse within the hierarchy's limits. See the
[full hierarchy interaction](../project/specs/SPC-0061-lsp-hierarchies.md).

## Compare revisions and iterations

| Intent                                      | Action                                                                                                                      |
| ------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| Review working changes                      | `:base HEAD` or `Space d` and select a base. The resolved revision remains pinned.                                          |
| Inspect a standalone commit                 | `:compare_commit` and select the commit and parent.                                                                         |
| Inspect exact revisions                     | `:compare_range BASE TARGET`.                                                                                               |
| Inspect branch changes from common ancestor | `:compare_merge_base` and choose the reference and target.                                                                  |
| Return to prior live review                 | `:compare_live` or `:compare`.                                                                                              |
| Review subsequent disk edits                | `:checkpoint` captures a named checkpoint. `Space d` selects it; `:compare` toggles the live comparison and iteration lens. |
| Review outside Git                          | `remeow --directory PATH`; capture an initial checkpoint and compare later filesystem changes.                              |

Historical comparisons use immutable source sides. The live working copy
and index remain separate. Use `:comparison` for details of the comparison.
For Jujutsu use `--vcs jj`; for Sapling use `--vcs sapling` with its configured
backend profile. The [VCS specifications](../project/specs/SPC-0043-jujutsu-review.md)
and [Sapling setup](../project/specs/SPC-0045-sapling-review.md) describe their
revision syntax and capability boundaries.

## Read large changes and specifications

Review opens a full-width unified stream. `Space b` toggles side-by-side;
`:review_file_scope` limits the stream to the current file. Toggle the sidebar
with `Space e`. `Space E` changes between changed and all files, and `Space T`
between a tree and a list. `Space V` shows the files of all worktrees, and a
file of another worktree opens with that worktree. `l` and `h` open and close folders. Context and the lower drawer use shared separators between
panes; use Ctrl-h/j/k/l to go to the pane or column on that side and `Ctrl-w z` to zoom a pane.
Drag a divider to resize panes and columns, or use `Ctrl-w >`, `Ctrl-w <` and
`Ctrl-w =`.
`za`, `zm`, and `zR` control folds. Expand hidden source context from the
omission row, or open the full source in Context. Use `:intraline` to toggle
changed-token emphasis. The evidence view explains risk and exact moved
blocks, with counts of incomplete analysis.

Markdown is shown as written, with colored markup. Use `:outline` to inspect
headings, and `gd` or `gD` on a link to navigate. Select text or sections and
leave a comment with `c`. Pin agreed design context with `p`; open it
alongside the implementation with `:context_file`. The
[Markdown workflow](../project/specs/SPC-0031-markdown-review.md) describes
section acceptance and link handling.

## Send work and discuss changes

1. In Explore or Review, pin useful source and write comments using `c`.
   The multiline composer supports Shift-selection, Ctrl-z to undo, Ctrl-j
   for a new line, Ctrl-e for an external editor and Ctrl-s to save or preview. Esc keeps the draft.
2. Bind an agent with `:agent_connect` or launch one with `:new_agent`.
   For an existing session, select the adapter with `j/k` and Enter, then the
   session. For a new session select the agent and model and, if you like, write
   the first task. Enter starts the agent and connects it. ReMeow uses the agent's ordinary
   interactive session.
3. Press `S` to send a task or the accumulated review. The form shows the
   recipient, the included comments and context, and what is left out. Enter
   sends, and Alt-x shows the exact text. `Space h` lists the sent
   reviews and shows whether the agent received each one. A review that was not
   delivered can be sent again from there.
4. Press `Space t` for the main thread, comments, drafts and code threads. In a
   thread press Tab to switch between more actions and the messages. Use `j/k` or
   arrows to select an action and Enter to activate it. `d` marks a thread done. `gc` opens threads at the
   source caret, `]t` and `[t` navigate open threads, `]T` and `[T` unread
   threads. Use `c` to reply. Agents can open a comment at any code location
   or in the main thread through the [comments CLI](../project/specs/SPC-0014-comments-cli.md).
5. After each new turn, refresh with `r`, inspect the checkpoint or live diff,
   and resolve each comment after verifying its result. If the source has
   drifted, inspect the original excerpt, select the intended new range,
   and use the thread's reattach action. Agent messages never close your
   review decision automatically.
6. Use `:finish_review` to record **Approve** or **Ask for changes** for
   the exact comparison. After **Approve** the review starts from the approved
   files. `:messages` shows open changes, open threads,
   freshness and delivery evidence. `:checks` shows the exact checked
   revision or checkpoint. View related files or attachments from their
   thread; use the configured external viewer when necessary.

## Review decisions and direct changes

`a` accepts a change and hides it; `A` accepts a file. `Space a` shows accepted
changes, and `Space A` accepts everything that is left. Both `a` and `A` also work
in Whole files. `u` takes back the
last accept, resolved comment, removed pin or discarded draft. Accepted content
that changes requires fresh inspection. Stage an exact accepted tracked Git
change using `Alt-s` or `:stage_accepted`; confirm the displayed index patch.
An index conflict or changed source requires a new preview. Use `x` to ask the
agent for a revert, `:reject` to inspect a reverse patch and `:undo_reject` to inspect retained recovery evidence.
The current read-only workspaces require verified writer coordination before
ReMeow can reverse source bytes. You can apply an inspected correction with
your editor or Git. See the [reverse-patch boundary](../project/specs/SPC-0023-reverse-patch.md).
Optional Protect is an explicit advanced action with separate verification;
ordinary acceptance does not require it.

## Organize multiple tasks

- `:new_worktree` creates a worktree from a selected base and branch. Use
  `:new_issue_worktree` with the configured GitHub tracker to create one from
  an issue. `:link_issue` and `:worktree_issue` connect or inspect an existing
  worktree's task. Issue metadata is retained for offline review.
- `:worktrees` switches among existing worktrees; `:previous_worktree` returns
  to a recent one. Configure GitHub access in the tracker profile. ReMeow
  shows the target and proposed operation before creating the worktree.
- `:start_page` opens the start page with what waits for you, worktrees and tasks, `:save_layout NAME` saves a
  layout and worktree membership, and `:open_layout NAME` reopens it.
  Use `:layout_add PATH` to add another project to the layout.
- Run two `remeow --workspace PATH --view NAME` instances simultaneously.
  Each maintains its own layout, caret, marks and history. Review decisions
  and conversations are shared within the worktree. The automatically
  started daemon shares watches and approved language-server connections.
  See [shared services](../project/specs/SPC-0055-shared-services.md).
