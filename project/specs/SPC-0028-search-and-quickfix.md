---
id: SPC-0028
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0016, REQ-0071, REQ-0077, REQ-0082, REQ-0083, REQ-0088, REQ-0090]
---

# Search and Quickfix

## Scope

The shared picker searches file names, current source, review rows and saved
directives and conversation messages in Explore and Review.

## The picker window

The window has a text field and the results. Tab goes from one to the other. In
the field every letter is text, and Up and Down move through the results. The Vim
keys add Ctrl-`n` and Ctrl-`p`.

In the results, Space marks a row, `a` marks all of them, `p` pins, `v` opens
the source beside the current one, `l` keeps the results as a list and `/` goes
back to the field. The Vim keys add `j`, `k`, `g` and `G`. The border shows the
buttons for the place that has the keys. Enter opens the selected result from
both.

The preview stands beside the results from 90 columns. Below that `o` in the
results switches between them. A text search shows its options under the field as
checkboxes that also take a click. The number of matches says when more exist or
when not everything was searched.

## Behaviour

Leader `f` loads a fresh regular-file catalog from the current workspace in
a background worker. Case-insensitive ranking prefers exact basenames,
basename prefixes and substrings, then contiguous or fuzzy path matches.
The picker retains the catalog while the query changes. In the
file picker Ctrl-r, or `r` in the results, reads the catalog again. New paths
appear, and deleted or ignored ones disappear.
The best 200 results retain stable path identities. Results show review
marks from the active comparison for changed, accepted and needs-fix files.

Leader `/` searches case-sensitive literal text one line at a time. A line with
several matches is one result. Every result shows its line, also beside a
preview. `Ctrl-s` cycles the search scope. Alt-c toggles case sensitivity and
Alt-r turns on Unicode regular expressions.

| Scope         | Search input                                                                                                                                                                           |
| ------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Repo          | Regular working files from the current source catalog                                                                                                                                  |
| Changed files | Working files in that catalog and in the active comparison                                                                                                                             |
| Diff only     | Removed and added rows on their respective sides of the active comparison, including folds and off-screen rows. The `:review_file_scope` filter limits this scope to the current file. |
| Directives    | Stored directive text, including resolved directives. Each hit opens the directive history.                                                                                            |
| Threads       | Saved conversation messages, including General and resolved code threads. Each hit opens its stable conversation.                                                                      |

The query uses the shared [composer](SPC-0056-multiline-composer.md) in
single-line mode. Left/Right, Home/End, Ctrl-word motions, Shift-selection,
Delete, Ctrl-u, Ctrl-z and paste work at the query caret. Alt-Up and Alt-Down
recall the last 32 queries in the same scope during the worktree session. A query
has at most 256 bytes. Use Up/Down, Ctrl-j/k or mouse selection to choose a
result. Enter before the first result opens it when it arrives. The preview shows
source context with syntax styling where a parser is available. Enter opens the
result. `Ctrl-v` opens source in the Context Split where terminal width permits.
A diff jump unfolds its target without changing the saved acceptance mark. A
working-tree text result opens only if its observed contents still match. A diff
result is actionable for its original comparison generation.

Space in the results or Ctrl-x marks or unmarks the selected result; `a` or
Alt-a toggles all received marks. `p` in the results adds the selected current
file or exact source line to the pinned sections once its preview is ready. With
marks it adds all marked current sources or none of them. Remeow verifies the
source catalog and file contents before persisting the pin. The pinned excerpt
can be included in the next handoff. Historical results retain their source side
and can be inspected in a split or in Review.

`l` in the results or `Ctrl-q` copies the marked subset into Quickfix, or all
results currently received when no mark is present. `]q` and `[q` cycle entries
in the Vim set. The drawer also accepts Enter or mouse selection. Further
searching leaves the saved list intact. `:quickfix_clear` returns the drawer
to the directive list. Quickfix belongs to the current worktree and clears
when changing worktrees.

`/`, or Ctrl-f in the classic key set, opens forward source-local search in the
focused source, context pane or Review projection. `g /` opens backward search
in the Vim set, preserving `?` for action help. The editable query defaults to
case-sensitive literal matching. Alt-r changes literal/regex mode and Alt-c
toggles case. Typing previews highlighted matches and a count capped at 10,000
without moving the caret. Enter confirms and jumps; Escape restores the previous
search. `n` and `N`, or F3 and Shift-F3 in the classic set, repeat with
wraparound. In the Vim set `*` and `#` search the whole word under the caret.
`:nohlsearch` clears highlighting while retaining the last query. Character find
motions have their own history.

In Review the search also finds lines in folded files, folded changes and hidden
unchanged blocks, in the order of the files, and opens the place that it jumps
to. Accepted changes that are hidden stay out of it, and so do lines outside an
active risk filter.

### Additional source scopes

`:search_tracked` searches Git-tracked working source using the index catalog;
the repository catalog is the fallback on non-Git workspaces, with a
visible scope label. `:search_open` searches the Main and open Context
sources, deduplicating identical observations. It preserves the exact
displayed snapshot and source identity, including historical source.
`:search_todos` lists lines containing a configured TODO-style marker. The
default set is TODO, FIXME, HACK, BUG and NOTE. The top-level Starlark
`todo_markers` list replaces the defaults. An additional query filters
marker lines. These scopes are also available in the live-grep cycle.
In a comparison of old versions, only the diff, directives and threads can be
searched. Leader `/` starts there with the diff. Leader `f`, Leader `s`,
`:search_tracked` and `:search_todos` are unavailable.

`:find_document_symbols` opens the focused source's document symbols through LSP
or syntax fallback. The same preview, splitting, and current-source pinning and
Quickfix rules apply to these results.

### Jump history

`:jumps` opens the same picker with recent significant source
visits and named marks. Fuzzy search matches the displayed path, line, column,
revision side and saved excerpt. Enter jumps to the exact source location;
Ctrl-v opens it in Context. A changed or unavailable source produces an explicit
notice. Previous immutable Git comparisons and retained checkpoints can be
reopened from a saved location. Ordinary character and line movement does not
add history entries.

Use `:mark NAME` to save a location at the current source caret and
`:jump_mark NAME` to return to it. A name has 1 to 32 bytes.
Reusing the name replaces its address. A new mark above the limit is refused.
Up to 32 recent locations and 12 marks are retained per worktree and named
view. The latest back and forward history is restored with the named view.
An 8 KiB persistence budget prunes older visits and traversal records; named
marks have a separate 4 KiB budget and are preserved or explicitly refused.
Source identity and comparison endpoint checks apply to restored locations.

## Boundary

In Git, the catalog lists tracked and nonignored untracked paths. In a plain
folder it follows the Explore directory catalog and its ignore rules. Readers
read up to 1 MiB per file without following symlinks. Live grep takes at most
200 results and scans up to 100,000 paths or roughly 96 MiB of text per query.
Search workers stream batches for the active input, preserve selected result
identity when it survives an edited query, and discard results and previews
from superseded queries. Leader `s` uses the active [language
server](SPC-0029-language-server.md) when it supports workspace symbols. Without
one it lists [definitions by name](SPC-0029-language-server.md).

## Failure paths

The picker reports its result cap, scan cap and invalid expressions. It skips
missing files, non-UTF-8 content, binaries and nonregular files during grep, and
counts the files that are not readable as text.
When a current result or its catalog membership changes, search again before
pinning. When a comparison is refreshed or replaced, repeat diff search to
get results for the new generation.
