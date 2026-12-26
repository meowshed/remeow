// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use anyhow::{Result, bail, ensure};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use serde::Deserialize;

use super::invocation::Invocation;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    Close,
    Help,
    HelpSelect,
    Prompt,
    Visual,
    FocusMain,
    FocusSidebar,
    FocusContext,
    FocusDrawer,
    FocusLeft,
    FocusDown,
    FocusUp,
    FocusRight,
    ToggleSidebar,
    ToggleContext,
    ToggleDrawer,
    OpenContext,
    SidebarFile,
    FileListRow,
    AllFiles,
    FileTree,
    AllWorktrees,
    DrawerItem,
    Zoom,
    Compare,
    CompareAgainst,
    HistoryCommit,
    HistoryRange,
    HistoryMergeBase,
    HistoryReturn,
    HistoryRow,
    HistoryField,
    HistoryParent,
    CreateCheckpoint,
    UseCheckpoint,
    JumpForward,
    Refresh,
    ReloadConfig,
    Themes,
    ThemeSelect,
    ThemeRow,
    NeedsYou,
    Dashboard,
    DashboardProfile,
    DashboardRefresh,
    DashboardRow,
    VisualCharacter,
    VisualBlock,
    VisualSwap,
    VisualYank,
    CopyLine,
    SelectLeft,
    SelectRight,
    SelectUp,
    SelectDown,
    SelectStart,
    SelectEnd,
    SelectAll,
    Menu,
    LineMenu,
    UseKeys,
    MessageAction,
    MenuRow,
    FocusNext,
    FocusPrevious,
    FlashJump,
    FlashAll,
    FlashSyntax,
    FlashRemote,
    CaretWordEndPrevious,
    CaretBigWordEndPrevious,
    CaretMatch,
    CaretSearchWord,
    CaretSearchWordBack,
    CaretLeft,
    CaretRight,
    CaretWordNext,
    CaretWordPrevious,
    CaretWordEnd,
    CaretBigWordNext,
    CaretBigWordPrevious,
    CaretBigWordEnd,
    CaretStart,
    CaretFirstNonblank,
    CaretEnd,
    CaretFind,
    CaretFindBack,
    CaretTill,
    CaretTillBack,
    CaretRepeatFind,
    CaretReverseFind,
    CaretPageUp,
    CaretPageDown,
    CaretScreenTop,
    CaretScreenMiddle,
    CaretScreenBottom,
    CaretParagraphNext,
    CaretParagraphPrevious,
    CaretColumn,
    ReviewUp,
    ReviewDown,
    ReviewHalfUp,
    ReviewHalfDown,
    ReviewFirst,
    ReviewLast,
    ReviewPreviousHunk,
    ReviewNextHunk,
    ReviewPreviousUnreviewed,
    ReviewNextUnreviewed,
    ReviewPreviousUnreviewedFile,
    ReviewNextUnreviewedFile,
    ReviewFileScope,
    ReviewProjection,
    ReviewGapExpand,
    ReviewGapCollapse,
    ReviewGapAll,
    ReviewPeekSource,
    ReadingWrap,
    ReadingNumbers,
    ReadingScrollLeft,
    ReadingScrollRight,
    ReadingRecenter,
    ReadingScrollUp,
    ReadingScrollDown,
    ReviewInfo,
    ReviewRound,
    ForgetLaunch,
    RoundVerdict,
    Activity,
    ActivitySelect,
    ActivityAcknowledge,
    InnerWord,
    OuterWord,
    InnerFunction,
    OuterFunction,
    InnerHunk,
    OuterHunk,
    ReviewBaseColumn,
    ReviewCurrentColumn,
    ReviewToggleFold,
    ReviewFoldAll,
    ReviewUnfoldAll,
    ReviewAcceptHunk,
    ReviewAcceptFile,
    AcceptAll,
    ShowAccepted,
    AskRevert,
    Reject,
    ExportReject,
    Undo,
    UndoReject,
    StageAccepted,
    Protect,
    Protections,
    InspectProtection,
    ProtectionSource,
    RestoreRegion,
    Unprotect,
    Quit,
    Cancel,
    Choose,
    Worktrees,
    WorkspaceTree,
    WorkspaceSessions,
    SaveWorkspace,
    ResumeWorkspace,
    WorkspaceAttach,
    WorkspaceDetach,
    WorkspaceSessionRow,
    PreviousWorktree,
    OpenFolder,
    NewWorktree,
    NewTaskWorktree,
    NewIssueWorktree,
    LinkIssue,
    WorktreeIssue,
    TrackerField,
    SendAgentTask,
    WorktreeField,
    Worktree,
    AgentConnect,
    AgentStatus,
    NewAgent,
    ChooseAgent,
    Integrations,
    AgentDisconnect,
    OpenAgentTerminal,
    Base,
    ReviewRow,
    ReviewRange,
    ReviewScroll,
    PaneWider,
    PaneNarrower,
    PaneTaller,
    PaneShorter,
    PanesReset,
    ResizeSidebar,
    ResizeContext,
    ResizeDrawer,
    FindFiles,
    SearchText,
    FindSymbols,
    FindDocumentSymbols,
    SearchTracked,
    SearchOpen,
    SearchTodos,
    PickerMove,
    PickerRow,
    PickerMark,
    PickerMarkRow,
    PickerAll,
    PickerPreview,
    PickerSplit,
    PickerPin,
    PickerQuickfix,
    PickerScope,
    PickerCase,
    PickerLiteral,
    PickerRefreshFiles,
    PickerOlderQuery,
    PickerNewerQuery,
    QuickfixNext,
    QuickfixPrevious,
    QuickfixClear,
    LanguageStart,
    LanguageStop,
    LanguageRestart,
    HierarchyCallers,
    HierarchyCallees,
    HierarchySupertypes,
    HierarchySubtypes,
    HierarchyLast,
    HierarchyRow,
    HierarchyMark,
    HierarchyQuickfix,
    HierarchySort,
    HierarchyFilter,
    HierarchyBack,
    HierarchySuper,
    HierarchySub,
    HierarchySite,
    HierarchyYank,
    HierarchyExpandAll,
    HierarchyCollapseAll,
    HierarchyContext,
    LanguageDefinition,
    LanguageDeclaration,
    LanguageTypeDefinition,
    OccurrenceNext,
    OccurrencePrevious,
    LanguageContext,
    LanguageReferences,
    LanguageImplementations,
    LanguageHover,
    DiagnosticNext,
    DiagnosticPrevious,
    RiskSummary,
    RiskDetails,
    InlineDiff,
    CursorLine,
    JumpHistory,
    SetJumpMark,
    JumpMark,
    RiskFilter,
    RiskFull,
    RiskResort,
    RiskBlast,
    RiskFoldNoise,
    MarkdownOutline,
    MarkdownPin,
    MarkdownAccept,
    MarkdownPrevious,
    MarkdownNext,
    RiskNext,
    RiskPrevious,
    MouseToggle,
    ScreenReader,
    DescribeLine,
    Directive,
    Directives,
    DirectiveResolve,
    DirectiveReattach,
    DirectiveThread,
    DirectiveKindNext,
    ReviewReopen,
    Pin,
    SwitchMode,
    OpenEditor,
    Send,
    Handoffs,
    Checks,
    CheckRow,
    Threads,
    OpenThread,
    SourceThreads,
    ThreadNew,
    ThreadFilter,
    ThreadNext,
    ThreadPrevious,
    ThreadUnreadNext,
    ThreadUnreadPrevious,
    ThreadSource,
    ThreadResolve,
    ThreadReattach,
    ThreadAnchor,
    ThreadCandidate,
    RetryMessage,
    SendPins,
    SendDirectives,
    SendReferences,
    References,
    ShowReference,
    Artifacts,
    Artifact,
    OpenSource,
    JumpBack,
    Basket,
    Unpin,
    SourceSearch,
    SourceSearchBackward,
    ClearSearchHighlight,
    SearchNext,
    SearchPrevious,
}

