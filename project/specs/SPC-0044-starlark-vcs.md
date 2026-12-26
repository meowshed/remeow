---
id: SPC-0044
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0023]
---

# Starlark repository providers

## Scope

A user can add a provider to an installed ReMeow. A provider declares its
repository marker, versioned module and named read command profiles in
configuration. The [fixture config](../../examples/vcs/fixture-config.star)
and [fixture module](../../examples/vcs/fixture.star) exercise the contract
with the synthetic executable in [the conformance test](../../tests/scripted_vcs.rs).

## Boundary

Run `remeow vcs doctor ID` from the repository to inspect its configured
module, working directory, executable and argv templates. Supply the returned
token through `remeow vcs doctor ID --approve TOKEN` when you trust those read
profiles in this checkout. Only a read from an approved declaration can run a
native command. Changing the implementation, an imported module, the read
profile or its executable changes the approval. Approval applies to a single
repository root. Native command profiles are trusted programs.

The host processes each recipe as a complete argv list in its validated working
directory, with a closed stdin and a restricted environment. `env_allow` inherits
named variables and optional `env_set` supplies literal values. Doctor displays
environment names. The loader bounds evaluation, output, invocation time and
cancellation. The backend can declare up to 16 `absent_metadata` paths relative to
its marker when a local metadata class is outside its tested read contract.

## Behaviour

Use `--vcs ID` or `REMEOW_VCS=ID` to select a configured provider. Declare
`auto_discover = True` for a provider with a verified side-effect-free read path.
Auto discovery selects the nearest matching root and gives native Git or Jujutsu
precedence at the same root. An ambiguous marker requires explicit selection. The
marker is one directory name other than `.git` or `.jj`.

A version 1 module defines `prepare(request, context)` and
`decode(input, context)`. Context supplies `backend` and canonical `worktree`.
Prepare returns `profile`, `args` and optional `timeout_ms` in the range
1–30000. The selected `vcs_read` profile must have target kind `vcs` and appear
in the backend's profile list. Decode receives `{"request": request,
"stdout": stdout}` for UTF-8 metadata. The host reads file payloads as bytes.
An approved metadata profile can declare `allow_no_match = True` when its
tool returns exit status 1 and valid structured output for an empty match.

| Operation   | Request arguments                                                    | Provider response                                                                 |
| ----------- | -------------------------------------------------------------------- | --------------------------------------------------------------------------------- |
| `probe`     | None                                                                 | A small object showing the verified provider                                      |
| `head`      | `selector` is `HEAD`                                                 | Immutable `revision` and optional `label`                                         |
| `resolve`   | `selector` is the provided revision expression, or `HEAD`            | One immutable `revision` and optional `label`                                     |
| `inventory` | `base` is the pinned revision or null for a current source inventory | `entries` containing each relative path once                                      |
| `file_info` | `path`, `revision`                                                   | `mode` or null for a missing historical file, with optional `bytes` for preflight |
| `file`      | `path`, `revision`                                                   | Raw bytes on stdout                                                               |

Inventory entries have a UTF-8 `path`, `status`, optional copy or rename
`source`, and optional `base_mode`. Statuses are `clean`, `modified`,
`modified_or_added`, `added`,
`removed`, `missing`, `untracked`, `ignored`, `copied`, `renamed`, `conflict`
and `unavailable`. For `modified_or_added`, the result depends on whether
the requested revision contains the file. Historical modes are `regular`,
`executable`, `symlink` and
`unsupported`. Current files are read through the host's no-follow working
tree reader. Only the provider supplies revision history. ReMeow shares
Explore, directives, handoff, filesystem checkpoints and reverse patch
preview with these providers. The configured backend owns a review state
namespace for its checkout.

## Failure paths

Doctor reports missing tooling and requires new approval after a change. Malformed
metadata, unsafe paths and over-budget outputs fail the read. Metadata output
holds at most 2 MiB, a file 1 MiB and an inventory 100,000 paths. An unavailable
source inventory leaves the last comparison usable and reports why source
enumeration failed. Use an explicit supported native backend or filesystem review
for a checkout outside a provider's contract. Comparison of two past revisions
needs Git. Scripted providers expose the selected checkout without managing VCS
history, an index or aggregate workspace sessions.
