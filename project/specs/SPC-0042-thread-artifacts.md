---
id: SPC-0042
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0047]
---

# Thread artifacts

## Scope

Bound agents can add screenshots, reports, named local outputs and links
when they post a thread message. The artifact belongs to that message in
the active worktree. The review UI shows the saved message, artifact ID,
media kind and recorded checkpoint or iteration.

## Behaviour

Use `--attach PATH` to save a small supported file with a message.
Use `--artifact PATH` to reference a named worktree output or
`--artifact URL` to link an HTTPS or loopback HTTP address. Repeat the
options to add more than one artifact. `--artifact-checkpoint ID` sets
the retained input explicitly. If a reply refers to a queued handoff,
the handoff supplies its checkpoint and iteration unless a different
checkpoint was selected explicitly.

```sh
printf '%s\n' 'Screenshot and test report' |
  remeow comments --binding "$binding" --observed "$target" post \
    --thread 1 --id "$message_id" --stdin \
    --attach out/screenshot.png --artifact out/report.html
```

Structured posts can use an `artifacts` array. Each entry supplies
`source` with kind `copy`, `local`, or `link`. File sources use a
native-component packet `path`. Link sources use a `uri`. Entries can set
`name`, `media` and `checkpoint`. Copy media is verified from the file's
bytes and path.

The agent's existing comment delta contains metadata for the published
artifact with the message. Retries reuse the saved message and artifact
IDs. Reading a thread leaves attachments unopened. ReMeow retains
managed copies after the original output moves or is deleted.

Click an artifact line in the conversation, press `Alt-o` to pick one,
or use `:artifact ID`. The detail shows the name, source and recorded
input. On a truecolor terminal, a supported PNG or JPEG appears as a
color thumbnail. Enter opens the artifact through the configured or
system opener. Esc returns to the conversation and its previous position.

## Boundary

A message can carry up to six artifacts. PNG, JPEG, HTML and text attachments
can be copied up to 4 MiB each, with 64 MiB total managed storage per worktree.
Other formats need a named reference. A name has up to 400 bytes and an address
up to 2,048 bytes. The store commits copied bytes and message metadata together.
Named local files are checked and materialized only on explicit open, with a 16
MiB limit. Export files are private and live for the terminal session.

The opener can be configured through command profile `artifact-open`
with purpose `artifact_open` and target kind `artifact`. It can receive
`{target.value}`, `{target.kind}` and `{target.media}` as separate
arguments. The value is an HTTPS or loopback URL or a private file path.
Without a profile, ReMeow opens through the desktop launcher on macOS
or Linux.

Inline decoding only handles PNG and JPEG. The
[image crate limits](https://docs.rs/image/latest/image/struct.Limits.html)
bound the dimensions and allocations used for the thumbnail.

## Failure paths

Copying a path follows the worktree boundary and requires a regular file that is
not empty. Paths in `.git` are refused. So is a declared media type that differs
from the file. A bad source path, URL, checkpoint or storage limit rejects the
post as one operation. An unreadable or unsupported preview leaves media details
and the Open action available. A missing named file reports the failure when
opened. Existing message history remains accessible in text-only terminals.