impl Command {
    const ALL: &[(Self, &str, &str)] = &[
        (Self::Close, "close", "Close pane or quit"),
        (Self::Help, "help", "Search actions and keys"),
        (
            Self::HelpSelect,
            "help_select",
            "Select action in contextual help",
        ),
        (Self::Prompt, "prompt", "Command prompt"),
        (Self::Visual, "visual", "Toggle Visual mode"),
        (Self::FocusMain, "focus_main", "Focus main pane"),
        (Self::FocusSidebar, "focus_sidebar", "Focus sidebar"),
        (Self::FocusContext, "focus_context", "Focus context pane"),
        (Self::FocusDrawer, "focus_drawer", "Focus drawer"),
        (Self::FocusLeft, "focus_left", "Go to the pane on the left"),
        (Self::FocusDown, "focus_down", "Go to the pane below"),
        (Self::FocusUp, "focus_up", "Go to the pane above"),
        (
            Self::FocusRight,
            "focus_right",
            "Go to the pane on the right",
        ),
        (Self::ToggleSidebar, "toggle_sidebar", "Toggle sidebar"),
        (Self::ToggleContext, "toggle_context", "Toggle context pane"),
        (Self::ToggleDrawer, "toggle_drawer", "Toggle drawer"),
        (Self::OpenContext, "context_file", "Open a file in Context"),
        (
            Self::FileListRow,
            "file_list_row",
            "Open a row of the file list",
        ),
        (
            Self::AllFiles,
            "all_files",
            "List all files or only the changed ones",
        ),
        (
            Self::FileTree,
            "file_tree",
            "Show the file list as a tree or not",
        ),
        (
            Self::AllWorktrees,
            "all_worktrees",
            "List the files of all worktrees or only of this one",
        ),
        (
            Self::SidebarFile,
            "review_file",
            "Open the selected review file",
        ),
        (
            Self::DrawerItem,
            "review_item",
            "Open an item in the review drawer",
        ),
        (Self::Zoom, "zoom", "Toggle pane zoom"),
        (Self::Compare, "compare", "Switch comparison"),
        (
            Self::HistoryCommit,
            "compare_commit",
            "Inspect a commit against a selected parent",
        ),
        (
            Self::HistoryRange,
            "compare_range",
            "Compare two immutable revisions",
        ),
        (
            Self::HistoryMergeBase,
            "compare_merge_base",
            "Compare merge base to a target revision",
        ),
        (Self::HistoryReturn, "compare_live", "Return to live review"),
        (Self::ReviewRound, "finish_review", "Finish the review"),
        (Self::JumpHistory, "jumps", "Search jump history and marks"),
        (Self::SetJumpMark, "mark", "Save named source mark"),
        (Self::JumpMark, "jump_mark", "Open named source mark"),
        (
            Self::CursorLine,
            "cursor_line",
            "Highlight the line of the cursor or not",
        ),
        (
            Self::InlineDiff,
            "intraline",
            "Toggle intra-line change emphasis",
        ),
        (
            Self::ForgetLaunch,
            "forget_launch",
            "Forget the interrupted start of an agent",
        ),
        (
            Self::RoundVerdict,
            "finish_answer",
            "Choose the answer: approve or ask for changes",
        ),
        (
            Self::HistoryRow,
            "history_row",
            "Choose a historical commit row",
        ),
        (
            Self::HistoryField,
            "history_field",
            "Choose a revision range field",
        ),
        (
            Self::HistoryParent,
            "history_parent",
            "Cycle the selected commit parent",
        ),
        (
            Self::CompareAgainst,
            "compare_against",
            "Choose what to compare with",
        ),
        (
            Self::CreateCheckpoint,
            "checkpoint",
            "Create a file checkpoint",
        ),
        (
            Self::UseCheckpoint,
            "use_checkpoint",
            "Compare with the base or a checkpoint",
        ),
        (Self::JumpForward, "jump_forward", "Jump forward"),
        (Self::Refresh, "refresh", "Refresh comparison"),
        (Self::ReloadConfig, "reload_config", "Reload configuration"),
        (Self::Themes, "themes", "Preview and choose a color scheme"),
        (Self::ThemeSelect, "theme", "Select a color scheme by ID"),
        (Self::ThemeRow, "theme_row", "Preview a color scheme row"),
        (Self::NeedsYou, "needs_you", "See which worktrees need you"),
        (
            Self::Dashboard,
            "start_page",
            "Open or close the start page",
        ),
        (
            Self::DashboardProfile,
            "start_page_profile",
            "Choose a start page",
        ),
        (
            Self::DashboardRefresh,
            "start_page_refresh",
            "Read the start page again",
        ),
        (
            Self::DashboardRow,
            "start_page_row",
            "Open a row of the start page",
        ),
        (
            Self::VisualCharacter,
            "visual_character",
            "Select characters",
        ),
        (
            Self::VisualBlock,
            "visual_block",
            "Select rectangular block",
        ),
        (
            Self::VisualSwap,
            "visual_swap",
            "Go to the other end of the selection",
        ),
        (Self::VisualYank, "visual_yank", "Yank selected text"),
        (Self::CopyLine, "copy_line", "Copy the line"),
        (Self::SelectLeft, "select_left", "Extend selection left"),
        (Self::SelectRight, "select_right", "Extend selection right"),
        (Self::SelectUp, "select_up", "Extend selection up"),
        (Self::SelectDown, "select_down", "Extend selection down"),
        (
            Self::SelectStart,
            "select_start",
            "Extend selection to line start",
        ),
        (
            Self::SelectEnd,
            "select_end",
            "Extend selection to line end",
        ),
        (
            Self::SelectAll,
            "select_all",
            "Select everything in the pane",
        ),
        (Self::Menu, "menu", "Open the menu"),
        (
            Self::UseKeys,
            "use_keys",
            "Use and remember classic or vim keys",
        ),
        (Self::LineMenu, "line_menu", "Show actions for this line"),
        (
            Self::MessageAction,
            "message_action",
            "Press the button in the message line",
        ),
        (Self::MenuRow, "menu_row", "Choose a menu row"),
        (Self::FocusNext, "focus_next", "Focus the next pane"),
        (
            Self::FocusPrevious,
            "focus_previous",
            "Focus the previous pane",
        ),
        (Self::FlashJump, "flash_jump", "Flash jump in focused pane"),
        (Self::FlashAll, "flash_all", "Flash jump in visible panes"),
        (Self::FlashSyntax, "flash_syntax", "Flash syntax jump"),
        (Self::FlashRemote, "flash_remote", "Flash remote jump"),
        (
            Self::CaretWordEndPrevious,
            "caret_word_end_previous",
            "Previous word end",
        ),
        (
            Self::CaretBigWordEndPrevious,
            "caret_big_word_end_previous",
            "Previous WORD end",
        ),
        (Self::CaretMatch, "caret_match", "Matching delimiter"),
        (
            Self::CaretSearchWord,
            "caret_search_word",
            "Search word forward",
        ),
        (
            Self::CaretSearchWordBack,
            "caret_search_word_back",
            "Search word backward",
        ),
        (Self::CaretLeft, "caret_left", "Move caret left"),
        (Self::CaretRight, "caret_right", "Move caret right"),
        (Self::CaretWordNext, "caret_word_next", "Next word"),
        (
            Self::CaretWordPrevious,
            "caret_word_previous",
            "Previous word",
        ),
        (Self::CaretWordEnd, "caret_word_end", "End of word"),
        (Self::CaretBigWordNext, "caret_big_word_next", "Next WORD"),
        (
            Self::CaretBigWordPrevious,
            "caret_big_word_previous",
            "Previous WORD",
        ),
        (Self::CaretBigWordEnd, "caret_big_word_end", "End of WORD"),
        (Self::CaretStart, "caret_start", "Start of line"),
        (
            Self::CaretFirstNonblank,
            "caret_first_nonblank",
            "First nonblank character",
        ),
        (Self::CaretEnd, "caret_end", "End of line"),
        (Self::CaretFind, "caret_find", "Find character forward"),
        (
            Self::CaretFindBack,
            "caret_find_back",
            "Find character backward",
        ),
        (Self::CaretTill, "caret_till", "Move before character"),
        (
            Self::CaretTillBack,
            "caret_till_back",
            "Move after character",
        ),
        (
            Self::CaretRepeatFind,
            "caret_repeat_find",
            "Repeat character motion",
        ),
        (
            Self::CaretReverseFind,
            "caret_reverse_find",
            "Reverse character motion",
        ),
        (Self::CaretPageUp, "caret_page_up", "Previous page"),
        (Self::CaretPageDown, "caret_page_down", "Next page"),
        (Self::CaretScreenTop, "caret_screen_top", "Top visible row"),
        (
            Self::CaretScreenMiddle,
            "caret_screen_middle",
            "Middle visible row",
        ),
        (
            Self::CaretScreenBottom,
            "caret_screen_bottom",
            "Bottom visible row",
        ),
        (
            Self::CaretParagraphNext,
            "caret_paragraph_next",
            "Next paragraph",
        ),
        (
            Self::CaretParagraphPrevious,
            "caret_paragraph_previous",
            "Previous paragraph",
        ),
        (Self::CaretColumn, "caret_column", "Go to column"),
        (Self::ReviewUp, "review_up", "Move up a review row"),
        (Self::ReviewDown, "review_down", "Move down a review row"),
        (Self::InnerWord, "inner_word", "Select inner word"),
        (
            Self::OuterWord,
            "outer_word",
            "Select word with surrounding whitespace",
        ),
        (
            Self::InnerFunction,
            "inner_function",
            "Select the function or section body",
        ),
        (
            Self::OuterFunction,
            "outer_function",
            "Select the function or section",
        ),
        (Self::InnerHunk, "inner_change", "Select the changed lines"),
        (
            Self::OuterHunk,
            "outer_change",
            "Select the change with the lines around it",
        ),
        (
            Self::ReviewProjection,
            "side_by_side",
            "Show the versions side by side or not",
        ),
        (Self::ReadingWrap, "reading_wrap", "Toggle source soft wrap"),
        (
            Self::ReadingNumbers,
            "reading_numbers",
            "Toggle relative line numbers",
        ),
        (
            Self::ReadingScrollLeft,
            "reading_scroll_left",
            "Scroll source left",
        ),
        (
            Self::ReadingScrollRight,
            "reading_scroll_right",
            "Scroll source right",
        ),
        (
            Self::ReadingRecenter,
            "reading_recenter",
            "Put the current line in the middle",
        ),
        (
            Self::ReadingScrollUp,
            "reading_scroll_up",
            "Scroll the source up",
        ),
        (
            Self::ReadingScrollDown,
            "reading_scroll_down",
            "Scroll the source down",
        ),
        (
            Self::ReviewGapExpand,
            "review_gap_expand",
            "Expand nearby unchanged source",
        ),
        (
            Self::ReviewGapCollapse,
            "review_gap_collapse",
            "Collapse expanded source",
        ),
        (
            Self::ReviewGapAll,
            "review_gap_all",
            "Reveal all source in this gap",
        ),
        (
            Self::ReviewPeekSource,
            "review_source",
            "Inspect full source at review position",
        ),
        (Self::ReviewInfo, "comparison", "Show what is compared"),
        (Self::Activity, "messages", "Messages"),
        (Self::ActivitySelect, "message_row", "Choose a message"),
        (
            Self::ActivityAcknowledge,
            "message_remove",
            "Remove the message",
        ),
        (
            Self::ReviewBaseColumn,
            "review_base_column",
            "Select the historical column",
        ),
        (
            Self::ReviewCurrentColumn,
            "review_current_column",
            "Select the current column",
        ),
        (Self::ReviewHalfUp, "review_half_up", "Move up half a page"),
        (
            Self::ReviewHalfDown,
            "review_half_down",
            "Move down half a page",
        ),
        (Self::ReviewFirst, "review_first", "Go to first review row"),
        (Self::ReviewLast, "review_last", "Go to last review row"),
        (
            Self::ReviewPreviousHunk,
            "review_previous_change",
            "Previous change",
        ),
        (Self::ReviewNextHunk, "review_next_change", "Next change"),
        (
            Self::ReviewPreviousUnreviewed,
            "review_previous_unreviewed",
            "Previous unreviewed change",
        ),
        (
            Self::ReviewPreviousUnreviewedFile,
            "review_previous_unreviewed_file",
            "Previous unreviewed file",
        ),
        (
            Self::ReviewNextUnreviewedFile,
            "review_next_unreviewed_file",
            "Next unreviewed file",
        ),
        (
            Self::ReviewNextUnreviewed,
            "review_next_unreviewed",
            "Next unreviewed change",
        ),
        (
            Self::ReviewFileScope,
            "review_file_scope",
            "Toggle current-file scope",
        ),
        (
            Self::ReviewToggleFold,
            "review_toggle_fold",
            "Toggle current fold",
        ),
        (Self::ReviewFoldAll, "review_fold_all", "Fold all changes"),
        (
            Self::ReviewUnfoldAll,
            "review_unfold_all",
            "Unfold all changes",
        ),
        (
            Self::ReviewAcceptHunk,
            "review_accept_change",
            "Accept the change",
        ),
        (
            Self::ReviewAcceptFile,
            "review_accept_file",
            "Accept the file",
        ),
        (
            Self::AcceptAll,
            "accept_all",
            "Accept all changes after a question",
        ),
        (
            Self::ShowAccepted,
            "show_accepted",
            "Show or hide accepted changes",
        ),
        (Self::Quit, "quit", "Quit"),
        (Self::Cancel, "cancel", "Cancel innermost interaction"),
        (Self::Choose, "choose", "Open selected worktree"),
        (Self::Worktrees, "worktrees", "Find a worktree"),
        (
            Self::WorkspaceTree,
            "layout",
            "Show the worktrees of this layout",
        ),
        (Self::WorkspaceSessions, "layouts", "Choose a saved layout"),
        (Self::SaveWorkspace, "save_layout", "Save the layout"),
        (Self::ResumeWorkspace, "open_layout", "Open a saved layout"),
        (
            Self::WorkspaceAttach,
            "layout_add",
            "Open a worktree and add it to the layout",
        ),
        (
            Self::WorkspaceDetach,
            "layout_remove",
            "Remove the worktree from the layout",
        ),
        (
            Self::WorkspaceSessionRow,
            "layout_row",
            "Choose a row of the layout",
        ),
        (
            Self::PreviousWorktree,
            "previous_worktree",
            "Switch to the previous worktree",
        ),
        (
            Self::OpenFolder,
            "open_folder",
            "Open a folder for filesystem review",
        ),
        (Self::NewWorktree, "new_worktree", "New worktree"),
        (
            Self::NewIssueWorktree,
            "new_issue_worktree",
            "New worktree from issue",
        ),
        (Self::LinkIssue, "link_issue", "Link issue to this worktree"),
        (
            Self::WorktreeIssue,
            "worktree_issue",
            "Open linked worktree issue",
        ),
        (
            Self::TrackerField,
            "tracker_field",
            "Select an issue search field",
        ),
        (
            Self::NewTaskWorktree,
            "new_task_worktree",
            "New worktree with a task",
        ),
        (
            Self::SendAgentTask,
            "send_agent_task",
            "Give the agent a task",
        ),
        (
            Self::WorktreeField,
            "worktree_field",
            "Select worktree form field",
        ),
        (Self::Worktree, "worktree", "Switch worktree"),
        (
            Self::AgentConnect,
            "agent_connect",
            "Connect or change agent",
        ),
        (Self::AgentStatus, "agent_status", "Show the agent"),
        (
            Self::NewAgent,
            "new_agent",
            "Start an agent in this worktree",
        ),
        (
            Self::ChooseAgent,
            "choose_agent",
            "Preview a listed agent and model",
        ),
        (Self::Integrations, "agent_setup", "Show the agent setup"),
        (
            Self::ThreadAnchor,
            "thread_place",
            "Show where a thread belongs",
        ),
        (
            Self::ThreadCandidate,
            "thread_next_place",
            "Show the next possible place",
        ),
        (
            Self::OpenAgentTerminal,
            "open_agent_terminal",
            "Open agent terminal",
        ),
        (
            Self::AgentDisconnect,
            "agent_disconnect",
            "Disconnect worktree agent",
        ),
        (Self::Base, "base", "Select comparison base"),
        (Self::ReviewRow, "review_row", "Select a review row"),
        (
            Self::ReviewRange,
            "review_range",
            "Select a source line range",
        ),
        (Self::ReviewScroll, "review_scroll", "Scroll the review"),
        (
            Self::PaneWider,
            "pane_wider",
            "Make the pane or column wider",
        ),
        (
            Self::PaneNarrower,
            "pane_narrower",
            "Make the pane or column narrower",
        ),
        (Self::PaneTaller, "pane_taller", "Make the pane taller"),
        (Self::PaneShorter, "pane_shorter", "Make the pane shorter"),
        (
            Self::PanesReset,
            "panes_reset",
            "Reset the sizes of all panes",
        ),
        (Self::ResizeSidebar, "resize_sidebar", "Set sidebar width"),
        (Self::ResizeContext, "resize_context", "Set context width"),
        (Self::ResizeDrawer, "resize_drawer", "Set drawer height"),
        (
            Self::PickerMove,
            "picker_move",
            "Move within picker results",
        ),
        (Self::PickerRow, "picker_row", "Select a picker result"),
        (Self::PickerMark, "picker_mark", "Mark or unmark a result"),
        (
            Self::PickerMarkRow,
            "picker_mark_row",
            "Mark or unmark a result by row",
        ),
        (
            Self::PickerAll,
            "picker_all",
            "Toggle all received result marks",
        ),
        (
            Self::PickerPreview,
            "picker_preview",
            "Toggle picker preview",
        ),
        (
            Self::PickerSplit,
            "picker_split",
            "Open selected source in Context",
        ),
        (
            Self::PickerPin,
            "picker_pin",
            "Pin marked or selected source",
        ),
        (
            Self::PickerQuickfix,
            "picker_quickfix",
            "Create Quickfix from marked or received results",
        ),
        (Self::PickerScope, "picker_scope", "Cycle text search scope"),
        (
            Self::PickerCase,
            "picker_case",
            "Toggle text search case sensitivity",
        ),
        (
            Self::PickerLiteral,
            "picker_literal",
            "Toggle literal or regex text search",
        ),
        (
            Self::PickerOlderQuery,
            "picker_older_query",
            "Recall an older query",
        ),
        (
            Self::PickerNewerQuery,
            "picker_newer_query",
            "Recall a newer query",
        ),
        (
            Self::PickerRefreshFiles,
            "picker_refresh_files",
            "Refresh the live file catalog",
        ),
        (Self::FindFiles, "find_files", "Find files"),
        (Self::SearchText, "search_text", "Search text"),
        (Self::FindSymbols, "find_symbols", "Find workspace symbols"),
        (
            Self::FindDocumentSymbols,
            "find_document_symbols",
            "Find symbols in focused source",
        ),
        (
            Self::SearchTracked,
            "search_tracked",
            "Search tracked files",
        ),
        (Self::SearchOpen, "search_open", "Search open sources"),
        (Self::SearchTodos, "search_todos", "Search TODO markers"),
        (Self::QuickfixNext, "quickfix_next", "Next Quickfix result"),
        (
            Self::QuickfixPrevious,
            "quickfix_previous",
            "Previous Quickfix result",
        ),
        (
            Self::QuickfixClear,
            "quickfix_clear",
            "Clear Quickfix results",
        ),
        (Self::LanguageStart, "lsp_start", "Start a language server"),
        (Self::LanguageStop, "lsp_stop", "Stop language servers"),
        (
            Self::LanguageRestart,
            "lsp_restart",
            "Start or restart the language server",
        ),
        (
            Self::HierarchyCallers,
            "hierarchy_callers",
            "Call hierarchy: callers",
        ),
        (
            Self::HierarchyCallees,
            "hierarchy_callees",
            "Call hierarchy: callees",
        ),
        (
            Self::HierarchySupertypes,
            "hierarchy_supertypes",
            "Type hierarchy: supertypes",
        ),
        (
            Self::HierarchySubtypes,
            "hierarchy_subtypes",
            "Type hierarchy: subtypes",
        ),
        (
            Self::HierarchyLast,
            "hierarchy_last",
            "Reopen last hierarchy",
        ),
        (Self::HierarchyRow, "hierarchy_row", "Select hierarchy row"),
        (Self::HierarchyMark, "hierarchy_mark", "Mark hierarchy node"),
        (
            Self::HierarchyQuickfix,
            "hierarchy_quickfix",
            "Send hierarchy selection to Quickfix",
        ),
        (
            Self::HierarchySort,
            "hierarchy_sort",
            "Cycle hierarchy sort order",
        ),
        (
            Self::HierarchyFilter,
            "hierarchy_filter",
            "Filter hierarchy",
        ),
        (
            Self::HierarchyBack,
            "hierarchy_back",
            "Back to previous hierarchy root",
        ),
        (
            Self::HierarchySuper,
            "hierarchy_super",
            "Explore callers or supertypes",
        ),
        (
            Self::HierarchySub,
            "hierarchy_sub",
            "Explore callees or subtypes",
        ),
        (
            Self::HierarchySite,
            "hierarchy_site",
            "Cycle definition and call sites",
        ),
        (
            Self::HierarchyYank,
            "hierarchy_yank",
            "Copy hierarchy source position",
        ),
        (
            Self::HierarchyExpandAll,
            "hierarchy_expand_all",
            "Expand hierarchy within limits",
        ),
        (
            Self::HierarchyCollapseAll,
            "hierarchy_collapse_all",
            "Collapse hierarchy",
        ),
        (
            Self::HierarchyContext,
            "hierarchy_context",
            "Open hierarchy source in Context",
        ),
        (
            Self::LanguageDefinition,
            "lsp_definition",
            "Go to definition",
        ),
        (
            Self::LanguageContext,
            "lsp_context",
            "Open definition in Context",
        ),
        (
            Self::LanguageReferences,
            "lsp_references",
            "Find references",
        ),
        (
            Self::LanguageImplementations,
            "lsp_implementations",
            "Find implementations",
        ),
        (
            Self::LanguageDeclaration,
            "lsp_declaration",
            "Go to declaration",
        ),
        (
            Self::LanguageTypeDefinition,
            "lsp_type_definition",
            "Go to type definition",
        ),
        (
            Self::OccurrenceNext,
            "occurrence_next",
            "Next symbol occurrence",
        ),
        (
            Self::OccurrencePrevious,
            "occurrence_previous",
            "Previous symbol occurrence",
        ),
        (Self::LanguageHover, "lsp_hover", "Show symbol information"),
        (Self::DiagnosticNext, "diagnostic_next", "Next diagnostic"),
        (
            Self::DiagnosticPrevious,
            "diagnostic_previous",
            "Previous diagnostic",
        ),
        (Self::RiskSummary, "risk_summary", "Findings"),
        (Self::RiskDetails, "risk_details", "Findings at the cursor"),
        (
            Self::RiskFilter,
            "risk_filter",
            "Show only findings and open comments",
        ),
        (Self::RiskFull, "review_all", "Show all changes"),
        (
            Self::RiskResort,
            "risk_resort",
            "Sort files by their findings",
        ),
        (
            Self::RiskBlast,
            "blast_radius",
            "Count the uses of the changed symbol",
        ),
        (
            Self::RiskFoldNoise,
            "fold_review_noise",
            "Fold generated and whitespace hints",
        ),
        (Self::RiskNext, "risk_next", "Next finding"),
        (Self::RiskPrevious, "risk_previous", "Previous finding"),
        (Self::MarkdownOutline, "outline", "Open Markdown outline"),
        (Self::MarkdownPin, "pin_section", "Pin the Markdown section"),
        (
            Self::MarkdownAccept,
            "accept_section",
            "Preview acceptance for a Markdown section",
        ),
        (
            Self::MarkdownPrevious,
            "heading_previous",
            "Previous Markdown heading",
        ),
        (Self::MarkdownNext, "heading_next", "Next Markdown heading"),
        (
            Self::MouseToggle,
            "mouse_toggle",
            "Toggle terminal mouse capture",
        ),
        (
            Self::ScreenReader,
            "screen_reader",
            "Screen reader mode on or off",
        ),
        (
            Self::DescribeLine,
            "describe_line",
            "Describe this line in words",
        ),
        (
            Self::Directive,
            "comment",
            "Comment on the line or selection",
        ),
        (Self::Directives, "comments", "Show the comments"),
        (
            Self::DirectiveResolve,
            "comment_done",
            "Mark a comment as done or open",
        ),
        (
            Self::DirectiveReattach,
            "comment_move",
            "Move a comment to other lines",
        ),
        (
            Self::DirectiveThread,
            "comment_history",
            "Show the history of a comment",
        ),
        (
            Self::DirectiveKindNext,
            "comment_kind_next",
            "Change the kind of comment",
        ),
        (
            Self::ReviewReopen,
            "review_reopen",
            "Reopen the selected review decision",
        ),
        (Self::Pin, "pin", "Pin or unpin the section"),
        (
            Self::SwitchMode,
            "switch_mode",
            "Switch between the review and whole files",
        ),
        (
            Self::OpenEditor,
            "open_editor",
            "Open selected source in editor",
        ),
        (Self::Send, "send", "Send the review"),
        (Self::Handoffs, "sent_reviews", "Show the sent reviews"),
        (Self::References, "references", "Show the links"),
        (Self::Artifacts, "artifacts", "Files in this thread"),
        (Self::Artifact, "artifact", "Show a file of a thread"),
        (Self::ShowReference, "show_reference", "Choose a link"),
        (
            Self::SendReferences,
            "send_references",
            "Send the links or not",
        ),
        (Self::Checks, "checks", "Show checks for an exact revision"),
        (Self::CheckRow, "check_row", "Choose a check row"),
        (Self::Threads, "threads", "Open worktree threads"),
        (Self::OpenThread, "thread", "Open a thread"),
        (
            Self::SourceThreads,
            "source_threads",
            "Threads at the source caret",
        ),
        (Self::ThreadNew, "thread_new", "Comment on this line"),
        (
            Self::ThreadFilter,
            "thread_filter",
            "Cycle the thread list filter",
        ),
        (Self::ThreadNext, "thread_next", "Jump to next open thread"),
        (
            Self::ThreadPrevious,
            "thread_previous",
            "Jump to previous open thread",
        ),
        (
            Self::ThreadUnreadNext,
            "thread_unread_next",
            "Jump to next unread thread",
        ),
        (
            Self::ThreadUnreadPrevious,
            "thread_unread_previous",
            "Jump to previous unread thread",
        ),
        (
            Self::ThreadSource,
            "thread_source",
            "Show the selected thread source",
        ),
        (
            Self::ThreadResolve,
            "thread_done",
            "Mark the thread as done or open",
        ),
        (
            Self::ThreadReattach,
            "thread_move",
            "Move the thread to the selected lines",
        ),
        (
            Self::RetryMessage,
            "retry_message",
            "Check or retry a queued message",
        ),
        (
            Self::SendPins,
            "send_pins",
            "Send the pinned sections or not",
        ),
        (
            Self::SendDirectives,
            "send_comments",
            "Send the comments or not",
        ),
        (Self::OpenSource, "open", "Open repository source"),
        (Self::JumpBack, "jump_back", "Jump back"),
        (Self::Basket, "pinned", "Pinned sections"),
        (Self::Unpin, "unpin", "Unpin the selected section"),
        (
            Self::AskRevert,
            "ask_revert",
            "Ask the agent to revert this change",
        ),
        (
            Self::Reject,
            "reject",
            "Show reverse patch for the selected change",
        ),
        (
            Self::ExportReject,
            "reject_patch",
            "Export preview to a new patch file",
        ),
        (Self::Undo, "undo", "Undo the last accept, done or removal"),
        (
            Self::UndoReject,
            "undo_reject",
            "Show changes that can be restored",
        ),
        (
            Self::StageAccepted,
            "stage_accepted",
            "Stage the accepted change",
        ),
        (
            Self::Protect,
            "protect",
            "Protect the selected current source",
        ),
        (Self::Protections, "protections", "Show the protected code"),
        (
            Self::InspectProtection,
            "protection",
            "Show observed and protected text",
        ),
        (
            Self::ProtectionSource,
            "protection_source",
            "Open protected source",
        ),
        (
            Self::RestoreRegion,
            "restore_region",
            "Bring the protected text back",
        ),
        (Self::Unprotect, "unprotect", "Remove a protection"),
        (
            Self::SourceSearch,
            "source_search",
            "Search the current source file",
        ),
        (
            Self::SourceSearchBackward,
            "source_search_backward",
            "Find backwards in source",
        ),
        (
            Self::ClearSearchHighlight,
            "nohlsearch",
            "Clear source search highlighting",
        ),
        (Self::SearchNext, "search_next", "Next source match"),
        (
            Self::SearchPrevious,
            "search_previous",
            "Previous source match",
        ),
    ];

