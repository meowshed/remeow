---
id: SPC-0029
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0017, REQ-0081, REQ-0086, REQ-0087, REQ-0088, REQ-0089]
---

# Language servers

## Scope

Explore, Review and Context can request definitions, references,
implementations, declarations, type definitions, document symbols, occurrences
and hover information for current source. Active language servers also populate
workspace-symbol search and report diagnostics for known document versions.

## Boundary

A Starlark `language_server` declaration provides the argument vector, filetype
or glob, root markers, priority, settings and environment allow-list. The exact
canonical worktree root must appear in `workspace_opt_in`. The value `"."` in a
trusted checked-in configuration resolves to the current canonical worktree
root. Loading configuration registers settings as data. The first opening of a
matching current source file schedules a background launch preparation. The
preview appears when the same source remains focused and no other interaction is
active. The reviewer may also use `:lsp_start` to request a new preview
explicitly. The preview identifies the configuration origin, resolved
executable, arguments, launch root and permitted environment names. Before
spawn, Remeow rechecks the approved executable and workspace. Launch uses a
direct argument vector with only the declared variables in the child
environment. Remeow uses the nearest matching root marker within the workspace
or the workspace root when no marker matches.

Enter approves the launch and `n` refuses it for this worktree. Escape means
"not now": nothing is stored, and the question comes back in the next run. An
approval and a refusal are committed to the private per-worktree database,
scoped to the exact profile, root, configuration, executable fingerprint and names
of the declared environment. The values come from the reviewer's terminal and are
not part of the approval. Only a digest of launch evidence and the decision are
persisted. An unchanged approval reconnects automatically; an unchanged refusal
remains silent. Changes to the launch evidence require a fresh decision. Manual
`:lsp_start` overrides an earlier choice and asks nothing when an unchanged approval
exists. A server that failed does not start again by itself in the same run. Historical bytes and workspaces without
an exact opt-in do not trigger offers.

The approved servers of the last run start again when the workspace opens, before
one of their files is open. After `:lsp_stop` no server starts or is offered in this
worktree, also in the next run, until `:lsp_start` or `:lsp_restart`. `:lsp_restart`
gives the server of the current file a new process, or all servers when no such file
is open. Every reviewer that shares the server loses its connection. Without a
running server it does the same as `:lsp_start`.

Each exact approved profile and root has one shared stdio connection in the
local daemon. Each reviewer and the daemon allow up to 64 active server
connections. Each server keeps up to eight documents open. The daemon
multiplexes requests and cancellation through a bounded queue. A workspace
switch or a change to the server declaration detaches that reviewer; other
attachments remain active. See [shared local
services](SPC-0055-shared-services.md). The client negotiates UTF-8, UTF-16 or
UTF-32 positions, defaults to UTF-16 when the server omits its choice, and uses
the server's declared text synchronization mode. Capabilities and framing follow
the [LSP 3.17
specification](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/).
The client handles configuration and workspace-folder queries and rejects
requests to edit the workspace or execute a command.

| Limit                             | Value                     |
| --------------------------------- | ------------------------- |
| Server start                      | 8 seconds                 |
| One request                       | 7 seconds                 |
| One protocol message              | 8 MiB                     |
| Locations or symbols in one reply | 200                       |
| Source read to verify one reply   | 16 MiB                    |
| Hover text                        | 8 KiB                     |
| Diagnostics kept                  | 200 per file, 64 files    |
| Semantic tokens kept              | 32,768 per file, 16 files |
| Occurrences in one reply          | 10,000                    |

## Behaviour

The two-letter keys and `K` in this table belong to the Vim set.

| Action         | Result                                                                                      |
| -------------- | ------------------------------------------------------------------------------------------- |
| `gd` / `gD`    | Open the definition in the main view or Context Split. Multiple locations open in Quickfix. |
| `gr` / `gi`    | Open references or implementations in Quickfix.                                             |
| `K`            | Show the server's hover text.                                                               |
| Leader `s`     | Find workspace symbols using the active file's server.                                      |
| `]d` / `[d`    | Jump to the next or previous diagnostic in the active source, with wraparound.              |
| `gy` / `gO`    | Open the type of the symbol, or list the symbols of the file.                               |
| `:lsp_stop`    | Stop the active connections, clear their diagnostics and keep the servers off.              |
| `:lsp_restart` | Start the server, or replace its process.                                                   |

