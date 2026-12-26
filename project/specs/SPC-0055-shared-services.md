---
id: SPC-0055
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0061]
---

# Shared local services

## Scope

Multiple interactive reviewer clients can attach within one user state
directory. Each client owns its presentation, caret, current file, selection,
jump history, and pending input. The daemon owns the native filesystem watches
and approved language-server connections. SQLite remains the durable
authority for review decisions, threads and bookmarks.

## Lifecycle

A TUI starts the service on demand. Run `remeow daemon start` to keep it
running after the last client leaves. `remeow daemon status` reports its
process ID, active subscriptions, watched workspaces and language-server
count. `remeow daemon stop` closes the subscriptions and reaps language
servers before removing the endpoint. The command returns when that is done, so
a new service can start at once. It fails when no service runs, and when the
service is still stopping after 10 seconds. An automatically started service
exits after five seconds without subscriptions.

The service uses a private application-state directory, an exclusive file lock
and a random 256-bit capability for a versioned loopback IPC connection. The
capability stays in the user state directory. On Unix the directory and endpoint
must be owned by the current user without group or public access. The Unix and
Windows builds use the same local-only framing. A frame has at most 16 MiB, and
a client has three seconds to identify itself. The daemon accepts 288
connections and 256 subscriptions. The 256-subscription budget allows
shared-reader and workspace-watch connections alongside the 64 distinct active
language servers.

## Workspace observations

Native filesystem watches are shared by canonical worktree root, backend
and backend identity. The shared feed also owns the macOS metadata
reconciliation worker when available. Each connection receives classified
workspace events.
Each TUI maintains its own observed sequence, dirty paths and refresh
boundary, so one client's successful scan does not clear another client's
pending changes. A disconnected or lagging subscription marks observations
unknown and the next refresh reconnects. A native watch invalidated by
lost events or a changed directory inventory is replaced when a client
refreshes, even if another reviewer still holds the old subscription.
A new connection observes an invalidation that occurred before subscription.
Script-defined VCS providers
continue to use a process-local watcher.

## Language servers

A shared server is keyed by the exact workspace identity, approved effective
configuration, root, executable fingerprint and approved environment values.
The client displays the launch preview and the daemon rechecks the approved
executable and workspace. Multiple clients with that key use one native
language server. Different worktrees and different approved configurations
have distinct servers. Script-defined VCS providers use process-local
language servers.

Each attachment has its own request namespace. The daemon serializes pending
requests, maps replies back to the originating attachment, and cancels a
native request only for the client that owns it. A client's newer query
supersedes its previous query. Document observations are synchronized through
the shared server. Diagnostics carry their document identity and are
checked against the client's rendered source. Closing one attachment leaves
the others active. The last attachment closes the native connection.

## Reviewer state

Open a worktree explicitly with `--workspace PATH`. Use `--view NAME` with
a Git or Jujutsu worktree to persist a separate named navigation bookmark.
Names consist of up to 64 ASCII letters, digits, hyphens and underscores.
Clients without a name use the existing default bookmark on exit; running
clients always retain independent view state. Conversation polling checks
the saved review state version and applies newer decisions and threads from
the same worktree. Concurrent writes retain the existing SQLite optimistic
version checks.

## Failure paths

An unavailable shared watch falls back to a watch in the TUI, and to manual
refresh when that fails too. Language servers have no such fallback: without the
daemon the launch reports an error. Lost events invalidate the affected
subscription. A client that does not take a language-server reply in time is
detached. A failed shared language server reports its error to the attached
clients and can be restarted through the normal approval preview.
Protocol-version or workspace mismatches are rejected. Durable review and thread
operations remain available when the daemon is offline.