    pub(crate) fn parse(name: &str) -> Result<Self> {
        let name = match name {
            "q" => "quit",
            "reload" => "reload_config",
            other => other,
        };
        Self::ALL
            .iter()
            .find(|(_, id, _)| *id == name)
            .map(|(command, _, _)| *command)
            .ok_or_else(|| anyhow::anyhow!("unknown command {name:?}"))
    }

    pub(crate) fn all() -> impl Iterator<Item = Self> {
        Self::ALL.iter().map(|(command, _, _)| *command)
    }

    pub fn name(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(command, _, _)| *command == self)
            .expect("listed command")
            .1
    }

    pub(crate) fn label(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(command, _, _)| *command == self)
            .expect("listed command")
            .2
    }
}

/// Which keys the interface adds to the common ones.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum KeySet {
    /// The usual Ctrl and function keys. Letters only act, they never move.
    Classic,
    /// Motions, text objects and other keys known from Vim.
    #[default]
    Vim,
}

impl KeySet {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Vim => "vim",
        }
    }
}

impl std::str::FromStr for KeySet {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        match value {
            "classic" => Ok(Self::Classic),
            "vim" => Ok(Self::Vim),
            other => bail!("unknown key set {other:?}; use classic or vim"),
        }
    }
}

/// Keys of both sets.
const COMMON: &[(&str, Command)] = &[
    ("!", Command::MessageAction),
    ("?", Command::Help),
    ("F1", Command::Help),
    (":", Command::Prompt),
    ("/", Command::SourceSearch),
    ("Enter", Command::Choose),
    ("Up", Command::ReviewUp),
    ("Down", Command::ReviewDown),
    ("Left", Command::CaretLeft),
    ("Right", Command::CaretRight),
    ("Home", Command::CaretStart),
    ("End", Command::CaretEnd),
    ("PageUp", Command::CaretPageUp),
    ("PageDown", Command::CaretPageDown),
    ("Ctrl-Home", Command::ReviewFirst),
    ("Ctrl-End", Command::ReviewLast),
    ("Shift-Left", Command::SelectLeft),
    ("Shift-Right", Command::SelectRight),
    ("Shift-Up", Command::SelectUp),
    ("Shift-Down", Command::SelectDown),
    ("Shift-Home", Command::SelectStart),
    ("Shift-End", Command::SelectEnd),
    // Words: Ctrl with arrows on Linux and Windows, Option with arrows on
    // macOS, which some terminals send as Alt-b and Alt-f. All of them work
    // everywhere, because over SSH the keyboard belongs to another system.
    ("Ctrl-Left", Command::CaretWordPrevious),
    ("Ctrl-Right", Command::CaretWordNext),
    ("Alt-Left", Command::CaretWordPrevious),
    ("Alt-Right", Command::CaretWordNext),
    ("Alt-b", Command::CaretWordPrevious),
    ("Alt-f", Command::CaretWordNext),
    ("Tab", Command::FocusNext),
    ("Shift-Tab", Command::FocusPrevious),
    ("c", Command::Directive),
    ("a", Command::ReviewAcceptHunk),
    ("A", Command::ReviewAcceptFile),
    ("x", Command::AskRevert),
    ("S", Command::Send),
    ("r", Command::Refresh),
    ("u", Command::Undo),
];

