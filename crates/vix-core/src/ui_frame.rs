//! Viewport-scoped semantic `UiFrame`, per-pane `UiFrameDelta` wire compression,
//! `DaemonFrameEncoder`, and `ClientFrameCache`.
//!
//! Strictly pure `vix-core` with zero TUI dependencies. Every collection inside `UiFrame`
//! is bounded to the visible `LayoutRect` viewport so 10,000-line `Rope` buffers,
//! multi-thousand-line terminal scrollbacks, large git diffs, and large pickers never
//! serialize off-screen rows over the wire.

use crate::agents_panel::{AgentsPanelPromptKind, InboxScope, SessionFilter, inbox_section_rank};
use crate::app::{AppState, AttentionToast, MessageKind, SidebarKind, TermCommentPromptKind};
use crate::explorer::ExplorerPromptKind;
use crate::git::{
    DiffDisplayRowKind, DiffLineKind, GitDiscardTarget, GitPromptKind, GitSection, GitSidebarItem,
    GitViewMode,
};
use crate::global_search::{GlobalSearchFilter, PreviewLine, SearchCaseMode, SearchTarget};
use crate::key::Mode;
use crate::layout_tree::{LayoutRect, PaneId, SplitAxis};
use crate::lsp::protocol::DiagnosticSeverity;
use crate::lsp::ui_state::{HoverPopupState, LspPickerKind};
use crate::osc::{AgentState, AttentionKind};
use crate::picker::{PickerBufferFilter, PickerKind};
use crate::search::SearchDirection;
use crate::terminal_buf::{BufferKind, TermSnapshot, TerminalSession};
use crate::ui_layout::{
    PaneInnerLayoutRect, SidebarLayoutRect, TablinePlan, WorkspaceAreasRect, build_tabline_plan,
    compute_pane_layout_with_header_rect, compute_sidebar_layout_rect,
    compute_workspace_areas_full_rect, iter_display_clusters, sanitize_single_line,
    should_show_pane_header, truncate_to_width,
};
use crate::workspace_hub::{GlobalAttentionToast, WorkspaceHub, short_tilde_path};
use crate::workspaces_sidebar::{WorkspacesPromptKind, WorkspacesSidebarItem};
use crate::worktree::WorktreeBaseMode;
use crate::wrap::{VisualRow, cursor_visual_pos};
use serde::{Deserialize, Serialize};
#[doc(hidden)]
pub use serde_json;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::Path;

struct Fnv1aHasher(u64);

impl Fnv1aHasher {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;

    fn new() -> Self {
        Self(Self::OFFSET_BASIS)
    }
}

impl Hasher for Fnv1aHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(Self::PRIME);
        }
    }
}

