---
id: SPC-0061
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0017, REQ-0085]
---

# Call and type hierarchy exploration

The interaction adapts [meow.yarn.nvim](https://github.com/retran/meow.yarn.nvim)
(revision `fa4ae75`) into the ReMeow reading and reviewing workflow. The
original MIT license is retained in [NOTICE](../../NOTICE).

An approved active language server supplies call/type hierarchy roots under
the current source caret. All roots returned by prepare are listed. Children
load asynchronously when expanded, honoring the server's capability and
opaque item data. Incoming caller edges retain the caller's call-site ranges;
outgoing callee edges retain the caller's source ranges as well as definitions.
The client validates negotiated positions and source fingerprints. External
symbols remain visible in the tree. Verified in-workspace source identities
are required for source previews, jumps and Quickfix.

## Interaction

| Binding                                         | Action                                                                  |
| ----------------------------------------------- | ----------------------------------------------------------------------- |
| `:hierarchy_callers` / `:hierarchy_callees`     | Callers / callees under the caret                                       |
| `:hierarchy_subtypes` / `:hierarchy_supertypes` | Subtypes / supertypes under the caret                                   |
| `:hierarchy_last`                               | Reopen the last hierarchy for the same source observation and server    |
| `j` / `k`, Down / Up                            | Next / previous visible node                                            |
| Tab, `l` / `h`, Left / Right                    | Toggle, expand, collapse or move to parent                              |
| `zO` / `zC`                                     | Bounded expansion / collapse all                                        |
| `K` / `J`                                       | Reroot on the selected node in the super/caller or sub/callee direction |
| Backspace                                       | Restore the previous root, tree, selected node, filter and marks        |
| `/`, Enter, Escape                              | Filter loaded nodes, retain ancestors, confirm or restore filter        |
| `s`                                             | Cycle server, name and file sort order                                  |
| Space                                           | Mark node and move down                                                 |
| Enter / Ctrl-v / Ctrl-q                         | Jump or open selected list / Context / Quickfix                         |
| `o`                                             | Cycle among definition and individual call sites                        |
| `y`                                             | Copy the selected source location                                       |
| Ctrl-d / Ctrl-u                                 | Scroll preview                                                          |
| `q`                                             | Close                                                                   |
| Escape                                          | Clear the marks, then the filter, then close                            |

`j`, `k`, `h`, `l`, `zO`, `zC`, Ctrl-d, Ctrl-u and `q` belong to the Vim set. The
classic set has the arrows, Tab and Escape. The commands are unavailable in a
comparison of old versions.

Named commands are exposed through the shared keymap and action help. The
preview uses the same cancellable source reader as the file picker. Selection
is maintained by node identity through sorting, expansion and filtering. The
underlying Review or Explore view retains its cursor. Enter, Context and
Quickfix use the usual source navigation and jump history.

## Layout

From 94 columns inside the popup the preview stands beside the tree. On narrower
terminals it stands below. Compact terminals retain the
tree and offer Context for full source inspection. The hierarchy uses the
current theme, optional Nerd Font icons, ASCII preferences and popup frame.
Short file labels keep names visible; the preview identifies the full
verified path, selected site, byte column and selected code line.

```text
┌ Call hierarchy · Callers ───────────────────────────────────────────┐
│ verify_token                         3 / 7 visible · 1 marked      │
│ ▾ f verify_token  auth.rs:12        │ tests/auth.rs:84 · site 1/3   │
│ ● ▸ f check_access ×2  api.rs:42    │   83  let token = input();    │
│   ↻ f verify_token  auth.rs:12      │ › 84  verify_token(token)?;   │
│   · f fallback  external/lib.rs    │   85  Ok(())                   │
│ Enter jump · Tab toggle · K/J root · Space mark · Ctrl-q list        │
└─────────────────────────────────────────────────────────────────────┘
```

Branches show distinct unloaded, loading, expanded, leaf, error and
recursive states. Filtering searches loaded symbol names, detail and paths
without discarding ancestors. A repeated symbol along its own ancestry is
shown as a leaf reference. A tree has at most 512 nodes and eight levels. `zO`
opens up to three levels with at most 32 requests; manual expansion and retry
remain available within the limits of the tree. One reply gives at most 200
symbols, 64 call sites for a symbol and 512 call sites in all. The header says
`bounded` when something was left out. Backspace goes back through up to eight
earlier roots. Stale source evidence and closed sessions discard outstanding
responses. Selection and previews always retain source identity.
