#![cfg_attr(
    not(test),
    deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro)
)]
pub mod review;
pub use review::{
    ReviewComment, ReviewSide, ReviewStore, ReviewTargetKind, comments_to_json_pretty,
    resolve_review_store_path,
};
pub mod agents_panel;
pub mod app;
pub mod buffer;
pub mod command;
pub mod config;
pub mod daemon;
pub mod explorer;
pub mod global_search;
pub mod help;
pub mod history;
pub mod key;
pub mod layout_persistence;
pub mod layout_tree;
pub mod motion;
pub mod picker;
pub mod prompt;
pub mod register;
pub mod search;
pub mod syntax;
pub mod workspace;
pub mod workspace_hub;
pub mod workspaces_sidebar;
pub mod worktree;
pub mod wrap;
pub use daemon::{
    ClientToDaemon, DAEMON_PROTOCOL_VERSION, DaemonBindOutcome, DaemonLockGuard, DaemonServer,
    DaemonServerHandle, DaemonStatusReport, DaemonToClient, DaemonWorkspaceSummary, IpcReadBuffer,
    MAX_IPC_FRAME_BYTES, MAX_UNIX_SOCKET_PATH_BYTES, current_effective_uid, encode_ipc_frame,
    ensure_secure_socket_parent, lock_path_for_socket, read_ipc_message,
    resolve_default_socket_path, resolve_socket_path_with, try_current_effective_uid,
    verify_secure_socket_for_connect, write_ipc_message,
};
pub use layout_persistence::{
    LAYOUT_VERSION, PersistedPane, PersistedSessionKind, PersistedSplitNode, PersistedTab,
    PersistedWorkspaceLayout, layout_file_path_for_store, load_workspace_layout,
    remove_workspace_layout, save_workspace_layout,
};
pub use workspace_hub::{
    GlobalAttentionToast, HubDaemonRequest, RecentWorkspaceEntry, WorkspaceHub, WorkspaceId,
    WorkspaceKind, WorkspaceRecord, default_workspaces_store_path,
};
pub use workspaces_sidebar::{
    WorkspacesPrompt, WorkspacesPromptKind, WorkspacesSidebarItem, WorkspacesSidebarState,
};
pub use worktree::{
    WorktreeBaseMode, WorktreeRepoInfo, create_git_worktree, ensure_worktrees_excluded,
    inspect_worktree_repo, remove_git_worktree, sanitize_worktree_slug,
};
pub use wrap::VisualRow;

pub use agents_panel::{
    AgentsPanelPrompt, AgentsPanelPromptKind, AgentsPanelState, InboxScope, SessionEntry,
    SessionFilter,
};
pub use app::{
    AppState, AttentionToast, Cursor, DispatchOutcome, JumpEntry, MessageKind, SidebarKind,
    StatusMessage, TermCommentPrompt, TermCommentPromptKind, Viewport, discover_git_workspace_root,
    read_git_head_branch,
};
pub use buffer::{Buffer, BufferError, LineEnding, SaveInfo, TAB_WIDTH, expand_tilde};
pub use command::{
    CharFindKind, Command, Direction, ExCommand, ExParseError, InsertPosition, Motion,
    SubstituteRange, TablineFilter, TextObjectKind, TextObjectScope, ViewportAlign,
    parse_ex_command,
};
pub use config::{
    Config, ConfigError, FormatterSetting, LspConfig, LspLanguageConfig, VALID_CLIPBOARD_MODES,
    VALID_ICON_STYLES, is_valid_clipboard, is_valid_icon_style,
};
pub use help::{HELP_TEXT, HELP_TOPICS, find_help_topic_line};
pub use history::{EditOp, History, Transaction};
pub use key::{KeyCode, KeyEvent, KeyMapper, Mode, Modifiers, MouseButton, MouseEvent, MouseKind};
pub use motion::{
    find_matching_bracket_bounded, line_last_non_blank_col, paragraph_backward, paragraph_forward,
    word_under_cursor,
};
pub use prompt::{
    PromptState, SidebarFilterState, complete_ex_command, complete_ex_command_in, complete_ex_path,
    complete_ex_path_in,
};
pub use register::{RegisterContent, Registers, TextRange};
pub use search::{SearchDirection, SearchJump, SearchMatch, SearchState};
pub mod highlight;
pub use highlight::{HighlightKind, StyledSegment, SyntaxKind};

pub use explorer::{
    ExplorerClipboard, ExplorerEntry, ExplorerPasteOutcome, ExplorerPrompt, ExplorerPromptKind,
    ExplorerState,
};

pub use syntax::{ALL_LANGUAGE_NAMES, LanguageId, SyntaxState};

