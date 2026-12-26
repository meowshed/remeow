---
id: SPC-0004
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0004]
---

# Portable review packet

## Scope

A packet provides the selected worktree context for a new task or a revision.
It is an immutable value shared by Rust consumers, the JSON interchange
format and the built-in Markdown renderer. Adapter API versions, recipient
selection and delivery attempts belong to the handoff workflow in
[#8](https://github.com/meowshed/remeow/issues/8) and
[#14](https://github.com/meowshed/remeow/issues/14). Those features use this
packet in the Send preview and report the exact formatted bytes and recipient.

## Boundary

The [v1 JSON Schema](../../schemas/review-packet-v1.json) describes the original
envelope and its content. The
[v2 JSON Schema](../../schemas/review-packet-v2.json) adds explicit protection
instructions. The [v3 JSON Schema](../../schemas/review-packet-v3.json) adds
external references. A consumer checks `schema_version` before using the
content. All versions reject unknown fields. Readers accept omitted or null
optional locations and comparison fields.

- `packet_id` and `session_id` are opaque producer-issued IDs. A workspace is
  identified by the pair `backend` and `workspace_id`. The workspace identity
  is opaque and can be supplied without publishing an absolute checkout path.
- `comparison.baseline` is a backend-tagged immutable revision ID or null
  for an empty baseline. Consumers preserve the complete ID as a string.
  `previous_snapshot_id` identifies the earlier iteration when one is
  available. `snapshot_id` identifies the snapshot being handed off when
  supplied.
- Locations identify the baseline, previous snapshot, current or revision side.
  A baseline location requires a baseline revision and a previous-snapshot
  location requires its ID. The revision side is the target of a comparison of
  two revisions. Its source generation has the revision and the BLAKE3 hash of
  the file, as `REVISION:HASH`. A location carries a source generation and can
  include an inclusive 1-based line range, a symbol and the selected UTF-8
  excerpt verbatim. Whole-file selections can omit the range. Locations on the
  baseline can describe deleted lines.
- Optional provenance records observations from the backend. A null index
  means index observations are unavailable. A null untracked value means
  that status is unknown. `incomplete` identifies a partial observation.
- Paths are ordered arrays of repository-relative components. `utf8` holds
  Unicode text. For components that cannot be represented in Unicode,
  `unix_hex` encodes Unix bytes as lowercase hexadecimal, and
  `windows_utf16_hex` encodes Windows code units as four lowercase hex
  digits each, most significant digit first. Consumers should preserve the
  tagged components. Resolve them on a compatible backend and filesystem.
- Pins, directives and region lists retain their supplied order. Directives have
  a kind and written instruction. Version 1 `accepted` entries retain the
  preservation instruction supplied by the producer. Version 2 uses `protected`
  for current locations with line ranges and carries an empty legacy list.
  ReMeow uses version 2 when a new handoff includes protection instructions or
  protection omissions. Version 3 has the same rules and adds `references`.
  ReMeow uses it when a handoff includes at least one reference. Their fields
  are in [SPC-0041](SPC-0041-embedded-workflows.md). Ordinary accepted marks
  stay local. Markdown displays instructions apart from source excerpts and
  escapes terminal control characters.

## Behaviour

The producer selects which sections to include. Rust callers provide
`PacketContent` and `Selection` to `ReviewPacket::build`. A disabled section
records the count of eligible entries removed and drops the associated
entries, paths and prior item diagnostics. Producers can supply explicit
exclusions for ignored, oversized, stale or unavailable items. An excerpt
above the individual byte limit is omitted with its own diagnostic. Its
location and any reviewer instruction are retained.

## Failure paths

Packets from external producers must already satisfy the limits.
The reader reports invalid input without changing it.

A packet can include up to 256 pins, 256 directives, 256 accepted regions, 256
protected regions, 48 references and 1,024 exclusions. An identifier or symbol
is nonblank, has no control characters and uses at most 256 UTF-8 bytes. Each
instruction and source excerpt has a 16 KiB UTF-8 limit. A path has at most 256
components and 4,096 bytes, counting one separator byte between decoded
components. The compact JSON and any JSON passed to the reader have a 512 KiB
limit. Count or total-size excess returns an error so the caller can deselect
context and try again. JSON Schema describes the structural constraints. Rust
validation additionally checks byte limits, backend agreement, ordered ranges,
side availability, distinct IDs within each section, canonical path encodings
and consistency of disabled sections.

## Headless usage

```sh
remeow packet schema
remeow packet schema --version 2
remeow packet schema --version 3
remeow packet check examples/packets/task.json
remeow packet markdown examples/packets/revision.json
```

Without `--version`, `packet schema` prints version 1. An unknown version is an
error. Check and Markdown accept an omitted filename or `-` for stdin. These
commands work outside a repository without loading project configuration. The
localized task [JSON](../../examples/packets/task.json) and
[Markdown](../../examples/packets/task.md) show pinned context and exclusions
for ignored and oversized files. The revision
[JSON](../../examples/packets/revision.json) and
[Markdown](../../examples/packets/revision.md) show deleted-side context,
accepted regions, a non-Git revision ID, an escaped path, and stale or disabled
context.