/// One entry of the menu that Leader opens.
pub(crate) struct MenuEntry {
    pub section: &'static str,
    pub key: &'static str,
    pub command: Command,
    pub label: &'static str,
}

const fn entry(
    section: &'static str,
    key: &'static str,
    command: Command,
    label: &'static str,
) -> MenuEntry {
    MenuEntry {
        section,
        key,
        command,
        label,
    }
}

/// The menu in display order. Accepting a change and sending are left out so that
/// typing ahead cannot trigger them. Accepting everything asks first.
pub(crate) const MENU: &[MenuEntry] = &[
    entry("Go to", "f", Command::FindFiles, "Files…"),
    entry("Go to", "/", Command::SearchText, "Text…"),
    entry("Go to", "s", Command::FindSymbols, "Symbols…"),
    entry("Go to", "t", Command::Threads, "Threads…"),
    entry("Go to", "v", Command::Worktrees, "Worktrees…"),
    entry("Go to", "n", Command::NeedsYou, "Needs you…"),
    entry("Review", "j", Command::ReviewNextHunk, "Next change"),
    entry(
        "Review",
        "k",
        Command::ReviewPreviousHunk,
        "Previous change",
    ),
    entry(
        "Review",
        "u",
        Command::ReviewNextUnreviewedFile,
        "Unreviewed file",
    ),
    entry("Review", "d", Command::CompareAgainst, "Compare with…"),
    entry("Review", "l", Command::Visual, "Select lines"),
    entry("Review", "a", Command::ShowAccepted, "Show accepted"),
    entry("Review", "A", Command::AcceptAll, "Accept all…"),
    entry("Review", "w", Command::ReviewRound, "Finish review…"),
    entry("Code", "D", Command::LanguageDefinition, "Definition"),
    entry("Code", "R", Command::LanguageReferences, "References…"),
    entry(
        "Code",
        "I",
        Command::LanguageImplementations,
        "Implementations…",
    ),
    entry("Code", "K", Command::LanguageHover, "Symbol info…"),
    entry("Code", "Y", Command::LanguageTypeDefinition, "Type"),
    entry("Code", "O", Command::FindDocumentSymbols, "File symbols…"),
    entry("Code", "C", Command::HierarchyCallers, "Callers…"),
    entry("Code", "L", Command::LanguageRestart, "(Re)start server"),
    entry("Code", "X", Command::LanguageStop, "Stop servers"),
    entry("Look at", "x", Command::SwitchMode, "Whole files"),
    entry("Look at", "b", Command::ReviewProjection, "Side by side"),
    entry("Look at", "e", Command::ToggleSidebar, "File list"),
    entry("Look at", "E", Command::AllFiles, "All files"),
    entry("Look at", "T", Command::FileTree, "Files as a tree"),
    entry("Look at", "V", Command::AllWorktrees, "All worktrees"),
    entry("Look at", "p", Command::Basket, "Pinned…"),
    entry("Look at", "i", Command::RiskSummary, "Findings…"),
    entry("Look at", "h", Command::Handoffs, "Sent reviews…"),
    entry("Agent and app", "g", Command::AgentStatus, "Agent…"),
    entry("Agent and app", "m", Command::Activity, "Messages…"),
    entry(
        "Agent and app",
        "o",
        Command::MouseToggle,
        "Mouse on or off",
    ),
    entry("Agent and app", ",", Command::Themes, "Color scheme…"),
    entry("Agent and app", "?", Command::Help, "All actions…"),
    entry("Agent and app", "q", Command::Quit, "Quit"),
];

