---
id: SPC-0038
artifact: spec
status: live
revised: 2026-12-25
states: [REQ-0043, REQ-0073]
---

# Workspace dashboard

## Scope

`:dashboard` opens the start page. It shows the worktrees that need the reviewer,
the place in the current review, all worktrees, saved layouts and the actions for this worktree.
**Needs you** lists the same worktrees as the window of that name, and open worktrees of other
projects with new replies or a waiting agent. It is hidden when nothing waits. The reviewer
can open an item by clicking or pressing Enter. On narrow terminals the
lists stack in one column.

## Configuration

Set the default profile, widget order, visibility and row limits in
Starlark. A profile can hide empty widgets. Key bindings use the shared
command registry. A slot can provide a default command for its text or
counter rows. Set `startup = True` to open the dashboard after the initial
workspace scan.

```python
settings = config(dashboard = {
    "startup": False,
    "profile": "review",
    "profiles": {
        "review": [
            {"widget": "review"},
            {"widget": "worktrees", "rows": 6},
            {"widget": "sessions", "hide_empty": True},
        ],
    },
})
```

Project and user layers can declare widgets and address the same IDs in
their layout. Inline widget actions and slot defaults use command
invocations such as `worktree 2` or `resume_workspace '#4'`.

## Boundary

A custom widget declares a stable ID, a title, a relative Starlark
module and the inputs it needs. Supported inputs are `worktrees`,
`sessions`, `review`, `task`, `agent` and `status`. See
[live worktree status](SPC-0039-live-worktree-status.md) for the status records. Task and agent data come
from the worktree's saved integrations. The dashboard reads current
session metadata on a background worker. Widget evaluation uses the
bounded Starlark loader and immutable data passed by the host. A row
command runs only when the reviewer selects it and it is available in
the active workspace.

```python
settings = config(
    dashboard_widgets = [
        dashboard_widget(
            id = "linked_task",
            title = "Linked task",
            module = "linked-task.star",
            inputs = ["task"],
        ),
    ],
)
```

In `linked-task.star`:

```python
api_version = 1

def render(data, context):
    task = data["task"]
    if task == None:
        return []
    return [
        {"kind": "text", "id": "task", "text": task["title"]},
        {"kind": "counter", "id": "count", "label": "Linked tasks", "value": 1},
        {"kind": "row", "id": "open", "label": "Open issue", "command": "worktree_issue"},
    ]
```

## Behaviour

- Use `j` and `k` to move between rows. Press `/` to filter, Esc to
  leave the filter, and Enter to follow a row. The buttons in the border show these keys.
- `:dashboard_profile NAME` selects a configured profile. `p` or its
  button goes to the next one when there are several.
- `r` or `:dashboard_refresh` refreshes all visible widgets. Supply a
  widget ID to refresh one. `:reload_config` reloads Starlark configuration
  and refreshes the open dashboard. The focused row stays selected
  when the widget and row IDs still match.

## Workspace and review rounds

The default dashboard includes the `workflow` widget, showing the linked
issue, review progress, bound agent and observed activity, latest delivery,
last recorded outcome and valid actions for creating a worktree, starting or
resuming a task, opening the agent and capturing a checkpoint. The clean
review's starter actions include checkpoint creation and the workspace dashboard.
The workflow widget is independently configurable in dashboard profiles.

`Space w` or `:review_round` opens **Finish review** in live Review. It identifies
the comparison, checkpoint when selected, latest published iteration,
reviewed and unavailable changes, open comments and what the checks cover.
Tab changes the answer between **Approve** and **Ask for changes**. Enter
records the answer with an optional message. Approve requires all
visible comparison changes to be accepted, no unavailable changes and no open
directives. The record includes a digest of the complete compared change set,
base and observed revision, selected checkpoint, persisted accepted IDs, counts,
summary and current iteration. ReMeow rescans the exact comparison and checks
that the persisted decisions and iteration are unchanged before committing the
record. Identical retries return the existing outcome. A changed comparison
requires refresh and another explicit decision. Recording does not publish an
agent message, stage, commit or resolve a thread. Continue feedback through the
existing Send workflow.

## Failure paths

An invalid widget result is displayed in its own widget. An unavailable
command reports an error in the dashboard. The other widgets remain
operable during a refresh or when a widget reports a failure.
