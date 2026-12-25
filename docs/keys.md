# Default key reference

Generated from ReMeow 0.1.0-alpha with built-in settings. `config show` reports the effective keymap for your workspace. `?` displays available actions in the current mode and pane.

The default Leader is Space. The Vim set is the default. Choose the other one with `keymap(keys = "classic")` or `--keys classic`. Alt is Option on macOS.

## Both sets

```text
!                        message_action
/                        source_search
:                        prompt
?                        help
A                        review_accept_file
Alt-Left                 caret_word_previous
Alt-Right                caret_word_next
Alt-a                    review_reopen
Alt-b                    caret_word_previous
Alt-d                    send_directives
Alt-e                    send_references
Alt-f                    caret_word_next
Alt-h                    directive_thread
Alt-k                    directive_kind_next
Alt-o                    artifacts
Alt-p                    send_pins
Alt-r                    directive_resolve
Alt-s                    stage_accepted
Alt-t                    directive_reattach
Alt-x                    agent_disconnect
Alt-z                    activity_acknowledge
Ctrl-End                 review_last
Ctrl-Home                review_first
Ctrl-Left                caret_word_previous
Ctrl-Right               caret_word_next
Ctrl-r                   restore_region
Ctrl-s                   keep_draft
Ctrl-x                   unprotect
Down                     review_down
End                      caret_end
Enter                    choose
F1                       help
F2                       popup_actions
Home                     caret_start
Left                     caret_left
PageDown                 caret_page_down
PageUp                   caret_page_up
Right                    caret_right
S                        send
Shift-Down               select_down
Shift-End                select_end
Shift-Home               select_start
Shift-Left               select_left
Shift-Right              select_right
Shift-Tab                focus_previous
Shift-Up                 select_up
Space ,                  themes
Space /                  search_text
Space ?                  help
Space b                  review_projection
Space d                  compare_against
Space e                  toggle_sidebar
Space f                  find_files
Space g                  agent_status
Space h                  handoffs
Space i                  risk_summary
Space j                  review_next_hunk
Space k                  review_previous_hunk
Space l                  visual
Space m                  activity
Space n                  dashboard
Space o                  mouse_toggle
Space p                  basket
Space q                  quit
Space s                  find_symbols
Space t                  threads
Space u                  review_next_unreviewed_file
Space v                  worktrees
Space w                  review_round
Space x                  switch_mode
Tab                      focus_next
Up                       review_up
a                        review_accept_hunk
c                        directive
d                        workspace_detach
p                        pin
r                        refresh
u                        undo_reject
x                        reject
```

## Vim set

```text
#                        caret_search_word_back
$                        caret_end
%                        caret_match
*                        caret_search_word
,                        caret_reverse_find
0                        caret_start
;                        caret_repeat_find
B                        caret_big_word_previous
Ctrl-b                   caret_page_up
Ctrl-d                   review_half_down
Ctrl-e                   reading_scroll_down
Ctrl-f                   caret_page_down
Ctrl-i                   jump_forward
Ctrl-o                   jump_back
Ctrl-q                   visual_block
Ctrl-u                   review_half_up
Ctrl-v                   visual_block
Ctrl-w h                 focus_sidebar
Ctrl-w j                 focus_drawer
Ctrl-w k                 focus_main
Ctrl-w l                 focus_context
Ctrl-w s                 toggle_drawer
Ctrl-w v                 toggle_context
Ctrl-w z                 zoom
Ctrl-y                   reading_scroll_up
E                        caret_big_word_end
F                        caret_find_back
G                        review_last
H                        caret_screen_top
K                        lsp_hover
L                        caret_screen_bottom
M                        caret_screen_middle
N                        search_previous
T                        caret_till_back
V                        visual
W                        caret_big_word_next
[ T                      thread_unread_previous
[ c                      review_previous_hunk
[ d                      diagnostic_previous
[ f                      review_previous_unreviewed_file
[ m                      heading_previous
[ q                      quickfix_previous
[ r                      risk_previous
[ t                      thread_previous
[ u                      review_previous_unreviewed
[ w                      occurrence_previous
] T                      thread_unread_next
] c                      review_next_hunk
] d                      diagnostic_next
] f                      review_next_unreviewed_file
] m                      heading_next
] q                      quickfix_next
] r                      risk_next
] t                      thread_next
] u                      review_next_unreviewed
] w                      occurrence_next
^                        caret_first_nonblank
a f                      outer_function
a h                      outer_hunk
a w                      outer_word
b                        caret_word_previous
e                        caret_word_end
f                        caret_find
g /                      source_search_backward
g B                      jump_forward
g D                      lsp_context
g E                      caret_big_word_end_previous
g b                      jump_back
g c                      source_threads
g d                      lsp_definition
g e                      caret_word_end_previous
g g                      review_first
g h                      review_base_column
g i                      lsp_implementations
g l                      review_current_column
g r                      lsp_references
h                        caret_left
i f                      inner_function
i h                      inner_hunk
i w                      inner_word
j                        review_down
k                        review_up
l                        caret_right
n                        search_next
o                        visual_swap
q                        close
s                        flash_jump
t                        caret_till
v                        visual_character
w                        caret_word_next
y                        visual_yank
y y                      copy_line
z C                      hierarchy_collapse_all
z O                      review_gap_all
z R                      review_unfold_all
z a                      review_toggle_fold
z c                      review_gap_collapse
z h                      reading_scroll_left
z l                      reading_scroll_right
z m                      review_fold_all
z n                      reading_numbers
z o                      review_gap_expand
z w                      reading_wrap
z z                      reading_recenter
{                        caret_paragraph_previous
|                        caret_column
}                        caret_paragraph_next
```

## Classic set

```text
Alt-Down                 review_next_hunk
Alt-Up                   review_previous_hunk
Backspace                jump_back
Ctrl-a                   select_all
Ctrl-f                   source_search
Ctrl-g                   search_next
Ctrl-q                   quit
Ctrl-z                   undo_reject
F3                       search_next
F5                       refresh
F7                       review_next_hunk
Shift-F3                 search_previous
Shift-F7                 review_previous_hunk
```