/// Menu entries of the Vim set only.
const VIM_MENU: &[MenuEntry] = &[entry("Go to", "Space", Command::FlashJump, "Jump")];

/// Every menu entry in display order, whichever key set it belongs to.
pub(crate) fn menu_entries() -> impl Iterator<Item = &'static MenuEntry> {
    VIM_MENU.iter().chain(MENU)
}

const CLASSIC: &[(&str, Command)] = &[
    ("Ctrl-a", Command::SelectAll),
    ("Ctrl-z", Command::Undo),
    ("Ctrl-f", Command::SourceSearch),
    ("Ctrl-p", Command::FindFiles),
    ("F3", Command::SearchNext),
    ("Shift-F3", Command::SearchPrevious),
    ("Ctrl-g", Command::SearchNext),
    ("F7", Command::ReviewNextHunk),
    ("Shift-F7", Command::ReviewPreviousHunk),
    ("Alt-Down", Command::ReviewNextHunk),
    ("Alt-Up", Command::ReviewPreviousHunk),
    ("Backspace", Command::JumpBack),
    ("F8", Command::PaneWider),
    ("Shift-F8", Command::PaneNarrower),
    ("F9", Command::PaneTaller),
    ("Shift-F9", Command::PaneShorter),
    ("Ctrl-F8", Command::PanesReset),
    ("F5", Command::Refresh),
    ("F12", Command::LanguageDefinition),
    ("Shift-F12", Command::LanguageReferences),
    ("Ctrl-F12", Command::LanguageImplementations),
    ("Alt-F12", Command::LanguageHover),
    ("Ctrl-q", Command::Quit),
];

