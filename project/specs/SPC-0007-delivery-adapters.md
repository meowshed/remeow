---
id: SPC-0007
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0009]
---

# Starlark delivery adapters

## Scope

A user-authored adapter selects recipients, formats a review packet and returns
an ordered delivery plan. Users register adapters and command profiles in
Starlark configuration. The headless CLI exposes the plan and an explicit
approval step. Sending from the TUI does not run a delivery plan. It uses the
[durable queue](SPC-0015-durable-handoff.md).

## Boundary

A registered module exports `api_version = 1` and
`prepare(packet, context)`. The adapter API version is independent of the
review packet schema version. The entry name defaults to `prepare` and can be
overridden in the adapter declaration. The inputs are JSON-compatible
Starlark data.

- `packet` is the [versioned review packet](SPC-0004-review-packet.md).
- `context` contains `api_version` and `targets`. The caller supplies
  concrete targets as a JSON list of `{id, kind, fields}` objects. For example,
  a Rex target contains the server address, full session ID and full block
  ID. IDs are unique. Fields are strings. An empty list requires the script
  to obtain a recipient from a subsequent invocation.
- The script returns `{"steps": [...]}` with one to eight operations.
  Every step names a target ID from the caller's list and a display label.
  A `run_profile` step also supplies `profile`, `stdin`, optional
  `timeout_ms` and typed `args`. A `publish_file` step supplies `payload`
  and selects a `file` target with an absolute `path`.
- The evaluator uses the configuration loader's bounded imports, call stack,
  evaluation ticks, heap and cancellation. The module and imports stay
  within the declaring configuration's directory. It receives ordinary
  Starlark and JSON functions. Host effects occur after approval. Scripts and
  native executables use the permissions of their trusted configuration and
  process. The adapter evaluator is a bounded integration API.

## Behaviour

A delivery profile declares its executable, fixed argument vector, recipient
kind and names of permitted environment variables. Whole-argument placeholders
`{target.FIELD}` resolve a field of the selected target. A whole-argument
`{arg.NAME}` must match a declared parameter of type `token`, `text`, or
`u16`. Dynamic strings occupy one argument and cannot start with a dash or
contain control characters. Tokens also exclude whitespace. A profile runs
as an executable with an argument vector and an explicitly populated
environment. A configured clipboard profile can use its fixed local
recipient. Other profiles bind at least one concrete target field.

The preview shows every recipient, resolved operation, exact UTF-8 payload, byte
count and approval token. It names the environment variables. Their values, also
those from `env_set`, are bound to approval and excluded from the preview.
Execution recomputes the plan and checks the provided token before performing
any operation. The token incorporates the packet, candidate targets, selected
recipient and payload, the script and loaded modules, the profile, executable
contents, relevant arguments and environment. Changing any of those inputs
requires a new preview.

A profile completion reports a successful process exit and bounded output.
A file publication writes the previewed bytes and creates the destination
without overwriting an existing file. Steps execute in order and each
completed step keeps its receipt. A failure stops subsequent steps.
Provider acknowledgement beyond a successful command requires a transport
that exposes it. The Rex example uses `rex send` via stdin with an explicit
server, session and block, autostart disabled and a single-line JSON packet.

## Failure paths

Missing, duplicate or wrong-kind targets, invalid parameters, disallowed
profiles, unknown API versions and unsupported plans stop preparation. The
target document is bounded to 64 KiB and 64 targets. A target has 1 to 16 fields
of at most 4096 bytes each, without control characters. A step label has at most
256 bytes. A step can carry up to 192 KiB of payload, and the plan can carry up
to 256 KiB. Evaluation may reject a plan whose complete returned data exceeds
the evaluator's limit.

A process receives up to 30 seconds per step, with a default of five seconds.
Stdout and stderr are each bounded to 64 KiB, and more output fails the step
with an unknown outcome. The host stops and reaps a timed-out direct child and
reports the transport outcome as unknown. A changed approval or a replaced
output destination requires review. If an adapter cannot prepare,
`remeow packet markdown FILE` provides a headless representation for copying or
saving, and the file adapter can prepare an explicit alternate delivery.

## Examples

The [example configuration](../../examples/adapters/config.star) registers
[Rex](../../examples/adapters/rex.star) and
[local-file](../../examples/adapters/file.star) adapters. Given a caller-supplied
target document and a review packet, run:

```sh
remeow --config examples/adapters/config.star adapter preview rex \
  --packet examples/packets/task.json --targets targets.json
remeow --config examples/adapters/config.star adapter execute rex \
  --packet examples/packets/task.json --targets targets.json --approve APPROVAL
```

A Rex target has kind `rex` and fields `server`, `session` and `block`.
A file target has kind `file` and field `path`. Use the approval printed by
the matching preview.
