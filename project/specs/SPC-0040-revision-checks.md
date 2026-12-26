---
id: SPC-0040
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0045]
---

# Revision checks

## Scope

`:checks` opens check runs for the current Git commit through
GitHub. In a historical review it starts with the target commit.
`:checks PROVIDER` selects a configured local or hosted check adapter. It
starts with the selected checkpoint when there is one. `:checks` again or Esc
closes the window.

## Behaviour

The screen identifies the requested commit or checkpoint, check status,
conclusion, available timestamps and result age. A result can include the
original run URL, a short summary and a source location. The window shows the
first line of the summary. Press Enter to
open a displayed HTTPS link through the desktop launcher on macOS or
Linux. The original URL stays visible in the check details.

`Tab` cycles through available commits and the selected checkpoint,
`r` rereads the endpoint, and `j` and `k` or the arrows select results. Pending and
running results refresh every eight seconds while the screen is open. If a
location belongs to a checked Git revision, `o`, `gd` or a click opens it (`F12`
in the classic set) after verifying that its current file matches the checked
source bytes.

Check evidence records the checked input separately from the review base,
tracked edits, and untracked files. A clean working file does not cause
an earlier check to be relabeled as executing against HEAD. The workspace
tree and start page can display the latest cached check result with its
endpoint. Dashboard widgets can read it through the `status` input. ReMeow keeps
the results of the latest eight endpoints until it closes.

## Boundary

The hosted lookup uses the repository's github.com origin and requests
up to 30 check runs for the exact SHA through authenticated `gh api`.
The host verifies each returned `head_sha` before displaying it.
[GitHub Checks API](https://docs.github.com/en/rest/checks/runs#list-check-runs-for-a-git-reference)
· [GitHub CLI](https://cli.github.com/manual/gh_api)

For a custom provider, declare an adapter `checks` capability with
`prepare`, `decode` and allowed `profiles`. A profile uses purpose
`check_read`, target kind `checks` and can receive `{target.endpoint}`
as a JSON argument. The bounded Starlark request carries version 1,
provider, project and endpoint. Endpoints are `{"kind": "commit", "sha": SHA}`,
`{"kind": "snapshot", "id": ID}` or `{"kind": "unknown"}`.

`project` is empty for a custom provider. The decoder returns a list of at most
30 typed check records with `id`, `provider`,
`project`, `name`, `endpoint` and `state`. States are `queued`, `running`,
`completed` and `unavailable`. Optional fields include `conclusion`,
`started_at`, `completed_at`, `url`, `summary` and `location`. A location
contains a native-component packet `path` and a one-based `line`. The provider,
project and endpoint must match the request, except that an endpoint can be
`unknown`. IDs must be unique, a URL must use HTTPS and a summary has at most
4096 bytes.
An adapter can return unknown coverage when its runner cannot establish
the checked input.

## Failure paths

Missing credentials, provider errors or unsupported endpoints display an
unavailable notice. A decoder result that breaks a rule above is rejected as a
whole. On Windows a link does not open and the notice asks to open the displayed URL
in a browser. Cached runs stay visible with their age on an error.
Changing worktrees or endpoints cannot install an earlier worker's result
in the new comparison. GitHub only supplies evidence for published commit
SHAs. A failed source byte check leaves the existing review position intact.