const VIM: &[(&str, Command)] = &[
    ("q", Command::Close),
    ("h", Command::CaretLeft),
    ("j", Command::ReviewDown),
    ("k", Command::ReviewUp),
    ("l", Command::CaretRight),
    ("w", Command::CaretWordNext),
    ("b", Command::CaretWordPrevious),
    ("e", Command::CaretWordEnd),
    ("W", Command::CaretBigWordNext),
    ("B", Command::CaretBigWordPrevious),
    ("E", Command::CaretBigWordEnd),
    ("g e", Command::CaretWordEndPrevious),
    ("g E", Command::CaretBigWordEndPrevious),
    ("0", Command::CaretStart),
    ("^", Command::CaretFirstNonblank),
    ("$", Command::CaretEnd),
    ("|", Command::CaretColumn),
    ("f", Command::CaretFind),
    ("F", Command::CaretFindBack),
    ("t", Command::CaretTill),
    ("T", Command::CaretTillBack),
    (";", Command::CaretRepeatFind),
    (",", Command::CaretReverseFind),
    ("}", Command::CaretParagraphNext),
    ("{", Command::CaretParagraphPrevious),
    ("g g", Command::ReviewFirst),
    ("G", Command::ReviewLast),
    ("H", Command::CaretScreenTop),
    ("M", Command::CaretScreenMiddle),
    ("L", Command::CaretScreenBottom),
    ("%", Command::CaretMatch),
    ("*", Command::CaretSearchWord),
    ("#", Command::CaretSearchWordBack),
    ("n", Command::SearchNext),
    ("N", Command::SearchPrevious),
    ("g /", Command::SourceSearchBackward),
    ("s", Command::FlashJump),
    ("v", Command::VisualCharacter),
    ("V", Command::Visual),
    ("Ctrl-v", Command::VisualBlock),
    // Terminals on Windows paste with Ctrl-v.
    ("Ctrl-q", Command::VisualBlock),
    ("o", Command::VisualSwap),
    ("y", Command::VisualYank),
    ("y y", Command::CopyLine),
    ("i w", Command::InnerWord),
    ("a w", Command::OuterWord),
    ("i f", Command::InnerFunction),
    ("a f", Command::OuterFunction),
    ("i h", Command::InnerHunk),
    ("a h", Command::OuterHunk),
    ("[ c", Command::ReviewPreviousHunk),
    ("] c", Command::ReviewNextHunk),
    ("[ u", Command::ReviewPreviousUnreviewed),
    ("] u", Command::ReviewNextUnreviewed),
    ("[ f", Command::ReviewPreviousUnreviewedFile),
    ("] f", Command::ReviewNextUnreviewedFile),
    ("[ t", Command::ThreadPrevious),
    ("] t", Command::ThreadNext),
    ("[ T", Command::ThreadUnreadPrevious),
    ("] T", Command::ThreadUnreadNext),
    ("[ d", Command::DiagnosticPrevious),
    ("] d", Command::DiagnosticNext),
    ("[ q", Command::QuickfixPrevious),
    ("] q", Command::QuickfixNext),
    ("[ r", Command::RiskPrevious),
    ("] r", Command::RiskNext),
    ("[ m", Command::MarkdownPrevious),
    ("] m", Command::MarkdownNext),
    ("[ w", Command::OccurrencePrevious),
    ("] w", Command::OccurrenceNext),
    ("g d", Command::LanguageDefinition),
    ("g D", Command::LanguageContext),
    ("g r", Command::LanguageReferences),
    ("g i", Command::LanguageImplementations),
    ("g y", Command::LanguageTypeDefinition),
    ("g O", Command::FindDocumentSymbols),
    ("K", Command::LanguageHover),
    ("g c", Command::SourceThreads),
    ("g h", Command::ReviewBaseColumn),
    ("g l", Command::ReviewCurrentColumn),
    ("Ctrl-o", Command::JumpBack),
    ("Ctrl-i", Command::JumpForward),
    ("g b", Command::JumpBack),
    ("g B", Command::JumpForward),
    ("Ctrl-u", Command::ReviewHalfUp),
    ("Ctrl-d", Command::ReviewHalfDown),
    ("Ctrl-b", Command::CaretPageUp),
    ("Ctrl-f", Command::CaretPageDown),
    ("Ctrl-y", Command::ReadingScrollUp),
    ("Ctrl-e", Command::ReadingScrollDown),
    ("z w", Command::ReadingWrap),
    ("z n", Command::ReadingNumbers),
    ("z h", Command::ReadingScrollLeft),
    ("z l", Command::ReadingScrollRight),
    ("z z", Command::ReadingRecenter),
    ("z o", Command::ReviewGapExpand),
    ("z c", Command::ReviewGapCollapse),
    ("z O", Command::ReviewGapAll),
    ("z a", Command::ReviewToggleFold),
    ("z m", Command::ReviewFoldAll),
    ("z R", Command::ReviewUnfoldAll),
    ("z C", Command::HierarchyCollapseAll),
    ("Ctrl-h", Command::FocusLeft),
    ("Ctrl-j", Command::FocusDown),
    ("Ctrl-k", Command::FocusUp),
    ("Ctrl-l", Command::FocusRight),
    ("Ctrl-w h", Command::FocusLeft),
    ("Ctrl-w j", Command::FocusDown),
    ("Ctrl-w k", Command::FocusUp),
    ("Ctrl-w l", Command::FocusRight),
    ("Ctrl-w Left", Command::FocusLeft),
    ("Ctrl-w Down", Command::FocusDown),
    ("Ctrl-w Up", Command::FocusUp),
    ("Ctrl-w Right", Command::FocusRight),
    ("Ctrl-w w", Command::FocusNext),
    ("Ctrl-w W", Command::FocusPrevious),
    ("Ctrl-w v", Command::ToggleContext),
    ("Ctrl-w s", Command::ToggleDrawer),
    ("Ctrl-w z", Command::Zoom),
    ("Ctrl-w >", Command::PaneWider),
    ("Ctrl-w <", Command::PaneNarrower),
    ("Ctrl-w +", Command::PaneTaller),
    ("Ctrl-w -", Command::PaneShorter),
    ("Ctrl-w =", Command::PanesReset),
];

