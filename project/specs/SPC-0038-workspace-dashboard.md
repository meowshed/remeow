---
id: SPC-0038
artifact: spec
status: live
revised: 2026-12-22
states: [REQ-0043]
---

# Workspace dashboard

## Scope

Leader `D` or `:dashboard` opens the dashboard. It shows recent worktrees,
saved workspace sessions and the active review position. The Needs attention
widget opens worktrees with unread replies or current agent attention requests. The reviewer
can open an item by clicking or pressing Enter. On narrow terminals the
widgets stack in one column.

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
  leave the filter, and Enter to follow a row.
- `:dashboard_profile NAME` selects a configured profile. The profile
  button cycles through configured profiles.
- `r` or `:dashboard_refresh` refreshes all visible widgets. Supply a
  widget ID to refresh one. Leader `R` reloads Starlark configuration
  and refreshes the open dashboard. The focused row stays selected
  when the widget and row IDs still match.

## Failure paths

An invalid widget result is displayed in its own widget. An unavailable
command reports an error in the dashboard. The other widgets remain
operable during a refresh or when a widget reports a failure.