fn compute_pane_rev(
    pane_id: PaneId,
    rect: LayoutRect,
    is_active: bool,
    is_zoomed: bool,
    is_preview: bool,
    content: &PaneContentFrame,
) -> u64 {
    let mut h = Fnv1aHasher::new();
    pane_id.hash(&mut h);
    rect.hash(&mut h);
    is_active.hash(&mut h);
    is_zoomed.hash(&mut h);
    is_preview.hash(&mut h);
    content.hash(&mut h);
    h.finish()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CursorShape {
    SteadyBlock,
    SteadyBar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ScreenCursor {
    pub x: u16,
    pub y: u16,
    pub shape: CursorShape,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PaneHeaderFrame {
    pub rect: LayoutRect,
    pub left_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dirty_suffix: Option<String>,
    pub right_label: String,
    pub is_active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent_mode: Option<Mode>,
    pub is_preview: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WelcomeRecentEntry {
    pub name: String,
    pub short_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_hint: Option<String>,
    pub waiting_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WelcomeFrame {
    pub version: String,
    pub context_label: String,
    pub use_ascii_dot: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_workspaces: Vec<WelcomeRecentEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EditorPaneFrame {
    pub inner: PaneInnerLayoutRect,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<PaneHeaderFrame>,
    pub wrap: bool,
    pub top_row_offset: usize,
    pub cursor_line: usize,
    pub show_cursorline: bool,
    pub relative_number: bool,
    pub use_diag_dot: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_highlight_line: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub line_severities: Vec<(usize, DiagnosticSeverity)>,
    pub bracket_targets: [Option<(usize, usize, usize)>; 2],
    pub visual_rows: Vec<VisualRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub welcome: Option<WelcomeFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor_offset: Option<(u16, u16)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TerminalCommentStripFrame {
    pub vis_row: usize,
    pub resolved: bool,
    pub wrapped_lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TerminalPaneFrame {
    pub inner: PaneInnerLayoutRect,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<PaneHeaderFrame>,
    pub snapshot: TermSnapshot,
    pub show_vi_cursor: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comment_strips: Vec<TerminalCommentStripFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor_offset: Option<(u16, u16)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PaneContentFrame {
    Editor(EditorPaneFrame),
    Terminal(TerminalPaneFrame),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PaneFrame {
    pub pane_id: PaneId,
    pub rect: LayoutRect,
    pub is_active: bool,
    pub is_zoomed: bool,
    pub is_preview: bool,
    pub rev: u64,
    pub content: PaneContentFrame,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PaneSlotDelta {
    Full(Box<PaneFrame>),
    Unchanged { pane_id: PaneId, rev: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GitDiffRowKindFrame {
    FileHeader {
        path: String,
        additions: usize,
        deletions: usize,
        section_label: String,
    },
    HunkHeader {
        header: String,
    },
    Line {
        kind: DiffLineKind,
        old_line: Option<usize>,
        new_line: Option<usize>,
        display_text: String,
    },
    Comment {
        resolved: bool,
        wrapped_lines: Vec<String>,
    },
    Blank,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GitDiffRowFrame {
    pub is_cursor: bool,
    pub kind: GitDiffRowKindFrame,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GitDiffFrame {
    pub rect: LayoutRect,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<PaneHeaderFrame>,
    pub inner_rect: LayoutRect,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_message: Option<String>,
    pub rows: Vec<GitDiffRowFrame>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkspaceBodyFrame {
    GitDiff(GitDiffFrame),
    Panes {
        panes: Vec<PaneFrame>,
        dividers: Vec<(SplitAxis, LayoutRect)>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkspaceBodyDelta {
    GitDiff(GitDiffFrame),
    Panes {
        panes: Vec<PaneSlotDelta>,
        dividers: Vec<(SplitAxis, LayoutRect)>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SidebarSubHeaderFrame {
    Filter {
        editing: bool,
        window_text: String,
        cursor_col: usize,
        show_cursor: bool,
    },
    Label(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ExplorerRowFrame {
    pub name: String,
    pub is_dir: bool,
    pub depth: usize,
    pub expanded: bool,
    pub is_selected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clipboard_cut: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GitCommitRowFrame {
    pub short_sha: String,
    pub subject: String,
    pub is_selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GitStatusRowFrame {
    Header {
        title: String,
        count: usize,
        is_selected: bool,
    },
    File {
        name: String,
        status_char: char,
        open_comments: usize,
        is_selected: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GitSidebarBodyFrame {
    Commits {
        empty: bool,
        rows: Vec<GitCommitRowFrame>,
    },
    WorkingTree {
        rows: Vec<GitStatusRowFrame>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AgentsSidebarRowFrame {
    SectionHeader(String),
    Session {
        title: String,
        status: AgentState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attention_kind: Option<AttentionKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        progress: Option<u8>,
        needs_attention: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exited: Option<i32>,
        resumable: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workspace_tag: Option<String>,
        is_selected: bool,
    },
    Subtitle {
        text: String,
        is_selected: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkspacesSidebarRowFrame {
    SectionHeader(String),
    Workspace {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch_hint: Option<String>,
        pinned: bool,
        is_active: bool,
        is_live: bool,
        waiting_count: usize,
        is_selected: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SidebarBodyFrame {
    Files {
        focused: bool,
        rows: Vec<ExplorerRowFrame>,
    },
    Git {
        focused: bool,
        body: GitSidebarBodyFrame,
    },
    Agents {
        focused: bool,
        empty: bool,
        rows: Vec<AgentsSidebarRowFrame>,
    },
    Workspaces {
        focused: bool,
        empty: bool,
        rows: Vec<WorkspacesSidebarRowFrame>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SidebarFrame {
    pub layout: SidebarLayoutRect,
    pub active_tab: SidebarKind,
    pub any_attention: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_header: Option<SidebarSubHeaderFrame>,
    pub body: SidebarBodyFrame,
    pub git_view_mode: GitViewMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StatusBarFrame {
    pub mode: Mode,
    pub file_label: String,
    pub buf_pos: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lsp_label: Option<String>,
    pub diag_errors: usize,
    pub diag_warnings: usize,
    pub right_status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CommandBarFrame {
    CommandInput {
        input: String,
        cursor_x: u16,
    },
    SearchInput {
        forward: bool,
        input: String,
        cursor_x: u16,
    },
    Message {
        kind: MessageKind,
        text: String,
    },
    IdleHints {
        hints: Vec<(String, String)>,
    },
    Blank,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HoverPopupLineFrame {
    pub text: String,
    pub is_code: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HoverPopupFrame {
    pub rect: LayoutRect,
    pub inner_rect: LayoutRect,
    pub focused: bool,
    pub visible_start: usize,
    pub total_lines: usize,
    pub lines: Vec<HoverPopupLineFrame>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GitPromptModalFrame {
    Commit {
        window_text: String,
        cursor_col: usize,
    },
    Comment {
        title: String,
        input: String,
        cursor_display_width: usize,
    },
    DeleteComment {
        comment_id: u64,
    },
    Discard {
        target_desc: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExplorerPromptModalFrame {
    Create {
        window_text: String,
        cursor_col: usize,
    },
    Rename {
        window_text: String,
        cursor_col: usize,
    },
    Delete {
        name: String,
        is_dir: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AgentsPromptModalFrame {
    NewAgent {
        window_text: String,
        cursor_col: usize,
    },
    Rename {
        window_text: String,
        cursor_col: usize,
    },
    ConfirmKill {
        title: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkspacesPromptModalFrame {
    AddFolder {
        window_text: String,
        cursor_col: usize,
    },
    NewWorktree {
        window_text: String,
        cursor_col: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        head_branch: Option<String>,
        has_origin_main: bool,
        base_mode: WorktreeBaseMode,
    },
    Rename {
        window_text: String,
        cursor_col: usize,
    },
    ConfirmRemoveLocal {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        force_warning: Option<String>,
    },
    ConfirmRemoveWorktree {
        name: String,
        confirm_dirty_delete: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TermCommentPopupFrame {
    pub title: String,
    pub is_edit: bool,
    pub input: String,
    pub cursor_display_width: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PickerRowFrame {
    pub label: String,
    pub badge: String,
    pub matched_indices: Vec<usize>,
    pub is_selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PickerModalFrame {
    pub kind: PickerKind,
    pub buffer_filter: PickerBufferFilter,
    pub filtered_count: usize,
    pub total_count: usize,
    pub query: String,
    pub rows: Vec<PickerRowFrame>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workspace_preview_lines: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GlobalSearchBadgeKind {
    File,
    DirtyBuffer,
    CleanBuffer,
    Agent,
    Terminal,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GlobalSearchRowFrame {
    pub badge_kind: GlobalSearchBadgeKind,
    pub target_label: String,
    pub line: usize,
    pub line_text: String,
    pub match_byte_range: (usize, usize),
    pub is_selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GlobalSearchPreviewFrame {
    pub title: String,
    pub num_width: usize,
    pub lines: Vec<PreviewLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GlobalSearchModalFrame {
    pub filter: GlobalSearchFilter,
    pub case_mode: SearchCaseMode,
    pub regex_mode: bool,
    pub include_hidden: bool,
    pub nav_mode: bool,
    pub scanning: bool,
    pub total_hits: usize,
    pub truncated: bool,
    pub query_is_empty: bool,
    pub prompt_window: String,
    pub prompt_cursor_col: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub rows: Vec<GlobalSearchRowFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<GlobalSearchPreviewFrame>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LspPickerRowFrame {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<DiagnosticSeverity>,
    pub display_path: String,
    pub line: usize,
    pub col: usize,
    pub label: String,
    pub is_selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LspPickerModalFrame {
    pub kind: LspPickerKind,
    pub total_items: usize,
    pub detail_box_height: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub detail_lines: Vec<String>,
    pub rows: Vec<LspPickerRowFrame>,
    pub preview_lines: Vec<PreviewLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiFrame {
    pub terminal_area: LayoutRect,
    pub areas: WorkspaceAreasRect,
    pub theme_name: String,
    pub transparent_bg: bool,
    pub icon_style: String,
    pub mode: Mode,
    pub cursor_shape: CursorShape,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<ScreenCursor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tabline: Option<TablinePlan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar: Option<SidebarFrame>,
    pub body: WorkspaceBodyFrame,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_bar: Option<StatusBarFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_bar: Option<CommandBarFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hover_popup: Option<HoverPopupFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attention_toast: Option<AttentionToast>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_prompt: Option<GitPromptModalFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explorer_prompt: Option<ExplorerPromptModalFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents_prompt: Option<AgentsPromptModalFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspaces_prompt: Option<WorkspacesPromptModalFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term_comment_popup: Option<TermCommentPopupFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picker_modal: Option<PickerModalFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub global_search_modal: Option<GlobalSearchModalFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lsp_picker_modal: Option<LspPickerModalFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub global_toast: Option<GlobalAttentionToast>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiFrameDelta {
    pub terminal_area: LayoutRect,
    pub areas: WorkspaceAreasRect,
    pub theme_name: String,
    pub transparent_bg: bool,
    pub icon_style: String,
    pub mode: Mode,
    pub cursor_shape: CursorShape,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<ScreenCursor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tabline: Option<TablinePlan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar: Option<SidebarFrame>,
    pub body: WorkspaceBodyDelta,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_bar: Option<StatusBarFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_bar: Option<CommandBarFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hover_popup: Option<HoverPopupFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attention_toast: Option<AttentionToast>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_prompt: Option<GitPromptModalFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explorer_prompt: Option<ExplorerPromptModalFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents_prompt: Option<AgentsPromptModalFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspaces_prompt: Option<WorkspacesPromptModalFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term_comment_popup: Option<TermCommentPopupFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picker_modal: Option<PickerModalFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub global_search_modal: Option<GlobalSearchModalFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lsp_picker_modal: Option<LspPickerModalFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub global_toast: Option<GlobalAttentionToast>,
}

#[derive(Debug, Clone, Default)]
pub struct DaemonFrameEncoder {
    last_panes: HashMap<PaneId, PaneFrame>,
}

impl DaemonFrameEncoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.last_panes.clear();
    }

    pub fn encode_delta(&mut self, frame: UiFrame) -> UiFrameDelta {
        let mut next_panes = HashMap::new();
        let body = match frame.body {
            WorkspaceBodyFrame::GitDiff(diff) => WorkspaceBodyDelta::GitDiff(diff),
            WorkspaceBodyFrame::Panes { panes, dividers } => {
                let mut slots = Vec::with_capacity(panes.len());
                for mut pane in panes {
                    if let Some(prev) = self.last_panes.get(&pane.pane_id) {
                        if prev.rev == pane.rev && prev == &pane {
                            let slot = PaneSlotDelta::Unchanged {
                                pane_id: pane.pane_id,
                                rev: pane.rev,
                            };
                            next_panes.insert(pane.pane_id, pane);
                            slots.push(slot);
                            continue;
                        }
                        if prev.rev == pane.rev {
                            pane.rev = pane.rev.wrapping_add(1);
                        }
                    }
                    next_panes.insert(pane.pane_id, pane.clone());
                    slots.push(PaneSlotDelta::Full(Box::new(pane)));
                }
                WorkspaceBodyDelta::Panes {
                    panes: slots,
                    dividers,
                }
            }
        };
        self.last_panes = next_panes;

        UiFrameDelta {
            terminal_area: frame.terminal_area,
            areas: frame.areas,
            theme_name: frame.theme_name,
            transparent_bg: frame.transparent_bg,
            icon_style: frame.icon_style,
            mode: frame.mode,
            cursor_shape: frame.cursor_shape,
            cursor: frame.cursor,
            tabline: frame.tabline,
            sidebar: frame.sidebar,
            body,
            status_bar: frame.status_bar,
            command_bar: frame.command_bar,
            hover_popup: frame.hover_popup,
            attention_toast: frame.attention_toast,
            git_prompt: frame.git_prompt,
            explorer_prompt: frame.explorer_prompt,
            agents_prompt: frame.agents_prompt,
            workspaces_prompt: frame.workspaces_prompt,
            term_comment_popup: frame.term_comment_popup,
            picker_modal: frame.picker_modal,
            global_search_modal: frame.global_search_modal,
            lsp_picker_modal: frame.lsp_picker_modal,
            global_toast: frame.global_toast,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ClientFrameCache {
    current: Option<UiFrame>,
}

impl ClientFrameCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn current(&self) -> Option<&UiFrame> {
        self.current.as_ref()
    }

    pub fn apply_delta(&mut self, delta: UiFrameDelta) -> Result<&UiFrame, String> {
        let body = match delta.body {
            WorkspaceBodyDelta::GitDiff(diff) => WorkspaceBodyFrame::GitDiff(diff),
            WorkspaceBodyDelta::Panes { panes, dividers } => {
                let mut resolved = Vec::with_capacity(panes.len());
                for slot in panes {
                    match slot {
                        PaneSlotDelta::Full(pane) => resolved.push(*pane),
                        PaneSlotDelta::Unchanged { pane_id, rev } => {
                            let prev_panes = match self.current.as_ref().map(|f| &f.body) {
                                Some(WorkspaceBodyFrame::Panes { panes: prev, .. }) => prev,
                                _ => {
                                    return Err(format!(
                                        "ClientFrameCache missing cached panes for Unchanged {pane_id:?}"
                                    ));
                                }
                            };
                            let Some(cached) = prev_panes.iter().find(|p| p.pane_id == pane_id)
                            else {
                                return Err(format!(
                                    "ClientFrameCache unknown {pane_id:?} in Unchanged slot"
                                ));
                            };
                            if cached.rev != rev {
                                return Err(format!(
                                    "ClientFrameCache rev mismatch for {pane_id:?}: cached {} != delta {}",
                                    cached.rev, rev
                                ));
                            }
                            resolved.push(cached.clone());
                        }
                    }
                }
                WorkspaceBodyFrame::Panes {
                    panes: resolved,
                    dividers,
                }
            }
        };

        self.current = Some(UiFrame {
            terminal_area: delta.terminal_area,
            areas: delta.areas,
            theme_name: delta.theme_name,
            transparent_bg: delta.transparent_bg,
            icon_style: delta.icon_style,
            mode: delta.mode,
            cursor_shape: delta.cursor_shape,
            cursor: delta.cursor,
            tabline: delta.tabline,
            sidebar: delta.sidebar,
            body,
            status_bar: delta.status_bar,
            command_bar: delta.command_bar,
            hover_popup: delta.hover_popup,
            attention_toast: delta.attention_toast,
            git_prompt: delta.git_prompt,
            explorer_prompt: delta.explorer_prompt,
            agents_prompt: delta.agents_prompt,
            workspaces_prompt: delta.workspaces_prompt,
            term_comment_popup: delta.term_comment_popup,
            picker_modal: delta.picker_modal,
            global_search_modal: delta.global_search_modal,
            lsp_picker_modal: delta.lsp_picker_modal,
            global_toast: delta.global_toast,
        });

        self.current
            .as_ref()
            .ok_or_else(|| "ClientFrameCache missing frame after apply_delta".to_string())
    }
}

pub fn wrap_input_with_cursor(
    input: &str,
    cursor_display_w: usize,
    max_width: usize,
) -> (Vec<String>, usize, usize) {
    if max_width == 0 {
        return (vec![String::new()], 0, 0);
    }

    let mut lines: Vec<String> = Vec::new();
    let mut cur_line = String::new();
    let mut cur_w = 0usize;
    let mut seen_w = 0usize;
    let mut cursor_pos: Option<(usize, usize)> = None;

    let mut chars = input.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch == '\n' {
            chars.next();
            if cursor_pos.is_none() && seen_w >= cursor_display_w {
                cursor_pos = Some((cur_w, lines.len()));
            }
            lines.push(std::mem::take(&mut cur_line));
            cur_w = 0;
            continue;
        }

        if ch.is_whitespace() {
            chars.next();
            let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
            if cur_w + cw > max_width && !cur_line.is_empty() {
                lines.push(std::mem::take(&mut cur_line));
                cur_w = 0;
            }
            if cursor_pos.is_none() && seen_w >= cursor_display_w {
                cursor_pos = Some((cur_w, lines.len()));
            }
            cur_line.push(ch);
            cur_w += cw;
            seen_w += cw;
            continue;
        }

        let mut word = String::new();
        let mut word_w = 0usize;
        while let Some(&wc) = chars.peek() {
            if wc.is_whitespace() {
                break;
            }
            chars.next();
            word.push(wc);
            word_w += unicode_width::UnicodeWidthChar::width(wc).unwrap_or(0);
        }

        if cur_w + word_w <= max_width {
            for wc in word.chars() {
                let cw = unicode_width::UnicodeWidthChar::width(wc).unwrap_or(0);
                if cursor_pos.is_none() && seen_w >= cursor_display_w {
                    cursor_pos = Some((cur_w, lines.len()));
                }
                cur_line.push(wc);
                cur_w += cw;
                seen_w += cw;
            }
        } else if word_w <= max_width {
            if !cur_line.is_empty() {
                lines.push(std::mem::take(&mut cur_line));
                cur_w = 0;
            }
            for wc in word.chars() {
                let cw = unicode_width::UnicodeWidthChar::width(wc).unwrap_or(0);
                if cursor_pos.is_none() && seen_w >= cursor_display_w {
                    cursor_pos = Some((cur_w, lines.len()));
                }
                cur_line.push(wc);
                cur_w += cw;
                seen_w += cw;
            }
        } else {
            if !cur_line.is_empty() {
                lines.push(std::mem::take(&mut cur_line));
                cur_w = 0;
            }
            for wc in word.chars() {
                let cw = unicode_width::UnicodeWidthChar::width(wc).unwrap_or(0);
                if cur_w + cw > max_width && !cur_line.is_empty() {
                    lines.push(std::mem::take(&mut cur_line));
                    cur_w = 0;
                }
                if cursor_pos.is_none() && seen_w >= cursor_display_w {
                    cursor_pos = Some((cur_w, lines.len()));
                }
                cur_line.push(wc);
                cur_w += cw;
                seen_w += cw;
            }
        }
    }

    if cursor_pos.is_none() {
        if cur_w >= max_width {
            lines.push(std::mem::take(&mut cur_line));
            cursor_pos = Some((0, lines.len()));
        } else {
            cursor_pos = Some((cur_w, lines.len()));
        }
    }

    lines.push(cur_line);
    let (cx, cy) = cursor_pos.unwrap_or((0, 0));
    (lines, cx, cy)
}

fn wrap_text_variable_widths(text: &str, first_w: usize, cont_w: usize) -> Vec<String> {
    if first_w == 0 || cont_w == 0 {
        return vec![String::new()];
    }
    let mut out: Vec<String> = Vec::new();
    for paragraph in text.split('\n') {
        let mut cur = String::new();
        let mut cur_w = 0usize;
        let mut chars = paragraph.chars().peekable();
        while let Some(&ch) = chars.peek() {
            let budget = if out.is_empty() { first_w } else { cont_w };
            if ch.is_whitespace() {
                chars.next();
                if cur.is_empty() && !out.is_empty() {
                    continue;
                }
                let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
                if cur_w + cw <= budget {
                    cur.push(ch);
                    cur_w += cw;
                } else if !cur.is_empty() {
                    out.push(cur.trim_end().to_string());
                    cur.clear();
                    cur_w = 0;
                }
            } else {
                let mut word = String::new();
                let mut word_w = 0usize;
                while let Some(&wc) = chars.peek() {
                    if wc.is_whitespace() {
                        break;
                    }
                    chars.next();
                    word.push(wc);
                    word_w += unicode_width::UnicodeWidthChar::width(wc).unwrap_or(0);
                }

                if cur_w + word_w <= budget {
                    cur.push_str(&word);
                    cur_w += word_w;
                } else if word_w <= cont_w {
                    out.push(cur.trim_end().to_string());
                    cur.clear();
                    cur.push_str(&word);
                    cur_w = word_w;
                } else {
                    if !cur.is_empty() {
                        out.push(cur.trim_end().to_string());
                        cur.clear();
                        cur_w = 0;
                    }
                    for wc in word.chars() {
                        let w_budget = if out.is_empty() { first_w } else { cont_w };
                        let cw = unicode_width::UnicodeWidthChar::width(wc).unwrap_or(0);
                        if cur_w + cw > w_budget && !cur.is_empty() {
                            out.push(std::mem::take(&mut cur));
                            cur_w = 0;
                        }
                        cur.push(wc);
                        cur_w += cw;
                    }
                }
            }
        }
        out.push(cur.trim_end().to_string());
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

pub fn wrap_comment_visual_lines(
    first_prefix: &str,
    cont_prefix: &str,
    body: &str,
    max_w: usize,
) -> Vec<String> {
    if max_w == 0 {
        return Vec::new();
    }
    let first_pw = unicode_width::UnicodeWidthStr::width(first_prefix);
    let cont_pw = unicode_width::UnicodeWidthStr::width(cont_prefix);

    if first_pw >= max_w || cont_pw >= max_w {
        let combined = format!("{first_prefix}{body}");
        return wrap_text_variable_widths(&combined, max_w, max_w)
            .into_iter()
            .map(|mut s| {
                let w = unicode_width::UnicodeWidthStr::width(s.as_str());
                if w < max_w {
                    s.push_str(&" ".repeat(max_w - w));
                }
                s
            })
            .collect();
    }

    let first_avail = max_w - first_pw;
    let cont_avail = max_w - cont_pw;
    let body_lines = wrap_text_variable_widths(body, first_avail, cont_avail);
    let mut out = Vec::with_capacity(body_lines.len().max(1));
    for (idx, chunk) in body_lines.into_iter().enumerate() {
        let prefix = if idx == 0 { first_prefix } else { cont_prefix };
        let mut line = format!("{prefix}{chunk}");
        let w = unicode_width::UnicodeWidthStr::width(line.as_str());
        if w < max_w {
            line.push_str(&" ".repeat(max_w - w));
        }
        out.push(line);
    }
    if out.is_empty() {
        let mut line = first_prefix.to_string();
        let w = unicode_width::UnicodeWidthStr::width(line.as_str());
        if w < max_w {
            line.push_str(&" ".repeat(max_w - w));
        }
        out.push(line);
    }
    out
}

pub fn tail_window_to_width(s: &str, max_w: usize) -> (String, usize) {
    if max_w == 0 || s.is_empty() {
        return (String::new(), 0);
    }
    let clusters = iter_display_clusters(s);
    let mut kept = Vec::new();
    let mut used = 0usize;
    for &(_, _, w, cl) in clusters.iter().rev() {
        if w == 0 && cl.chars().all(char::is_control) {
            continue;
        }
        if used + w > max_w {
            break;
        }
        used += w;
        kept.push(if cl == "\t" { " " } else { cl });
    }
    let mut out = String::with_capacity(s.len().min(max_w * 4));
    for seg in kept.into_iter().rev() {
        out.push_str(seg);
    }
    (out, used)
}

pub fn terminal_session_status_badges(
    session: &TerminalSession,
    badge_info: (bool, usize, usize),
    is_active: bool,
    mode: Mode,
) -> String {
    let (in_alt_screen, display_offset, history_size) = badge_info;
    let comment_count = session.comments().len();
    let detached_count = session.detached_comment_count();
    let comment_badge = if comment_count == 0 {
        String::new()
    } else if comment_count == 1 {
        " [1 comment]".to_string()
    } else {
        format!(" [{comment_count} comments]")
    };
    let detached_badge = if detached_count > 0 && !(is_active && mode == Mode::Terminal) {
        format!(" [{detached_count} detached]")
    } else {
        String::new()
    };

    let state_badge = if is_active && mode == Mode::Terminal {
        if display_offset > 0 {
            format!(" [scrolled -{display_offset}]")
        } else {
            String::new()
        }
    } else if is_active {
        if let Some(code) = session.meta.exited {
            if session.meta.resume.is_some() {
                format!(" [EXITED {code} · R:resume]")
            } else {
                format!(" [EXITED {code} · R:restart]")
            }
        } else if in_alt_screen {
            " [COPY · ALT SCREEN · i:live]".to_string()
        } else if display_offset > 0 {
            format!(" [SCROLLBACK · -{display_offset}/{history_size} · i:live]")
        } else {
            " [SCROLLBACK · i:live]".to_string()
        }
    } else if let Some(code) = session.meta.exited {
        if session.meta.resume.is_some() {
            format!(" [EXITED {code} · R:resume]")
        } else {
            format!(" [EXITED {code} · R:restart]")
        }
    } else {
        String::new()
    };

    format!("{state_badge}{comment_badge}{detached_badge}")
}

pub fn cursor_shape_for_state(state: &AppState) -> CursorShape {
    if state.mode == Mode::GlobalSearch && state.global_search().is_some_and(|gs| gs.nav_mode) {
        return CursorShape::SteadyBlock;
    }
    if state.is_sidebar_filter_editing() {
        return CursorShape::SteadyBar;
    }
    match state.mode {
        Mode::Command | Mode::Insert | Mode::Search | Mode::Picker | Mode::GlobalSearch => {
            CursorShape::SteadyBar
        }
        Mode::Normal
        | Mode::Visual
        | Mode::VisualLine
        | Mode::VisualBlock
        | Mode::Explorer
        | Mode::GitSidebar
        | Mode::GitDiff
        | Mode::AgentsSidebar
        | Mode::WorkspacesSidebar
        | Mode::Terminal
        | Mode::LspPicker => CursorShape::SteadyBlock,
    }
}

fn append_zoom_badge(base_right: &str, state: &AppState, is_active_view: bool) -> String {
    if state.is_active_pane_zoomed() && is_active_view {
        let zoom_badge = if state.icon_style == "ascii" {
            "[zoom] spc z"
        } else {
            "⤢ zoomed · spc z"
        };
        if base_right.is_empty() {
            zoom_badge.to_string()
        } else {
            format!("{base_right}  {zoom_badge}")
        }
    } else {
        base_right.to_string()
    }
}

fn format_picker_path(path: &Path, cwd: Option<&Path>) -> String {
    if let Some(c) = cwd
        && let Ok(rel) = path.strip_prefix(c)
    {
        return rel.to_string_lossy().to_string();
    }
    path.to_string_lossy().to_string()
}

fn build_git_diff_frame(state: &AppState, diff_rect: LayoutRect) -> GitDiffFrame {
    let open_comments = state.git.review.open_count_total();
    let comment_str = if open_comments == 1 {
        ", 1 comment".to_string()
    } else if open_comments > 1 {
        format!(", {open_comments} comments")
    } else {
        String::new()
    };
    let diff_title = match state.git.view_mode {
        GitViewMode::WorkingTree => format!(
            "Continuous Diff ({} files, +{} -{}){comment_str}",
            state.git.diff_files.len(),
            state.git.total_additions,
            state.git.total_deletions,
        ),
        GitViewMode::Commits => {
            if let Some(commit) = state.git.selected_commit() {
                let prefix = format!("Commit {}: ", commit.short_sha);
                let suffix = format!(
                    " (+{} -{}){comment_str}",
                    state.git.total_additions, state.git.total_deletions
                );
                let max_title_w = diff_rect.width.saturating_sub(3) as usize;
                let fixed_w = unicode_width::UnicodeWidthStr::width(prefix.as_str())
                    + unicode_width::UnicodeWidthStr::width(suffix.as_str());
                if fixed_w + unicode_width::UnicodeWidthStr::width(commit.subject.as_str())
                    <= max_title_w
                {
                    format!("{prefix}{}{suffix}", commit.subject)
                } else if max_title_w > fixed_w + 2 {
                    let subj_budget = max_title_w - fixed_w;
                    let trunc_subj = truncate_to_width(&commit.subject, subj_budget);
                    format!("{prefix}{trunc_subj}{suffix}")
                } else {
                    truncate_to_width(&format!("{prefix}{}{suffix}", commit.subject), max_title_w)
                }
            } else {
                "Commits (empty)".to_string()
            }
        }
    };

    let (header, inner_rect) = if diff_rect.height >= 2 && diff_rect.width > 0 {
        let hdr_rect = LayoutRect {
            x: diff_rect.x,
            y: diff_rect.y,
            width: diff_rect.width,
            height: 1,
        };
        let is_active = state.mode == Mode::GitDiff;
        let hdr = PaneHeaderFrame {
            rect: hdr_rect,
            left_label: diff_title,
            dirty_suffix: None,
            right_label: state.git.branch.trim().to_string(),
            is_active,
            accent_mode: is_active.then_some(state.mode),
            is_preview: false,
        };
        (
            Some(hdr),
            LayoutRect {
                x: diff_rect.x,
                y: diff_rect.y + 1,
                width: diff_rect.width,
                height: diff_rect.height - 1,
            },
        )
    } else {
        (None, diff_rect)
    };

    if state.git.diff_rows.is_empty() {
        let msg = match state.git.view_mode {
            GitViewMode::WorkingTree => "Working tree clean — nothing to diff",
            GitViewMode::Commits => {
                if state.git.commits.is_empty() {
                    "No commits yet"
                } else {
                    "Empty commit — no file changes"
                }
            }
        };
        return GitDiffFrame {
            rect: diff_rect,
            header,
            inner_rect,
            empty_message: Some(msg.to_string()),
            rows: Vec::new(),
        };
    }

    if inner_rect.width == 0 || inner_rect.height == 0 {
        return GitDiffFrame {
            rect: diff_rect,
            header,
            inner_rect,
            empty_message: None,
            rows: Vec::new(),
        };
    }

    let is_nerd = state.icon_style == "nerd";
    let comment_lines_for = |comment_id: u64, max_w: usize| -> Vec<String> {
        let Some(comment) = state.git.comment_by_id(comment_id) else {
            return Vec::new();
        };
        let (first_prefix, cont_prefix) = if is_nerd {
            if comment.resolved {
                (
                    format!("          ▎ ✓ #{} [resolved] ", comment.id),
                    "          ▎   ",
                )
            } else {
                (
                    format!("          ▎ 💬 #{} [{}] ", comment.id, comment.author),
                    "          ▎   ",
                )
            }
        } else if comment.resolved {
            (
                format!("          | #{} [resolved] ", comment.id),
                "          |   ",
            )
        } else {
            (
                format!("          | #{} [{}] ", comment.id, comment.author),
                "          |   ",
            )
        };
        wrap_comment_visual_lines(&first_prefix, cont_prefix, &comment.body, max_w)
    };

    let viewport_h = inner_rect.height as usize;
    let max_w = inner_rect.width as usize;
    let row_visual_height = |idx: usize| -> usize {
        match state.git.diff_rows[idx].kind {
            DiffDisplayRowKind::Comment { comment_id } => {
                comment_lines_for(comment_id, max_w).len().max(1)
            }
            _ => 1,
        }
    };

    let cursor = state
        .git
        .diff_cursor
        .min(state.git.diff_rows.len().saturating_sub(1));
    let mut start = state
        .git
        .diff_scroll
        .min(state.git.diff_rows.len().saturating_sub(1));
    if cursor < start {
        start = cursor;
    }
    let mut needed: usize = (start..=cursor).map(&row_visual_height).sum();
    while needed > viewport_h && start < cursor {
        needed = needed.saturating_sub(row_visual_height(start));
        start += 1;
    }

    let mut rows = Vec::new();
    let mut y_offset = 0usize;
    let mut actual_idx = start;
    while actual_idx < state.git.diff_rows.len() && y_offset < viewport_h {
        let row = &state.git.diff_rows[actual_idx];
        let is_cursor = actual_idx == cursor;
        match &row.kind {
            DiffDisplayRowKind::FileHeader { file_idx } => {
                let f_info = &state.git.diff_files[*file_idx];
                let section_label = match f_info.section {
                    GitSection::Staged => "Staged".to_string(),
                    GitSection::Unstaged => "Unstaged".to_string(),
                    GitSection::Untracked => "Untracked".to_string(),
                    GitSection::Committed => state
                        .git
                        .selected_commit()
                        .map(|c| format!("Commit {}", c.short_sha))
                        .unwrap_or_else(|| "Commit".to_string()),
                };
                rows.push(GitDiffRowFrame {
                    is_cursor,
                    kind: GitDiffRowKindFrame::FileHeader {
                        path: row.path.clone(),
                        additions: f_info.additions,
                        deletions: f_info.deletions,
                        section_label,
                    },
                });
                y_offset += 1;
            }
            DiffDisplayRowKind::HunkHeader { file_idx, hunk_idx } => {
                let txt = state.git.diff_files[*file_idx].hunks[*hunk_idx]
                    .header
                    .trim_end();
                rows.push(GitDiffRowFrame {
                    is_cursor,
                    kind: GitDiffRowKindFrame::HunkHeader {
                        header: truncate_to_width(txt, max_w),
                    },
                });
                y_offset += 1;
            }
            DiffDisplayRowKind::Line {
                file_idx,
                hunk_idx,
                line_idx,
            } => {
                let old_s = row.old_line.map(|n| n.to_string()).unwrap_or_default();
                let new_s = row.new_line.map(|n| n.to_string()).unwrap_or_default();
                let line_info = &state.git.diff_files[*file_idx].hunks[*hunk_idx].lines[*line_idx];
                let sign = match line_info.kind {
                    DiffLineKind::Added => "+",
                    DiffLineKind::Removed => "-",
                    _ => " ",
                };
                let gutter = format!("{old_s:>4} {new_s:>4}  {sign} ");
                let gutter_w = unicode_width::UnicodeWidthStr::width(gutter.as_str()) as u16;
                let text_w = inner_rect.width.saturating_sub(gutter_w);
                let txt = line_info.text.trim_end();
                let scroll_x = state.git.diff_scroll_x;
                let display_text = if txt.chars().count() > scroll_x {
                    let skipped: String = txt.chars().skip(scroll_x).collect();
                    truncate_to_width(&skipped, text_w as usize)
                } else {
                    String::new()
                };
                rows.push(GitDiffRowFrame {
                    is_cursor,
                    kind: GitDiffRowKindFrame::Line {
                        kind: line_info.kind.clone(),
                        old_line: row.old_line,
                        new_line: row.new_line,
                        display_text,
                    },
                });
                y_offset += 1;
            }
            DiffDisplayRowKind::Comment { comment_id } => {
                if let Some(comment) = state.git.comment_by_id(*comment_id) {
                    let mut wrapped_lines = comment_lines_for(*comment_id, max_w);
                    let rem = viewport_h.saturating_sub(y_offset);
                    if wrapped_lines.len() > rem {
                        wrapped_lines.truncate(rem);
                    }
                    y_offset += wrapped_lines.len();
                    rows.push(GitDiffRowFrame {
                        is_cursor,
                        kind: GitDiffRowKindFrame::Comment {
                            resolved: comment.resolved,
                            wrapped_lines,
                        },
                    });
                }
            }
            DiffDisplayRowKind::Blank => {
                rows.push(GitDiffRowFrame {
                    is_cursor,
                    kind: GitDiffRowKindFrame::Blank,
                });
                y_offset += 1;
            }
        }
        actual_idx += 1;
    }

    GitDiffFrame {
        rect: diff_rect,
        header,
        inner_rect,
        empty_message: None,
        rows,
    }
}

fn build_pane_frame(
    state: &AppState,
    pane_id: PaneId,
    lr: LayoutRect,
    show_header: bool,
) -> Option<(PaneFrame, Option<(u16, u16)>)> {
    let view = state.pane_view(pane_id)?;
    let is_zoomed = view.is_active && state.is_active_pane_zoomed();

    if lr.width == 0 || lr.height == 0 {
        let inner = compute_pane_layout_with_header_rect(lr, view.buffer.line_count(), show_header);
        let content = if let Some(session) = view.terminal {
            let mut snap = session.snapshot();
            snap.cells.clear();
            PaneContentFrame::Terminal(TerminalPaneFrame {
                inner,
                header: None,
                snapshot: snap,
                show_vi_cursor: false,
                comment_strips: Vec::new(),
                cursor_offset: None,
            })
        } else {
            PaneContentFrame::Editor(EditorPaneFrame {
                inner,
                header: None,
                wrap: state.wrap,
                top_row_offset: view.viewport.top_row_offset,
                cursor_line: view.cursor.line,
                show_cursorline: false,
                relative_number: state.relative_number && view.is_active,
                use_diag_dot: state.icon_style == "nerd",
                preview_highlight_line: None,
                line_severities: Vec::new(),
                bracket_targets: [None, None],
                visual_rows: Vec::new(),
                welcome: None,
                cursor_offset: None,
            })
        };
        let rev = compute_pane_rev(
            pane_id,
            lr,
            view.is_active,
            is_zoomed,
            view.is_preview,
            &content,
        );
        return Some((
            PaneFrame {
                pane_id,
                rect: lr,
                is_active: view.is_active,
                is_zoomed,
                is_preview: view.is_preview,
                rev,
                content,
            },
            None,
        ));
    }

    let inner = compute_pane_layout_with_header_rect(lr, view.buffer.line_count(), show_header);

    if let Some(session) = view.terminal {
        let mut snap = session.snapshot();
        let header = inner.header.map(|hdr_rect| {
            let base_title = session.meta.display_title();
            let badges = terminal_session_status_badges(
                session,
                (snap.in_alt_screen, snap.display_offset, snap.history_size),
                view.is_active,
                state.mode,
            );
            let left_label = format!("{base_title}{badges}");
            let base_right = if session.meta.exited.is_none()
                && view.is_active
                && state.mode == Mode::Terminal
            {
                "live"
            } else {
                ""
            };
            let right_label = append_zoom_badge(base_right, state, view.is_active);
            PaneHeaderFrame {
                rect: hdr_rect,
                left_label,
                dirty_suffix: None,
                right_label,
                is_active: view.is_active,
                accent_mode: view.is_active.then_some(state.mode),
                is_preview: false,
            }
        });

        let viewport_h = inner.content.height as usize;
        let max_w = inner.content.width as usize;
        let show_vi_cursor = view.is_active && state.mode != Mode::Terminal;

        let mut raw_strips: Vec<TerminalCommentStripFrame> = Vec::new();
        if viewport_h > 0 && max_w > 0 && state.mode != Mode::Terminal {
            let visible_comments = session.visible_comments_for_snapshot();
            let is_nerd = state.icon_style == "nerd";
            for &(vis_row, anchor) in &visible_comments {
                if vis_row >= snap.cells.len() {
                    continue;
                }
                let sent_tag = if anchor.delivered { " [sent]" } else { "" };
                let (first_prefix, cont_prefix) = if is_nerd {
                    if anchor.resolved {
                        (
                            format!(" ▎ ✓ #{} [resolved]{sent_tag} ", anchor.comment_id),
                            " ▎   ",
                        )
                    } else {
                        (
                            format!(
                                " ▎ 💬 #{} [{}]{sent_tag} ",
                                anchor.comment_id, anchor.author
                            ),
                            " ▎   ",
                        )
                    }
                } else if anchor.resolved {
                    (
                        format!(" | #{} [resolved]{sent_tag} ", anchor.comment_id),
                        " |   ",
                    )
                } else {
                    (
                        format!(" | #{} [{}]{sent_tag} ", anchor.comment_id, anchor.author),
                        " |   ",
                    )
                };
                let wrapped_lines =
                    wrap_comment_visual_lines(&first_prefix, cont_prefix, &anchor.body, max_w);
                if !wrapped_lines.is_empty() {
                    raw_strips.push(TerminalCommentStripFrame {
                        vis_row,
                        resolved: anchor.resolved,
                        wrapped_lines,
                    });
                }
            }
        }

        let mut start_snap_row = 0usize;
        if !raw_strips.is_empty()
            && show_vi_cursor
            && let Some((vi_row, _)) = snap.vi_cursor
            && vi_row < snap.cells.len()
        {
            let row_total_h = |r: usize| -> usize {
                1 + raw_strips
                    .iter()
                    .filter(|s| s.vis_row == r)
                    .map(|s| s.wrapped_lines.len())
                    .sum::<usize>()
            };
            let selected_row_h = row_total_h(vi_row).min(viewport_h);
            let mut needed: usize =
                (start_snap_row..vi_row).map(&row_total_h).sum::<usize>() + selected_row_h;
            while needed > viewport_h && start_snap_row < vi_row {
                needed = needed.saturating_sub(row_total_h(start_snap_row));
                start_snap_row += 1;
            }
        }

        let end_snap_row = (start_snap_row + viewport_h).min(snap.cells.len());
        if viewport_h == 0 || max_w == 0 {
            snap.cells.clear();
        } else {
            if start_snap_row > 0 || snap.cells.len() > end_snap_row {
                snap.cells = snap.cells[start_snap_row..end_snap_row].to_vec();
            }
            for row_cells in &mut snap.cells {
                if row_cells.len() > max_w {
                    row_cells.truncate(max_w);
                }
            }
        }
        if start_snap_row > 0 {
            snap.vi_cursor = snap
                .vi_cursor
                .and_then(|(r, c)| r.checked_sub(start_snap_row).map(|nr| (nr, c)));
            snap.cursor.0 = snap.cursor.0.saturating_sub(start_snap_row);
        }

        let mut screen_y = 0usize;
        let mut kept_rows = 0usize;
        let mut vi_cursor_screen_row: Option<usize> = None;
        let mut comment_strips: Vec<TerminalCommentStripFrame> = Vec::new();
        let mut raw_strips: Vec<Option<TerminalCommentStripFrame>> =
            raw_strips.into_iter().map(Some).collect();

        for row_idx in 0..snap.cells.len() {
            if screen_y >= viewport_h {
                break;
            }
            kept_rows = row_idx + 1;
            if show_vi_cursor && snap.vi_cursor.is_some_and(|(r, _)| r == row_idx) {
                vi_cursor_screen_row = Some(screen_y);
            }
            screen_y += 1;
            let orig_row = start_snap_row + row_idx;
            for slot in &mut raw_strips {
                if screen_y >= viewport_h {
                    break;
                }
                if slot.as_ref().is_some_and(|s| s.vis_row == orig_row)
                    && let Some(mut s) = slot.take()
                {
                    s.vis_row = row_idx;
                    let remaining = viewport_h - screen_y;
                    if s.wrapped_lines.len() > remaining {
                        s.wrapped_lines.truncate(remaining);
                    }
                    screen_y += s.wrapped_lines.len();
                    if !s.wrapped_lines.is_empty() {
                        comment_strips.push(s);
                    }
                }
            }
        }
        snap.cells.truncate(kept_rows);

        let mut cursor_offset = None;
        if view.is_active && state.term_comment_prompt.is_none() && viewport_h > 0 && max_w > 0 {
            if state.mode == Mode::Terminal {
                if snap.cursor_visible {
                    let (cur_row, cur_col) = snap.cursor;
                    if cur_row < viewport_h && cur_col < max_w {
                        cursor_offset = Some((cur_col as u16, cur_row as u16));
                    }
                }
            } else if matches!(
                state.mode,
                Mode::Normal | Mode::Visual | Mode::VisualLine | Mode::VisualBlock
            ) && let Some((_, vi_col)) = snap.vi_cursor
                && let Some(cur_screen_row) = vi_cursor_screen_row
                && cur_screen_row < viewport_h
                && vi_col < max_w
            {
                cursor_offset = Some((vi_col as u16, cur_screen_row as u16));
            }
        }

        let screen_cursor =
            cursor_offset.map(|(cx, cy)| (inner.content.x + cx, inner.content.y + cy));
        let content = PaneContentFrame::Terminal(TerminalPaneFrame {
            inner,
            header,
            snapshot: snap,
            show_vi_cursor,
            comment_strips,
            cursor_offset,
        });
        let rev = compute_pane_rev(
            pane_id,
            lr,
            view.is_active,
            is_zoomed,
            view.is_preview,
            &content,
        );
        return Some((
            PaneFrame {
                pane_id,
                rect: lr,
                is_active: view.is_active,
                is_zoomed,
                is_preview: view.is_preview,
                rev,
                content,
            },
            screen_cursor,
        ));
    }

    let header = inner.header.map(|hdr_rect| {
        let disp_name = if view.buffer.display_name().is_empty() {
            "[No Name]".to_string()
        } else {
            view.buffer.display_name()
        };
        let dirty_suffix = if view.is_dirty {
            Some(if state.icon_style == "ascii" {
                " *".to_string()
            } else {
                " •".to_string()
            })
        } else {
            None
        };
        let right_diag = if state.lsp.config().diagnostics {
            let diags = state.diagnostics_for_doc(view.doc_id);
            let mut errs = 0usize;
            let mut warns = 0usize;
            for d in diags {
                match d.severity.unwrap_or(DiagnosticSeverity::Error) {
                    DiagnosticSeverity::Error => errs += 1,
                    DiagnosticSeverity::Warning => warns += 1,
                    _ => {}
                }
            }
            match (errs > 0, warns > 0) {
                (true, true) => format!("E:{errs} W:{warns}"),
                (true, false) => format!("E:{errs}"),
                (false, true) => format!("W:{warns}"),
                (false, false) => String::new(),
            }
        } else {
            String::new()
        };
        let base_right = if view.is_preview {
            if right_diag.is_empty() {
                "preview  q:close".to_string()
            } else {
                format!("{right_diag}  preview  q:close")
            }
        } else {
            right_diag
        };
        let right_label = append_zoom_badge(&base_right, state, view.is_active);
        PaneHeaderFrame {
            rect: hdr_rect,
            left_label: disp_name,
            dirty_suffix,
            right_label,
            is_active: view.is_active,
            accent_mode: view.is_active.then_some(state.mode),
            is_preview: view.is_preview,
        }
    });

    let visual_rows = if inner.text.height > 0 {
        let mut rows = state.render_pane_visual_rows(
            pane_id,
            inner.text.width as usize,
            inner.text.height as usize,
        );
        if rows.len() > inner.text.height as usize {
            rows.truncate(inner.text.height as usize);
        }
        rows
    } else {
        Vec::new()
    };

    let mut line_severities: Vec<(usize, DiagnosticSeverity)> = Vec::new();
    if state.lsp.config().diagnostics && inner.text.height > 0 {
        let diags = state.diagnostics_for_doc(view.doc_id);
        if !diags.is_empty() {
            let top_line = visual_rows.first().map(|r| r.line_idx).unwrap_or(0);
            let bottom_line = top_line + inner.text.height as usize;
            let start_idx = diags.partition_point(|d| (d.range.start.line as usize) < top_line);
            for diag in &diags[start_idx..] {
                let line = diag.range.start.line as usize;
                if line > bottom_line {
                    break;
                }
                let sev = diag.severity.unwrap_or(DiagnosticSeverity::Error);
                match line_severities.binary_search_by_key(&line, |&(l, _)| l) {
                    Ok(pos) => {
                        if (sev as u8) < (line_severities[pos].1 as u8) {
                            line_severities[pos].1 = sev;
                        }
                    }
                    Err(pos) => line_severities.insert(pos, (line, sev)),
                }
            }
        }
    }

    let bracket_targets: [Option<(usize, usize, usize)>; 2] =
        if view.is_active && inner.text.width > 0 {
            if let Some((b1, b2)) = state.active_matching_brackets() {
                let text_w = inner.text.width as usize;
                let map_pos = |(bl, bc): (usize, usize)| -> Option<(usize, usize, usize)> {
                    if state.wrap {
                        let (sub_row, screen_col) = cursor_visual_pos(view.buffer, bl, bc, text_w);
                        (screen_col < text_w).then_some((bl, sub_row, screen_col))
                    } else {
                        let disp_col = view.buffer.display_col_for_grapheme(bl, bc);
                        let left_col = view.viewport.left_col;
                        (disp_col >= left_col && disp_col < left_col.saturating_add(text_w))
                            .then(|| (bl, 0, disp_col - left_col))
                    }
                };
                [map_pos(b1), map_pos(b2)]
            } else {
                [None, None]
            }
        } else {
            [None, None]
        };

    let welcome = if view.show_welcome && inner.text.width >= 28 && inner.text.height >= 7 {
        let root_str = short_tilde_path(&state.root_dir);
        let branch_str = state.git.branch.trim();
        let context_label = if branch_str.is_empty() {
            root_str
        } else {
            format!("{root_str} · {branch_str}")
        };
        let recent_workspaces = state
            .recent_workspaces_snapshot
            .iter()
            .take(5)
            .map(|entry| WelcomeRecentEntry {
                name: entry.name.clone(),
                short_path: short_tilde_path(&entry.root_dir),
                branch_hint: entry.branch_hint.clone(),
                waiting_count: entry.waiting_count,
            })
            .collect();
        Some(WelcomeFrame {
            version: env!("CARGO_PKG_VERSION").to_string(),
            context_label,
            use_ascii_dot: state.icon_style == "ascii",
            recent_workspaces,
        })
    } else {
        None
    };

    let hide_cursor_for_hover = state.hover_popup().is_some_and(|h| h.focused);
    let mut cursor_offset = None;
    if view.is_active
        && !hide_cursor_for_hover
        && matches!(
            state.mode,
            Mode::Normal | Mode::Insert | Mode::Visual | Mode::VisualLine | Mode::VisualBlock
        )
        && let Some((cx, cy)) = state.pane_cursor_screen_pos(
            pane_id,
            inner.text.width as usize,
            inner.text.height as usize,
        )
        && cx < inner.text.width
        && cy < inner.text.height
    {
        cursor_offset = Some((cx, cy));
    }

    let show_cursorline = view.is_active && matches!(state.mode, Mode::Normal | Mode::Insert);
    let preview_highlight_line = state
        .preview_highlight_line
        .and_then(|(doc_id, line)| (doc_id == view.doc_id).then_some(line));

    let screen_cursor = cursor_offset.map(|(cx, cy)| (inner.text.x + cx, inner.text.y + cy));
    let content = PaneContentFrame::Editor(EditorPaneFrame {
        inner,
        header,
        wrap: state.wrap,
        top_row_offset: view.viewport.top_row_offset,
        cursor_line: view.cursor.line,
        show_cursorline,
        relative_number: state.relative_number && view.is_active,
        use_diag_dot: state.icon_style == "nerd",
        preview_highlight_line,
        line_severities,
        bracket_targets,
        visual_rows,
        welcome,
        cursor_offset,
    });
    let rev = compute_pane_rev(
        pane_id,
        lr,
        view.is_active,
        is_zoomed,
        view.is_preview,
        &content,
    );

    Some((
        PaneFrame {
            pane_id,
            rect: lr,
            is_active: view.is_active,
            is_zoomed,
            is_preview: view.is_preview,
            rev,
            content,
        },
        screen_cursor,
    ))
}

fn build_sidebar_frame(
    state: &AppState,
    exp_rect: LayoutRect,
) -> (Option<SidebarFrame>, Option<(u16, u16)>) {
    if exp_rect.width == 0 || exp_rect.height == 0 {
        return (None, None);
    }

    let sl = compute_sidebar_layout_rect(exp_rect, state.transparent_bg);
    let active_tab = match state.sidebar {
        SidebarKind::Workspaces => SidebarKind::Workspaces,
        SidebarKind::Git => SidebarKind::Git,
        SidebarKind::Agents => SidebarKind::Agents,
        SidebarKind::Files | SidebarKind::None => SidebarKind::Files,
    };

    let any_attention =
        state.agents_panel.entries.iter().any(|e| {
            e.needs_attention || matches!(e.status, AgentState::Blocked | AgentState::Error)
        }) || state.buffer_summaries().iter().any(|b| {
            b.needs_attention
                || matches!(
                    b.agent_status,
                    Some(AgentState::Blocked | AgentState::Error)
                )
        });

    let right_pad = u16::from(!state.transparent_bg && sl.body.width >= 4);
    let mut filter_cursor = None;

    let sub_header = if let Some(f) = state.active_sidebar_filter().filter(|f| f.active) {
        if let Some(f_rect) = sl.filter_row
            && f_rect.width > 0
            && f_rect.height > 0
        {
            let draw_w = f_rect.width.saturating_sub(right_pad);
            if draw_w > 0 {
                let prefix_w = 4usize;
                let avail_w = (draw_w as usize).saturating_sub(prefix_w);
                let (win_text, cursor_col) = f.prompt.horizontal_window(avail_w);
                let show_cursor = state.is_sidebar_filter_editing();
                if show_cursor {
                    let cursor_off = prefix_w.saturating_add(cursor_col);
                    let clamped_off = cursor_off.min(draw_w.saturating_sub(1) as usize);
                    filter_cursor = Some((f_rect.x.saturating_add(clamped_off as u16), f_rect.y));
                }
                Some(SidebarSubHeaderFrame::Filter {
                    editing: f.editing,
                    window_text: win_text.to_string(),
                    cursor_col,
                    show_cursor,
                })
            } else {
                None
            }
        } else {
            None
        }
    } else if sl.filter_row.is_some_and(|r| r.width > 0) {
        match active_tab {
            SidebarKind::Git => Some(SidebarSubHeaderFrame::Label(match state.git.view_mode {
                GitViewMode::WorkingTree => "  changes · tab commits".to_string(),
                GitViewMode::Commits => "  commits · tab changes".to_string(),
            })),
            SidebarKind::Agents => {
                let scope_label = match state.agents_panel.scope {
                    InboxScope::AllWorkspaces => "all",
                    InboxScope::CurrentWorkspace => "current",
                };
                let label = if state.agents_panel.filter != SessionFilter::All {
                    format!(
                        "  {scope_label} · {}",
                        state.agents_panel.filter.label().to_lowercase()
                    )
                } else {
                    format!("  scope: {scope_label} · tab switch")
                };
                Some(SidebarSubHeaderFrame::Label(label))
            }
            SidebarKind::Files | SidebarKind::Workspaces | SidebarKind::None => None,
        }
    } else {
        None
    };

    let inner_w = sl.body.width.saturating_sub(right_pad);
    let inner_h = sl.body.height as usize;

    let body = match active_tab {
        SidebarKind::Git => {
            let focused = state.mode == Mode::GitSidebar;
            let git_body = if state.git.view_mode == GitViewMode::Commits {
                if state.git.commits.is_empty() || inner_w == 0 || inner_h == 0 {
                    GitSidebarBodyFrame::Commits {
                        empty: state.git.commits.is_empty(),
                        rows: Vec::new(),
                    }
                } else {
                    let start = state.git.commit_scroll.min(state.git.commits.len());
                    let end = (start + inner_h).min(state.git.commits.len());
                    let rows = (start..end)
                        .map(|idx| {
                            let c = &state.git.commits[idx];
                            GitCommitRowFrame {
                                short_sha: c.short_sha.clone(),
                                subject: c.subject.clone(),
                                is_selected: idx == state.git.commit_selected,
                            }
                        })
                        .collect();
                    GitSidebarBodyFrame::Commits { empty: false, rows }
                }
            } else if inner_w == 0 || inner_h == 0 {
                GitSidebarBodyFrame::WorkingTree { rows: Vec::new() }
            } else {
                let start = state.git.sidebar_scroll.min(state.git.sidebar_items.len());
                let end = (start + inner_h).min(state.git.sidebar_items.len());
                let rows = (start..end)
                    .map(|idx| {
                        let is_selected = idx == state.git.sidebar_selected;
                        match &state.git.sidebar_items[idx] {
                            GitSidebarItem::Header { title, count, .. } => {
                                GitStatusRowFrame::Header {
                                    title: title.clone(),
                                    count: *count,
                                    is_selected,
                                }
                            }
                            GitSidebarItem::File(f) => {
                                let name = Path::new(&f.path)
                                    .file_name()
                                    .map(|n| n.to_string_lossy().to_string())
                                    .unwrap_or_default();
                                GitStatusRowFrame::File {
                                    name,
                                    status_char: f.status_char,
                                    open_comments: state.git.review.open_count_for_file(&f.path),
                                    is_selected,
                                }
                            }
                        }
                    })
                    .collect();
                GitSidebarBodyFrame::WorkingTree { rows }
            };
            SidebarBodyFrame::Git {
                focused,
                body: git_body,
            }
        }
        SidebarKind::Agents => {
            let focused = state.mode == Mode::AgentsSidebar;
            if state.agents_panel.entries.is_empty() || inner_w == 0 || inner_h == 0 {
                SidebarBodyFrame::Agents {
                    focused,
                    empty: state.agents_panel.entries.is_empty(),
                    rows: Vec::new(),
                }
            } else {
                let show_ws_tag = state.agents_panel.scope == InboxScope::AllWorkspaces
                    && state
                        .agents_panel
                        .entries
                        .iter()
                        .any(|e| !e.is_current_workspace);
                let max_w = inner_w as usize;
                let mut all_rows: Vec<(Option<usize>, AgentsSidebarRowFrame)> = Vec::new();
                let mut emitted_section: Option<&'static str> = None;

                for (entry_idx, entry) in state.agents_panel.entries.iter().enumerate() {
                    let section_label =
                        match inbox_section_rank(entry.status, entry.needs_attention) {
                            0 => "  waiting for input",
                            1 => "  active",
                            _ => "  idle",
                        };
                    if emitted_section != Some(section_label) {
                        emitted_section = Some(section_label);
                        all_rows.push((
                            None,
                            AgentsSidebarRowFrame::SectionHeader(section_label.to_string()),
                        ));
                    }

                    let is_selected = entry_idx == state.agents_panel.selected;
                    let workspace_tag = if show_ws_tag && !entry.workspace_name.trim().is_empty() {
                        Some(sanitize_single_line(&entry.workspace_name))
                    } else {
                        None
                    };

                    all_rows.push((
                        Some(entry_idx),
                        AgentsSidebarRowFrame::Session {
                            title: entry.title.clone(),
                            status: entry.status,
                            attention_kind: entry.attention_kind,
                            progress: entry.progress,
                            needs_attention: entry.needs_attention,
                            exited: entry.exited,
                            resumable: entry.resumable,
                            workspace_tag,
                            is_selected,
                        },
                    ));

                    let expand_subtitle = is_selected
                        || entry.needs_attention
                        || matches!(entry.status, AgentState::Blocked | AgentState::Error);
                    if expand_subtitle
                        && let Some(msg) =
                            entry.status_msg.as_deref().filter(|m| !m.trim().is_empty())
                        && max_w > 4
                    {
                        all_rows.push((
                            Some(entry_idx),
                            AgentsSidebarRowFrame::Subtitle {
                                text: msg.trim().to_string(),
                                is_selected,
                            },
                        ));
                    }
                }

                let selected_idx = state.agents_panel.selected;
                let selected_first_row = all_rows
                    .iter()
                    .position(|(idx, _)| *idx == Some(selected_idx))
                    .unwrap_or(0);
                let selected_last_row = all_rows
                    .iter()
                    .rposition(|(idx, _)| *idx == Some(selected_idx))
                    .unwrap_or(selected_first_row);

                let mut start_row = state
                    .agents_panel
                    .scroll
                    .min(all_rows.len().saturating_sub(1));
                if selected_last_row - selected_first_row + 1 > inner_h {
                    start_row = selected_first_row;
                } else {
                    if selected_first_row < start_row {
                        start_row = selected_first_row;
                    }
                    if selected_last_row >= start_row + inner_h {
                        start_row = selected_last_row + 1 - inner_h;
                    }
                    if start_row > 0
                        && all_rows[start_row - 1].0.is_none()
                        && selected_last_row < start_row - 1 + inner_h
                    {
                        start_row -= 1;
                    }
                }

                let rows = all_rows
                    .into_iter()
                    .skip(start_row)
                    .take(inner_h)
                    .map(|(_, r)| r)
                    .collect();
                SidebarBodyFrame::Agents {
                    focused,
                    empty: false,
                    rows,
                }
            }
        }
        SidebarKind::Workspaces => {
            let focused = state.mode == Mode::WorkspacesSidebar;
            let total = state.workspaces_sidebar.rows.len();
            if total == 0 || inner_w == 0 || inner_h == 0 {
                SidebarBodyFrame::Workspaces {
                    focused,
                    empty: total == 0,
                    rows: Vec::new(),
                }
            } else {
                let max_start = total.saturating_sub(inner_h);
                let mut start = state.workspaces_sidebar.scroll.min(max_start);
                let sel = state.workspaces_sidebar.selected.min(total - 1);
                if sel < start {
                    start = sel;
                } else if sel >= start + inner_h {
                    start = sel + 1 - inner_h;
                }
                let end = (start + inner_h).min(total);
                let rows = (start..end)
                    .map(|idx| match &state.workspaces_sidebar.rows[idx] {
                        WorkspacesSidebarItem::SectionHeader(label) => {
                            WorkspacesSidebarRowFrame::SectionHeader(label.clone())
                        }
                        WorkspacesSidebarItem::WorkspaceRow {
                            name,
                            branch_hint,
                            pinned,
                            is_active,
                            is_live,
                            waiting_count,
                            ..
                        } => WorkspacesSidebarRowFrame::Workspace {
                            name: name.clone(),
                            branch_hint: branch_hint.clone(),
                            pinned: *pinned,
                            is_active: *is_active,
                            is_live: *is_live,
                            waiting_count: *waiting_count,
                            is_selected: idx == state.workspaces_sidebar.selected,
                        },
                    })
                    .collect();
                SidebarBodyFrame::Workspaces {
                    focused,
                    empty: false,
                    rows,
                }
            }
        }
        SidebarKind::Files | SidebarKind::None => {
            let focused = state.mode == Mode::Explorer;
            let rows = if inner_w == 0 || inner_h == 0 {
                Vec::new()
            } else {
                let start = state.explorer.scroll_top.min(state.explorer.entries.len());
                let end = (start + inner_h).min(state.explorer.entries.len());
                state.explorer.entries[start..end]
                    .iter()
                    .enumerate()
                    .map(|(i, entry)| {
                        let actual_idx = start + i;
                        let clipboard_cut = state
                            .explorer
                            .clipboard
                            .as_ref()
                            .filter(|c| c.path == entry.path)
                            .map(|c| c.cut);
                        ExplorerRowFrame {
                            name: entry.name.clone(),
                            is_dir: entry.is_dir,
                            depth: entry.depth,
                            expanded: entry.expanded,
                            is_selected: actual_idx == state.explorer.selected,
                            clipboard_cut,
                        }
                    })
                    .collect()
            };
            SidebarBodyFrame::Files { focused, rows }
        }
    };

    (
        Some(SidebarFrame {
            layout: sl,
            active_tab,
            any_attention,
            sub_header,
            body,
            git_view_mode: state.git.view_mode,
        }),
        filter_cursor,
    )
}

fn build_status_bar_frame(state: &AppState, status_rect: LayoutRect) -> Option<StatusBarFrame> {
    if status_rect.width == 0 || status_rect.height == 0 {
        return None;
    }

    let file_name = if matches!(state.mode, Mode::GitSidebar | Mode::GitDiff) || state.git.active {
        state.git.branch.clone()
    } else if let Some(term) = state.terminal.as_ref() {
        let badges =
            terminal_session_status_badges(term, term.status_badge_info(), true, state.mode);
        format!("{}{badges}", term.meta.display_title())
    } else if state.buffer.display_name().is_empty() {
        "[No Name]".to_string()
    } else {
        state.buffer.display_name()
    };
    let ro = if state.buffer.is_read_only() {
        " [RO]"
    } else {
        ""
    };
    let dirty = if state.is_dirty() { " [+]" } else { "" };
    let buf_pos = if state.doc_count() > 1 {
        let pos = state
            .buffer_summaries()
            .iter()
            .position(|b| b.is_active)
            .map(|i| i + 1)
            .unwrap_or(1);
        format!(" [buf {pos}/{}]", state.doc_count())
    } else {
        String::new()
    };

    let (cur_line_num, cur_col_num) = if let Some(term) = state.terminal.as_ref() {
        let (row, col) = if state.mode == Mode::Terminal {
            term.cursor_pos()
        } else {
            term.vi_cursor_abs_pos()
        };
        (row + 1, col + 1)
    } else {
        (state.cursor.line + 1, state.cursor.col + 1)
    };

    let right_status = if let Some(pending) = state.key_mapper.pending_keys() {
        format!("{pending}  {cur_line_num}:{cur_col_num}  ")
    } else {
        format!("{cur_line_num}:{cur_col_num}  ")
    };

    let (lsp_label, diag_errors, diag_warnings) = if state.lsp.config().diagnostics {
        let (e, w) = state.active_diagnostic_counts();
        (state.active_lsp_status_label(), e, w)
    } else {
        (None, 0, 0)
    };

    Some(StatusBarFrame {
        mode: state.mode,
        file_label: format!("{file_name}{dirty}{ro}"),
        buf_pos,
        lsp_label,
        diag_errors,
        diag_warnings,
        right_status,
    })
}

fn build_command_bar_frame(
    state: &AppState,
    cmd_rect: LayoutRect,
) -> (Option<CommandBarFrame>, Option<(u16, u16)>) {
    if cmd_rect.width == 0 || cmd_rect.height == 0 {
        return (None, None);
    }

    match state.mode {
        Mode::Command => {
            let cx = (1 + state.prompt_cursor_display_width())
                .min(cmd_rect.width.saturating_sub(1) as usize) as u16;
            (
                Some(CommandBarFrame::CommandInput {
                    input: state.command_prompt.input().to_string(),
                    cursor_x: cx,
                }),
                Some((cmd_rect.x + cx, cmd_rect.y)),
            )
        }
        Mode::Search => {
            let cx = (1 + state.prompt_cursor_display_width())
                .min(cmd_rect.width.saturating_sub(1) as usize) as u16;
            (
                Some(CommandBarFrame::SearchInput {
                    forward: state.search.active_direction == SearchDirection::Forward,
                    input: state.search.input.clone(),
                    cursor_x: cx,
                }),
                Some((cmd_rect.x + cx, cmd_rect.y)),
            )
        }
        Mode::Picker | Mode::GlobalSearch | Mode::LspPicker => (Some(CommandBarFrame::Blank), None),
        _ => {
            if let Some(msg) = &state.message {
                return (
                    Some(CommandBarFrame::Message {
                        kind: msg.kind.clone(),
                        text: msg.text.clone(),
                    }),
                    None,
                );
            }
            let idle_hints: &[(&str, &str)] = match state.mode {
                Mode::Normal if state.is_clean_preview_pane_active() => &[
                    ("q", "close preview"),
                    ("spc ff", "files"),
                    ("spc w", "workspaces"),
                    ("spc a", "inbox"),
                ],
                Mode::Normal => &[
                    ("spc ff", "files"),
                    ("spc fg", "grep"),
                    ("spc e", "explorer"),
                    ("spc g", "git"),
                    ("spc a", "inbox"),
                ],
                Mode::Insert => &[("esc", "normal"), ("tab", "indent"), ("bksp", "delete")],
                Mode::Visual | Mode::VisualLine | Mode::VisualBlock => &[
                    ("y", "yank"),
                    ("d", "delete"),
                    ("c", "change"),
                    ("esc", "normal"),
                ],
                Mode::Explorer => &[
                    ("a", "new"),
                    ("r", "rename"),
                    ("d", "del"),
                    (".", "hidden"),
                    ("v/s", "split"),
                    ("q", "close"),
                ],
                Mode::GitSidebar => match state.git.view_mode {
                    GitViewMode::WorkingTree => &[
                        ("s", "stage"),
                        ("u", "unstage"),
                        ("x", "discard"),
                        ("c", "commit"),
                        ("tab", "commits"),
                        ("↵", "open"),
                        ("q", "close"),
                    ],
                    GitViewMode::Commits => &[
                        ("j/k", "select"),
                        ("↵", "diff"),
                        ("tab", "changes"),
                        ("q", "close"),
                    ],
                },
                Mode::GitDiff => match state.git.view_mode {
                    GitViewMode::WorkingTree => &[
                        ("]h/[h", "hunk"),
                        ("s", "stage"),
                        ("u", "unstage"),
                        ("x", "discard"),
                        ("c", "commit"),
                        ("m", "comment"),
                        ("t", "resolve"),
                        ("tab", "commits"),
                        ("q", "close"),
                    ],
                    GitViewMode::Commits => &[
                        ("]h/[h", "hunk"),
                        ("]f/[f", "file"),
                        ("m", "comment"),
                        ("t", "resolve"),
                        ("y", "yank"),
                        ("tab", "changes"),
                        ("q", "close"),
                    ],
                },
                Mode::AgentsSidebar => &[
                    ("↵", "open"),
                    ("tab", "scope"),
                    ("n", "term"),
                    ("a", "agent"),
                    ("r", "rename"),
                    ("R", "restart"),
                    ("x", "kill"),
                    ("f", "filter"),
                    ("q", "close"),
                ],
                Mode::WorkspacesSidebar => &[
                    ("↵", "switch"),
                    ("a", "add"),
                    ("w", "worktree"),
                    ("r", "rename"),
                    ("p", "pin"),
                    ("x", "rm"),
                    ("q", "close"),
                ],
                Mode::Terminal => &[("ctrl+space", "scrollback"), ("ctrl+\\ ctrl+n", "normal")],
                Mode::Command
                | Mode::Search
                | Mode::Picker
                | Mode::GlobalSearch
                | Mode::LspPicker => &[],
            };
            if idle_hints.is_empty() {
                (Some(CommandBarFrame::Blank), None)
            } else {
                let hints = idle_hints
                    .iter()
                    .map(|(k, d)| ((*k).to_string(), (*d).to_string()))
                    .collect();
                (Some(CommandBarFrame::IdleHints { hints }), None)
            }
        }
    }
}

pub fn build_hover_popup_frame_for_rect(
    pane_rect: LayoutRect,
    cursor_screen_x: u16,
    cursor_screen_y: u16,
    hover: &HoverPopupState,
) -> Option<HoverPopupFrame> {
    if hover.lines.is_empty() || pane_rect.width < 5 || pane_rect.height < 5 {
        return None;
    }

    let max_w = (pane_rect.width as usize).saturating_sub(2).min(100);
    if max_w == 0 {
        return None;
    }
    let wrapped = crate::lsp::ui_state::wrap_hover_lines(&hover.lines, max_w);
    let total_lines = wrapped.len();
    let desired_h = total_lines.saturating_add(2).min(u16::MAX as usize) as u16;
    let space_above = cursor_screen_y.saturating_sub(pane_rect.y);
    let space_below = pane_rect
        .bottom()
        .saturating_sub(cursor_screen_y.saturating_add(1));

    let (best_space, use_below) = if space_below >= desired_h {
        (space_below, true)
    } else if space_above >= desired_h {
        (space_above, false)
    } else if space_below >= space_above {
        (space_below, true)
    } else {
        (space_above, false)
    };

    if best_space < 3 {
        return None;
    }

    let popup_h = desired_h.min(best_space);
    let popup_w = max_w as u16 + 2;
    let y = if use_below {
        cursor_screen_y.saturating_add(1)
    } else {
        cursor_screen_y.saturating_sub(popup_h)
    };

    let actual_popup_w = popup_w.min(pane_rect.width);
    let max_x = pane_rect.x + pane_rect.width.saturating_sub(actual_popup_w);
    let popup_x = cursor_screen_x.clamp(pane_rect.x, max_x);
    let rect = LayoutRect {
        x: popup_x,
        y,
        width: actual_popup_w,
        height: popup_h,
    };
    let inner_rect = LayoutRect {
        x: rect.x.saturating_add(1),
        y: rect.y.saturating_add(1),
        width: rect.width.saturating_sub(2),
        height: rect.height.saturating_sub(2),
    };

    if inner_rect.height == 0 || inner_rect.width == 0 {
        return Some(HoverPopupFrame {
            rect,
            inner_rect,
            focused: hover.focused,
            visible_start: 0,
            total_lines,
            lines: Vec::new(),
        });
    }

    let inner_h = inner_rect.height as usize;
    let max_scroll = total_lines.saturating_sub(inner_h);
    let visible_start = hover.scroll.min(max_scroll);
    let end = (visible_start + inner_h).min(total_lines);
    let lines = wrapped[visible_start..end]
        .iter()
        .map(|(line, is_code)| HoverPopupLineFrame {
            text: truncate_to_width(line, inner_rect.width as usize),
            is_code: *is_code,
        })
        .collect();

    Some(HoverPopupFrame {
        rect,
        inner_rect,
        focused: hover.focused,
        visible_start,
        total_lines,
        lines,
    })
}

fn build_hover_popup_frame(state: &AppState, ws_rect: LayoutRect) -> Option<HoverPopupFrame> {
    let hover = state.hover_popup()?;
    let view = state.pane_view(state.active_pane)?;
    let pane_rects = state.effective_pane_rects(ws_rect);
    let show_hdr = should_show_pane_header(state, pane_rects.len());
    let &(_, lr) = pane_rects.iter().find(|(id, _)| *id == state.active_pane)?;
    let inner = compute_pane_layout_with_header_rect(lr, view.buffer.line_count(), show_hdr);
    let (cx, cy) = state.pane_cursor_screen_pos(
        state.active_pane,
        inner.text.width as usize,
        inner.text.height as usize,
    )?;
    build_hover_popup_frame_for_rect(inner.content, inner.text.x + cx, inner.text.y + cy, hover)
}

fn multiline_comment_popup_cursor(
    content_rect: LayoutRect,
    input: &str,
    cursor_display_width: usize,
) -> Option<(u16, u16)> {
    let has_footer = content_rect.height >= 3;
    let input_h = if has_footer {
        content_rect.height.saturating_sub(2)
    } else {
        content_rect.height.saturating_sub(1)
    };
    let in_pad = u16::from(content_rect.width >= 12);
    let text_w = content_rect.width.saturating_sub(in_pad * 2);
    if input_h == 0 || text_w == 0 {
        return None;
    }
    let (_, wx, wy) = wrap_input_with_cursor(input, cursor_display_width, text_w as usize);
    let vis_rows = input_h as usize;
    let scroll_y = if wy >= vis_rows { wy + 1 - vis_rows } else { 0 };
    Some((
        content_rect.x + in_pad + (wx as u16).min(text_w.saturating_sub(1)),
        content_rect.y + 1 + ((wy - scroll_y) as u16).min(input_h.saturating_sub(1)),
    ))
}

fn build_git_prompt_frame(
    state: &AppState,
    area: LayoutRect,
) -> (Option<GitPromptModalFrame>, Option<(u16, u16)>) {
    let Some(ref prompt) = state.git.prompt else {
        return (None, None);
    };
    if !matches!(state.mode, Mode::GitSidebar | Mode::GitDiff) || area.width < 10 || area.height < 5
    {
        return (None, None);
    }

    let is_comment_prompt = matches!(
        prompt.kind,
        GitPromptKind::AddComment { .. } | GitPromptKind::EditComment { .. }
    );
    let popup_width = if is_comment_prompt {
        72u16
            .min(area.width.saturating_sub(4))
            .max(area.width.min(10))
    } else {
        60u16
            .min(area.width.saturating_sub(4))
            .max(area.width.min(10))
    };
    let popup_height = if is_comment_prompt {
        9u16.min(area.height.saturating_sub(2))
            .max(area.height.min(5))
    } else {
        6u16.min(area.height.saturating_sub(2))
            .max(5u16.min(area.height))
    };
    if popup_width < 4 || popup_height < 3 {
        return (None, None);
    }
    let popup_x = area.x + (area.width.saturating_sub(popup_width)) / 2;
    let popup_y = area.y + (area.height.saturating_sub(popup_height)) / 2;
    let pad_x = if popup_width >= 24 {
        2u16
    } else if popup_width >= 10 {
        1u16
    } else {
        0u16
    };
    let pad_y = u16::from(popup_height >= if is_comment_prompt { 7 } else { 6 });
    let cx = popup_x + pad_x;
    let cw = popup_width.saturating_sub(pad_x * 2);
    let cy = popup_y + pad_y;
    let ch = popup_height.saturating_sub(pad_y * 2);
    if cw == 0 || ch == 0 {
        return (None, None);
    }

    let content_rect = LayoutRect {
        x: cx,
        y: cy,
        width: cw,
        height: ch,
    };
    match &prompt.kind {
        GitPromptKind::Commit => {
            let prefix = if cw >= 8 { "  > " } else { "> " };
            let prefix_w = unicode_width::UnicodeWidthStr::width(prefix);
            let avail_w = (cw as usize).saturating_sub(prefix_w);
            let (window_text, cursor_col) = prompt.prompt.horizontal_window(avail_w);
            let cur = (ch >= 2).then(|| {
                (
                    cx + ((prefix_w + cursor_col) as u16).min(cw.saturating_sub(1)),
                    cy + 1,
                )
            });
            (
                Some(GitPromptModalFrame::Commit {
                    window_text: window_text.to_string(),
                    cursor_col,
                }),
                cur,
            )
        }
        GitPromptKind::AddComment { file, line, .. } => {
            let title = format!("Add Review Comment ({file}:{line})");
            let input = prompt.prompt.input().to_string();
            let cursor_display_width = prompt.prompt.cursor_display_width();
            let cur = multiline_comment_popup_cursor(content_rect, &input, cursor_display_width);
            (
                Some(GitPromptModalFrame::Comment {
                    title,
                    input,
                    cursor_display_width,
                }),
                cur,
            )
        }
        GitPromptKind::EditComment { comment_id } => {
            let title = format!("Edit Review Comment #{comment_id}");
            let input = prompt.prompt.input().to_string();
            let cursor_display_width = prompt.prompt.cursor_display_width();
            let cur = multiline_comment_popup_cursor(content_rect, &input, cursor_display_width);
            (
                Some(GitPromptModalFrame::Comment {
                    title,
                    input,
                    cursor_display_width,
                }),
                cur,
            )
        }
        GitPromptKind::DeleteComment { comment_id } => (
            Some(GitPromptModalFrame::DeleteComment {
                comment_id: *comment_id,
            }),
            None,
        ),
        GitPromptKind::Discard(target) => {
            let target_desc = match target {
                GitDiscardTarget::File { path, .. } => path.clone(),
                GitDiscardTarget::Hunk {
                    path, hunk_header, ..
                } => format!("{path}: {hunk_header}"),
            };
            (Some(GitPromptModalFrame::Discard { target_desc }), None)
        }
    }
}

struct PopupInputWindow {
    window_text: String,
    cursor_col: usize,
    cur: Option<(u16, u16)>,
}

fn single_line_popup_window(
    prompt: &crate::prompt::PromptState,
    area: LayoutRect,
    target_w: u16,
    target_h: u16,
) -> Option<PopupInputWindow> {
    let popup_width = target_w
        .min(area.width.saturating_sub(4))
        .max(area.width.min(10));
    let popup_height = target_h
        .min(area.height.saturating_sub(2))
        .max(5u16.min(area.height));
    let popup_x = area.x + (area.width.saturating_sub(popup_width)) / 2;
    let popup_y = area.y + (area.height.saturating_sub(popup_height)) / 2;
    let pad_x = if popup_width >= 20 { 2u16 } else { 1u16 };
    let pad_y = u16::from(popup_height >= 6);
    let cx = popup_x + pad_x;
    let cw = popup_width.saturating_sub(pad_x * 2);
    let cy = popup_y + pad_y;
    let ch = popup_height.saturating_sub(pad_y * 2);
    if cw == 0 || ch == 0 {
        return None;
    }
    let prefix = if cw >= 8 { "  > " } else { "> " };
    let prefix_w = unicode_width::UnicodeWidthStr::width(prefix);
    let avail_w = (cw as usize).saturating_sub(prefix_w);
    let (window_text, cursor_col) = prompt.horizontal_window(avail_w);
    let cur = (ch >= 2).then(|| {
        (
            cx + ((prefix_w + cursor_col) as u16).min(cw.saturating_sub(1)),
            cy + 1,
        )
    });
    Some(PopupInputWindow {
        window_text: window_text.to_string(),
        cursor_col,
        cur,
    })
}

fn build_explorer_prompt_frame(
    state: &AppState,
    area: LayoutRect,
) -> (Option<ExplorerPromptModalFrame>, Option<(u16, u16)>) {
    let Some(ref prompt) = state.explorer.prompt else {
        return (None, None);
    };
    if state.mode != Mode::Explorer || area.width < 10 || area.height < 5 {
        return (None, None);
    }
    match &prompt.kind {
        ExplorerPromptKind::Create { .. } => {
            let Some(PopupInputWindow {
                window_text,
                cursor_col,
                cur,
            }) = single_line_popup_window(&prompt.prompt, area, 50, 6)
            else {
                return (None, None);
            };
            (
                Some(ExplorerPromptModalFrame::Create {
                    window_text,
                    cursor_col,
                }),
                cur,
            )
        }
        ExplorerPromptKind::Rename { .. } => {
            let Some(PopupInputWindow {
                window_text,
                cursor_col,
                cur,
            }) = single_line_popup_window(&prompt.prompt, area, 50, 6)
            else {
                return (None, None);
            };
            (
                Some(ExplorerPromptModalFrame::Rename {
                    window_text,
                    cursor_col,
                }),
                cur,
            )
        }
        ExplorerPromptKind::Delete { name, is_dir, .. } => (
            Some(ExplorerPromptModalFrame::Delete {
                name: name.clone(),
                is_dir: *is_dir,
            }),
            None,
        ),
    }
}

fn build_agents_prompt_frame(
    state: &AppState,
    area: LayoutRect,
) -> (Option<AgentsPromptModalFrame>, Option<(u16, u16)>) {
    let Some(ref prompt) = state.agents_panel.prompt else {
        return (None, None);
    };
    if state.mode != Mode::AgentsSidebar || area.width < 10 || area.height < 5 {
        return (None, None);
    }
    match &prompt.kind {
        AgentsPanelPromptKind::NewAgent => {
            let Some(PopupInputWindow {
                window_text,
                cursor_col,
                cur,
            }) = single_line_popup_window(&prompt.prompt, area, 52, 6)
            else {
                return (None, None);
            };
            (
                Some(AgentsPromptModalFrame::NewAgent {
                    window_text,
                    cursor_col,
                }),
                cur,
            )
        }
        AgentsPanelPromptKind::Rename { .. } => {
            let Some(PopupInputWindow {
                window_text,
                cursor_col,
                cur,
            }) = single_line_popup_window(&prompt.prompt, area, 52, 6)
            else {
                return (None, None);
            };
            (
                Some(AgentsPromptModalFrame::Rename {
                    window_text,
                    cursor_col,
                }),
                cur,
            )
        }
        AgentsPanelPromptKind::ConfirmKill { title, .. } => (
            Some(AgentsPromptModalFrame::ConfirmKill {
                title: title.clone(),
            }),
            None,
        ),
    }
}

fn build_workspaces_prompt_frame(
    state: &AppState,
    area: LayoutRect,
) -> (Option<WorkspacesPromptModalFrame>, Option<(u16, u16)>) {
    let Some(ref prompt) = state.workspaces_sidebar.prompt else {
        return (None, None);
    };
    if state.mode != Mode::WorkspacesSidebar || area.width < 10 || area.height < 5 {
        return (None, None);
    }
    match &prompt.kind {
        WorkspacesPromptKind::AddFolder => {
            let Some(PopupInputWindow {
                window_text,
                cursor_col,
                cur,
            }) = single_line_popup_window(&prompt.prompt, area, 52, 6)
            else {
                return (None, None);
            };
            (
                Some(WorkspacesPromptModalFrame::AddFolder {
                    window_text,
                    cursor_col,
                }),
                cur,
            )
        }
        WorkspacesPromptKind::NewWorktree {
            head_branch,
            has_origin_main,
            base_mode,
            ..
        } => {
            let Some(PopupInputWindow {
                window_text,
                cursor_col,
                cur,
            }) = single_line_popup_window(&prompt.prompt, area, 58, 7)
            else {
                return (None, None);
            };
            (
                Some(WorkspacesPromptModalFrame::NewWorktree {
                    window_text,
                    cursor_col,
                    head_branch: head_branch.clone(),
                    has_origin_main: *has_origin_main,
                    base_mode: *base_mode,
                }),
                cur,
            )
        }
        WorkspacesPromptKind::Rename { .. } => {
            let Some(PopupInputWindow {
                window_text,
                cursor_col,
                cur,
            }) = single_line_popup_window(&prompt.prompt, area, 52, 6)
            else {
                return (None, None);
            };
            (
                Some(WorkspacesPromptModalFrame::Rename {
                    window_text,
                    cursor_col,
                }),
                cur,
            )
        }
        WorkspacesPromptKind::ConfirmRemoveLocal {
            name,
            force_warning,
            ..
        } => (
            Some(WorkspacesPromptModalFrame::ConfirmRemoveLocal {
                name: name.clone(),
                force_warning: force_warning.clone(),
            }),
            None,
        ),
        WorkspacesPromptKind::ConfirmRemoveWorktree {
            name,
            confirm_dirty_delete,
            ..
        } => (
            Some(WorkspacesPromptModalFrame::ConfirmRemoveWorktree {
                name: name.clone(),
                confirm_dirty_delete: *confirm_dirty_delete,
            }),
            None,
        ),
    }
}

fn build_term_comment_popup_frame(
    state: &AppState,
    area: LayoutRect,
) -> (Option<TermCommentPopupFrame>, Option<(u16, u16)>) {
    let Some(ref prompt) = state.term_comment_prompt else {
        return (None, None);
    };
    if area.width < 10 || area.height < 5 {
        return (None, None);
    }
    let popup_width = 76u16
        .min(area.width.saturating_sub(4))
        .max(area.width.min(10));
    let popup_height = 9u16
        .min(area.height.saturating_sub(2))
        .max(area.height.min(5));
    if popup_width < 4 || popup_height < 3 {
        return (None, None);
    }
    let popup_x = area.x + (area.width.saturating_sub(popup_width)) / 2;
    let popup_y = area.y + (area.height.saturating_sub(popup_height)) / 2;
    let pad_x = if popup_width >= 24 {
        2u16
    } else if popup_width >= 10 {
        1u16
    } else {
        0u16
    };
    let pad_y = u16::from(popup_height >= 7);
    let content_x = popup_x + pad_x;
    let content_w = popup_width.saturating_sub(pad_x * 2);
    let content_y = popup_y + pad_y;
    let content_h = popup_height.saturating_sub(pad_y * 2);
    if content_w == 0 || content_h == 0 {
        return (None, None);
    }

    let (title, is_edit) = match &prompt.kind {
        TermCommentPromptKind::Add { .. } => (
            format!("Add Terminal Comment ({})", prompt.session_title),
            false,
        ),
        TermCommentPromptKind::Edit { comment_id } => (
            format!(
                "Edit Terminal Comment #{comment_id} ({})",
                prompt.session_title
            ),
            true,
        ),
    };
    let input = prompt.prompt.input().to_string();
    let cursor_display_width = prompt.prompt.cursor_display_width();
    let cur = multiline_comment_popup_cursor(
        LayoutRect {
            x: content_x,
            y: content_y,
            width: content_w,
            height: content_h,
        },
        &input,
        cursor_display_width,
    );

    (
        Some(TermCommentPopupFrame {
            title,
            is_edit,
            input,
            cursor_display_width,
        }),
        cur,
    )
}

fn build_picker_modal_frame(
    state: &AppState,
    area: LayoutRect,
) -> (Option<PickerModalFrame>, Option<(u16, u16)>) {
    if state.mode != Mode::Picker || area.width < 12 || area.height < 5 {
        return (None, None);
    }
    let Some(picker) = state.picker() else {
        return (None, None);
    };

    let modal_w = (area.width * 3 / 4).clamp(30, 80).min(area.width);
    let modal_h = (area.height * 2 / 3).clamp(8, 22).min(area.height);
    let modal_x = area.x + (area.width.saturating_sub(modal_w)) / 2;
    let modal_y = area.y + (area.height.saturating_sub(modal_h)) / 2;
    let pad_x = if modal_w >= 24 {
        2u16
    } else if modal_w >= 14 {
        1u16
    } else {
        0u16
    };
    let pad_y = u16::from(modal_h >= 8);
    let inner_x = modal_x + pad_x;
    let inner_y = modal_y + pad_y;
    let inner_w = modal_w.saturating_sub(pad_x * 2);
    let inner_h = modal_h.saturating_sub(pad_y * 2);
    if inner_w == 0 || inner_h == 0 {
        return (None, None);
    }

    let query = picker.query().to_string();
    let mut cur = None;
    if inner_h > 1 {
        let input_y = inner_y + 1;
        let prefix = if inner_w >= 10 { "  > " } else { "> " };
        let prefix_w = unicode_width::UnicodeWidthStr::width(prefix);
        if (inner_w as usize) > prefix_w {
            let avail_w = (inner_w as usize).saturating_sub(prefix_w + 1);
            let (_, cursor_col) = tail_window_to_width(&query, avail_w);
            let cx = (inner_x + prefix_w as u16 + cursor_col as u16)
                .min((inner_x + inner_w).saturating_sub(1));
            cur = Some((cx, input_y));
        } else {
            cur = Some((inner_x, input_y));
        }
    }

    let has_footer = inner_h >= 4;
    let gap_top = u16::from(inner_h >= 6);
    let list_y = inner_y + 2 + gap_top;
    let list_end = if has_footer {
        inner_y + inner_h - 1
    } else {
        inner_y + inner_h
    };

    let mut rows = Vec::new();
    let mut workspace_preview_lines = Vec::new();
    if list_y < list_end {
        let list_h = (list_end - list_y) as usize;
        let split_preview = picker.kind == PickerKind::Workspaces && inner_w >= 68 && {
            let left_w = (inner_w * 58 / 100).max(20);
            let right_x = inner_x + left_w + 1;
            (inner_x + inner_w).saturating_sub(right_x) >= 12
        };

        let selected = picker.selected_index();
        let max_start = picker.filtered().len().saturating_sub(list_h);
        let start_idx = selected.saturating_sub(list_h / 2).min(max_start);
        for i in 0..list_h {
            let item_idx = start_idx + i;
            if let Some(filtered_item) = picker.filtered().get(item_idx)
                && let Some(item) = picker.item(filtered_item.item_idx)
            {
                rows.push(PickerRowFrame {
                    label: item.label.clone(),
                    badge: item.badge.clone(),
                    matched_indices: filtered_item.matched_indices.clone(),
                    is_selected: item_idx == selected,
                });
            }
        }

        if split_preview
            && let Some(filtered_item) = picker.filtered().get(selected)
            && let Some(item) = picker.item(filtered_item.item_idx)
            && let Some(detail) = item.detail.as_deref()
        {
            workspace_preview_lines = detail
                .lines()
                .take(list_h)
                .map(sanitize_single_line)
                .collect();
        }
    }

    (
        Some(PickerModalFrame {
            kind: picker.kind,
            buffer_filter: picker.filter(),
            filtered_count: picker.filtered().len(),
            total_count: picker.total_count(),
            query,
            rows,
            workspace_preview_lines,
        }),
        cur,
    )
}

fn build_global_search_modal_frame(
    state: &AppState,
    area: LayoutRect,
) -> (Option<GlobalSearchModalFrame>, Option<(u16, u16)>) {
    if state.mode != Mode::GlobalSearch || area.width < 12 || area.height < 5 {
        return (None, None);
    }
    let Some(gs) = state.global_search() else {
        return (None, None);
    };

    let modal_w = (area.width as usize * 9 / 10)
        .clamp(40, 140)
        .min(area.width as usize) as u16;
    let modal_h = (area.height as usize * 4 / 5)
        .clamp(10, 34)
        .min(area.height as usize) as u16;
    let modal_x = area.x + (area.width.saturating_sub(modal_w)) / 2;
    let modal_y = area.y + (area.height.saturating_sub(modal_h)) / 2;
    let pad_x = if modal_w >= 24 {
        2u16
    } else if modal_w >= 12 {
        1u16
    } else {
        0u16
    };
    let pad_y = u16::from(modal_h >= 10);
    let inner_x = modal_x + pad_x;
    let inner_y = modal_y + pad_y;
    let inner_w = modal_w.saturating_sub(pad_x * 2);
    let inner_h = modal_h.saturating_sub(pad_y * 2);
    if inner_w == 0 || inner_h == 0 {
        return (None, None);
    }

    let mode_badge = if gs.nav_mode { "[NAV]" } else { "[EDIT]" };
    let show_mode_badge = inner_w >= 20;
    let badge_reserve = if show_mode_badge {
        mode_badge.len() + 2
    } else {
        0
    };
    let prefix = if inner_w >= 14 { "  > " } else { "> " };
    let prefix_w = unicode_width::UnicodeWidthStr::width(prefix);

    let mut prompt_window = String::new();
    let mut prompt_cursor_col = 0usize;
    let mut cur = None;
    if inner_h > 1 {
        let prompt_y = inner_y + 1;
        if (inner_w as usize) > prefix_w {
            let avail_w = (inner_w as usize).saturating_sub(prefix_w + badge_reserve);
            let (win, ccol) = gs.prompt.horizontal_window(avail_w);
            prompt_window = win.to_string();
            prompt_cursor_col = ccol;
            if !gs.nav_mode {
                let cx = (inner_x + prefix_w as u16 + ccol as u16)
                    .min((inner_x + inner_w).saturating_sub(1));
                cur = Some((cx, prompt_y));
            }
        } else if !gs.nav_mode {
            cur = Some((inner_x, prompt_y));
        }
    }

    let has_footer = inner_h >= 4;
    let gap_top = u16::from(inner_h >= 7);
    let body_y = inner_y + 2 + gap_top;
    let body_end = if has_footer {
        inner_y + inner_h - 1
    } else {
        inner_y + inner_h
    };

    let mut rows = Vec::new();
    let mut preview_frame = None;
    if body_y < body_end {
        let mut body_h = body_end - body_y;
        if gs.error.is_some() {
            body_h = body_h.saturating_sub(1);
        }
        if body_h > 0 && !gs.hits.is_empty() {
            let visible_rows = body_h as usize;
            let selected = gs.selected.min(gs.hits.len().saturating_sub(1));
            let max_start = gs.hits.len().saturating_sub(visible_rows);
            let start_idx = selected.saturating_sub(visible_rows / 2).min(max_start);

            for i in 0..visible_rows {
                let Some(hit) = gs.hits.get(start_idx + i) else {
                    break;
                };
                let (badge_kind, target_label) = match &hit.target {
                    SearchTarget::DiskFile { rel_path, .. } => {
                        (GlobalSearchBadgeKind::File, rel_path.clone())
                    }
                    SearchTarget::OpenBuffer {
                        display_name,
                        is_dirty: true,
                        ..
                    } => (GlobalSearchBadgeKind::DirtyBuffer, display_name.clone()),
                    SearchTarget::OpenBuffer {
                        display_name,
                        is_dirty: false,
                        ..
                    } => (GlobalSearchBadgeKind::CleanBuffer, display_name.clone()),
                    SearchTarget::Terminal {
                        kind: BufferKind::Agent,
                        title,
                        ..
                    } => (GlobalSearchBadgeKind::Agent, title.clone()),
                    SearchTarget::Terminal { title, .. } => {
                        (GlobalSearchBadgeKind::Terminal, title.clone())
                    }
                };
                rows.push(GlobalSearchRowFrame {
                    badge_kind,
                    target_label,
                    line: hit.line,
                    line_text: hit.line_text.clone(),
                    match_byte_range: hit.match_byte_range,
                    is_selected: start_idx + i == selected,
                });
            }

            let show_preview = inner_w >= 72;
            if show_preview && let Some(ref preview) = gs.preview {
                let avail_lines = if body_h >= 4 {
                    (body_h - 2) as usize
                } else {
                    body_h.saturating_sub(1) as usize
                };
                let num_width = preview
                    .lines
                    .iter()
                    .map(|l| l.line_num)
                    .max()
                    .unwrap_or(1)
                    .to_string()
                    .len()
                    .max(2);
                let lines = if avail_lines > 0 && !preview.lines.is_empty() {
                    let match_idx = preview.lines.iter().position(|l| l.is_match).unwrap_or(0);
                    let max_p_start = preview.lines.len().saturating_sub(avail_lines);
                    let p_start = match_idx.saturating_sub(avail_lines / 2).min(max_p_start);
                    preview
                        .lines
                        .iter()
                        .skip(p_start)
                        .take(avail_lines)
                        .cloned()
                        .collect()
                } else {
                    Vec::new()
                };
                preview_frame = Some(GlobalSearchPreviewFrame {
                    title: preview.title.clone(),
                    num_width,
                    lines,
                });
            }
        }
    }

    (
        Some(GlobalSearchModalFrame {
            filter: gs.filter,
            case_mode: gs.case_mode,
            regex_mode: gs.regex_mode,
            include_hidden: gs.include_hidden,
            nav_mode: gs.nav_mode,
            scanning: gs.needs_poll(),
            total_hits: gs.hits.len(),
            truncated: gs.truncated,
            query_is_empty: gs.query().is_empty(),
            prompt_window,
            prompt_cursor_col,
            error: gs.error.clone(),
            rows,
            preview: preview_frame,
        }),
        cur,
    )
}

fn build_lsp_picker_modal_frame(state: &AppState, area: LayoutRect) -> Option<LspPickerModalFrame> {
    if state.mode != Mode::LspPicker || area.width < 12 || area.height < 5 {
        return None;
    }
    let picker = state.lsp_picker()?;

    let modal_w = (area.width as usize * 9 / 10)
        .clamp(40, 140)
        .min(area.width as usize) as u16;
    let modal_h = (area.height as usize * 4 / 5)
        .clamp(10, 34)
        .min(area.height as usize) as u16;
    let pad_x = if modal_w >= 24 {
        2u16
    } else if modal_w >= 12 {
        1u16
    } else {
        0u16
    };
    let pad_y = u16::from(modal_h >= 8);
    let content_w = modal_w.saturating_sub(pad_x * 2);
    let content_h = modal_h.saturating_sub(pad_y * 2);
    if content_w == 0 || content_h == 0 {
        return None;
    }

    let has_footer = content_h >= 4;
    let gap_top = u16::from(content_h >= 6);
    let body_y = 1 + gap_top;
    let body_end = if has_footer { content_h - 1 } else { content_h };
    let selected_detail = picker
        .selected_item()
        .map(|it| it.detail.as_str())
        .unwrap_or("");

    let mut detail_box_height = 0u16;
    let mut detail_lines = Vec::new();
    let mut rows = Vec::new();
    let mut preview_lines = Vec::new();
    if body_y < body_end {
        let mut inner_h = body_end - body_y;
        let narrow = content_w < 56;
        let mut detail_h_used = 0u16;
        if !selected_detail.is_empty() {
            let max_detail_h = (inner_h as usize / 3).max(1);
            let h = selected_detail
                .lines()
                .take(max_detail_h)
                .count()
                .clamp(1, max_detail_h) as u16;
            if inner_h > h + 2 {
                detail_box_height = h;
                let d_rect_width = if narrow {
                    content_w as usize
                } else {
                    content_w.saturating_sub(content_w / 2 + 1) as usize
                };
                let src_lines: Vec<String> = selected_detail
                    .lines()
                    .take(h as usize)
                    .map(str::to_string)
                    .collect();
                let wrapped = crate::lsp::ui_state::wrap_hover_lines(&src_lines, d_rect_width);
                detail_lines = wrapped
                    .into_iter()
                    .take(h as usize)
                    .map(|(line, _)| truncate_to_width(&line, d_rect_width))
                    .collect();
                if narrow {
                    inner_h -= h + 1;
                } else {
                    detail_h_used = h + 1;
                }
            }
        }

        let max_items = inner_h as usize;
        if max_items > 0 {
            let start_idx = if picker.selected >= max_items / 2 {
                picker.selected.saturating_sub(max_items / 2)
            } else {
                0
            };
            let end_idx = (start_idx + max_items).min(picker.items.len());
            for item_idx in start_idx..end_idx {
                let item = &picker.items[item_idx];
                rows.push(LspPickerRowFrame {
                    severity: item.severity,
                    display_path: format_picker_path(&item.path, Some(state.root_dir.as_path())),
                    line: item.line,
                    col: item.col,
                    label: item.label.clone(),
                    is_selected: item_idx == picker.selected,
                });
            }
        }

        if !narrow {
            let p_height = inner_h.saturating_sub(detail_h_used) as usize;
            if p_height > 0 && !picker.preview_lines.is_empty() {
                let match_idx = picker
                    .preview_lines
                    .iter()
                    .position(|l| l.is_match)
                    .unwrap_or(0);
                let p_start = match_idx
                    .saturating_sub(p_height / 2)
                    .min(picker.preview_lines.len().saturating_sub(p_height));
                preview_lines = picker
                    .preview_lines
                    .iter()
                    .skip(p_start)
                    .take(p_height)
                    .cloned()
                    .collect();
            }
        }
    }

    Some(LspPickerModalFrame {
        kind: picker.kind.clone(),
        total_items: picker.items.len(),
        detail_box_height,
        detail_lines,
        rows,
        preview_lines,
    })
}

pub(crate) fn build_app_ui_frame(state: &AppState, terminal_area: LayoutRect) -> UiFrame {
    let sidebar_visible = state.sidebar != SidebarKind::None || state.explorer.visible;
    let areas = compute_workspace_areas_full_rect(terminal_area, sidebar_visible, state.tabline);
    let tabline = areas.tabline.map(|tr| build_tabline_plan(state, tr));

    let mut active_cursor_xy: Option<(u16, u16)> = None;

    let body = if state.git.active {
        WorkspaceBodyFrame::GitDiff(build_git_diff_frame(state, areas.workspace))
    } else {
        let pane_rects = state.effective_pane_rects(areas.workspace);
        let show_header = should_show_pane_header(state, pane_rects.len());
        let dividers = state.effective_dividers(areas.workspace);
        let mut panes = Vec::with_capacity(pane_rects.len());
        for (pane_id, lr) in pane_rects {
            if let Some((pf, pcur)) = build_pane_frame(state, pane_id, lr, show_header) {
                if let Some(c) = pcur {
                    active_cursor_xy = Some(c);
                }
                panes.push(pf);
            }
        }
        WorkspaceBodyFrame::Panes { panes, dividers }
    };

    let sidebar = if let Some(exp_rect) = areas.explorer {
        let (sb, fcur) = build_sidebar_frame(state, exp_rect);
        if let Some(c) = fcur {
            active_cursor_xy = Some(c);
        }
        sb
    } else {
        None
    };

    let status_bar = build_status_bar_frame(state, areas.status);
    let (command_bar, cmd_cur) = build_command_bar_frame(state, areas.command);
    if let Some(c) = cmd_cur {
        active_cursor_xy = Some(c);
    }

    let hover_popup = build_hover_popup_frame(state, areas.workspace);
    let attention_toast = state.attention_toast.clone();

    let (git_prompt, git_cur) = build_git_prompt_frame(state, terminal_area);
    if let Some(c) = git_cur {
        active_cursor_xy = Some(c);
    }
    let (explorer_prompt, exp_cur) = build_explorer_prompt_frame(state, terminal_area);
    if let Some(c) = exp_cur {
        active_cursor_xy = Some(c);
    }
    let (agents_prompt, ag_cur) = build_agents_prompt_frame(state, terminal_area);
    if let Some(c) = ag_cur {
        active_cursor_xy = Some(c);
    }
    let (workspaces_prompt, ws_cur) = build_workspaces_prompt_frame(state, terminal_area);
    if let Some(c) = ws_cur {
        active_cursor_xy = Some(c);
    }
    let (term_comment_popup, tc_cur) = build_term_comment_popup_frame(state, terminal_area);
    if let Some(c) = tc_cur {
        active_cursor_xy = Some(c);
    }
    let (picker_modal, pk_cur) = build_picker_modal_frame(state, terminal_area);
    if let Some(c) = pk_cur {
        active_cursor_xy = Some(c);
    }
    let (global_search_modal, gs_cur) = build_global_search_modal_frame(state, terminal_area);
    if let Some(c) = gs_cur {
        active_cursor_xy = Some(c);
    }
    let lsp_picker_modal = build_lsp_picker_modal_frame(state, terminal_area);

    let cursor_shape = cursor_shape_for_state(state);
    let cursor = active_cursor_xy.map(|(x, y)| ScreenCursor {
        x,
        y,
        shape: cursor_shape,
    });

    UiFrame {
        terminal_area,
        areas,
        theme_name: state.theme_name.clone(),
        transparent_bg: state.transparent_bg,
        icon_style: state.icon_style.clone(),
        mode: state.mode,
        cursor_shape,
        cursor,
        tabline,
        sidebar,
        body,
        status_bar,
        command_bar,
        hover_popup,
        attention_toast,
        git_prompt,
        explorer_prompt,
        agents_prompt,
        workspaces_prompt,
        term_comment_popup,
        picker_modal,
        global_search_modal,
        lsp_picker_modal,
        global_toast: None,
    }
}

pub(crate) fn build_hub_ui_frame(hub: &WorkspaceHub, terminal_area: LayoutRect) -> UiFrame {
    let state = hub.active();
    let mut frame = build_app_ui_frame(state, terminal_area);
    if let Some(gtoast) = hub.global_toast()
        && state.attention_toast.is_none()
        && !state.has_modal_prompt()
        && !matches!(
            state.mode,
            Mode::Picker | Mode::GlobalSearch | Mode::LspPicker
        )
    {
        frame.global_toast = Some(gtoast.clone());
    }
    frame
}

#[cfg(test)]
mod tests {
    use crate::command::{Command, Direction, VisualKind};
    use crate::config::Config;
    use crate::layout_tree::{LayoutRect, PaneId, SplitAxis};
    use crate::lsp::protocol::{DiagnosticSeverity, LspDiagnostic, LspPosition, LspRange};
    use crate::terminal_buf::{BufferKind, TerminalSession};
    use crate::ui_frame::{
        ClientFrameCache, CursorShape, DaemonFrameEncoder, PaneContentFrame, PaneSlotDelta,
        UiFrame, UiFrameDelta, WorkspaceBodyDelta, WorkspaceBodyFrame,
    };
    use crate::{AppState, Buffer, ExplorerEntry, WorkspaceHub};
    use std::path::PathBuf;

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let dir =
                std::env::temp_dir().join(format!("{prefix}_{}_{}", std::process::id(), nanos));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn ui_frame_is_strictly_viewport_scoped_on_10k_line_buffer_and_scrollback() {
        let base_tmp = TempDirGuard::new("vix_uiframe_vp");
        let ws_root = base_tmp.path().join("alpha_repo");
        std::fs::create_dir_all(&ws_root).unwrap();

        let mut rust_src = String::with_capacity(600_000);
        for i in 0..10_000 {
            rust_src.push_str(&format!(
                "pub fn compute_item_{i}(val: usize) -> usize {{ val.wrapping_add({i}) }}\n"
            ));
        }
        let file_path = ws_root.join("engine.rs");
        let buf = Buffer::from_text(&rust_src, Some(file_path));

        let mut state = AppState::new(buf, &Config::default());
        state.root_dir = ws_root.clone();

        let mut term_session = TerminalSession::new_headless(80, 24, "/bin/sh", BufferKind::Agent);
        for i in 0..3_000 {
            let line = format!("\x1b[32magent step {i}: analyzing workspace\x1b[0m\r\n");
            let _ = term_session.feed_bytes(line.as_bytes());
        }
        assert!(term_session.snapshot().history_size >= 2_900);

        state.attach_terminal_session(term_session, Some(SplitAxis::Vertical));

        let area = LayoutRect {
            x: 0,
            y: 0,
            width: 100,
            height: 24,
        };
        state.sync_viewport_area(area);
        state.ensure_syntax_ready();

        let frame = state.build_ui_frame(area);
        assert_eq!(frame.cursor_shape, CursorShape::SteadyBlock);

        let WorkspaceBodyFrame::Panes {
            ref panes,
            ref dividers,
        } = frame.body
        else {
            panic!("expected Panes workspace body");
        };
        assert_eq!(panes.len(), 2);
        assert_eq!(dividers.len(), 1);

        let mut saw_editor = false;
        let mut saw_terminal = false;
        for pane in panes {
            match &pane.content {
                PaneContentFrame::Editor(ed) => {
                    saw_editor = true;
                    assert!(!ed.visual_rows.is_empty());
                    assert!(
                        ed.visual_rows.len() <= 24,
                        "editor visual_rows ({}) must be strictly viewport-scoped (<= 24)",
                        ed.visual_rows.len()
                    );
                }
                PaneContentFrame::Terminal(term) => {
                    saw_terminal = true;
                    assert!(!term.snapshot.cells.is_empty());
                    assert!(
                        term.snapshot.cells.len() <= 24,
                        "terminal snapshot rows ({}) must be strictly viewport-scoped (<= 24)",
                        term.snapshot.cells.len()
                    );
                    assert!(term.snapshot.history_size >= 2_900);
                }
            }
        }
        assert!(saw_editor && saw_terminal);

        let json = serde_json::to_string(&frame).unwrap();
        assert!(
            json.len() < 32_768,
            "serialized UiFrame JSON ({} bytes) must be < 32_768 bytes",
            json.len()
        );
        let round_trip: UiFrame = serde_json::from_str(&json).unwrap();
        assert_eq!(round_trip, frame);

        // Also verify sidebar viewport bounding with 500 explorer entries.
        state.explorer.visible = true;
        state.explorer.entries = (0..500)
            .map(|idx| ExplorerEntry {
                path: ws_root.join(format!("file_{idx}.rs")),
                name: format!("file_{idx}.rs"),
                is_dir: false,
                depth: 0,
                expanded: false,
            })
            .collect();
        state.sync_viewport_area(area);
        let frame_with_sidebar = state.build_ui_frame(area);
        let sidebar_json = serde_json::to_string(&frame_with_sidebar).unwrap();
        assert!(
            sidebar_json.len() < 32_768,
            "UiFrame JSON with 500-entry explorer ({} bytes) must be < 32_768 bytes",
            sidebar_json.len()
        );
    }

    #[test]
    fn daemon_encoder_and_client_cache_emit_unchanged_for_idle_splits_and_update_on_any_pane_change()
     {
        let base_tmp = TempDirGuard::new("vix_uiframe_delta");
        let ws_root = base_tmp.path().join("beta_repo");
        std::fs::create_dir_all(&ws_root).unwrap();

        let file_path = ws_root.join("lib.rs");
        std::fs::write(
            &file_path,
            "pub fn alpha() {\n    let first = 1;\n    let second = 2;\n    let third = 3;\n}\n",
        )
        .unwrap();

        let mut state = AppState::new(Buffer::empty(), &Config::default());
        state.root_dir = ws_root.clone();

        // Left pane: headless Agent terminal
        let mut agent = TerminalSession::new_headless(80, 24, "claude", BufferKind::Agent);
        let _ = agent.feed_bytes(b"Agent ready > ");
        state.attach_terminal_session(agent, None);
        // Exit live terminal mode to Normal before splitting right with Editor file
        state.dispatch(Command::ExitTerminalMode);
        state.dispatch(Command::SplitPane {
            axis: SplitAxis::Vertical,
            path: Some(file_path.clone()),
        });

        let mut hub = WorkspaceHub::from_single(state);
        let area = LayoutRect {
            x: 0,
            y: 0,
            width: 100,
            height: 24,
        };
        hub.sync_viewport_area(area);
        hub.active_mut().ensure_syntax_ready();

        let mut encoder = DaemonFrameEncoder::new();
        let mut cache = ClientFrameCache::new();
        assert!(cache.current().is_none());

        // Frame 1: both Left (Agent) and Right (Editor) slots are Full
        let frame1 = hub.build_ui_frame(area);
        let delta1 = encoder.encode_delta(frame1.clone());
        let WorkspaceBodyDelta::Panes {
            panes: ref slots1, ..
        } = delta1.body
        else {
            panic!("expected Panes delta");
        };
        assert_eq!(slots1.len(), 2);
        assert!(matches!(slots1[0], PaneSlotDelta::Full(_)));
        assert!(matches!(slots1[1], PaneSlotDelta::Full(_)));

        let wire1 = serde_json::to_vec(&delta1).unwrap();
        let decoded1: UiFrameDelta = serde_json::from_slice(&wire1).unwrap();
        let reconstructed1 = cache.apply_delta(decoded1).unwrap().clone();
        assert_eq!(reconstructed1, frame1);
        assert_eq!(cache.current(), Some(&frame1));

        // Frame 2: move cursor `j` in Right editor pane while Left agent is untouched
        hub.dispatch(Command::Move {
            dir: Direction::Down,
            count: 1,
        });
        hub.sync_viewport_area(area);
        let frame2 = hub.build_ui_frame(area);
        let delta2 = encoder.encode_delta(frame2.clone());
        let WorkspaceBodyDelta::Panes {
            panes: ref slots2, ..
        } = delta2.body
        else {
            panic!("expected Panes delta");
        };
        assert_eq!(slots2.len(), 2);
        assert!(
            matches!(slots2[0], PaneSlotDelta::Unchanged { .. }),
            "Left untouched agent pane must emit Unchanged, got {:?}",
            slots2[0]
        );
        let left_slot_json = serde_json::to_string(&slots2[0]).unwrap();
        assert!(
            left_slot_json.len() < 64,
            "Unchanged slot JSON ({left_slot_json}, {} bytes) must be < 64 bytes",
            left_slot_json.len()
        );
        assert!(
            matches!(slots2[1], PaneSlotDelta::Full(_)),
            "Right moved editor pane must emit Full"
        );
        let wire2 = serde_json::to_vec(&delta2).unwrap();
        let decoded2: UiFrameDelta = serde_json::from_slice(&wire2).unwrap();
        assert_eq!(cache.apply_delta(decoded2).unwrap(), &frame2);

        // Frame 3a: toggle Visual mode -> rev changes, Right emits Full, Left stays Unchanged
        let mut prev_right_rev = match &slots2[1] {
            PaneSlotDelta::Full(p) => p.rev,
            PaneSlotDelta::Unchanged { rev, .. } => *rev,
        };

        let mut assert_right_changed = |hub: &mut WorkspaceHub| {
            hub.sync_viewport_area(area);
            let f = hub.build_ui_frame(area);
            let d = encoder.encode_delta(f.clone());
            let WorkspaceBodyDelta::Panes { ref panes, .. } = d.body else {
                panic!("expected Panes delta");
            };
            let right_slot = panes.last().unwrap();
            let new_rev = match right_slot {
                PaneSlotDelta::Full(p) => p.rev,
                PaneSlotDelta::Unchanged { .. } => {
                    panic!("expected Right pane to emit Full on visual state change")
                }
            };
            assert_ne!(new_rev, prev_right_rev);
            prev_right_rev = new_rev;
            let wire = serde_json::to_vec(&d).unwrap();
            let decoded: UiFrameDelta = serde_json::from_slice(&wire).unwrap();
            assert_eq!(cache.apply_delta(decoded).unwrap(), &f);
        };

        hub.dispatch(Command::EnterVisual(VisualKind::Char));
        assert_right_changed(&mut hub);

        // Frame 3b: exit Visual mode + search highlight update
        hub.dispatch(Command::ExitVisual);
        hub.dispatch(Command::EnterSearch(crate::SearchDirection::Forward));
        for ch in "second".chars() {
            hub.dispatch(Command::SearchPushChar(ch));
        }
        hub.dispatch(Command::SubmitSearch);
        assert_right_changed(&mut hub);

        // Frame 3c: LSP diagnostic update on active editor file
        hub.active_mut().lsp.diagnostics.insert(
            file_path.clone(),
            vec![LspDiagnostic {
                range: LspRange {
                    start: LspPosition {
                        line: 1,
                        character: 4,
                    },
                    end: LspPosition {
                        line: 1,
                        character: 9,
                    },
                },
                severity: Some(DiagnosticSeverity::Error),
                message: "unused variable".to_string(),
            }],
        );
        assert_right_changed(&mut hub);

        // Frame 3d: relative_number toggle
        hub.active_mut().relative_number = !hub.active().relative_number;
        assert_right_changed(&mut hub);

        // Frame 3e: ToggleZoomPane (now zoomed to 1 pane, rect & is_zoomed change -> emits Full)
        hub.dispatch(Command::ToggleZoomPane);
        assert_right_changed(&mut hub);
    }

    #[test]
    fn client_frame_cache_rejects_unknown_or_mismatched_unchanged_pane_cleanly() {
        let mut state = AppState::new(Buffer::from_text("hello\n", None), &Config::default());
        let area = LayoutRect {
            x: 0,
            y: 0,
            width: 80,
            height: 24,
        };
        state.sync_viewport_area(area);

        let base_frame = state.build_ui_frame(area);
        let mut encoder = DaemonFrameEncoder::new();
        let mut bad_delta = encoder.encode_delta(base_frame.clone());
        bad_delta.body = WorkspaceBodyDelta::Panes {
            panes: vec![PaneSlotDelta::Unchanged {
                pane_id: PaneId(99),
                rev: 1,
            }],
            dividers: Vec::new(),
        };

        // 1) Fresh ClientFrameCache has no cached frame -> returns Err cleanly
        let mut fresh_cache = ClientFrameCache::new();
        let err_fresh = fresh_cache.apply_delta(bad_delta.clone());
        assert!(err_fresh.is_err());
        assert!(fresh_cache.current().is_none());

        // 2) Seeded ClientFrameCache rejects unknown PaneId(99) without corrupting current()
        let mut seeded_cache = ClientFrameCache::new();
        let mut enc2 = DaemonFrameEncoder::new();
        let valid_delta = enc2.encode_delta(base_frame.clone());
        seeded_cache.apply_delta(valid_delta).unwrap();
        assert!(seeded_cache.apply_delta(bad_delta).is_err());
        assert_eq!(seeded_cache.current(), Some(&base_frame));

        // 3) Seeded ClientFrameCache rejects mismatched rev for an existing PaneId
        let WorkspaceBodyFrame::Panes { ref panes, .. } = base_frame.body else {
            panic!("expected Panes");
        };
        let real_pane_id = panes[0].pane_id;
        let wrong_rev = panes[0].rev.wrapping_add(42);
        let mut mismatch_delta = encoder.encode_delta(base_frame.clone());
        mismatch_delta.body = WorkspaceBodyDelta::Panes {
            panes: vec![PaneSlotDelta::Unchanged {
                pane_id: real_pane_id,
                rev: wrong_rev,
            }],
            dividers: Vec::new(),
        };
        assert!(seeded_cache.apply_delta(mismatch_delta).is_err());
        assert_eq!(seeded_cache.current(), Some(&base_frame));
    }

    #[test]
    fn ui_frame_bounds_git_diff_and_modals_to_viewport_and_handles_tiny_areas() {
        use crate::git::{
            DiffDisplayRow, DiffDisplayRowKind, DiffLineKind, GitDiffFile, GitDiffLine, GitHunk,
            GitSection,
        };
        use crate::picker::{PickerItem, PickerKind, PickerState};

        let mut state = AppState::new(Buffer::from_text("hello\n", None), &Config::default());
        let area = LayoutRect {
            x: 0,
            y: 0,
            width: 100,
            height: 24,
        };
        state.sync_viewport_area(area);

        // 1) Continuous Git Diff with 1,000 diff lines
        let lines: Vec<GitDiffLine> = (0..1_000)
            .map(|i| GitDiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(i + 1),
                text: format!("    let added_line_{i} = {i};"),
            })
            .collect();
        state.git.active = true;
        state.git.total_additions = 1_000;
        state.git.diff_files = vec![GitDiffFile {
            path: "src/huge.rs".to_string(),
            old_path: None,
            section: GitSection::Unstaged,
            raw_header_lines: Vec::new(),
            additions: 1_000,
            deletions: 0,
            hunks: vec![GitHunk {
                header: "@@ -0,0 +1,1000 @@".to_string(),
                old_start: 0,
                old_count: 0,
                new_start: 1,
                new_count: 1_000,
                lines,
            }],
            is_binary: false,
        }];
        let mut diff_rows = vec![
            DiffDisplayRow {
                kind: DiffDisplayRowKind::FileHeader { file_idx: 0 },
                path: "src/huge.rs".to_string(),
                section: GitSection::Unstaged,
                old_line: None,
                new_line: None,
            },
            DiffDisplayRow {
                kind: DiffDisplayRowKind::HunkHeader {
                    file_idx: 0,
                    hunk_idx: 0,
                },
                path: "src/huge.rs".to_string(),
                section: GitSection::Unstaged,
                old_line: None,
                new_line: None,
            },
        ];
        for i in 0..1_000 {
            diff_rows.push(DiffDisplayRow {
                kind: DiffDisplayRowKind::Line {
                    file_idx: 0,
                    hunk_idx: 0,
                    line_idx: i,
                },
                path: "src/huge.rs".to_string(),
                section: GitSection::Unstaged,
                old_line: None,
                new_line: Some(i + 1),
            });
        }
        state.git.diff_rows = diff_rows;

        let diff_frame = state.build_ui_frame(area);
        let WorkspaceBodyFrame::GitDiff(ref gd) = diff_frame.body else {
            panic!("expected GitDiff body");
        };
        assert!(gd.rows.len() <= 24);
        let diff_json = serde_json::to_string(&diff_frame).unwrap();
        assert!(diff_json.len() < 32_768);
        state.git.active = false;

        // 2) Picker modal with 2,000 items
        let items: Vec<PickerItem> = (0..2_000)
            .map(|i| PickerItem {
                label: format!("crates/module_{i}/src/file_{i}.rs"),
                path: Some(PathBuf::from(format!("crates/module_{i}/src/file_{i}.rs"))),
                doc_id: None,
                badge: String::new(),
                kind_tag: None,
                workspace_id: None,
                detail: None,
            })
            .collect();
        state.picker = Some(PickerState::new(PickerKind::Files, items));
        state.mode = crate::Mode::Picker;
        let picker_frame = state.build_ui_frame(area);
        let pm = picker_frame.picker_modal.as_ref().expect("picker modal");
        assert!(pm.rows.len() <= 22);
        assert_eq!(pm.total_count, 2_000);
        let picker_json = serde_json::to_string(&picker_frame).unwrap();
        assert!(picker_json.len() < 32_768);

        // 3) HoverPopupState with 5,000 lines stays strictly viewport-scoped (< 32 KiB)
        state.picker = None;
        state.mode = crate::Mode::Normal;
        state.hover_popup = Some(crate::lsp::ui_state::HoverPopupState {
            lines: (0..5_000)
                .map(|i| format!("hover doc line {i}: detailed rustdoc explanation for symbol"))
                .collect(),
            scroll: 120,
            max_scroll: None,
            focused: true,
            anchor_line: 0,
            anchor_col: 0,
        });
        state.sync_viewport_area(area);
        let frame = state.build_ui_frame(area);
        let hp = frame.hover_popup.as_ref().expect("hover popup frame");
        assert!(hp.lines.len() <= 20);
        assert_eq!(hp.total_lines, 5_000);
        assert!(serde_json::to_string(&frame).unwrap().len() < 32_768);

        // 4) Terminal comment strip with 5,000 lines is clipped to <= viewport_h (< 32 KiB)
        let mut comment_term = TerminalSession::new_headless(80, 24, "claude", BufferKind::Agent);
        let _ = comment_term.feed_bytes(b"line_00\r\nline_01\r\n");
        comment_term.enter_vi_mode();
        comment_term.add_comment_anchor(crate::terminal_buf::TerminalCommentAnchor {
            comment_id: 1,
            monotonic_row: 0,
            end_monotonic_row: 0,
            detached: false,
            in_alt_screen: false,
            line_text: "line_00".to_string(),
            body: (0..5_000)
                .map(|i| format!("review comment line {i}: detailed feedback on output"))
                .collect::<Vec<_>>()
                .join("\n"),
            resolved: false,
            delivered: false,
            author: "human".to_string(),
            store_path: None,
        });
        let mut term_state = AppState::new(Buffer::empty(), &Config::default());
        term_state.attach_terminal_session(comment_term, None);
        term_state.dispatch(Command::ExitTerminalMode);
        term_state.sync_viewport_area(area);
        term_state.dispatch(Command::Move {
            dir: Direction::Up,
            count: 2,
        });
        let term_frame = term_state.build_ui_frame(area);
        let WorkspaceBodyFrame::Panes { ref panes, .. } = term_frame.body else {
            panic!("expected Panes body for terminal");
        };
        let PaneContentFrame::Terminal(ref tp) = panes[0].content else {
            panic!("expected Terminal pane content");
        };
        assert!(!tp.comment_strips.is_empty());
        let strip_line_total: usize = tp
            .comment_strips
            .iter()
            .map(|s| s.wrapped_lines.len())
            .sum();
        assert!(
            strip_line_total <= tp.inner.content.height as usize,
            "terminal comment strips ({strip_line_total} lines) must be <= viewport_h ({})",
            tp.inner.content.height
        );
        assert!(
            tp.snapshot.cells.len() + strip_line_total <= tp.inner.content.height as usize,
            "kept terminal rows + comment lines must fit viewport_h"
        );
        let term_json = serde_json::to_string(&term_frame).unwrap();
        assert!(
            term_json.len() < 32_768,
            "UiFrame JSON with 5,000-line terminal comment ({} bytes) must be < 32_768 bytes",
            term_json.len()
        );

        // 5) Mode::LspPicker (OpenDiagnostics) with a 5,000-line diagnostic message stays < 32 KiB
        let diag_tmp = TempDirGuard::new("vix_uiframe_diag");
        let diag_path = diag_tmp.path().join("diag_target.rs");
        std::fs::write(&diag_path, "fn main() {}\n").unwrap();
        let mut diag_state = AppState::new(
            Buffer::from_text("fn main() {}\n", Some(diag_path.clone())),
            &Config::default(),
        );
        diag_state.root_dir = diag_tmp.path().to_path_buf();
        diag_state.lsp.diagnostics.insert(
            diag_path,
            vec![LspDiagnostic {
                range: LspRange {
                    start: LspPosition {
                        line: 0,
                        character: 0,
                    },
                    end: LspPosition {
                        line: 0,
                        character: 2,
                    },
                },
                severity: Some(DiagnosticSeverity::Error),
                message: (0..5_000)
                    .map(|i| format!("compiler diagnostic note {i}: trait bound unsatisfied"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            }],
        );
        diag_state.dispatch(Command::OpenDiagnostics);
        assert_eq!(diag_state.mode, crate::Mode::LspPicker);
        diag_state.sync_viewport_area(area);
        let diag_frame = diag_state.build_ui_frame(area);
        let lpm = diag_frame
            .lsp_picker_modal
            .as_ref()
            .expect("lsp picker modal");
        assert!(lpm.detail_box_height > 0);
        assert!(lpm.detail_lines.len() <= lpm.detail_box_height as usize);
        let diag_json = serde_json::to_string(&diag_frame).unwrap();
        assert!(
            diag_json.len() < 32_768,
            "UiFrame JSON with 5,000-line diagnostic ({} bytes) must be < 32_768 bytes",
            diag_json.len()
        );

        // 6) Tiny terminal sizes never panic (even with active hover popup and LSP picker)
        for &(w, h) in &[(0, 0), (1, 1), (4, 2), (12, 5)] {
            let tiny = LayoutRect {
                x: 0,
                y: 0,
                width: w,
                height: h,
            };
            state.sync_viewport_area(tiny);
            let tf = state.build_ui_frame(tiny);
            let mut enc = DaemonFrameEncoder::new();
            let mut cache = ClientFrameCache::new();
            let d = enc.encode_delta(tf.clone());
            assert_eq!(cache.apply_delta(d).unwrap(), &tf);

            diag_state.sync_viewport_area(tiny);
            let dtf = diag_state.build_ui_frame(tiny);
            let mut d_enc = DaemonFrameEncoder::new();
            let mut d_cache = ClientFrameCache::new();
            let dd = d_enc.encode_delta(dtf.clone());
            assert_eq!(d_cache.apply_delta(dd).unwrap(), &dtf);
        }
    }

    #[test]
    fn nowrap_horizontally_scrolled_matching_brackets_never_underflow() {
        let text = format!("({})\n", "a".repeat(100));
        let mut state = AppState::new(Buffer::from_text(&text, None), &Config::default());
        state.wrap = false;
        let area = LayoutRect {
            x: 0,
            y: 0,
            width: 80,
            height: 24,
        };

        // Cursor on closing `)` at col 101 -> scrolls `left_col > 0`, opening `(` at col 0 is offscreen left.
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 101,
        });
        state.sync_viewport_area(area);
        assert!(state.viewport.left_col > 0);
        let frame_right = state.build_ui_frame(area);
        let WorkspaceBodyFrame::Panes { ref panes, .. } = frame_right.body else {
            panic!("expected Panes body");
        };
        let PaneContentFrame::Editor(ref ed_right) = panes[0].content else {
            panic!("expected Editor pane");
        };
        assert_eq!(
            ed_right.bracket_targets,
            [Some((0, 0, 101 - state.viewport.left_col)), None]
        );

        // Also verify `[None, Some(...)]` when cursor is at `(0, 0)` while `left_col > 0`
        // (before `sync_viewport_area` resets `left_col`, e.g. scrolled right with closing `)` visible).
        state.cursor.col = 0;
        state.viewport.left_col = 30;
        let frame_left_offscreen = state.build_ui_frame(area);
        let WorkspaceBodyFrame::Panes {
            panes: ref panes_left,
            ..
        } = frame_left_offscreen.body
        else {
            panic!("expected Panes body");
        };
        let PaneContentFrame::Editor(ref ed_left) = panes_left[0].content else {
            panic!("expected Editor pane");
        };
        assert_eq!(ed_left.bracket_targets, [None, Some((0, 0, 101 - 30))]);
    }
}