/// Keys that belong to windows not yet redesigned. This list only shrinks.
const WINDOWS: &[(&str, Command)] = &[
    ("d", Command::WorkspaceDetach),
    ("p", Command::Pin),
    ("Alt-a", Command::ReviewReopen),
    ("Alt-d", Command::SendDirectives),
    ("Alt-e", Command::SendReferences),
    ("Alt-h", Command::DirectiveThread),
    ("Alt-k", Command::DirectiveKindNext),
    ("Alt-o", Command::Artifacts),
    ("Alt-p", Command::SendPins),
    ("Alt-r", Command::DirectiveResolve),
    ("Alt-s", Command::StageAccepted),
    ("Alt-t", Command::DirectiveReattach),
    ("Alt-x", Command::AgentDisconnect),
    ("Alt-z", Command::ActivityAcknowledge),
    ("Ctrl-r", Command::RestoreRegion),
    ("Ctrl-x", Command::Unprotect),
];

/// Every default binding of a key set.
fn defaults(set: KeySet) -> impl Iterator<Item = (String, Command)> {
    let own = match set {
        KeySet::Classic => CLASSIC,
        KeySet::Vim => VIM,
    };
    let plain = |list: &'static [(&'static str, Command)]| {
        list.iter()
            .map(|(keys, command)| ((*keys).to_owned(), *command))
    };
    let extra = match set {
        KeySet::Classic => &[],
        KeySet::Vim => VIM_MENU,
    };
    plain(COMMON).chain(plain(own)).chain(plain(WINDOWS)).chain(
        MENU.iter()
            .chain(extra)
            .map(|entry| (format!("<Leader> {}", entry.key), entry.command)),
    )
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct KeymapPatch {
    pub keys: Option<KeySet>,
    pub leader: Option<String>,
    pub hint_delay_ms: Option<u16>,
    pub context_hints: Option<bool>,
    pub chord_timeout_ms: Option<u16>,
    pub bindings: BTreeMap<String, Option<String>>,
    /// Bindings that only apply to one key set.
    pub classic: BTreeMap<String, Option<String>>,
    pub vim: BTreeMap<String, Option<String>>,
    #[serde(skip)]
    pub location: Option<String>,
}

impl KeymapPatch {
    pub(super) fn validate(&self) -> Result<()> {
        let leader = self
            .leader
            .as_deref()
            .map(parse_leader)
            .transpose()?
            .unwrap_or_else(default_leader);
        if let Some(delay) = self.hint_delay_ms {
            ensure!(delay <= 3000, "hint_delay_ms must be between 0 and 3000");
        }
        if let Some(timeout) = self.chord_timeout_ms {
            ensure!(
                (1..=5000).contains(&timeout),
                "chord_timeout_ms must be between 1 and 5000"
            );
        }
        for bindings in [&self.bindings, &self.classic, &self.vim] {
            self.validate_bindings(bindings, leader)?;
        }
        Ok(())
    }

    fn validate_bindings(
        &self,
        bindings: &BTreeMap<String, Option<String>>,
        leader: Stroke,
    ) -> Result<()> {
        let mut seen: Vec<(&str, Vec<Stroke>)> = Vec::new();
        for (binding, command) in bindings {
            let chord = parse_chord(binding, leader)?;
            ensure!(
                !chord.iter().any(|key| key.reserved()),
                "Esc and Ctrl-c are reserved"
            );
            if let Some(command) = command {
                for (other, keys) in &seen {
                    if self.leader.is_none()
                        && other.contains("<Leader>") != binding.contains("<Leader>")
                    {
                        continue;
                    }
                    validate_chords(other, keys, binding, &chord, true)?;
                }
                seen.push((binding, chord));
                Invocation::parse(command)?;
            }
        }
        Ok(())
    }
}

/// A printable key or a terminal key with modifiers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Stroke {
    code: KeyCode,
    modifiers: KeyModifiers,
}

impl Stroke {
    pub(crate) fn new(event: KeyEvent) -> Option<Self> {
        if event.kind == KeyEventKind::Release {
            return None;
        }
        let mut modifiers = event.modifiers;
        if matches!(event.code, KeyCode::Char(_) | KeyCode::BackTab)
            && modifiers == KeyModifiers::SHIFT
        {
            modifiers = KeyModifiers::NONE;
        }
        Some(Self {
            code: event.code,
            modifiers,
        })
    }

    fn reserved(self) -> bool {
        self.code == KeyCode::Esc || self.interrupt()
    }