The menu has a **Code** section with Leader `D`, `R`, `I` and `K` for the
definition, references, implementations and hover text, `Y` for the type, `O` for
the symbols of the file, `C` for callers, `L` to start or restart the server and `X`
to stop the servers. The classic key set has F12, Shift-F12, Ctrl-F12 and Alt-F12 for them. The key bar offers **Definition**
when a server is ready for the file, and always in the Context Split. The line
menu has the definition and the references. In Markdown, the definition keys
[follow links](SPC-0031-markdown-review.md) instead.

Without a ready server, the definition and the references go by the name at the
caret, also on removed lines. The definition is looked up in the syntax trees of
all source files with a known grammar, the current file first. A single result
opens at once, several open in the picker, and without any the picker lists the
uses. References list every line with the whole word. The title of the picker
says that the result goes by name. This lookup knows nothing about scopes and
types, so different things with one name are all listed. Implementations and
hover text need a server.

The request uses the exact byte position under the focused source caret,
converted to the negotiated encoding. Definitions and symbol results reuse
source navigation and its jump history. References include the declaration.
Search results retain verified workspace paths and source fingerprints.
Diagnostics appear as `!` in the current source gutter. A focused diagnostic is
available in the message line. Reports require the server's document version to
match an open observation. The rendered source must match that observation's
contents before the gutter displays a report.

### Additional navigation

`:lsp_declaration` requests the declaration and `:lsp_type_definition` the type
definition under the caret. Single decoded destinations jump directly; multiple
locations appear in Quickfix. The server capability and negotiated positions
apply to both location and location-link results.

`:find_document_symbols` opens document symbols. Hierarchical symbols retain
qualified parent names; flat symbol information retains its container. The
picker shows symbol kinds and exact selection coordinates. If the provider is
unavailable, the same picker searches the Rust or Markdown syntax scopes for the
focused source. Historical snapshots use their inspected syntax. Leader `s`
searches workspace symbols. An unavailable provider switches to the definitions
in the code of the project and keeps the query. It finds the names that contain
the text, in any case, and lists nothing for an empty query. This lookup and the
one for a definition read only files up to 192 KiB. The search window says how many
files it did not read.

When the source caret rests for 150 ms, an idle language client requests
`textDocument/documentHighlight`. Current text, read and write locations receive
distinct underline styles. Exact source fingerprints and negotiated offsets
guard the report; stale replies are discarded. Interactive requests supersede
highlight work, including requests from other readers of the same daemon
connection. Explicit occurrence navigation has interactive priority. When the
provider is unavailable, the focused source uses whole-word occurrences. In the
Vim set `[w` and `]w` navigate the same occurrences with wraparound and preserve
the source-search query and jump history.

## Failure paths

In a comparison of old versions, server requests and the lookup by name are
unavailable. Document symbols and Markdown links still work there. Ineligible
servers, unsupported methods, empty results and server failures have distinct
status messages. A request from a changed working file asks for a refresh.
Replies for an old workspace, picker query or source position are discarded. The
client cancels superseded requests and applies frame, queue, result and time
limits. It accepts source locations within the current catalog and rejects
remote URIs and paths outside the workspace. Local Windows drive paths use
standard file URIs and recognize canonical verbatim roots. On shutdown it
attempts the protocol handshake for 350 ms and then ends the direct child. A
server that exits can be started again through the launch preview after two
seconds.

## Hierarchies

[Call and type hierarchy exploration](SPC-0061-lsp-hierarchies.md) uses the
same approved server, document synchronization, bounded queue and verified
source locations.

## Semantic highlighting

The client declares full-document relative semantic token support with the
standard token types and modifiers. An active approved server advertising a
full provider receives a background request for each synchronized focused
current document. A change supersedes pending requests for that document.
Navigation retains its independent in-flight request. Standard server
refresh requests are acknowledged and coalesced in the background. After
interactive requests complete, opted-in open documents with still-current
content receive refreshed full tokens. The server legend and
negotiated UTF-8/16/32 position encoding determine exact byte spans. Invalid,
overlapping, oversized or multiline ranges are discarded as a response;
unknown token types retain their existing Tree-sitter colors. Declaration and
definition tokens are emphasized, deprecated tokens are crossed out, and
readonly variables use the constant role. The shared daemon distributes
results only to semantic-token subscribers. Each result carries the source
identity and is rendered only on the matching current side. Semantic roles
augment Tree-sitter and remain underneath selection, intraline and caret
presentation. Configure `reading = {"semantic_tokens": False}` to retain
Tree-sitter highlighting alone.
