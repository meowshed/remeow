---
id: SPC-0038
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0043, REQ-0073]
---

# Start page

## Scope

`:start_page` opens the start page. It shows the worktrees that need the reviewer,
the place in the current review, all worktrees, saved layouts and the actions for this worktree.
**Needs you** lists the same worktrees as the window of that name, and open worktrees of other
projects with new replies or a waiting agent. It is hidden when nothing waits. The reviewer
can open an item by clicking or pressing Enter. On narrow terminals the
lists stack in one column. `:start_page` or Esc closes the page.

## Configuration

Set the default profile, widget order, visibility and row limits in
Starlark. A profile can hide empty widgets. Key bindings use the shared
command registry. A slot can provide a default command for its text or
counter rows with `default_action`. Set `startup = True` to open it after the initial
workspace scan.

```python
settings = config(start_page = {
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

The built-in widgets are:

| Widget      | Title          | Content                                         |
| ----------- | -------------- | ----------------------------------------------- |
| `attention` | Needs you      | Worktrees that wait for the reviewer            |
| `review`    | Where you were | The place in the current review or file         |
| `worktrees` | Worktrees      | Worktrees of the repository and of this layout  |
| `sessions`  | Saved layouts  | Saved workspace sessions                        |
| `workflow`  | This worktree  | State and actions of the task, agent and review |

The `default` profile has all of them in this order. A slot shows 8 rows
unless `rows` sets 1 to 16, and `workflow` shows 16 in the `default` profile.
A profile has at most 16 widgets, each once, and a layer at most 16 profiles.
If the selected profile does not exist, the first one by name is used.

Project and user layers can declare widgets and address the same IDs in
their layout. Inline widget actions and slot defaults use command
invocations such as `worktree 2` or `open_layout '#4'`.

## Boundary

A custom widget declares a stable ID, a title, a relative Starlark
module and the inputs it needs. Supported inputs are `worktrees`,
`sessions`, `review`, `task`, `agent` and `status`. See
[live worktree status](SPC-0039-live-worktree-status.md) for the status records. Task and agent data come
from the worktree's saved integrations, and each is `None` when there is none.
`context` has the widget `id`, the `profile` and the `rows` of the slot. The
start page reads current session metadata on a background worker. Widget
evaluation uses the bounded Starlark loader and immutable data passed by the
host. A result has at most 64 elements with unique IDs of 1 to 96 bytes and text
of 1 to 1024 bytes. A row command runs only when the reviewer selects it and it
is available in the active workspace.

```python
settings = config(
    start_page_widgets = [
        start_page_widget(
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

- Use `j` and `k` or the arrows to move between rows, and `Ctrl-d` and
  `Ctrl-u` to move by five. Press `/` to filter, Esc to
  leave the filter, and Enter to follow a row. The buttons in the border show these keys.
- `:start_page_profile NAME` selects a configured profile. `p` or its
  button goes to the next one when there are several. The choice lasts until
  ReMeow closes.
- `r` or `:start_page_refresh` refreshes all visible widgets. Supply a
  widget ID to refresh one. `:reload_config` reloads Starlark configuration
  and refreshes the open page. The focused row stays selected
  when the widget and row IDs still match.

## Workspace and review rounds

The default start page includes the `workflow` widget, showing the linked
issue, review progress, bound agent and observed activity, latest delivery,
last recorded outcome and an interrupted start of an agent. Its actions connect
or start an agent, open the main thread, send a task, create a worktree in a Git
repository, capture a checkpoint and, in live Review, finish the review. The clean
review's starter actions include checkpoint creation and the start page.
The workflow widget is independently configurable in start page profiles.

`Space w` or `:finish_review` opens **Finish review** in live Review and in whole files. It identifies
the comparison, checkpoint when selected, latest published iteration,
reviewed and unavailable changes, open comments and what the checks cover.
Tab changes the answer between **Approve** and **Ask for changes**. Enter
records the answer with an optional message. Approve requires all
visible comparison changes to be accepted, no unavailable changes and no open
directives. In a plain folder it also requires a selected checkpoint. The window
starts with **Approve** when these conditions are met. The message has at most
16,384 bytes. The record includes a digest of the complete compared change set,
base and observed revision, selected checkpoint, persisted accepted IDs, counts,
summary and current iteration. ReMeow rescans the exact comparison and checks
that the persisted decisions and iteration are unchanged before committing the
record. Identical retries return the existing outcome. A changed comparison
requires refresh and another explicit decision. Recording does not publish an
agent message, stage, commit or resolve a thread. Continue feedback through the
existing Send workflow.

Ctrl-a in the window accepts everything that is left and comes back with the
result. Changes with an open Fix comment stay unaccepted. **Approve** also saves
the approved files as the checkpoint `Finished review` and compares with it from
then on, so the review only has what changes later. The last commit and other
bases stay available in **Compare with**. **Ask for changes** keeps the
comparison: what was not accepted stays on the screen.

## Failure paths

An invalid widget result is displayed in its own widget. An unavailable
command, an unknown profile and a refresh of a widget that is not on the page
report an error on the start page. The other widgets remain
operable during a refresh or when a widget reports a failure.

If the review was refreshed or its decisions changed while **Finish review** was
open, nothing is recorded and the window asks to be opened again. The same holds
when another process changes a decision or sends a review.