pub use layout_tree::{
    DocId, LayoutRect, MAX_SPLIT_DEPTH, PaneId, SplitAxis, SplitDragHandle, SplitNode, TabId,
};
pub use picker::{
    FilteredItem, PickerBufferFilter, PickerItem, PickerKind, PickerState, collect_project_files,
    fuzzy_match,
};
pub use workspace::{BufferSummary, Document, Pane, PaneView, TabSummary, WorkspaceTab};

pub mod telemetry;
pub use telemetry::{CMD_CAP, CommandRecord, PerfRecorder, PerfStats, RING_CAP, SLOW_THRESHOLD_US};
pub mod ui_frame;
pub use ui_frame::{
    AgentsPromptModalFrame, AgentsSidebarRowFrame, ClientFrameCache, CommandBarFrame, CursorShape,
    DaemonFrameEncoder, EditorPaneFrame, ExplorerPromptModalFrame, ExplorerRowFrame,
    GitCommitRowFrame, GitDiffFrame, GitDiffRowFrame, GitDiffRowKindFrame, GitPromptModalFrame,
    GitSidebarBodyFrame, GitStatusRowFrame, GlobalSearchBadgeKind, GlobalSearchModalFrame,
    GlobalSearchPreviewFrame, GlobalSearchRowFrame, HoverPopupFrame, HoverPopupLineFrame,
    LspPickerModalFrame, LspPickerRowFrame, PaneContentFrame, PaneFrame, PaneHeaderFrame,
    PaneSlotDelta, PickerModalFrame, PickerRowFrame, ScreenCursor, SidebarBodyFrame, SidebarFrame,
    SidebarSubHeaderFrame, StatusBarFrame, TermCommentPopupFrame, TerminalCommentStripFrame,
    TerminalPaneFrame, UiFrame, UiFrameDelta, WelcomeFrame, WelcomeRecentEntry, WorkspaceBodyDelta,
    WorkspaceBodyFrame, WorkspacesPromptModalFrame, WorkspacesSidebarRowFrame,
    build_hover_popup_frame_for_rect, cursor_shape_for_state, tail_window_to_width,
    terminal_session_status_badges, wrap_comment_visual_lines, wrap_input_with_cursor,
};
pub mod ui_layout;
pub use ui_layout::{
    IconColorRole, MouseDragState, PaneInnerLayoutRect, PaneLayoutRect, SIDEBAR_TAB_LEADING,
    SIDEBAR_TAB_SEP, SIDEBAR_TABS, SidebarLayoutRect, TablineBg, TablineFg, TablineHitLayout,
    TablinePlan, TablineSpan, TablineStyle, WorkspaceAreasRect, build_tabline_plan,
    compute_layout_rect, compute_pane_layout_rect, compute_pane_layout_with_header_rect,
    compute_sidebar_layout_rect, compute_tabline_hit_layout_rect,
    compute_workspace_areas_full_rect, compute_workspace_areas_rect,
    compute_workspace_areas_with_explorer_rect, iter_display_clusters, layout_rect_contains,
    resolve_entry_icon, sanitize_single_line, should_show_pane_header, sidebar_tab_at_col_rect,
    truncate_styled_segments, truncate_to_width,
};
pub mod git;
pub use git::*;
pub mod osc;
pub use osc::{
    AgentState, AttentionKind, Osc7501Status, Osc7577Payload, OscEvent, OscInterceptor,
    ProgressState, PromptZone, decode_base64, encode_base64, encode_osc7501, encode_osc7577,
    encode_osc7577_clear, sha256, sha256_hex, verify_osc7577_mac,
};
pub mod lsp;
pub use lsp::client::{ClientEvent, LspClient, LspRequestKind, ResolvedLocation, ServerStatus};
pub use lsp::format::*;
pub use lsp::manager::{LspManager, LspManagerEvent};
pub use lsp::position::*;
pub use lsp::presets::*;
pub use lsp::protocol::*;
pub use lsp::transport::*;
pub use lsp::ui_state::*;
pub use lsp::uri::*;
pub mod terminal_buf;
pub use global_search::{
    GlobalSearchFilter, GlobalSearchHit, GlobalSearchState, OpenBufferInput, PreviewLine,
    SearchCaseMode, SearchPreview, SearchRequest, SearchTarget, TerminalInput, window_line_snippet,
};
pub use terminal_buf::{
    BufferKind, PendingCommentAnchor, PollOutcome, ResumeMetadata, TermCell, TermColor,
    TermLogicalLine, TermRowSegment, TermSnapshot, TerminalCommentAnchor, TerminalDimensions,
    TerminalFileTarget, TerminalMeta, TerminalSearchSnapshot, TerminalSession, ViMotionOutcome,
    encode_key_for_pty, encode_key_for_pty_with_mode, encode_mouse_for_pty, encode_paste_for_pty,
};
