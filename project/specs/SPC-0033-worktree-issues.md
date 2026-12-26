---
id: SPC-0033
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0038]
---

# Worktree issue links

## Scope

Press `i` in the worktree list, or choose **New worktree from issue** in the main
thread. `:new_issue_worktree [ISSUE]` opens the same flow. **New worktree** and
`:new_worktree [BRANCH]` use the [manual Git
workflow](SPC-0021-worktree-task-workflow.md) and work offline.

## Behaviour

### Look up an issue

The picker starts with GitHub and detects the repository from the Git `origin`
remote when possible. Enter a different `OWNER/REPO` in the **Project** field. Tab
changes fields and Ctrl-u clears the selected field. An empty **Find** field lists
up to 30 open issues. Enter title terms, a number, `#NUMBER`, or a full
`https://github.com/OWNER/REPO/issues/NUMBER` link. A URL selects its own
repository. Direct lookup can also open a closed issue. Select a search result to
fetch its details. The preview shows the provider's status, title, source link,
available description and its fetch age. `r` in the results reads them again.

GitHub uses the authenticated `gh` CLI to perform bounded list and view
requests without prompting. The program opens only the issue from the
requested repository and verifies the returned identity before saving it.
[GitHub CLI issue list](https://cli.github.com/manual/gh_issue_list) ·
[GitHub CLI issue view](https://cli.github.com/manual/gh_issue_view)

### Create or attach a worktree

Choose the issue, then edit the branch, the folder and where it starts from in the
Git form. The draft derives its branch from `issue-` or the configured
`worktree_prefix`, the issue ID and the title. Confirm the resolved Git preview to
create a checkout and persist the issue link. If the issue is already linked to an
available checkout in the repository, ReMeow says so and offers to open it.
Cancelling an unconfirmed preview leaves the branch and filesystem untouched.

In an existing checkout or directory, use `:link_issue [ISSUE]` to attach a task.
Confirmation applies to the current worktree. A worktree has one linked issue
which is shared by its review sessions and remains available across restarts. The
corresponding General entry and `:worktree_issue` open the saved details. `r`
refreshes the linked issue.

`S` in the linked issue view starts the usual agent task flow in that
worktree. The editable handoff goal includes the issue title, ID and
source link. Use `p` to include the available description excerpt as well.
Confirm the destination and the selected contents in the handoff preview.

## Boundary

### Configure another tracker

Add a `tracker` capability to a trusted Starlark adapter. The picker
uses its adapter ID as the **Tracker** value. Enter its project identifier
and a search term, or `=KEY` for direct lookup. This is a minimal fixture
configuration and module.

```python
# config.star
settings = config(
    command_profiles = [command_profile(
        id = "fixture-read",
        purpose = "tracker_read",
        target_kind = "tracker",
        argv = ["/bin/echo", "{target.project}"],
    )],
    adapters = [adapter(
        id = "fixture",
        module = "fixture.star",
        review_delivery = False,
        tracker = {
            "prepare": "prepare",
            "decode": "decode",
            "profiles": ["fixture-read"],
        },
    )],
)
```

```python
# fixture.star
api_version = 1

def prepare(request, context):
    return {"profile": "fixture-read"}

def decode(result, context):
    request = result["request"]
    return [{
        "key": {"provider": "fixture", "project": request["project"], "issue": "TASK-7"},
        "title": "Check the fixture",
        "url": "https://tracker.example/tasks/TASK-7",
        "status": "open",
        "description": "Review the fixture output.",
    }]
```

The versioned request supplies `provider`, `project`, and `selection`
with `operation` (`list` or `view`) and `value` (search or issue ID).
Context supplies the worktree path and result limit. The prepare entry
returns an allowed `tracker_read` command profile and optional `args`
and `timeout_ms`. The decode entry receives `request` and bounded
`stdout`. It returns up to 30 normalized task records. A direct lookup
must return the exact requested key. Descriptions are optional and
limited to 12 KiB, with longer previews marked as excerpts. See the
[configuration trust rules](SPC-0003-starlark-configuration.md).

## Failure paths

When authentication, the network, or a provider fails, the picker can show a
cached result for that exact lookup with its age and a notice. Each worktree keeps
the 16 newest lookups. An unavailable refresh keeps the saved issue details. A
link that changed in the meantime is not replaced. If linking fails after Git
creates the checkout, the current session offers a retry through
`:worktree_issue`. The checkout remains available through `:worktrees`. Issue
lookup and linking only write to local ReMeow state.