    pub(crate) fn interrupt(self) -> bool {
        self.code == KeyCode::Char('c') && self.modifiers == KeyModifiers::CONTROL
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Binding {
    spelling: String,
    keys: Vec<Stroke>,
    invocation: Invocation,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Keymap {
    pub keys: KeySet,
    pub leader: String,
    pub hint_delay_ms: u16,
    pub context_hints: bool,
    pub chord_timeout_ms: Option<u16>,
    bindings: Vec<Binding>,
    trie: Vec<Node>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self::build(
            KeySet::default(),
            "Space".into(),
            300,
            None,
            &BTreeMap::new(),
        )
        .expect("valid default keymap")
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct Node {
    children: Vec<(Stroke, String, usize)>,
    invocation: Option<Invocation>,
}

impl Keymap {
    /// The default keys of a set.
    pub fn for_set(keys: KeySet) -> Self {
        Self::build(keys, "Space".into(), 300, None, &BTreeMap::new())
            .expect("valid default keymap")
    }

    pub(super) fn build(
        keys: KeySet,
        leader: String,
        hint_delay_ms: u16,
        chord_timeout_ms: Option<u16>,
        overrides: &BTreeMap<String, Option<String>>,
    ) -> Result<Self> {
        let leader_key = parse_leader(&leader)?;
        let mut bindings = BTreeMap::new();
        for (spelling, command) in defaults(keys) {
            if parse_chord(&spelling, leader_key)? == [leader_key] {
                continue;
            }
            bindings.insert(spelling, Invocation::plain(command));
        }
        for (spelling, command) in overrides {
            if let Some(command) = command {
                bindings.insert(spelling.clone(), Invocation::parse(command)?);
            } else {
                let keys = parse_chord(spelling, leader_key)?;
                bindings
                    .retain(|name, _| parse_chord(name, leader_key).ok().as_ref() != Some(&keys));
            }
        }
        let mut resolved: Vec<Binding> = Vec::new();
        for (spelling, invocation) in bindings {
            let keys = parse_chord(&spelling, leader_key)?;
            ensure!(
                !keys.iter().any(|key| key.reserved()),
                "reserved key in {spelling:?}"
            );
            for existing in &resolved {
                validate_chords(
                    &existing.spelling,
                    &existing.keys,
                    &spelling,
                    &keys,
                    chord_timeout_ms.is_some()
                        || only_one_applies(existing.invocation.command, invocation.command),
                )?;
            }
            resolved.push(Binding {
                spelling,
                invocation,
                keys,
            });
        }
        let mut trie = vec![Node::default()];
        for binding in &resolved {
            let tokens = binding.spelling.split_whitespace();
            let mut parent = 0;
            for (key, token) in binding.keys.iter().zip(tokens) {
                parent = if let Some(child) = trie[parent]
                    .children
                    .iter()
                    .find(|(stroke, _, _)| stroke == key)
                {
                    child.2
                } else {
                    let child = trie.len();
                    trie.push(Node::default());
                    let label = if token == "<Leader>" { &leader } else { token };
                    trie[parent].children.push((*key, label.into(), child));
                    child
                };
            }
            trie[parent].invocation = Some(binding.invocation.clone());
        }
        for node in &mut trie {
            node.children.sort_by(|left, right| left.1.cmp(&right.1));
        }
        Ok(Self {
            keys,
            leader,
            hint_delay_ms,
            context_hints: true,
            chord_timeout_ms,
            bindings: resolved,
            trie,
        })
    }

    pub fn bindings(&self) -> impl Iterator<Item = (String, Command)> + '_ {
        self.invocations()
            .map(|(keys, invocation)| (keys, invocation.command))
    }

    pub(crate) fn invocations(&self) -> impl Iterator<Item = (String, &Invocation)> + '_ {
        self.bindings.iter().map(|binding| {
            (
                binding.spelling.replace("<Leader>", &self.leader),
                &binding.invocation,
            )
        })
    }

    pub(crate) fn child(&self, node: usize, key: Stroke) -> Option<(&str, usize)> {
        self.trie[node]
            .children
            .iter()
            .find_map(|(stroke, label, next)| (*stroke == key).then_some((label.as_str(), *next)))
    }

    /// The place in the key tree after Leader.
    pub(crate) fn leader_node(&self) -> Option<usize> {
        let leader = parse_leader(&self.leader).ok()?;
        self.child(0, leader)
            .map(|(_, node)| node)
            .filter(|node| !self.trie[*node].children.is_empty())
    }

    pub(crate) fn invocation(&self, node: usize) -> Option<&Invocation> {
        self.trie[node].invocation.as_ref()
    }

    pub(crate) fn children(&self, node: usize) -> impl Iterator<Item = (&str, usize)> + '_ {
        self.trie[node]
            .children
            .iter()
            .map(|(_, label, next)| (label.as_str(), *next))
    }
}

fn default_leader() -> Stroke {
    Stroke {
        code: KeyCode::Char(' '),
        modifiers: KeyModifiers::NONE,
    }
}

/// A selection decides between the two, so the shorter keys do not wait.
fn only_one_applies(left: Command, right: Command) -> bool {
    let visual = |command| {
        matches!(
            command,
            Command::InnerWord
                | Command::OuterWord
                | Command::InnerFunction
                | Command::OuterFunction
                | Command::InnerHunk
                | Command::OuterHunk
        )
    };
    left == Command::ReviewAcceptHunk && visual(right)
        || right == Command::ReviewAcceptHunk && visual(left)
        || matches!(
            (left, right),
            (Command::VisualYank, Command::CopyLine) | (Command::CopyLine, Command::VisualYank)
        )
}

fn validate_chords(
    left: &str,
    a: &[Stroke],
    right: &str,
    b: &[Stroke],
    ambiguity: bool,
) -> Result<()> {
    ensure!(
        a != b && (ambiguity || (!a.starts_with(b) && !b.starts_with(a))),
        "duplicate or ambiguous bindings {left:?} and {right:?}"
    );
    Ok(())
}

fn parse_leader(label: &str) -> Result<Stroke> {
    let key = parse_stroke(label)?;
    ensure!(!key.reserved(), "leader cannot use Esc or Ctrl-c");
    Ok(key)
}

fn parse_chord(label: &str, leader: Stroke) -> Result<Vec<Stroke>> {
    let keys = label
        .split_whitespace()
        .map(|stroke| {
            if stroke == "<Leader>" {
                Ok(leader)
            } else {
                parse_stroke(stroke)
            }
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        (1..=8).contains(&keys.len()),
        "expected one to eight key strokes in {label:?}"
    );
    Ok(keys)
}

fn parse_stroke(label: &str) -> Result<Stroke> {
    let (modifiers, name) = if let Some(name) = label.strip_prefix("Ctrl-") {
        (KeyModifiers::CONTROL, name)
    } else if let Some(name) = label.strip_prefix("Alt-") {
        (KeyModifiers::ALT, name)
    } else if let Some(name) = label.strip_prefix("Shift-") {
        (KeyModifiers::SHIFT, name)
    } else {
        (KeyModifiers::NONE, label)
    };
    if modifiers == KeyModifiers::SHIFT {
        ensure!(
            matches!(
                name,
                "Tab" | "Up" | "Down" | "Left" | "Right" | "Home" | "End" | "PageUp" | "PageDown"
            ) || name.len() > 1 && name.starts_with('F'),
            "Shift is only supported with Tab, arrows, Home, End, Page and function keys"
        );
        if name == "Tab" {
            return Ok(Stroke {
                code: KeyCode::BackTab,
                modifiers: KeyModifiers::NONE,
            });
        }
    }
    let code = match name {
        "Space" => KeyCode::Char(' '),
        "Esc" => KeyCode::Esc,
        "Tab" => KeyCode::Tab,
        "Enter" => KeyCode::Enter,
        "Backspace" => KeyCode::Backspace,
        "Up" => KeyCode::Up,
        "Down" => KeyCode::Down,
        "Left" => KeyCode::Left,
        "Right" => KeyCode::Right,
        "Home" => KeyCode::Home,
        "End" => KeyCode::End,
        "PageUp" => KeyCode::PageUp,
        "PageDown" => KeyCode::PageDown,
        _ => {
            let mut chars = name.chars();
            if let Some(ch) = chars.next()
                && chars.next().is_none()
                && !ch.is_control()
                && !ch.is_whitespace()
            {
                KeyCode::Char(ch)
            } else if let Some(number) = name.strip_prefix('F').and_then(|n| n.parse::<u8>().ok())
                && (1..=24).contains(&number)
            {
                KeyCode::F(number)
            } else {
                bail!("unsupported terminal key {label:?}");
            }
        }
    };
    ensure!(
        modifiers.is_empty() || !matches!(code, KeyCode::Char('A'..='Z')),
        "use lowercase modified keys"
    );
    Ok(Stroke { code, modifiers })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_aliases_keep_tab_zoom_and_fold_distinct() {
        let keys = Keymap::build(KeySet::Vim, "Space".into(), 300, None, &BTreeMap::new()).unwrap();
        for (binding, command) in [
            ("Tab", Command::FocusNext),
            ("Shift-Tab", Command::FocusPrevious),
            ("Ctrl-i", Command::JumpForward),
            ("g B", Command::JumpForward),
            ("Ctrl-w z", Command::Zoom),
            ("z a", Command::ReviewToggleFold),
            ("z R", Command::ReviewUnfoldAll),
        ] {
            let node = binding.split_whitespace().fold(0, |node, key| {
                keys.child(node, parse_stroke(key).unwrap()).unwrap().1
            });
            assert_eq!(keys.invocation(node).unwrap().command, command);
        }
    }

    #[test]
    fn a_key_has_one_action_in_each_set() {
        for set in [KeySet::Classic, KeySet::Vim] {
            let mut seen = BTreeMap::new();
            for (keys, command) in defaults(set) {
                if let Some(other) = seen.insert(keys.clone(), command) {
                    panic!("{keys} means {other:?} and {command:?} in {set:?}");
                }
            }
            Keymap::build(set, "Space".into(), 300, None, &BTreeMap::new()).unwrap();
        }
    }

    #[test]
    fn the_menu_neither_accepts_nor_sends() {
        for entry in MENU {
            assert!(
                !matches!(
                    entry.command,
                    Command::ReviewAcceptHunk
                        | Command::ReviewAcceptFile
                        | Command::Send
                        | Command::AskRevert
                        | Command::Reject
                        | Command::StageAccepted
                ),
                "{}",
                entry.label
            );
            assert!(entry.label.chars().count() <= 16, "{}", entry.label);
        }
    }
}
