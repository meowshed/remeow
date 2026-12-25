// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail, ensure};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use serde::Deserialize;

use super::invocation::Invocation;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    Close,
    Help,
    PopupActions,
    HelpSelect,
    Prompt,
    Visual,
    FocusMain,
    FocusSidebar,
    FocusContext,
    FocusDrawer,
    ToggleSidebar,
    ToggleContext,
    ToggleDrawer,
    OpenContext,
    SidebarFile,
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
    JumpHistory,
    SetJumpMark,
    JumpMark,
    RiskFilter,
    RiskFull,
    RiskResort,
    RiskBlast,
    RiskFoldNoise,
    MarkdownOutline,
    MarkdownToggle,
    MarkdownPin,
    MarkdownAccept,
    MarkdownPrevious,
    MarkdownNext,
    RiskNext,
    RiskPrevious,
    MouseToggle,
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
        (
            Self::PopupActions,
            "popup_actions",
            "Select actions in the current popup",
        ),
        (Self::Help, "help", "Search actions and key bindings"),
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
        (Self::ToggleSidebar, "toggle_sidebar", "Toggle sidebar"),
        (Self::ToggleContext, "toggle_context", "Toggle context pane"),
        (Self::ToggleDrawer, "toggle_drawer", "Toggle drawer"),
        (Self::OpenContext, "context_file", "Open a file in Context"),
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
        (Self::ReviewRound, "review_round", "Record review outcome"),
        (Self::JumpHistory, "jumps", "Search jump history and marks"),
        (Self::SetJumpMark, "mark", "Save named source mark"),
        (Self::JumpMark, "jump_mark", "Open named source mark"),
        (
            Self::InlineDiff,
            "intraline",
            "Toggle intra-line change emphasis",
        ),
        (
            Self::ForgetLaunch,
            "forget_launch",
            "Clear inspected interrupted launch",
        ),
        (Self::RoundVerdict, "round_verdict", "Choose review outcome"),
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
            "Choose comparison endpoint",
        ),
        (
            Self::CreateCheckpoint,
            "checkpoint",
            "Create a file checkpoint",
        ),
        (
            Self::UseCheckpoint,
            "use_checkpoint",
            "Open Git base or a saved checkpoint",
        ),
        (Self::JumpForward, "jump_forward", "Jump forward"),
        (Self::Refresh, "refresh", "Refresh comparison"),
        (Self::ReloadConfig, "reload_config", "Reload configuration"),
        (Self::Themes, "themes", "Preview and choose a color scheme"),
        (Self::ThemeSelect, "theme", "Select a color scheme by ID"),
        (Self::ThemeRow, "theme_row", "Preview a color scheme row"),
        (Self::NeedsYou, "needs_you", "See which worktrees need you"),
        (Self::Dashboard, "dashboard", "Open or close the dashboard"),
        (
            Self::DashboardProfile,
            "dashboard_profile",
            "Choose a dashboard profile",
        ),
        (
            Self::DashboardRefresh,
            "dashboard_refresh",
            "Refresh dashboard widgets",
        ),
        (Self::DashboardRow, "dashboard_row", "Open a dashboard row"),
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
        (Self::VisualSwap, "visual_swap", "Swap selection endpoints"),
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
        (
            Self::InnerHunk,
            "inner_hunk",
            "Select the changed lines of the hunk",
        ),
        (
            Self::OuterHunk,
            "outer_hunk",
            "Select the hunk with its context",
        ),
        (
            Self::ReviewProjection,
            "review_projection",
            "Switch unified and side-by-side review",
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
            "Center source viewport",
        ),
        (
            Self::ReadingScrollUp,
            "reading_scroll_up",
            "Scroll source viewport up",
        ),
        (
            Self::ReadingScrollDown,
            "reading_scroll_down",
            "Scroll source viewport down",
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
        (
            Self::ReviewInfo,
            "review_info",
            "Inspect workspace and comparison endpoints",
        ),
        (
            Self::Activity,
            "activity",
            "Inspect workspace activity and review progress",
        ),
        (
            Self::ActivitySelect,
            "activity_select",
            "Select activity row",
        ),
        (
            Self::ActivityAcknowledge,
            "activity_acknowledge",
            "Acknowledge activity notice",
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
            "review_previous_hunk",
            "Previous hunk",
        ),
        (Self::ReviewNextHunk, "review_next_hunk", "Next hunk"),
        (
            Self::ReviewPreviousUnreviewed,
            "review_previous_unreviewed",
            "Previous unreviewed hunk",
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
            "Next unreviewed hunk",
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
            "review_accept_hunk",
            "Accept current hunk",
        ),
        (
            Self::ReviewAcceptFile,
            "review_accept_file",
            "Accept current file",
        ),
        (Self::Quit, "quit", "Quit"),
        (Self::Cancel, "cancel", "Cancel innermost interaction"),
        (Self::Choose, "choose", "Open selected worktree"),
        (Self::Worktrees, "worktrees", "Find a worktree"),
        (
            Self::WorkspaceTree,
            "workspace_tree",
            "Show the worktree session tree",
        ),
        (
            Self::WorkspaceSessions,
            "workspace_sessions",
            "Choose a saved workspace session",
        ),
        (
            Self::SaveWorkspace,
            "save_workspace",
            "Save the current workspace session",
        ),
        (
            Self::ResumeWorkspace,
            "resume_workspace",
            "Resume a saved workspace session",
        ),
        (
            Self::WorkspaceAttach,
            "workspace_attach",
            "Attach and open a Git worktree",
        ),
        (
            Self::WorkspaceDetach,
            "workspace_detach",
            "Detach the selected worktree",
        ),
        (
            Self::WorkspaceSessionRow,
            "workspace_session_row",
            "Choose a session tree row",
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
            "Create worktree and send task",
        ),
        (Self::SendAgentTask, "send_agent_task", "Send agent task"),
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
        (Self::AgentStatus, "agent_status", "Show worktree agent"),
        (
            Self::NewAgent,
            "new_agent",
            "Start new agent in this checkout",
        ),
        (
            Self::ChooseAgent,
            "choose_agent",
            "Preview a listed agent and model",
        ),
        (
            Self::Integrations,
            "integrations",
            "List agent integrations",
        ),
        (
            Self::ThreadAnchor,
            "thread_anchor",
            "Inspect thread anchor and candidates",
        ),
        (
            Self::ThreadCandidate,
            "thread_candidate",
            "Inspect a candidate source location",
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
        (
            Self::ReviewScroll,
            "review_scroll",
            "Scroll the review viewport",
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
        (
            Self::LanguageStart,
            "lsp_start",
            "Preview a language server launch",
        ),
        (Self::LanguageStop, "lsp_stop", "Stop language servers"),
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
        (
            Self::RiskSummary,
            "risk_summary",
            "Show structural review summary",
        ),
        (
            Self::RiskDetails,
            "risk_details",
            "Inspect risk evidence at the cursor",
        ),
        (
            Self::RiskFilter,
            "risk_filter",
            "Show risk and open directives",
        ),
        (Self::RiskFull, "review_all", "Return to the full diff"),
        (
            Self::RiskResort,
            "risk_resort",
            "Toggle priority order in the risk view",
        ),
        (
            Self::RiskBlast,
            "blast_radius",
            "Count references to the changed symbol",
        ),
        (
            Self::RiskFoldNoise,
            "fold_review_noise",
            "Fold generated and whitespace hints",
        ),
        (Self::RiskNext, "risk_next", "Next risk finding"),
        (Self::RiskPrevious, "risk_previous", "Previous risk finding"),
        (Self::MarkdownOutline, "outline", "Open Markdown outline"),
        (
            Self::MarkdownToggle,
            "markdown_raw",
            "Toggle raw Markdown source",
        ),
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
        (Self::Directive, "directive", "Create or edit a directive"),
        (Self::Directives, "directives", "Open directive checklist"),
        (
            Self::DirectiveResolve,
            "directive_resolve",
            "Resolve or reopen a directive",
        ),
        (
            Self::DirectiveReattach,
            "directive_reattach",
            "Reattach a directive",
        ),
        (
            Self::DirectiveThread,
            "directive_thread",
            "Open directive thread",
        ),
        (
            Self::DirectiveKindNext,
            "directive_kind_next",
            "Change directive kind",
        ),
        (
            Self::ReviewReopen,
            "review_reopen",
            "Reopen the selected review decision",
        ),
        (Self::Pin, "pin", "Toggle a context pin"),
        (Self::SwitchMode, "switch_mode", "Switch Review and Explore"),
        (
            Self::OpenEditor,
            "open_editor",
            "Open selected source in editor",
        ),
        (Self::Send, "send", "Preview send to agent"),
        (Self::Handoffs, "handoffs", "Show queued handoffs"),
        (Self::References, "references", "Show workflow references"),
        (
            Self::Artifacts,
            "artifacts",
            "List artifacts in this conversation",
        ),
        (Self::Artifact, "artifact", "Inspect a thread artifact"),
        (
            Self::ShowReference,
            "show_reference",
            "Select a workflow reference",
        ),
        (
            Self::SendReferences,
            "send_references",
            "Toggle workflow references in handoff",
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
        (
            Self::ThreadNew,
            "thread_new",
            "Create a directive at the source caret",
        ),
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
            "thread_resolve",
            "Resolve or reopen the selected thread",
        ),
        (
            Self::ThreadReattach,
            "thread_reattach",
            "Reattach thread at current source selection",
        ),
        (
            Self::RetryMessage,
            "retry_message",
            "Check or retry a queued message",
        ),
        (
            Self::SendPins,
            "send_pins",
            "Toggle context pins in handoff",
        ),
        (
            Self::SendDirectives,
            "send_directives",
            "Toggle directives in handoff",
        ),
        (Self::OpenSource, "open", "Open repository source"),
        (Self::JumpBack, "jump_back", "Jump back"),
        (Self::Basket, "basket", "Open Context Basket"),
        (Self::Unpin, "unpin", "Remove selected context pin"),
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
            "Inspect local recovery history",
        ),
        (
            Self::StageAccepted,
            "stage_accepted",
            "Preview staging the accepted hunk",
        ),
        (
            Self::Protect,
            "protect",
            "Protect the selected current source",
        ),
        (
            Self::Protections,
            "protections",
            "Inspect protected regions",
        ),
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
            "Preview restoration of protected text",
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

    /// The answer to the question of the first start. It applies until the
    /// configuration or the command line selects a set.
    pub fn remembered() -> Option<Self> {
        let path = crate::store::key_choice_path(false).ok()?;
        std::fs::read_to_string(path).ok()?.trim().parse().ok()
    }

    pub(crate) fn remember(self) -> Result<()> {
        use std::io::Write as _;
        let path = crate::store::key_choice_path(true)?;
        let directory = path.parent().context("state directory")?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        writeln!(file, "{}", self.name())?;
        file.persist(path)?;
        Ok(())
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

/// The menu in display order. Accepting and sending are left out so that typing
/// ahead cannot trigger them.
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
    entry("Review", "w", Command::ReviewRound, "Finish review…"),
    entry("Look at", "x", Command::SwitchMode, "Whole files"),
    entry("Look at", "b", Command::ReviewProjection, "Side by side"),
    entry("Look at", "e", Command::ToggleSidebar, "File list"),
    entry("Look at", "p", Command::Basket, "Pinned…"),
    entry("Look at", "i", Command::RiskSummary, "Findings…"),
    entry("Look at", "h", Command::Handoffs, "Sent reviews…"),
    entry("Look at", "o", Command::MouseToggle, "Mouse on or off"),
    entry("Look at", "m", Command::Activity, "Messages…"),
    entry("Agent and app", "g", Command::AgentStatus, "Agent…"),
    entry("Agent and app", ",", Command::Themes, "Color scheme…"),
    entry("Agent and app", "?", Command::Help, "All actions…"),
    entry("Agent and app", "q", Command::Quit, "Quit"),
];

const CLASSIC: &[(&str, Command)] = &[
    ("Ctrl-a", Command::SelectAll),
    ("Ctrl-z", Command::Undo),
    ("Ctrl-f", Command::SourceSearch),
    ("F3", Command::SearchNext),
    ("Shift-F3", Command::SearchPrevious),
    ("Ctrl-g", Command::SearchNext),
    ("F7", Command::ReviewNextHunk),
    ("Shift-F7", Command::ReviewPreviousHunk),
    ("Alt-Down", Command::ReviewNextHunk),
    ("Alt-Up", Command::ReviewPreviousHunk),
    ("Backspace", Command::JumpBack),
    ("F5", Command::Refresh),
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
    ("Ctrl-w h", Command::FocusSidebar),
    ("Ctrl-w j", Command::FocusDrawer),
    ("Ctrl-w k", Command::FocusMain),
    ("Ctrl-w l", Command::FocusContext),
    ("Ctrl-w v", Command::ToggleContext),
    ("Ctrl-w s", Command::ToggleDrawer),
    ("Ctrl-w z", Command::Zoom),
];

/// Keys that belong to windows not yet redesigned. This list only shrinks.
const WINDOWS: &[(&str, Command)] = &[
    ("F2", Command::PopupActions),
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
    plain(COMMON).chain(plain(own)).chain(plain(WINDOWS)).chain(
        MENU.iter()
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
