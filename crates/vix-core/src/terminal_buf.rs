//! Terminal & agent buffer engine backed by `alacritty_terminal` and `portable-pty`.
//!
//! Designed strictly inside `vix-core` with zero TUI/rendering crate dependencies.
//! PTY reads run on a dedicated lightweight thread feeding an `mpsc` channel so
//! UI rendering and polling never contend on a mutex.

use crate::command::{CharFindKind, Direction, Motion, OperatorTarget, VisualKind};
use crate::key::{KeyCode, KeyEvent, Modifiers, MouseButton, MouseKind};
use crate::osc::{
    AgentState, AttentionKind, OscEvent, OscInterceptor, ProgressState, PromptZone,
    verify_osc7577_mac,
};
use alacritty_terminal::event::{Event as TermEvent, EventListener};
use alacritty_terminal::grid::{Dimensions, GridCell, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config as TermConfig, Term, TermMode};
use alacritty_terminal::vi_mode::ViMotion;
use alacritty_terminal::vte::ansi::{Color as AnsiColor, NamedColor, Processor};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex};

/// Kind of buffer managed by the workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BufferKind {
    #[default]
    File,
    Terminal,
    Agent,
}

/// Authenticated program resume metadata captured via `OSC 7577`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResumeMetadata {
    pub argv: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub app: Option<String>,
    pub session_id: Option<String>,
    pub updated_at: u64,
}

/// Metadata tracked for a terminal or agent buffer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalMeta {
    pub kind: BufferKind,
    pub title: Option<String>,
    pub custom_name: Option<String>,
    pub cwd: Option<PathBuf>,
    #[serde(default)]
    pub launch_cwd: Option<PathBuf>,
    pub command: String,
    pub status: AgentState,
    pub attention_kind: Option<AttentionKind>,
    pub status_msg: Option<String>,
    pub progress: Option<u8>,
    pub needs_attention: bool,
    pub exited: Option<i32>,
    pub last_exit_code: Option<i32>,
    pub prompt_lines: Vec<usize>,
    pub resume: Option<ResumeMetadata>,
}

impl TerminalMeta {
    /// Construct initial metadata for a terminal or agent session.
    pub fn new(command: impl Into<String>, kind: BufferKind, cwd: Option<PathBuf>) -> Self {
        let command = command.into();
        let promoted_kind = if kind == BufferKind::Terminal && is_known_agent_command(&command) {
            BufferKind::Agent
        } else {
            kind
        };
        let launch_cwd = cwd.clone();
        Self {
            kind: promoted_kind,
            title: None,
            custom_name: None,
            cwd,
            launch_cwd,
            command,
            status: AgentState::Idle,
            attention_kind: None,
            status_msg: None,
            progress: None,
            needs_attention: false,
            exited: None,
            last_exit_code: None,
            prompt_lines: Vec::new(),
            resume: None,
        }
    }

    /// Best human-readable display title: `custom_name` -> `title` -> command basename.
    pub fn display_title(&self) -> String {
        if let Some(name) = self.custom_name.as_deref().filter(|s| !s.trim().is_empty()) {
            return name.to_string();
        }
        if let Some(title) = self.title.as_deref().filter(|s| !s.trim().is_empty()) {
            return title.to_string();
        }
        command_basename(&self.command)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "terminal".to_string())
    }
}

/// Terminal-agnostic color representation decoupled from any renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TermColor {
    #[default]
    Default,
    Named(u8),
    Indexed(u8),
    Rgb(u8, u8, u8),
}

/// Resolved file target extracted from terminal/agent output or an OSC 8 hyperlink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalFileTarget {
    pub path: PathBuf,
    pub line: Option<usize>,
    pub col: Option<usize>,
}

fn default_cell_char() -> char {
    ' '
}

fn is_default_cell_char(c: &char) -> bool {
    *c == ' '
}

fn is_false_flag(b: &bool) -> bool {
    !*b
}

fn is_default_term_color(c: &TermColor) -> bool {
    matches!(c, TermColor::Default)
}

mod serde_opt_arc_str {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::sync::Arc;

    pub fn serialize<S: Serializer>(
        val: &Option<Arc<str>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match val {
            Some(s) => serializer.serialize_some(&**s),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Arc<str>>, D::Error> {
        let opt = Option::<String>::deserialize(deserializer)?;
        Ok(opt.map(Arc::from))
    }
}

/// Single rendered cell snapshot from the terminal grid.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TermCell {
    #[serde(
        default = "default_cell_char",
        skip_serializing_if = "is_default_cell_char"
    )]
    pub ch: char,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zerowidth: Option<Vec<char>>,
    #[serde(default, skip_serializing_if = "is_default_term_color")]
    pub fg: TermColor,
    #[serde(default, skip_serializing_if = "is_default_term_color")]
    pub bg: TermColor,
    #[serde(default, skip_serializing_if = "is_false_flag")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "is_false_flag")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "is_false_flag")]
    pub underline: bool,
    #[serde(default, skip_serializing_if = "is_false_flag")]
    pub dim: bool,
    #[serde(default, skip_serializing_if = "is_false_flag")]
    pub inverse: bool,
    #[serde(default, skip_serializing_if = "is_false_flag")]
    pub wide_spacer: bool,
    #[serde(default, skip_serializing_if = "is_false_flag")]
    pub selected: bool,
    #[serde(default, skip_serializing_if = "is_false_flag")]
    pub search_match: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "serde_opt_arc_str"
    )]
    pub hyperlink: Option<std::sync::Arc<str>>,
}

impl TermCell {
    /// Full display symbol for this cell, including any combining / zero-width code points.
    pub fn symbol(&self) -> String {
        let mut s = String::with_capacity(
            self.ch.len_utf8() + self.zerowidth.as_ref().map_or(0, |zw| zw.len() * 4),
        );
        s.push(self.ch);
        if let Some(zw) = self.zerowidth.as_deref() {
            for &extra in zw {
                s.push(extra);
            }
        }
        s
    }
}

impl Default for TermCell {
    fn default() -> Self {
        Self {
            ch: ' ',
            zerowidth: None,
            fg: TermColor::Default,
            bg: TermColor::Default,
            bold: false,
            italic: false,
            underline: false,
            dim: false,
            inverse: false,
            wide_spacer: false,
            selected: false,
            search_match: false,
            hyperlink: None,
        }
    }
}

/// Immutable snapshot of the visible terminal grid for rendering.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TermSnapshot {
    pub rows: usize,
    pub cols: usize,
    pub cells: Vec<Vec<TermCell>>,
    pub cursor: (usize, usize),
    pub cursor_visible: bool,
    pub in_alt_screen: bool,
    pub display_offset: usize,
    pub history_size: usize,
    pub vi_mode: bool,
    pub vi_cursor: Option<(usize, usize)>,
}

/// Maps a contiguous byte slice of a logical terminal line back to its physical row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermRowSegment {
    /// Start byte offset (inclusive) within `TermLogicalLine::text`.
    pub byte_start: usize,
    /// End byte offset (exclusive) within `TermLogicalLine::text`.
    pub byte_end: usize,
    /// 0-based absolute physical row index from `topmost_line()` (`0..total_lines`).
    pub abs_phys_row: usize,
    /// Sparse `(rel_byte_offset, phys_col)` table populated only when this physical row
    /// contains multi-byte UTF-8, `Flags::WIDE_CHAR`, or `zerowidth()` combining code points.
    /// `None` activates the zero-allocation ASCII fast path (`col = byte_offset - byte_start`).
    pub col_map: Option<Vec<(usize, u16)>>,
}

impl TermRowSegment {
    /// Map a byte offset within `TermLogicalLine::text` to its 0-based physical column in O(log N).
    pub fn byte_offset_to_col(&self, line_byte_offset: usize) -> usize {
        let rel = line_byte_offset.saturating_sub(self.byte_start);
        match &self.col_map {
            None => rel,
            Some(map) => {
                if map.is_empty() {
                    return 0;
                }
                match map.binary_search_by_key(&rel, |&(b, _)| b) {
                    Ok(idx) => map[idx].1 as usize,
                    Err(0) => map[0].1 as usize,
                    Err(idx) => map[idx - 1].1 as usize,
                }
            }
        }
    }
}

/// One unwrapped logical line in a terminal/agent session (joining consecutive `Flags::WRAPLINE` rows).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermLogicalLine {
    /// 0-based logical line index within the snapshot.
    pub logical_idx: usize,
    /// Unwrapped UTF-8 text (trailing spaces trimmed from the final physical row).
    pub text: String,
    /// Physical row segments covering `0..text.len()`, sorted by `byte_start`.
    pub segments: Vec<TermRowSegment>,
}

impl TermLogicalLine {
    /// Map a byte offset in `self.text` back to `(abs_phys_row, phys_col)` in O(log N).
    pub fn byte_offset_to_abs_pos(&self, byte_offset: usize) -> (usize, usize) {
        if self.segments.is_empty() {
            return (0, 0);
        }
        let seg_idx = match self
            .segments
            .binary_search_by_key(&byte_offset, |s| s.byte_start)
        {
            Ok(i) => i,
            Err(0) => 0,
            Err(i) => i - 1,
        };
        let seg = &self.segments[seg_idx];
        (seg.abs_phys_row, seg.byte_offset_to_col(byte_offset))
    }
}

/// Immutable, `output_rev`-tagged logical-line snapshot of a `TerminalSession` for unified search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSearchSnapshot {
    pub output_rev: u64,
    pub history_size: usize,
    pub evicted_at_capture: usize,
    pub in_alt_screen: bool,
    pub cols: usize,
    pub lines: Vec<TermLogicalLine>,
}

/// Outcome returned by `vi_move_dir` / `vi_apply_motion` on a `TerminalSession`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViMotionOutcome {
    /// Motion completed normally.
    Ok,
    /// Motion hit the top/bottom visible edge of an alt-screen TUI while Visual selection
    /// is active (alt-screen has no local scrollback and forwarding scroll would erase the anchor).
    AltScreenVisualBoundary,
}

/// Eviction-safe scrollback anchor for an inline review comment on a terminal/agent session.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TerminalCommentAnchor {
    pub comment_id: u64,
    pub monotonic_row: u64,
    pub end_monotonic_row: u64,
    pub detached: bool,
    pub in_alt_screen: bool,
    pub line_text: String,
    pub body: String,
    pub resolved: bool,
    pub delivered: bool,
    pub author: String,
    #[serde(default)]
    pub store_path: Option<PathBuf>,
}

/// Live-tracked anchor for a terminal comment currently being composed in the Add popup.
///
/// Remapped across `resize()`, deferred alt-screen resize, scrollback eviction, `CSI 3 J`,
/// `RIS`, and alt-screen exit identically to committed `TerminalCommentAnchor` entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingCommentAnchor {
    pub monotonic_row: u64,
    pub end_monotonic_row: u64,
    pub in_alt_screen: bool,
    pub detached: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LogicalCommentSpan {
    start_lp: Option<usize>,
    end_lp: Option<usize>,
}

/// Outcome returned by `feed_bytes` / `poll`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PollOutcome {
    pub dirty: bool,
    pub attention_toast: Option<String>,
    pub exited: Option<i32>,
}

impl PollOutcome {
    fn merge(&mut self, other: Self) {
        self.dirty |= other.dirty;
        if let Some(toast) = other.attention_toast {
            self.attention_toast = Some(toast);
        }
        if let Some(code) = other.exited {
            self.exited = Some(code);
        }
    }
}

/// Dimensions adapter implementing `alacritty_terminal::grid::Dimensions`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalDimensions {
    pub cols: usize,
    pub rows: usize,
}

impl TerminalDimensions {
    pub fn new(cols: usize, rows: usize) -> Self {
        Self {
            cols: cols.max(2),
            rows: rows.max(1),
        }
    }
}

impl Dimensions for TerminalDimensions {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.cols
    }
}

enum PtyMsg {
    Bytes(Vec<u8>),
    Eof,
}

#[derive(Clone)]
struct PtyEventListener {
    writer_tx: Arc<Mutex<Option<SyncSender<Vec<u8>>>>>,
    captured_writes: Option<Arc<Mutex<Vec<Vec<u8>>>>>,
}

impl EventListener for PtyEventListener {
    fn send_event(&self, event: TermEvent) {
        if let TermEvent::PtyWrite(reply) = event {
            let bytes = reply.into_bytes();
            if let Some(captured) = self.captured_writes.as_ref()
                && let Ok(mut guard) = captured.lock()
            {
                guard.push(bytes.clone());
            }
            if let Ok(guard) = self.writer_tx.lock()
                && let Some(tx) = guard.as_ref()
            {
                let _ = tx.try_send(bytes);
            }
        }
    }
}

struct ChildCleanupGuard {
    child: Option<Box<dyn Child + Send + Sync>>,
}

impl ChildCleanupGuard {
    fn new(child: Box<dyn Child + Send + Sync>) -> Self {
        Self { child: Some(child) }
    }

    fn disarm(mut self) -> Box<dyn Child + Send + Sync> {
        self.child.take().expect("child guard already disarmed")
    }
}

impl Drop for ChildCleanupGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VtScanState {
    Ground,
    Esc,
    EscIntermediate,
    Csi,
    OscString,
    OscEsc,
    StString,
    StEsc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct VtSliceFlags {
    is_clear_viewport: bool,
    is_clear_scrollback: bool,
    is_alt_screen_mode: bool,
    is_ris: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VtBoundaryAction {
    None,
    FlushBefore,
    FlushAfter {
        is_clear_viewport: bool,
        is_clear_scrollback: bool,
        is_alt_screen_mode: bool,
        is_ris: bool,
    },
}

#[derive(Debug, Clone)]
struct VtSliceScanner {
    state: VtScanState,
    first_param: u16,
    cur_param: u16,
    param_slots: u8,
    in_first_param: bool,
    in_subparam: bool,
    saw_alt_screen_param: bool,
    at_csi_entry: bool,
    has_question_prefix: bool,
    has_other_prefix: bool,
    saw_intermediate: bool,
    csi_invalid: bool,
}

impl VtSliceScanner {
    fn new() -> Self {
        Self {
            state: VtScanState::Ground,
            first_param: 0,
            cur_param: 0,
            param_slots: 1,
            in_first_param: true,
            in_subparam: false,
            saw_alt_screen_param: false,
            at_csi_entry: true,
            has_question_prefix: false,
            has_other_prefix: false,
            saw_intermediate: false,
            csi_invalid: false,
        }
    }

    fn reset_csi(&mut self) {
        self.first_param = 0;
        self.cur_param = 0;
        self.param_slots = 1;
        self.in_first_param = true;
        self.in_subparam = false;
        self.saw_alt_screen_param = false;
        self.at_csi_entry = true;
        self.has_question_prefix = false;
        self.has_other_prefix = false;
        self.saw_intermediate = false;
        self.csi_invalid = false;
    }

    fn step(&mut self, b: u8) -> VtBoundaryAction {
        match self.state {
            VtScanState::Ground => {
                if b == 0x1b {
                    self.state = VtScanState::Esc;
                    VtBoundaryAction::FlushBefore
                } else {
                    VtBoundaryAction::None
                }
            }
            VtScanState::Esc => match b {
                b'[' => {
                    self.reset_csi();
                    self.state = VtScanState::Csi;
                    VtBoundaryAction::None
                }
                b']' => {
                    self.state = VtScanState::OscString;
                    VtBoundaryAction::None
                }
                b'P' | b'_' | b'^' | b'X' => {
                    self.state = VtScanState::StString;
                    VtBoundaryAction::None
                }
                b'c' => {
                    self.state = VtScanState::Ground;
                    VtBoundaryAction::FlushAfter {
                        is_clear_viewport: false,
                        is_clear_scrollback: false,
                        is_alt_screen_mode: false,
                        is_ris: true,
                    }
                }
                0x20..=0x2f => {
                    self.state = VtScanState::EscIntermediate;
                    VtBoundaryAction::None
                }
                0x1b => VtBoundaryAction::FlushBefore,
                0x18 | 0x1a | 0x30..=0x7e => {
                    self.state = VtScanState::Ground;
                    VtBoundaryAction::None
                }
                // C0 controls (0x00..=0x17, 0x19, 0x1c..=0x1f), DEL (0x7f), and 0x80..=0xff
                // stay in Esc, matching vte-0.15.0.
                _ => VtBoundaryAction::None,
            },
            VtScanState::EscIntermediate => match b {
                0x20..=0x2f => VtBoundaryAction::None,
                0x1b => {
                    self.state = VtScanState::Esc;
                    VtBoundaryAction::FlushBefore
                }
                0x18 | 0x1a | 0x30..=0x7e => {
                    self.state = VtScanState::Ground;
                    VtBoundaryAction::None
                }
                _ => VtBoundaryAction::None,
            },
            VtScanState::Csi => match b {
                0x18 | 0x1a => {
                    self.state = VtScanState::Ground;
                    VtBoundaryAction::None
                }
                0x1b => {
                    self.state = VtScanState::Esc;
                    VtBoundaryAction::FlushBefore
                }
                0x20..=0x2f => {
                    self.saw_intermediate = true;
                    self.at_csi_entry = false;
                    VtBoundaryAction::None
                }
                0x30..=0x39 => {
                    if self.saw_intermediate {
                        self.csi_invalid = true;
                    } else {
                        let d = u16::from(b - b'0');
                        self.cur_param = self.cur_param.saturating_mul(10).saturating_add(d);
                        if self.in_first_param {
                            self.first_param = self.cur_param;
                        }
                    }
                    self.at_csi_entry = false;
                    VtBoundaryAction::None
                }
                0x3a | 0x3b => {
                    if self.saw_intermediate {
                        self.csi_invalid = true;
                    }
                    if b == b';' {
                        if !self.in_subparam && matches!(self.cur_param, 47 | 1047 | 1049) {
                            self.saw_alt_screen_param = true;
                        }
                        self.cur_param = 0;
                        self.in_subparam = false;
                    } else {
                        self.in_subparam = true;
                    }
                    self.param_slots = self.param_slots.saturating_add(1);
                    self.in_first_param = false;
                    self.at_csi_entry = false;
                    VtBoundaryAction::None
                }
                0x3c..=0x3f => {
                    if self.at_csi_entry {
                        if b == b'?' {
                            self.has_question_prefix = true;
                        } else {
                            self.has_other_prefix = true;
                        }
                        self.at_csi_entry = false;
                    } else {
                        self.csi_invalid = true;
                    }
                    VtBoundaryAction::None
                }
                0x40..=0x7e => {
                    // vte 0.15 enforces a 32-slot parameter cap (including subparameters).
                    let within_vte_params = self.param_slots <= 32;
                    let clean_csi = !self.csi_invalid
                        && within_vte_params
                        && !self.has_question_prefix
                        && !self.has_other_prefix
                        && !self.saw_intermediate;
                    let is_clear_viewport = clean_csi && b == b'J' && self.first_param == 2;
                    let is_clear_scrollback = clean_csi && b == b'J' && self.first_param == 3;
                    let is_ed = !self.csi_invalid && within_vte_params && b == b'J';
                    let final_is_alt =
                        !self.in_subparam && matches!(self.cur_param, 47 | 1047 | 1049);
                    let is_alt_screen_mode = !self.csi_invalid
                        && within_vte_params
                        && self.has_question_prefix
                        && !self.saw_intermediate
                        && matches!(b, b'h' | b'l')
                        && (self.saw_alt_screen_param || final_is_alt);
                    let is_cursor_move =
                        clean_csi && matches!(b, b'H' | b'f' | b'A' | b'B' | b'd' | b'E' | b'F');
                    self.state = VtScanState::Ground;
                    if is_ed || is_alt_screen_mode || is_cursor_move {
                        VtBoundaryAction::FlushAfter {
                            is_clear_viewport,
                            is_clear_scrollback,
                            is_alt_screen_mode,
                            is_ris: false,
                        }
                    } else {
                        VtBoundaryAction::None
                    }
                }
                _ => VtBoundaryAction::None,
            },
            VtScanState::OscString => match b {
                0x07 | 0x18 | 0x1a => {
                    self.state = VtScanState::Ground;
                    VtBoundaryAction::FlushAfter {
                        is_clear_viewport: false,
                        is_clear_scrollback: false,
                        is_alt_screen_mode: false,
                        is_ris: false,
                    }
                }
                0x1b => {
                    self.state = VtScanState::OscEsc;
                    VtBoundaryAction::None
                }
                _ => VtBoundaryAction::None,
            },
            VtScanState::OscEsc => match b {
                b'\\' => {
                    self.state = VtScanState::Ground;
                    VtBoundaryAction::FlushAfter {
                        is_clear_viewport: false,
                        is_clear_scrollback: false,
                        is_alt_screen_mode: false,
                        is_ris: false,
                    }
                }
                b'c' => {
                    self.state = VtScanState::Ground;
                    VtBoundaryAction::FlushAfter {
                        is_clear_viewport: false,
                        is_clear_scrollback: false,
                        is_alt_screen_mode: false,
                        is_ris: true,
                    }
                }
                b'[' => {
                    self.reset_csi();
                    self.state = VtScanState::Csi;
                    VtBoundaryAction::FlushBefore
                }
                b']' => {
                    self.state = VtScanState::OscString;
                    VtBoundaryAction::FlushBefore
                }
                b'P' | b'_' | b'^' | b'X' => {
                    self.state = VtScanState::StString;
                    VtBoundaryAction::FlushBefore
                }
                0x20..=0x2f => {
                    self.state = VtScanState::EscIntermediate;
                    VtBoundaryAction::FlushBefore
                }
                0x1b => VtBoundaryAction::FlushBefore,
                0x18 | 0x1a | 0x30..=0x7e => {
                    self.state = VtScanState::Ground;
                    VtBoundaryAction::FlushBefore
                }
                _ => VtBoundaryAction::None,
            },
            VtScanState::StString => match b {
                0x18 | 0x1a => {
                    self.state = VtScanState::Ground;
                    VtBoundaryAction::None
                }
                0x1b => {
                    self.state = VtScanState::StEsc;
                    VtBoundaryAction::None
                }
                _ => VtBoundaryAction::None,
            },
            VtScanState::StEsc => match b {
                b'\\' | 0x18 | 0x1a => {
                    self.state = VtScanState::Ground;
                    VtBoundaryAction::None
                }
                b'c' => {
                    self.state = VtScanState::Ground;
                    VtBoundaryAction::FlushAfter {
                        is_clear_viewport: false,
                        is_clear_scrollback: false,
                        is_alt_screen_mode: false,
                        is_ris: true,
                    }
                }
                b'[' => {
                    self.reset_csi();
                    self.state = VtScanState::Csi;
                    VtBoundaryAction::FlushBefore
                }
                b']' => {
                    self.state = VtScanState::OscString;
                    VtBoundaryAction::FlushBefore
                }
                b'P' | b'_' | b'^' | b'X' => {
                    self.state = VtScanState::StString;
                    VtBoundaryAction::None
                }
                0x20..=0x2f => {
                    self.state = VtScanState::EscIntermediate;
                    VtBoundaryAction::None
                }
                0x1b => VtBoundaryAction::FlushBefore,
                0x30..=0x7e => {
                    self.state = VtScanState::Ground;
                    VtBoundaryAction::None
                }
                _ => VtBoundaryAction::None,
            },
        }
    }
}

/// Live or headless terminal/agent session wrapping `alacritty_terminal::Term` and an optional PTY.
pub struct TerminalSession {
    term: Term<PtyEventListener>,
    processor: Processor,
    osc: OscInterceptor,
    vt_scanner: VtSliceScanner,
    pub meta: TerminalMeta,
    cols: u16,
    rows: u16,
    output_rev: u64,
    evicted_rows: usize,
    scrollback_limit: usize,
    prompt_phys_rows: Vec<usize>,
    primary_logical_prompts: Vec<usize>,
    primary_prompts_need_remap: bool,
    comment_anchors: Vec<TerminalCommentAnchor>,
    primary_comment_logical_rows: Vec<(u64, LogicalCommentSpan)>,
    pending_comment_anchor: Option<PendingCommentAnchor>,
    primary_pending_comment_logical_rows: Option<LogicalCommentSpan>,
    primary_comments_need_remap: bool,
    search_query: Option<String>,
    master: Option<Box<dyn MasterPty + Send>>,
    writer_tx: Option<SyncSender<Vec<u8>>>,
    event_writer_tx: Arc<Mutex<Option<SyncSender<Vec<u8>>>>>,
    captured_pty_writes: Option<Arc<Mutex<Vec<Vec<u8>>>>>,
    child: Option<Box<dyn Child + Send + Sync>>,
    rx: Option<Receiver<PtyMsg>>,
    eof_seen: bool,
    pending_outcome: PollOutcome,
    osc7577_token: String,
}

impl std::fmt::Debug for TerminalSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalSession")
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .field("meta", &self.meta)
            .field("has_pty", &self.master.is_some())
            .field("eof_seen", &self.eof_seen)
            .finish()
    }
}

impl TerminalSession {
    const DEFAULT_SCROLLBACK: usize = 10_000;
    const PTY_OUTPUT_QUEUE_CAPACITY: usize = 256;
    const PTY_INPUT_QUEUE_CAPACITY: usize = 256;
    const MAX_BYTES_PER_POLL: usize = 256 * 1024;

    /// Spawn a real PTY-backed terminal or agent session.
    pub fn spawn(
        command: Option<&str>,
        cwd: Option<&Path>,
        cols: u16,
        rows: u16,
        kind: BufferKind,
    ) -> Result<Self, String> {
        let (cmd_builder, display_cmd) = build_pty_command(command);
        Self::spawn_with_builder(cmd_builder, display_cmd, cwd, cols, rows, kind)
    }

    fn spawn_with_builder(
        mut cmd_builder: CommandBuilder,
        display_cmd: String,
        cwd: Option<&Path>,
        cols: u16,
        rows: u16,
        kind: BufferKind,
    ) -> Result<Self, String> {
        let cols = cols.max(2);
        let rows = rows.max(1);

        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("failed to open PTY: {e}"))?;

        // Acquire master reader and writer BEFORE spawning the child so any failure
        // here returns early without leaving an orphan child process behind.
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("failed to clone PTY reader: {e}"))?;
        let mut writer = pair
            .master
            .take_writer()
            .map_err(|e| format!("failed to take PTY writer: {e}"))?;

        let osc7577_token = generate_osc7577_token();
        if let Some(dir) = cwd {
            cmd_builder.cwd(dir);
        }
        cmd_builder.env("TERM", "xterm-256color");
        cmd_builder.env("COLORTERM", "truecolor");
        cmd_builder.env("VIX_TERMINAL", "1");
        cmd_builder.env("OSC7577_TOKEN", &osc7577_token);

        let (writer_tx, writer_rx) = mpsc::sync_channel::<Vec<u8>>(Self::PTY_INPUT_QUEUE_CAPACITY);
        let (tx, rx) = mpsc::sync_channel::<PtyMsg>(Self::PTY_OUTPUT_QUEUE_CAPACITY);

        let child = pair
            .slave
            .spawn_command(cmd_builder)
            .map_err(|e| format!("failed to spawn PTY command `{display_cmd}`: {e}"))?;
        // Declared after master/channels so on any startup failure the child is
        // killed and reaped BEFORE channels/master are dropped.
        let child_guard = ChildCleanupGuard::new(child);

        // Drop the slave side immediately in the parent so the reader observes EOF
        // as soon as the child process exits.
        drop(pair.slave);

        std::thread::Builder::new()
            .name("vix-pty-writer".into())
            .spawn(move || {
                while let Ok(bytes) = writer_rx.recv() {
                    if writer.write_all(&bytes).is_err() || writer.flush().is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| format!("failed to spawn PTY writer thread: {e}"))?;

        std::thread::Builder::new()
            .name("vix-pty-reader".into())
            .spawn(move || {
                let mut buf = [0u8; 4096];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => {
                            let _ = tx.send(PtyMsg::Eof);
                            break;
                        }
                        Ok(n) => {
                            if tx.send(PtyMsg::Bytes(buf[..n].to_vec())).is_err() {
                                break;
                            }
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => {
                            let _ = tx.send(PtyMsg::Eof);
                            break;
                        }
                    }
                }
            })
            .map_err(|e| format!("failed to spawn PTY reader thread: {e}"))?;

        let child = child_guard.disarm();

        let dims = TerminalDimensions::new(cols as usize, rows as usize);
        let config = TermConfig {
            scrolling_history: Self::DEFAULT_SCROLLBACK,
            ..TermConfig::default()
        };
        let event_writer_tx = Arc::new(Mutex::new(Some(writer_tx.clone())));
        let listener = PtyEventListener {
            writer_tx: Arc::clone(&event_writer_tx),
            captured_writes: None,
        };
        let term = Term::new(config, &dims, listener);

        Ok(Self {
            term,
            processor: Processor::new(),
            osc: OscInterceptor::new(),
            vt_scanner: VtSliceScanner::new(),
            meta: TerminalMeta::new(display_cmd, kind, cwd.map(Path::to_path_buf)),
            cols,
            rows,
            output_rev: 0,
            evicted_rows: 0,
            scrollback_limit: Self::DEFAULT_SCROLLBACK,
            prompt_phys_rows: Vec::new(),
            primary_logical_prompts: Vec::new(),
            primary_prompts_need_remap: false,
            comment_anchors: Vec::new(),
            primary_comment_logical_rows: Vec::new(),
            pending_comment_anchor: None,
            primary_pending_comment_logical_rows: None,
            primary_comments_need_remap: false,
            search_query: None,
            master: Some(pair.master),
            writer_tx: Some(writer_tx),
            event_writer_tx,
            captured_pty_writes: None,
            child: Some(child),
            rx: Some(rx),
            eof_seen: false,
            pending_outcome: PollOutcome::default(),
            osc7577_token,
        })
    }

    /// Respawn a terminal or agent session in-place.
    ///
    /// When `!force_fresh` and authenticated `OSC 7577` resume metadata is present,
    /// spawns `resume.argv[0]` with `resume.argv[1..]` directly (never via `/bin/sh -lc`)
    /// in `resume.cwd` (falling back to the original user-chosen `self.meta.launch_cwd`).
    /// Otherwise falls back to spawning `self.meta.command` in `self.meta.launch_cwd`
    /// (ignoring any untrusted `OSC 7` cwd overwrite).
    ///
    /// Always rotates `OSC7577_TOKEN`, clears `exited`/`eof_seen`/`needs_attention`, and
    /// preserves `custom_name`, `launch_cwd`, and `kind`. On spawn failure, `self` is left
    /// untouched so exited scrollback stays intact.
    pub fn restart(&mut self, cols: u16, rows: u16, force_fresh: bool) -> Result<(), String> {
        let mut fresh = if !force_fresh
            && let Some(resume) = &self.meta.resume
            && !resume.argv.is_empty()
            && !resume.argv[0].is_empty()
        {
            let mut cmd_builder = CommandBuilder::new(&resume.argv[0]);
            if resume.argv.len() > 1 {
                cmd_builder.args(&resume.argv[1..]);
            }
            let effective_cwd = resume.cwd.as_deref().or(self.meta.launch_cwd.as_deref());
            let display_cmd = if !self.meta.command.trim().is_empty() {
                self.meta.command.clone()
            } else {
                resume.argv.join(" ")
            };
            Self::spawn_with_builder(
                cmd_builder,
                display_cmd,
                effective_cwd,
                cols,
                rows,
                self.meta.kind,
            )?
        } else {
            let cmd = (!self.meta.command.trim().is_empty()).then_some(self.meta.command.as_str());
            Self::spawn(
                cmd,
                self.meta.launch_cwd.as_deref(),
                cols,
                rows,
                self.meta.kind,
            )?
        };
        fresh.meta.custom_name = self.meta.custom_name.clone();
        fresh.meta.launch_cwd = self.meta.launch_cwd.clone();
        fresh.meta.kind = self.meta.kind;
        fresh.output_rev = self.output_rev.wrapping_add(1);
        *self = fresh;
        Ok(())
    }

    /// Create a headless terminal session with no spawned PTY (ideal for deterministic tests).
    pub fn new_headless(cols: u16, rows: u16, command: &str, kind: BufferKind) -> Self {
        Self::new_headless_with_scrollback(cols, rows, Self::DEFAULT_SCROLLBACK, command, kind)
    }

    /// Create an exited headless placeholder session for a restored persisted layout pane.
    ///
    /// Spawns zero child processes during layout restore while preserving `launch_cwd`,
    /// `kind`, display `title`, and optional `custom_name` so pressing `R` or `:TermRestart`
    /// launches a live shell in the saved working directory without locking dynamic OSC titles.
    pub fn new_restored_placeholder(
        cols: u16,
        rows: u16,
        cwd: PathBuf,
        title: String,
        custom_name: Option<String>,
        kind: BufferKind,
    ) -> Self {
        let mut session = Self::new_headless(cols, rows, "", kind);
        let _ = session.feed_bytes(
            "\x1b[2m[Restored layout session — press R or :TermRestart to start in saved cwd]\x1b[0m\r\n"
                .as_bytes(),
        );
        session.pending_outcome = PollOutcome::default();
        session.meta.kind = kind;
        session.meta.cwd = Some(cwd.clone());
        session.meta.launch_cwd = Some(cwd);
        let trimmed = title.trim();
        if !trimmed.is_empty() {
            session.meta.title = Some(trimmed.to_string());
        }
        if let Some(custom) = custom_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            session.meta.custom_name = Some(custom.to_string());
        }
        session.meta.exited = Some(0);
        session.meta.last_exit_code = Some(0);
        session.eof_seen = true;
        session.enter_vi_mode();
        session
    }

    pub(crate) fn new_headless_with_scrollback(
        cols: u16,
        rows: u16,
        scrollback_limit: usize,
        command: &str,
        kind: BufferKind,
    ) -> Self {
        let cols = cols.max(2);
        let rows = rows.max(1);
        let dims = TerminalDimensions::new(cols as usize, rows as usize);
        let config = TermConfig {
            scrolling_history: scrollback_limit,
            ..TermConfig::default()
        };
        let event_writer_tx = Arc::new(Mutex::new(None));
        let captured_pty_writes = Arc::new(Mutex::new(Vec::new()));
        let listener = PtyEventListener {
            writer_tx: Arc::clone(&event_writer_tx),
            captured_writes: Some(Arc::clone(&captured_pty_writes)),
        };
        let term = Term::new(config, &dims, listener);

        Self {
            term,
            processor: Processor::new(),
            osc: OscInterceptor::new(),
            vt_scanner: VtSliceScanner::new(),
            meta: TerminalMeta::new(command, kind, None),
            cols,
            rows,
            output_rev: 0,
            evicted_rows: 0,
            scrollback_limit,
            prompt_phys_rows: Vec::new(),
            primary_logical_prompts: Vec::new(),
            primary_prompts_need_remap: false,
            comment_anchors: Vec::new(),
            primary_comment_logical_rows: Vec::new(),
            pending_comment_anchor: None,
            primary_pending_comment_logical_rows: None,
            primary_comments_need_remap: false,
            search_query: None,
            master: None,
            writer_tx: None,
            event_writer_tx,
            captured_pty_writes: Some(captured_pty_writes),
            child: None,
            rx: None,
            eof_seen: false,
            pending_outcome: PollOutcome::default(),
            osc7577_token: generate_osc7577_token(),
        }
    }

    /// Return this session's current per-PTY `OSC 7577` authentication token.
    pub fn osc7577_token(&self) -> &str {
        &self.osc7577_token
    }

    /// Override this session's `OSC 7577` authentication token (primarily for deterministic headless tests).
    pub fn set_osc7577_token(&mut self, token: impl Into<String>) {
        self.osc7577_token = token.into();
    }

    /// Returns `true` when DECCKM (Application Cursor Keys) mode is active.
    pub fn app_cursor_mode(&self) -> bool {
        self.term.mode().contains(TermMode::APP_CURSOR)
    }

    /// Returns `true` when bracketed paste mode (`CSI ? 2004 h`) is active.
    pub fn bracketed_paste_mode(&self) -> bool {
        self.term.mode().contains(TermMode::BRACKETED_PASTE)
    }

    /// Returns `true` when the terminal is currently displaying its alternate screen buffer.
    pub fn is_alt_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    /// Returns `true` when any VT mouse tracking mode (`?1000` / `?1002` / `?1003`) is active.
    pub fn mouse_tracking_active(&self) -> bool {
        self.term.mode().intersects(TermMode::MOUSE_MODE)
    }

    /// Alias for [`Self::mouse_tracking_active`].
    pub fn mouse_mode_active(&self) -> bool {
        self.mouse_tracking_active()
    }

    /// Returns `true` if the cell at 1-based viewport coordinates has an OSC 8 hyperlink.
    pub fn has_hyperlink_at_viewport(&self, col_1based: u16, row_1based: u16) -> bool {
        let Some(pt) = self.viewport_to_grid_point(col_1based, row_1based) else {
            return false;
        };
        let grid = self.term.grid();
        grid[pt.line][pt.column].hyperlink().is_some()
    }

    fn viewport_to_grid_point(&self, col_1based: u16, row_1based: u16) -> Option<Point> {
        let grid = self.term.grid();
        let rows = grid.screen_lines();
        let cols = grid.columns();
        if rows == 0 || cols == 0 || col_1based == 0 || row_1based == 0 {
            return None;
        }
        let row_idx = (row_1based - 1) as usize;
        let col_idx = (col_1based - 1) as usize;
        if row_idx >= rows || col_idx >= cols {
            return None;
        }
        let display_offset = grid.display_offset() as i32;
        let raw_line = row_idx as i32 - display_offset;
        let topmost = grid.topmost_line().0;
        let bottommost = grid.bottommost_line().0;
        if raw_line < topmost || raw_line > bottommost {
            return None;
        }
        Some(Point::new(Line(raw_line), Column(col_idx)))
    }

    /// Extract a file target at 1-based viewport coordinates (supports OSC 8 hyperlinks,
    /// Markdown `[label](file://...)`, `path:line:col`, `path#L18-L24`, diff `a/`/`b/`
    /// prefixes, and soft-wrapped paths across `Flags::WRAPLINE`).
    pub fn file_target_at_viewport(
        &self,
        col_1based: u16,
        row_1based: u16,
        fallback_roots: &[&Path],
    ) -> Option<TerminalFileTarget> {
        let pt = self.viewport_to_grid_point(col_1based, row_1based)?;
        self.file_target_at_point(pt, fallback_roots)
    }

    /// Extract a file target under the current vi-mode cursor (or active terminal cursor).
    pub fn file_target_under_vi_cursor(
        &self,
        fallback_roots: &[&Path],
    ) -> Option<TerminalFileTarget> {
        let grid = self.term.grid();
        let pt = if self.term.mode().contains(TermMode::VI) {
            self.term.vi_mode_cursor.point
        } else {
            grid.cursor.point
        };
        let topmost = grid.topmost_line().0;
        let bottommost = grid.bottommost_line().0;
        let cols = grid.columns();
        if cols == 0 || pt.line.0 < topmost || pt.line.0 > bottommost || pt.column.0 >= cols {
            return None;
        }
        self.file_target_at_point(pt, fallback_roots)
    }

    fn file_target_at_point(
        &self,
        pt: Point,
        fallback_roots: &[&Path],
    ) -> Option<TerminalFileTarget> {
        let grid = self.term.grid();
        let cols = grid.columns();
        if cols == 0 {
            return None;
        }

        // 1. Prefer explicit OSC 8 hyperlink on the targeted cell.
        // Preserve path punctuation in explicit `file://` URIs (do not strip prose punctuation).
        if let Some(hyperlink) = grid[pt.line][pt.column].hyperlink()
            && let Some(target) =
                parse_file_reference_token_inner(hyperlink.uri(), fallback_roots, false)
        {
            return Some(target);
        }

        // 2. Reconstruct full logical line by following Flags::WRAPLINE.
        let topmost = grid.topmost_line().0;
        let bottommost = grid.bottommost_line().0;
        let mut start_line = pt.line.0;
        let mut guard = 0usize;
        while start_line > topmost && guard < 256 {
            let prev = Line(start_line - 1);
            if row_wraps(grid, prev, cols) {
                start_line -= 1;
                guard += 1;
            } else {
                break;
            }
        }
        let mut end_line = pt.line.0;
        guard = 0;
        while end_line < bottommost && guard < 256 {
            if row_wraps(grid, Line(end_line), cols) {
                end_line += 1;
                guard += 1;
            } else {
                break;
            }
        }

        let mut logical = String::new();
        let mut last_char_start: Option<usize> = None;
        let mut target_byte: Option<usize> = None;
        for line_idx in start_line..=end_line {
            let grid_row = &grid[Line(line_idx)];
            for col_idx in 0..cols {
                let cell = &grid_row[Column(col_idx)];
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER)
                    || cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    if line_idx == pt.line.0 && col_idx == pt.column.0 && target_byte.is_none() {
                        target_byte = last_char_start;
                    }
                    continue;
                }
                last_char_start = Some(logical.len());
                if line_idx == pt.line.0 && col_idx == pt.column.0 {
                    target_byte = Some(logical.len());
                }
                let ch = if cell.c == '\0' { ' ' } else { cell.c };
                logical.push(ch);
                if let Some(zw) = cell.zerowidth() {
                    for &extra in zw {
                        logical.push(extra);
                    }
                }
            }
        }

        let byte_pos = target_byte?;
        if byte_pos >= logical.len() || !logical.is_char_boundary(byte_pos) {
            return None;
        }

        // 3. Check Markdown links `[label](target)` spanning byte_pos.
        if let Some(target) = parse_markdown_link_at(&logical, byte_pos, fallback_roots) {
            return Some(target);
        }

        // 4. Scan whitespace-delimited token around byte_pos.
        let token_start = logical[..byte_pos]
            .rfind(|c: char| c.is_whitespace())
            .map_or(0, |idx| {
                idx + logical[idx..].chars().next().map_or(1, char::len_utf8)
            });
        let token_end = logical[byte_pos..]
            .find(|c: char| c.is_whitespace())
            .map_or(logical.len(), |off| byte_pos + off);
        let raw_token = logical[token_start..token_end].trim();
        parse_file_reference_token(raw_token, fallback_roots)
    }

    /// Returns `true` when SGR 1006 extended mouse coordinates (`CSI ? 1006 h`) are active.
    pub fn sgr_mouse_mode(&self) -> bool {
        self.term.mode().contains(TermMode::SGR_MOUSE)
    }

    /// Returns `true` when Alternate Scroll mode (`CSI ? 1007 h`) is active.
    pub fn alternate_scroll_mode(&self) -> bool {
        self.term.mode().contains(TermMode::ALTERNATE_SCROLL)
    }

    /// Route a mouse event to the PTY (SGR 1006 / X10 / Alternate Scroll) or local colored scrollback.
    ///
    /// Returns `Ok(true)` when the UI should redraw.
    pub fn handle_mouse_event(
        &mut self,
        kind: MouseKind,
        col_1based: u16,
        row_1based: u16,
        modifiers: Modifiers,
        in_terminal_mode: bool,
    ) -> Result<bool, String> {
        let mode = *self.term.mode();
        let can_write_pty = in_terminal_mode && self.meta.exited.is_none();

        // Case 1: Live terminal with mouse tracking active (CSI ?1000h / ?1002h / ?1003h)
        if can_write_pty && mode.intersects(TermMode::MOUSE_MODE) {
            if matches!(kind, MouseKind::Drag(_))
                && !mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION)
            {
                return Ok(false);
            }
            if let Some(bytes) = encode_mouse_for_pty(
                kind,
                col_1based,
                row_1based,
                modifiers,
                self.sgr_mouse_mode(),
            ) {
                self.write_bytes(&bytes)?;
                return Ok(true);
            }
            return Ok(false);
        }

        // Case 2: Wheel scrolling on a live alt-screen app (in Terminal mode, or in Normal/Vi Copy
        // mode when no Visual selection is active). Alt-screen has 0 local scrollback, so forward
        // wheel via SGR/X10 mouse mode (when active in Normal mode) or Alternate Scroll arrows.
        if self.meta.exited.is_none()
            && mode.contains(TermMode::ALT_SCREEN)
            && matches!(kind, MouseKind::ScrollUp | MouseKind::ScrollDown)
            && (in_terminal_mode || self.term.selection.is_none())
        {
            if mode.intersects(TermMode::MOUSE_MODE) {
                if let Some(bytes) = encode_mouse_for_pty(
                    kind,
                    col_1based,
                    row_1based,
                    modifiers,
                    self.sgr_mouse_mode(),
                ) {
                    self.write_bytes(&bytes)?;
                    return Ok(true);
                }
                return Ok(false);
            }
            if mode.contains(TermMode::ALTERNATE_SCROLL) {
                let key = if kind == MouseKind::ScrollUp {
                    KeyEvent::plain(KeyCode::Up)
                } else {
                    KeyEvent::plain(KeyCode::Down)
                };
                if let Some(seq) = encode_key_for_pty_with_mode(key, self.app_cursor_mode()) {
                    let mut bytes = Vec::with_capacity(seq.len() * 3);
                    for _ in 0..3 {
                        bytes.extend_from_slice(&seq);
                    }
                    self.write_bytes(&bytes)?;
                    return Ok(true);
                }
            }
            return Ok(false);
        }

        // Case 3: Wheel scrolling on primary screen (live without mouse tracking, or Normal/Vi Copy mode)
        if matches!(kind, MouseKind::ScrollUp | MouseKind::ScrollDown)
            && !mode.contains(TermMode::ALT_SCREEN)
        {
            let delta = if kind == MouseKind::ScrollUp { 3 } else { -3 };
            self.scroll_display(delta);
            return Ok(true);
        }

        Ok(false)
    }

    /// Returns `true` when grid-native Vi scrollback/copy mode is active.
    pub fn is_vi_mode(&self) -> bool {
        self.term.mode().contains(TermMode::VI)
    }

    /// Current scrollback viewport offset in lines above the live bottom (0 = bottom).
    pub fn display_offset(&self) -> usize {
        self.term.grid().display_offset()
    }

    /// Total number of scrollback history lines currently retained above the visible screen.
    pub fn history_size(&self) -> usize {
        self.term.grid().history_size()
    }

    /// Lightweight O(1) tuple `(in_alt_screen, display_offset, history_size)` for status badges
    /// without allocating a full `TermSnapshot`.
    pub fn status_badge_info(&self) -> (bool, usize, usize) {
        (
            self.is_alt_screen(),
            self.display_offset(),
            self.history_size(),
        )
    }

    /// Enter grid-native Vi scrollback/copy mode without altering scrollback history or colors.
    pub fn enter_vi_mode(&mut self) {
        self.term.selection = None;
        if !self.term.mode().contains(TermMode::VI) {
            self.term.toggle_vi_mode();
        } else {
            let top = self.term.topmost_line();
            let bottom = self.term.bottommost_line();
            let last_col = self.term.last_column();
            let pt = &mut self.term.vi_mode_cursor.point;
            pt.line = pt.line.clamp(top, bottom);
            pt.column = pt.column.min(last_col);
        }
    }

    /// Leave grid-native Vi copy mode, clearing selection & search highlight and snapping to bottom.
    pub fn exit_vi_mode(&mut self) {
        self.term.selection = None;
        self.search_query = None;
        if self.term.mode().contains(TermMode::VI) {
            self.term.toggle_vi_mode();
        }
        self.term.scroll_display(Scroll::Bottom);
    }

    /// Scroll the viewport by `scroll` lines (positive = UP into history, negative = DOWN toward bottom).
    pub fn scroll_display(&mut self, scroll: i32) {
        self.term.scroll_display(Scroll::Delta(scroll));
    }

    /// Align the scrollback viewport so the Vi cursor sits at the center (`zz`),
    /// top (`zt`), or bottom (`zb`) row of the terminal pane, clamped to `0..=history_size`.
    pub fn vi_align_viewport(&mut self, align: crate::command::ViewportAlign) {
        self.ensure_vi_mode();
        let rows = self.rows as usize;
        if rows == 0 {
            return;
        }
        let history_size = self.history_size();
        let cur_offset = self.display_offset() as i32;
        let vi_line = self.term.vi_mode_cursor.point.line.0;
        let target_vis_row = match align {
            crate::command::ViewportAlign::Center => (rows / 2) as i32,
            crate::command::ViewportAlign::Top => 0,
            crate::command::ViewportAlign::Bottom => rows.saturating_sub(1) as i32,
        };
        let desired_offset = (target_vis_row - vi_line).clamp(0, history_size as i32);
        let delta = desired_offset - cur_offset;
        if delta != 0 {
            self.scroll_display(delta);
        }
    }

    /// Scroll the viewport by one full page up into history (`up == true`) or down (`up == false`).
    pub fn scroll_page(&mut self, up: bool) {
        self.term
            .scroll_display(if up { Scroll::PageUp } else { Scroll::PageDown });
    }

    /// Scroll the viewport by half a page up (`up == true`) or down (`up == false`).
    pub fn scroll_half_page(&mut self, up: bool) {
        let half = (self.term.grid().screen_lines() / 2).max(1) as i32;
        self.term
            .scroll_display(Scroll::Delta(if up { half } else { -half }));
    }

    /// Scroll the viewport to the oldest line in scrollback history.
    pub fn scroll_top(&mut self) {
        self.term.scroll_display(Scroll::Top);
    }

    /// Snap the viewport back to the live bottom (`display_offset == 0`).
    pub fn scroll_bottom(&mut self) {
        self.term.scroll_display(Scroll::Bottom);
    }

    fn ensure_vi_mode(&mut self) {
        if !self.term.mode().contains(TermMode::VI) {
            self.term.toggle_vi_mode();
        }
    }

    /// Forward Normal/Copy-mode scroll requests to a live alt-screen child (such as `π`, `claude`,
    /// or `codex`) via synthetic SGR 1006 / X10 mouse wheel events targeted at the viewport center,
    /// or `ALTERNATE_SCROLL` Up/Down arrows when mouse tracking is disabled.
    ///
    /// Returns `Ok(true)` if bytes were forwarded, `Ok(false)` if alt-screen forwarding is not
    /// applicable (e.g. primary screen, exited process, or neither mouse nor alternate-scroll mode
    /// enabled), and `Err(msg)` if the PTY writer rejected the write (backpressure/disconnected).
    fn forward_alt_screen_scroll(&mut self, up: bool, ticks: usize) -> Result<bool, String> {
        if !self.is_alt_screen() || self.meta.exited.is_some() || ticks == 0 {
            return Ok(false);
        }
        let ticks = ticks.min(20);
        let mode = *self.term.mode();

        if mode.intersects(TermMode::MOUSE_MODE) {
            let kind = if up {
                MouseKind::ScrollUp
            } else {
                MouseKind::ScrollDown
            };
            let col = (self.cols / 2).max(1);
            let row = (self.rows / 2).max(1);
            if let Some(seq) =
                encode_mouse_for_pty(kind, col, row, Modifiers::NONE, self.sgr_mouse_mode())
            {
                let mut bytes = Vec::with_capacity(seq.len() * ticks);
                for _ in 0..ticks {
                    bytes.extend_from_slice(&seq);
                }
                self.write_bytes(&bytes)?;
                return Ok(true);
            }
            return Ok(false);
        }

        if mode.contains(TermMode::ALTERNATE_SCROLL) {
            let key = if up {
                KeyEvent::plain(KeyCode::Up)
            } else {
                KeyEvent::plain(KeyCode::Down)
            };
            if let Some(seq) = encode_key_for_pty_with_mode(key, self.app_cursor_mode()) {
                let mut bytes = Vec::with_capacity(seq.len() * ticks);
                for _ in 0..ticks {
                    bytes.extend_from_slice(&seq);
                }
                self.write_bytes(&bytes)?;
                return Ok(true);
            }
        }

        Ok(false)
    }

    /// Move the Vi cursor in a cardinal direction by `count` steps (clamped & early-exited).
    ///
    /// Returns `Ok(ViMotionOutcome::AltScreenVisualBoundary)` when vertical movement hits the
    /// top/bottom visible edge on an alt-screen TUI while Visual selection is active, or `Err`
    /// if forwarding an alt-screen edge-scroll failed due to PTY write backpressure.
    pub fn vi_move_dir(&mut self, dir: Direction, count: usize) -> Result<ViMotionOutcome, String> {
        self.ensure_vi_mode();
        let motion = match dir {
            Direction::Up => ViMotion::Up,
            Direction::Down => ViMotion::Down,
            Direction::Left => ViMotion::Left,
            Direction::Right => ViMotion::Right,
        };
        let grid = self.term.grid();
        let max_steps = match dir {
            Direction::Up | Direction::Down => grid.total_lines(),
            Direction::Left | Direction::Right => {
                grid.columns().saturating_mul(grid.total_lines().min(64))
            }
        };
        let steps = count.max(1).min(max_steps.max(1));
        for step_idx in 0..steps {
            let before = self.term.vi_mode_cursor.point;
            self.term.vi_motion(motion);
            if self.term.vi_mode_cursor.point == before {
                if matches!(dir, Direction::Up | Direction::Down) && self.is_alt_screen() {
                    if self.term.selection.is_none() {
                        let remaining = steps - step_idx;
                        self.forward_alt_screen_scroll(dir == Direction::Up, remaining)?;
                    } else {
                        return Ok(ViMotionOutcome::AltScreenVisualBoundary);
                    }
                }
                break;
            }
        }
        Ok(ViMotionOutcome::Ok)
    }

    /// Apply a Vim `Motion` directly on the colored terminal grid in Vi copy mode.
    ///
    /// Returns `Ok(ViMotionOutcome::AltScreenVisualBoundary)` when page/paragraph movement hits
    /// the top/bottom visible edge on an alt-screen TUI while Visual selection is active, or `Err`
    /// if forwarding an alt-screen page-scroll failed due to PTY write backpressure.
    pub fn vi_apply_motion(
        &mut self,
        motion: Motion,
        count: usize,
    ) -> Result<ViMotionOutcome, String> {
        self.ensure_vi_mode();
        let count = count.max(1);
        match motion {
            Motion::FileStart => {
                let top = self.term.topmost_line();
                let bottom = self.term.bottommost_line();
                let target_line = if count > 1 {
                    Line(
                        (top.0
                            .saturating_add(count.saturating_sub(1).min(i32::MAX as usize) as i32))
                        .min(bottom.0),
                    )
                } else {
                    self.term.scroll_display(Scroll::Top);
                    top
                };
                self.term.vi_goto_point(Point::new(target_line, Column(0)));
            }
            Motion::FileEnd => {
                self.term.scroll_display(Scroll::Bottom);
                let bottom = self.term.bottommost_line();
                self.term.vi_goto_point(Point::new(bottom, Column(0)));
            }
            Motion::HalfPageUp | Motion::HalfPageDown | Motion::PageUp | Motion::PageDown => {
                let up = matches!(motion, Motion::HalfPageUp | Motion::PageUp);
                if self.is_alt_screen() && self.term.selection.is_none() {
                    let base_ticks: usize = match motion {
                        Motion::HalfPageUp | Motion::HalfPageDown => 3,
                        Motion::PageUp | Motion::PageDown => 6,
                        _ => unreachable!(),
                    };
                    if self.forward_alt_screen_scroll(up, base_ticks.saturating_mul(count))? {
                        return Ok(ViMotionOutcome::Ok);
                    }
                }
                let before_line = self.term.vi_mode_cursor.point.line;
                let screen_lines = self.term.grid().screen_lines().max(1);
                let step = match motion {
                    Motion::HalfPageUp | Motion::HalfPageDown => (screen_lines / 2).max(1),
                    Motion::PageUp | Motion::PageDown => screen_lines,
                    _ => unreachable!(),
                };
                let total_delta = step
                    .saturating_mul(count)
                    .min(self.term.grid().total_lines()) as i32;
                let signed_delta = match motion {
                    Motion::HalfPageUp | Motion::PageUp => total_delta,
                    Motion::HalfPageDown | Motion::PageDown => -total_delta,
                    _ => unreachable!(),
                };
                let next_cursor = self.term.vi_mode_cursor.scroll(&self.term, signed_delta);
                self.term.scroll_display(Scroll::Delta(signed_delta));
                self.term.vi_goto_point(next_cursor.point);
                if self.is_alt_screen() && self.term.selection.is_some() {
                    let edge_line = if up {
                        self.term.topmost_line()
                    } else {
                        self.term.bottommost_line()
                    };
                    let desired_line = if up {
                        before_line.0.saturating_sub(total_delta)
                    } else {
                        before_line.0.saturating_add(total_delta)
                    };
                    let clamped_at_edge = if up {
                        desired_line < edge_line.0
                    } else {
                        desired_line > edge_line.0
                    };
                    if clamped_at_edge || self.term.vi_mode_cursor.point.line == before_line {
                        return Ok(ViMotionOutcome::AltScreenVisualBoundary);
                    }
                }
            }
            Motion::CharFind { kind, target } => {
                self.vi_char_find(kind, target, count, false);
            }
            Motion::RepeatCharFind { .. } => {}
            other => {
                let vi_motion = match other {
                    Motion::WordForward => ViMotion::SemanticRight,
                    Motion::WordBackward => ViMotion::SemanticLeft,
                    Motion::WordEnd => ViMotion::SemanticRightEnd,
                    Motion::WordEndBackward => ViMotion::SemanticLeftEnd,
                    Motion::BigWordForward => ViMotion::WordRight,
                    Motion::BigWordBackward => ViMotion::WordLeft,
                    Motion::BigWordEnd => ViMotion::WordRightEnd,
                    Motion::LineStart => ViMotion::First,
                    Motion::LineEnd | Motion::LineLastNonBlank => ViMotion::Last,
                    Motion::LineFirstNonBlank => ViMotion::FirstOccupied,
                    Motion::ScreenTop => ViMotion::High,
                    Motion::ScreenMiddle => ViMotion::Middle,
                    Motion::ScreenBottom => ViMotion::Low,
                    Motion::MatchBracket => ViMotion::Bracket,
                    Motion::ParagraphForward => ViMotion::ParagraphDown,
                    Motion::ParagraphBackward => ViMotion::ParagraphUp,
                    _ => return Ok(ViMotionOutcome::Ok),
                };
                let repeats = match vi_motion {
                    ViMotion::First
                    | ViMotion::Last
                    | ViMotion::FirstOccupied
                    | ViMotion::High
                    | ViMotion::Middle
                    | ViMotion::Low
                    | ViMotion::Bracket => 1,
                    _ => count.min(self.term.grid().total_lines().saturating_mul(8).max(64)),
                };
                for step_idx in 0..repeats {
                    let before = self.term.vi_mode_cursor.point;
                    self.term.vi_motion(vi_motion);
                    let is_paragraph =
                        matches!(vi_motion, ViMotion::ParagraphUp | ViMotion::ParagraphDown);
                    let stalled = if is_paragraph {
                        self.term.vi_mode_cursor.point.line == before.line
                    } else {
                        self.term.vi_mode_cursor.point == before
                    };
                    if stalled {
                        if is_paragraph && self.is_alt_screen() {
                            if self.term.selection.is_none() {
                                let remaining = repeats - step_idx;
                                self.forward_alt_screen_scroll(
                                    vi_motion == ViMotion::ParagraphUp,
                                    remaining.saturating_mul(3),
                                )?;
                            } else {
                                return Ok(ViMotionOutcome::AltScreenVisualBoundary);
                            }
                        }
                        break;
                    }
                }
            }
        }
        Ok(ViMotionOutcome::Ok)
    }

    /// Perform a single-line character find (`f`/`F`/`t`/`T` or `;`/`,` repeat) on the Vi grid.
    ///
    /// Returns `true` if a matching cell was found and the Vi cursor moved.
    pub fn vi_char_find(
        &mut self,
        kind: CharFindKind,
        target: char,
        count: usize,
        is_repeat: bool,
    ) -> bool {
        self.ensure_vi_mode();
        let grid = self.term.grid();
        let cols = grid.columns();
        if cols == 0 {
            return false;
        }
        let line = self.term.vi_mode_cursor.point.line;
        let cur_col = self.term.vi_mode_cursor.point.column.0.min(cols - 1);
        let row = &grid[line];
        let is_spacer = |c: usize| {
            let flags = row[Column(c)].flags;
            flags.contains(Flags::WIDE_CHAR_SPACER)
                || flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
        };

        let mut found_col = None;
        let mut remaining = count.max(1);
        match kind {
            CharFindKind::FindForward | CharFindKind::TillForward => {
                let mut start = cur_col.saturating_add(1);
                if start < cols && is_spacer(start) {
                    start += 1;
                }
                // Repeating `t` (`;`) or reversing `T` (`,`) skips an adjacent target only on a
                // single repeat (`count == 1`) so counted repeats still count adjacent targets.
                if is_repeat
                    && remaining == 1
                    && kind == CharFindKind::TillForward
                    && start < cols
                    && !is_spacer(start)
                    && row[Column(start)].c == target
                {
                    start += 1;
                }
                for c in start..cols {
                    if is_spacer(c) {
                        continue;
                    }
                    if row[Column(c)].c == target {
                        remaining -= 1;
                        if remaining == 0 {
                            let dest = if kind == CharFindKind::TillForward {
                                let mut d = c.saturating_sub(1);
                                if d > 0 && row[Column(d)].flags.contains(Flags::WIDE_CHAR_SPACER) {
                                    d -= 1;
                                }
                                d
                            } else {
                                c
                            };
                            found_col = Some(dest);
                            break;
                        }
                    }
                }
            }
            CharFindKind::FindBackward | CharFindKind::TillBackward => {
                let mut end = cur_col;
                // Repeating `T` (`;`) or reversing `t` (`,`) skips an adjacent target only on a
                // single repeat (`count == 1`) so counted repeats still count adjacent targets.
                if is_repeat && remaining == 1 && kind == CharFindKind::TillBackward && end > 0 {
                    let mut adj = end - 1;
                    while adj > 0 && is_spacer(adj) {
                        adj -= 1;
                    }
                    if !is_spacer(adj) && row[Column(adj)].c == target {
                        end = adj;
                    }
                }
                for c in (0..end).rev() {
                    if is_spacer(c) {
                        continue;
                    }
                    if row[Column(c)].c == target {
                        remaining -= 1;
                        if remaining == 0 {
                            let dest = if kind == CharFindKind::TillBackward {
                                let step = if row[Column(c)].flags.contains(Flags::WIDE_CHAR) {
                                    2
                                } else {
                                    1
                                };
                                (c + step).min(cols - 1)
                            } else {
                                c
                            };
                            found_col = Some(dest);
                            break;
                        }
                    }
                }
            }
        }
        if let Some(col) = found_col {
            self.term.vi_goto_point(Point::new(line, Column(col)));
            true
        } else {
            false
        }
    }

    /// Yank from the current Vi cursor to the target of a character find (`yf`, `y;`, `y,`).
    /// Returns `(yanked_text, false)` when a match is found.
    pub fn vi_yank_char_find(
        &mut self,
        kind: CharFindKind,
        target: char,
        count: usize,
        is_repeat: bool,
    ) -> Option<(String, bool)> {
        self.ensure_vi_mode();
        let orig_point = self.term.vi_mode_cursor.point;
        let orig_offset = self.term.grid().display_offset();
        let found = self.vi_char_find(kind, target, count, is_repeat);
        let text = if found {
            let dest_point = self.term.vi_mode_cursor.point;
            let is_backward = matches!(
                kind,
                CharFindKind::FindBackward | CharFindKind::TillBackward
            );
            if is_backward {
                // Backward character-wise motions (`F`, `T`, backward `;`/`,`) are exclusive of
                // the origin cell in Vim.
                if dest_point.column.0 < orig_point.column.0 {
                    let mut end_col = orig_point.column.0 - 1;
                    let row = &self.term.grid()[orig_point.line];
                    if end_col > 0 && row[Column(end_col)].flags.contains(Flags::WIDE_CHAR_SPACER) {
                        end_col -= 1;
                    }
                    let mut sel = Selection::new(
                        SelectionType::Simple,
                        Point::new(orig_point.line, Column(end_col)),
                        Side::Right,
                    );
                    sel.update(dest_point, Side::Left);
                    sel.include_all();
                    self.term.selection = Some(sel);
                    self.vi_yank_selection()
                } else {
                    self.vi_clear_selection();
                    None
                }
            } else {
                let mut sel = Selection::new(SelectionType::Simple, orig_point, Side::Left);
                sel.update(dest_point, Side::Right);
                sel.include_all();
                self.term.selection = Some(sel);
                self.vi_yank_selection()
            }
        } else {
            self.vi_clear_selection();
            None
        };
        self.term.scroll_display(Scroll::Bottom);
        if orig_offset > 0 {
            self.term.scroll_display(Scroll::Delta(orig_offset as i32));
        }
        self.term.vi_mode_cursor.point = orig_point;
        text.map(|t| (t, false))
    }

    /// Begin or switch a Visual selection (`Char`, `Line`, or `Block`) at the current Vi cursor.
    pub fn vi_start_selection(&mut self, kind: VisualKind) {
        self.ensure_vi_mode();
        let ty = match kind {
            VisualKind::Char => SelectionType::Simple,
            VisualKind::Line => SelectionType::Lines,
            VisualKind::Block => SelectionType::Block,
        };
        let point = self.term.vi_mode_cursor.point;
        if let Some(selection) = self.term.selection.as_mut() {
            selection.ty = ty;
            selection.update(point, Side::Left);
            selection.include_all();
        } else {
            let mut selection = Selection::new(ty, point, Side::Left);
            selection.include_all();
            self.term.selection = Some(selection);
        }
    }

    /// Clear any active Vi Visual selection.
    pub fn vi_clear_selection(&mut self) {
        self.term.selection = None;
    }

    /// Extract the active Vi Visual selection as text and clear the selection.
    pub fn vi_yank_selection(&mut self) -> Option<String> {
        let text = self.term.selection_to_string();
        self.term.selection = None;
        text
    }

    /// Yank `count` full logical lines starting at the logical line containing the Vi cursor (`yy`).
    pub fn vi_yank_lines(&mut self, count: usize) -> Option<String> {
        self.ensure_vi_mode();
        let grid = self.term.grid();
        let cols = grid.columns();
        let topmost = grid.topmost_line().0;
        let bottommost = self.term.bottommost_line().0;
        let cur_line = self
            .term
            .vi_mode_cursor
            .point
            .line
            .0
            .clamp(topmost, bottommost);

        // Walk back to the start of the current wrapped logical line.
        let mut start_line_idx = cur_line;
        while start_line_idx > topmost && row_wraps(grid, Line(start_line_idx - 1), cols) {
            start_line_idx -= 1;
        }

        // Advance across `count.max(1)` full logical lines.
        let logical_count = count.max(1);
        let mut end_line_idx = start_line_idx;
        for idx in 0..logical_count {
            while end_line_idx < bottommost && row_wraps(grid, Line(end_line_idx), cols) {
                end_line_idx += 1;
            }
            if idx + 1 < logical_count {
                if end_line_idx < bottommost {
                    end_line_idx += 1;
                } else {
                    break;
                }
            }
        }

        let mut selection = Selection::new(
            SelectionType::Lines,
            Point::new(Line(start_line_idx), Column(0)),
            Side::Left,
        );
        selection.update(Point::new(Line(end_line_idx), Column(0)), Side::Right);
        selection.include_all();
        self.term.selection = Some(selection);
        let text = self.term.selection_to_string();
        self.term.selection = None;
        text
    }

    /// Yank a Normal-mode operator target (`Line`, `Direction`, or `Motion`) from the Vi grid.
    /// Returns `(yanked_text, linewise)`.
    pub fn vi_yank_target(
        &mut self,
        target: OperatorTarget,
        count: usize,
    ) -> Option<(String, bool)> {
        self.ensure_vi_mode();
        match target {
            OperatorTarget::Line => self.vi_yank_lines(count).map(|t| (t, true)),
            OperatorTarget::VisualSelection => self.vi_yank_selection().map(|t| (t, false)),
            OperatorTarget::Direction(dir) => {
                let orig_point = self.term.vi_mode_cursor.point;
                let orig_offset = self.term.grid().display_offset();
                let linewise = matches!(dir, Direction::Up | Direction::Down);
                self.vi_start_selection(if linewise {
                    VisualKind::Line
                } else {
                    VisualKind::Char
                });
                let _ = self.vi_move_dir(dir, count);
                let text = self.vi_yank_selection();
                self.term.scroll_display(Scroll::Bottom);
                if orig_offset > 0 {
                    self.term.scroll_display(Scroll::Delta(orig_offset as i32));
                }
                self.term.vi_mode_cursor.point = orig_point;
                text.map(|t| (t, linewise))
            }
            OperatorTarget::Motion(motion) => {
                let orig_point = self.term.vi_mode_cursor.point;
                let orig_offset = self.term.grid().display_offset();
                let linewise = matches!(
                    motion,
                    Motion::FileStart
                        | Motion::FileEnd
                        | Motion::ParagraphForward
                        | Motion::ParagraphBackward
                        | Motion::ScreenTop
                        | Motion::ScreenMiddle
                        | Motion::ScreenBottom
                        | Motion::HalfPageUp
                        | Motion::HalfPageDown
                        | Motion::PageUp
                        | Motion::PageDown
                );
                self.vi_start_selection(if linewise {
                    VisualKind::Line
                } else {
                    VisualKind::Char
                });
                let _ = self.vi_apply_motion(motion, count);
                let text = self.vi_yank_selection();
                self.term.scroll_display(Scroll::Bottom);
                if orig_offset > 0 {
                    self.term.scroll_display(Scroll::Delta(orig_offset as i32));
                }
                self.term.vi_mode_cursor.point = orig_point;
                text.map(|t| (t, linewise))
            }
            OperatorTarget::TextObject { .. } => None,
        }
    }

    /// Search the entire terminal grid (scrollback + visible screen, case-insensitive literal,
    /// wrapping around) from the current Vi cursor position, moving the cursor and scrolling
    /// `display_offset` to reveal the match.
    pub fn vi_search(&mut self, query: &str, forward: bool) -> bool {
        self.ensure_vi_mode();
        if query.is_empty() {
            self.search_query = None;
            return false;
        }
        self.search_query = Some(query.to_string());
        let needle = query.to_lowercase();

        let grid = self.term.grid();
        let cols = grid.columns();
        let top = grid.topmost_line().0;
        let bottom = grid.screen_lines() as i32 - 1;
        let mut all_matches: Vec<Point> = Vec::new();
        let mut line_idx = top;
        while line_idx <= bottom {
            let log_start = line_idx;
            while line_idx < bottom && row_wraps(grid, Line(line_idx), cols) {
                line_idx += 1;
            }
            let log_end = line_idx;
            for_each_logical_line_match(grid, log_start, log_end, cols, &needle, |pts| {
                if let Some(&start_pt) = pts.first() {
                    all_matches.push(start_pt);
                }
            });
            line_idx += 1;
        }
        if all_matches.is_empty() {
            return false;
        }

        let cur = self.term.vi_mode_cursor.point;
        let target = if forward {
            all_matches
                .iter()
                .copied()
                .find(|&pt| pt > cur)
                .unwrap_or(all_matches[0])
        } else {
            all_matches
                .iter()
                .rev()
                .copied()
                .find(|&pt| pt < cur)
                .unwrap_or(*all_matches.last().unwrap())
        };
        self.term.vi_goto_point(target);
        true
    }

    /// Update the active search highlight query without moving the Vi cursor (for incremental search).
    pub fn vi_set_search_highlight(&mut self, query: Option<&str>) {
        self.search_query = query
            .filter(|q| !q.is_empty())
            .map(std::string::ToString::to_string);
    }

    /// Clear active search highlighting in Vi copy mode.
    pub fn vi_clear_search(&mut self) {
        self.search_query = None;
    }

    /// Jump the Vi cursor and viewport directly to an absolute physical row (`0..total_lines`)
    /// and column (`0..cols`), optionally activating Vi search highlighting.
    pub fn vi_goto_abs_pos(&mut self, abs_phys_row: usize, col: usize, highlight: Option<&str>) {
        self.ensure_vi_mode();
        self.term.selection = None;
        let grid = self.term.grid();
        let total_lines = grid.total_lines();
        let cols = grid.columns();
        let top = grid.topmost_line().0;
        let clamped_row = abs_phys_row.min(total_lines.saturating_sub(1));
        let clamped_col = col.min(cols.saturating_sub(1));
        let target_line = Line(top.saturating_add(clamped_row.min(i32::MAX as usize) as i32));
        self.term
            .vi_goto_point(Point::new(target_line, Column(clamped_col)));
        self.vi_set_search_highlight(highlight);
    }

    /// Monotonically increasing revision bumped on every PTY output chunk and grid resize.
    pub fn output_rev(&self) -> u64 {
        self.output_rev
    }

    /// Monotonically increasing count of scrollback rows evicted at `scrollback_limit`.
    pub fn evicted_rows(&self) -> usize {
        self.evicted_rows
    }

    /// Jump Vi cursor and viewport to the next (`next == true`) or previous (`next == false`)
    /// `OSC 133;A` prompt zone in `prompt_phys_rows`.
    pub fn vi_jump_prompt(&mut self, next: bool) -> bool {
        if self.is_alt_screen() {
            return false;
        }
        self.ensure_vi_mode();
        if self.prompt_phys_rows.is_empty() {
            return false;
        }
        let grid = self.term.grid();
        let top = grid.topmost_line().0;
        let bottom = grid.screen_lines() as i32 - 1;
        let total_lines = grid.total_lines();
        let cur_phys = (self.term.vi_mode_cursor.point.line.0 - top).max(0) as usize;
        let target_phys = if next {
            self.prompt_phys_rows
                .iter()
                .copied()
                .filter(|&p| p < total_lines && p > cur_phys)
                .min()
        } else {
            self.prompt_phys_rows
                .iter()
                .copied()
                .filter(|&p| p < total_lines && p < cur_phys)
                .max()
        };
        let Some(phys) = target_phys else {
            return false;
        };
        let target_line = Line((top + phys as i32).clamp(top, bottom));
        self.term.vi_goto_point(Point::new(target_line, Column(0)));
        true
    }

    /// All review comment anchors attached to this terminal/agent session (including detached ones).
    pub fn comments(&self) -> &[TerminalCommentAnchor] {
        &self.comment_anchors
    }

    /// Look up a terminal comment anchor by its `comment_id`.
    pub fn comment_by_id(&self, comment_id: u64) -> Option<&TerminalCommentAnchor> {
        self.comment_anchors
            .iter()
            .find(|a| a.comment_id == comment_id)
    }

    /// Resolve a comment anchor to its live 0-based physical row (`0..total_lines`), or `None` if
    /// detached, evicted, or belonging to the inactive screen buffer (primary vs alt-screen).
    pub fn comment_anchor_abs_row(&self, anchor: &TerminalCommentAnchor) -> Option<usize> {
        if anchor.detached || anchor.in_alt_screen != self.is_alt_screen() {
            return None;
        }
        let total_lines = self.term.grid().total_lines();
        let abs_row = anchor.monotonic_row.checked_sub(self.evicted_rows as u64)? as usize;
        (abs_row < total_lines).then_some(abs_row)
    }

    /// Return the anchored comment at physical row `abs_row` (preferring an exact start-row match,
    /// falling back to a multi-row Visual-range comment covering `abs_row`).
    pub fn comment_at_abs_row(&self, abs_row: usize) -> Option<&TerminalCommentAnchor> {
        let total_lines = self.term.grid().total_lines();
        let in_alt = self.is_alt_screen();
        let evicted = self.evicted_rows as u64;

        if let Some(exact) = self.comment_anchors.iter().find(|a| {
            !a.detached
                && a.in_alt_screen == in_alt
                && a.monotonic_row
                    .checked_sub(evicted)
                    .is_some_and(|r| (r as usize) < total_lines && r as usize == abs_row)
        }) {
            return Some(exact);
        }

        self.comment_anchors.iter().find(|a| {
            if a.detached || a.in_alt_screen != in_alt {
                return false;
            }
            let Some(start) = a.monotonic_row.checked_sub(evicted).map(|r| r as usize) else {
                return false;
            };
            let end = a
                .end_monotonic_row
                .checked_sub(evicted)
                .map(|r| r as usize)
                .unwrap_or(start)
                .min(total_lines.saturating_sub(1));
            start < total_lines && start <= abs_row && abs_row <= end
        })
    }

    /// Map currently visible screen rows (`0..rows`) to their anchored comments, sorted by
    /// `(visible_row, comment_id)`.
    pub fn visible_comments_for_snapshot(&self) -> Vec<(usize, &TerminalCommentAnchor)> {
        let grid = self.term.grid();
        let rows = grid.screen_lines();
        if rows == 0 || self.comment_anchors.is_empty() {
            return Vec::new();
        }
        let history_size = grid.history_size() as i32;
        let display_offset = grid.display_offset() as i32;

        let mut out = Vec::new();
        for anchor in &self.comment_anchors {
            if let Some(abs_row) = self.comment_anchor_abs_row(anchor) {
                let vis_row = abs_row as i32 - history_size + display_offset;
                if vis_row >= 0 && (vis_row as usize) < rows {
                    out.push((vis_row as usize, anchor));
                }
            }
        }
        out.sort_by_key(|&(vis_row, a)| (vis_row, a.comment_id));
        out
    }

    /// Number of comments whose scrollback row was evicted or cleared (`detached == true`).
    pub fn detached_comment_count(&self) -> usize {
        self.comment_anchors.iter().filter(|a| a.detached).count()
    }

    /// Jump Vi cursor and viewport to the next (`forward == true`) or previous (`forward == false`)
    /// non-detached comment anchor on the current screen buffer (wrapping around).
    pub fn vi_jump_comment(&mut self, forward: bool) -> bool {
        self.ensure_vi_mode();
        let grid = self.term.grid();
        let top = grid.topmost_line().0;
        let bottom = grid.screen_lines() as i32 - 1;
        let cur_phys = (self.term.vi_mode_cursor.point.line.0 - top).max(0) as usize;

        let mut anchored_rows: Vec<usize> = self
            .comment_anchors
            .iter()
            .filter_map(|a| self.comment_anchor_abs_row(a))
            .collect();
        if anchored_rows.is_empty() {
            return false;
        }
        anchored_rows.sort_unstable();
        anchored_rows.dedup();

        let target_phys = if forward {
            anchored_rows
                .iter()
                .copied()
                .find(|&p| p > cur_phys)
                .unwrap_or(anchored_rows[0])
        } else {
            anchored_rows
                .iter()
                .copied()
                .rev()
                .find(|&p| p < cur_phys)
                .unwrap_or(*anchored_rows.last().unwrap())
        };

        if target_phys == cur_phys {
            return false;
        }
        let target_line = Line((top + target_phys as i32).clamp(top, bottom));
        self.term.vi_goto_point(Point::new(target_line, Column(0)));
        true
    }

    /// Attach a new review comment anchor to this terminal/agent session.
    pub fn add_comment_anchor(&mut self, anchor: TerminalCommentAnchor) {
        self.comment_anchors.push(anchor);
    }

    /// Update the body text of an existing comment anchor.
    pub fn update_comment_anchor_body(&mut self, comment_id: u64, body: String) {
        if let Some(a) = self
            .comment_anchors
            .iter_mut()
            .find(|a| a.comment_id == comment_id)
        {
            a.body = body;
        }
    }

    /// Set or toggle the `resolved` flag of an existing comment anchor, returning the new value.
    pub fn set_comment_anchor_resolved(&mut self, comment_id: u64, resolved: bool) -> Option<bool> {
        let anchor = self
            .comment_anchors
            .iter_mut()
            .find(|a| a.comment_id == comment_id)?;
        anchor.resolved = resolved;
        Some(anchor.resolved)
    }

    /// Mark whether a comment anchor was delivered/pasted to the live PTY.
    pub fn set_comment_anchor_delivered(&mut self, comment_id: u64, delivered: bool) {
        if let Some(a) = self
            .comment_anchors
            .iter_mut()
            .find(|a| a.comment_id == comment_id)
        {
            a.delivered = delivered;
        }
    }

    /// Delete a comment anchor by ID. Returns `true` if removed.
    pub fn remove_comment_anchor(&mut self, comment_id: u64) -> bool {
        let before = self.comment_anchors.len();
        self.comment_anchors.retain(|a| a.comment_id != comment_id);
        self.comment_anchors.len() != before
    }

    /// Begin live-tracking a pending Add comment anchor while the comment popup is open.
    pub fn set_pending_comment_anchor(&mut self, anchor: PendingCommentAnchor) {
        self.pending_comment_anchor = Some(anchor);
        self.primary_pending_comment_logical_rows = None;
    }

    /// Inspect the current live-tracked pending Add comment anchor, if any.
    pub fn pending_comment_anchor(&self) -> Option<PendingCommentAnchor> {
        self.pending_comment_anchor
    }

    /// Consume and return the live-tracked pending Add comment anchor on submit.
    pub fn take_pending_comment_anchor(&mut self) -> Option<PendingCommentAnchor> {
        self.primary_pending_comment_logical_rows = None;
        self.pending_comment_anchor.take()
    }

    /// Discard any pending Add comment anchor (e.g. on cancel, edit, or buffer switch).
    pub fn clear_pending_comment_anchor(&mut self) {
        self.pending_comment_anchor = None;
        self.primary_pending_comment_logical_rows = None;
    }

    /// Extract the trimmed logical line text containing physical row `abs_row` (`0..total_lines`).
    pub fn vi_line_text_at_abs_row(&self, abs_row: usize) -> String {
        let grid = self.term.grid();
        let cols = grid.columns();
        let total_lines = grid.total_lines();
        if cols == 0 || total_lines == 0 {
            return String::new();
        }
        let topmost = grid.topmost_line().0;
        let bottommost = grid.screen_lines() as i32 - 1;
        let clamped_abs = abs_row.min(total_lines.saturating_sub(1));
        let cur_line = (topmost + clamped_abs as i32).clamp(topmost, bottommost);

        let mut start_line = cur_line;
        while start_line > topmost && row_wraps(grid, Line(start_line - 1), cols) {
            start_line -= 1;
        }
        let mut end_line = cur_line;
        while end_line < bottommost && row_wraps(grid, Line(end_line), cols) {
            end_line += 1;
        }

        let mut out = String::new();
        for line_idx in start_line..=end_line {
            let row = &grid[Line(line_idx)];
            for col_idx in 0..cols {
                let cell = &row[Column(col_idx)];
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER)
                    || cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                let ch = if cell.c == '\0' { ' ' } else { cell.c };
                out.push(ch);
                if let Some(zw) = cell.zerowidth() {
                    for &extra in zw {
                        out.push(extra);
                    }
                }
            }
        }
        out.trim_end_matches(' ').to_string()
    }

    /// If a Vi Visual selection is active, return `(start_abs_row, end_abs_row, selected_text)`.
    pub fn vi_selection_abs_row_range(&self) -> Option<(usize, usize, String)> {
        let range = self.term.selection.as_ref()?.to_range(&self.term)?;
        let grid = self.term.grid();
        let history_size = grid.history_size() as i32;
        let total_lines = grid.total_lines();
        if total_lines == 0 {
            return None;
        }
        let a = (history_size + range.start.line.0).max(0) as usize;
        let b = (history_size + range.end.line.0).max(0) as usize;
        let start_abs = a.min(b).min(total_lines.saturating_sub(1));
        let end_abs = a.max(b).min(total_lines.saturating_sub(1));
        let text = self
            .term
            .selection_to_string()
            .unwrap_or_default()
            .trim_end_matches('\n')
            .to_string();
        Some((start_abs, end_abs, text))
    }

    /// Drain any VT query replies captured in headless mode (e.g. `CSI 6n` DSR / DA responses).
    pub fn drain_captured_pty_writes(&self) -> Vec<Vec<u8>> {
        self.captured_pty_writes
            .as_ref()
            .and_then(|buf| buf.lock().ok())
            .map(|mut guard| std::mem::take(&mut *guard))
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) fn attach_test_writer(&mut self, capacity: usize) -> Receiver<Vec<u8>> {
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(capacity);
        self.writer_tx = Some(tx.clone());
        if let Ok(mut guard) = self.event_writer_tx.lock() {
            *guard = Some(tx);
        }
        rx
    }

    /// Current terminal width in columns.
    pub fn cols(&self) -> u16 {
        self.cols
    }

    /// Current terminal height in rows.
    pub fn rows(&self) -> u16 {
        self.rows
    }

    /// Returns `true` while the session has not exited OR its PTY reader has not yet reached EOF.
    ///
    /// Keeping polling active until both child exit and reader EOF ensures fast-exiting commands
    /// never drop their final output bytes before polling stops.
    pub fn is_live(&self) -> bool {
        self.meta.exited.is_none() || (self.rx.is_some() && !self.eof_seen)
    }

    /// Feed raw PTY output bytes through the OSC tee and `alacritty_terminal` parser.
    pub fn feed_bytes(&mut self, bytes: &[u8]) -> PollOutcome {
        self.feed_bytes_at(bytes, current_epoch_secs())
    }

    /// Feed raw PTY output bytes with an injectable Unix epoch clock (seconds) for deterministic
    /// `OSC 7577` replay-window verification in headless tests.
    pub fn feed_bytes_at(&mut self, bytes: &[u8], now_epoch_secs: u64) -> PollOutcome {
        let outcome = self.feed_bytes_inner(bytes, now_epoch_secs);
        self.pending_outcome.merge(outcome.clone());
        outcome
    }

    fn feed_bytes_inner(&mut self, bytes: &[u8], now_epoch_secs: u64) -> PollOutcome {
        if bytes.is_empty() {
            return PollOutcome::default();
        }

        let mut outcome = PollOutcome {
            dirty: true,
            attention_toast: None,
            exited: None,
        };

        // Process slices using the stateful VT boundary scanner so:
        // - Preceding plain output is flushed before entering CSI/OSC sequences (so newlines and
        //   scrollback eviction run before `CSI 2 J`, `CSI 3 J`, or `CSI ? ... h/l`).
        // - `CSI 2 J` / `CSI 3 J` / `CSI ? ... h/l` (including compound modes like `?1049;2004h`
        //   and chunk-split `ESC[2` + `J`) are isolated into exact slices without false positives
        //   from plain text or OSC payloads containing `"2J"`.
        // - OSC terminators (BEL / 7-bit ST / 8-bit ST) flush immediately so cursor-relative
        //   events like `OSC 133;A` capture the exact cursor row.
        let mut start = 0;
        for (idx, &b) in bytes.iter().enumerate() {
            match self.vt_scanner.step(b) {
                VtBoundaryAction::None => {}
                VtBoundaryAction::FlushBefore => {
                    if start < idx {
                        self.feed_slice(
                            &bytes[start..idx],
                            VtSliceFlags::default(),
                            now_epoch_secs,
                            &mut outcome,
                        );
                        start = idx;
                    }
                }
                VtBoundaryAction::FlushAfter {
                    is_clear_viewport,
                    is_clear_scrollback,
                    is_alt_screen_mode,
                    is_ris,
                } => {
                    self.feed_slice(
                        &bytes[start..=idx],
                        VtSliceFlags {
                            is_clear_viewport,
                            is_clear_scrollback,
                            is_alt_screen_mode,
                            is_ris,
                        },
                        now_epoch_secs,
                        &mut outcome,
                    );
                    start = idx + 1;
                }
            }
        }
        if start < bytes.len() {
            self.feed_slice(
                &bytes[start..],
                VtSliceFlags::default(),
                now_epoch_secs,
                &mut outcome,
            );
        }

        outcome
    }

    fn feed_slice(
        &mut self,
        slice: &[u8],
        flags: VtSliceFlags,
        now_epoch_secs: u64,
        outcome: &mut PollOutcome,
    ) {
        let VtSliceFlags {
            is_clear_viewport,
            is_clear_scrollback,
            is_alt_screen_mode,
            is_ris,
        } = flags;
        let events = self.osc.feed(slice);
        let hist_before = self.term.grid().history_size();
        let in_alt_before = self.term.mode().contains(TermMode::ALT_SCREEN);
        let cursor_line_before = self.term.grid().cursor.point.line.0.max(0) as usize;
        let screen_lines = self.term.grid().screen_lines();

        if !in_alt_before && is_alt_screen_mode {
            if !self.prompt_phys_rows.is_empty() {
                // Refresh primary logical prompt indices only before an alt-screen mode switch
                // (47/1047/1049), skipping unrelated private modes like `CSI ?25h`.
                self.sync_primary_prompt_lines();
            }
            if !self.comment_anchors.is_empty() || self.pending_comment_anchor.is_some() {
                self.sync_primary_comment_logical_rows();
            }
        }

        let clear_viewport_scroll = if !in_alt_before
            && self.scrollback_limit > 0
            && hist_before.saturating_add(screen_lines) > self.scrollback_limit
            && is_clear_viewport
        {
            let grid = self.term.grid();
            let cols = grid.columns();
            let mut last_nonempty: Option<usize> = None;
            for r in (0..screen_lines).rev() {
                let row = &grid[Line(r as i32)];
                if (0..cols).any(|c| !row[Column(c)].is_empty()) {
                    last_nonempty = Some(r);
                    break;
                }
            }
            last_nonempty.map_or(0, |r| r + 1)
        } else {
            0
        };

        // Capture a lightweight row-hash anchor of the newest history rows ONLY when this slice
        // could possibly fill or overflow `scrollback_limit` (zero overhead during normal output).
        let pre_anchor: Option<Vec<u64>> = if !in_alt_before
            && self.scrollback_limit > 0
            && hist_before > 0
            && hist_before.saturating_add(slice.len().max(clear_viewport_scroll))
                >= self.scrollback_limit
        {
            let grid = self.term.grid();
            let cols = grid.columns();
            let anchor_len = hist_before.min(16);
            let mut hashes = Vec::with_capacity(anchor_len);
            for offset in 1..=anchor_len {
                hashes.push(hash_grid_row(grid, Line(-(offset as i32)), cols));
            }
            Some(hashes)
        } else {
            None
        };

        self.processor.advance(&mut self.term, slice);
        self.output_rev = self.output_rev.wrapping_add(1);
        let in_alt_after = self.term.mode().contains(TermMode::ALT_SCREEN);

        if is_ris {
            // Full terminal reset (`ESC c`) clears grid + scrollback and exits alt-screen.
            self.prompt_phys_rows.clear();
            self.primary_logical_prompts.clear();
            self.meta.prompt_lines.clear();
            self.primary_prompts_need_remap = false;
            for anchor in &mut self.comment_anchors {
                anchor.detached = true;
            }
            if let Some(pending) = self.pending_comment_anchor.as_mut() {
                pending.detached = true;
            }
            self.primary_comment_logical_rows.clear();
            self.primary_pending_comment_logical_rows = None;
            self.primary_comments_need_remap = false;
        } else if in_alt_before && !in_alt_after {
            // Alt-screen buffer is discarded on exit: detach alt-screen comment anchors.
            for anchor in &mut self.comment_anchors {
                if anchor.in_alt_screen {
                    anchor.detached = true;
                }
            }
            if let Some(pending) = self.pending_comment_anchor.as_mut()
                && pending.in_alt_screen
            {
                pending.detached = true;
            }
            // Returning to primary screen: remap primary prompt markers & comment anchors if resized in alt-screen.
            if self.primary_prompts_need_remap {
                let logical = self.primary_logical_prompts.clone();
                self.remap_prompt_rows_from_logical(&logical);
                self.primary_prompts_need_remap = false;
            } else {
                self.meta.prompt_lines = self.primary_logical_prompts.clone();
            }
            if self.primary_comments_need_remap {
                let logical_comments = self.primary_comment_logical_rows.clone();
                let pending_logical = self.primary_pending_comment_logical_rows;
                self.remap_comment_anchors_from_logical(&logical_comments, pending_logical);
                self.primary_comments_need_remap = false;
            }
        }

        let mut prompts_changed = false;
        if !in_alt_before && !in_alt_after {
            let hist_after = self.term.grid().history_size();
            let evicted = if hist_after < hist_before {
                // Explicit scrollback clear (e.g. `CSI 3 J` / `RIS`) dropped top history rows.
                hist_before - hist_after
            } else if self.scrollback_limit > 0 && hist_after == self.scrollback_limit {
                let grew = hist_after.saturating_sub(hist_before);
                let grid = self.term.grid();
                let cols = grid.columns();
                let newlines = slice.iter().filter(|&&b| b == b'\n').count();
                let headroom = screen_lines
                    .saturating_sub(1)
                    .saturating_sub(cursor_line_before);
                if let Some(anchor) = pre_anchor.as_deref() {
                    // Find the exact number of rows scrolled into history by locating the
                    // immutable pre-advance history anchor inside `Line(-1)..=Line(-limit)`.
                    // This accurately captures `\n`, automatic line-wraps without `\n`,
                    // `CSI S`, and `CSI 2J`, while reporting 0 for DECSTBM sub-region scrolls.
                    let mut matched_shift: Option<usize> = None;
                    for shift in grew..self.scrollback_limit {
                        let check_len = anchor.len().min(self.scrollback_limit - shift);
                        let matches = (0..check_len).all(|idx| {
                            let line = Line(-((shift + idx + 1) as i32));
                            hash_grid_row(grid, line, cols) == anchor[idx]
                        });
                        if matches {
                            matched_shift = Some(shift);
                            break;
                        }
                    }
                    let anchor_evicted = match matched_shift {
                        Some(shift) => shift.saturating_sub(grew),
                        None => self.scrollback_limit.saturating_sub(grew),
                    };
                    // Fallback only if every anchor row had an identical hash (e.g. all blank lines)
                    // and `shift == grew` couldn't distinguish scrolling identical blank lines.
                    let all_identical = anchor
                        .first()
                        .is_some_and(|first| anchor.iter().all(|h| h == first));
                    if anchor_evicted == 0 && all_identical {
                        newlines
                            .saturating_sub(headroom)
                            .saturating_add(clear_viewport_scroll)
                            .saturating_sub(grew)
                    } else {
                        anchor_evicted
                    }
                } else {
                    // `hist_before == 0` and this single slice overflowed `scrollback_limit`.
                    let estimated_wraps = slice.len().checked_div(cols).unwrap_or(0);
                    newlines
                        .max(estimated_wraps)
                        .saturating_sub(headroom)
                        .saturating_add(clear_viewport_scroll)
                        .saturating_sub(grew)
                }
            } else {
                0
            };

            if is_clear_scrollback {
                for anchor in &mut self.comment_anchors {
                    if !anchor.in_alt_screen {
                        anchor.detached = true;
                    }
                }
                if let Some(pending) = self.pending_comment_anchor.as_mut()
                    && !pending.in_alt_screen
                {
                    pending.detached = true;
                }
            }

            if evicted > 0 {
                self.evicted_rows = self.evicted_rows.saturating_add(evicted);
                let evicted_u64 = self.evicted_rows as u64;
                for anchor in &mut self.comment_anchors {
                    if !anchor.in_alt_screen
                        && !anchor.detached
                        && anchor.monotonic_row < evicted_u64
                    {
                        anchor.detached = true;
                    }
                }
                if let Some(pending) = self.pending_comment_anchor.as_mut()
                    && !pending.in_alt_screen
                    && !pending.detached
                    && pending.monotonic_row < evicted_u64
                {
                    pending.detached = true;
                }
                if !self.prompt_phys_rows.is_empty() {
                    self.prompt_phys_rows.retain_mut(|row| {
                        if *row < evicted {
                            false
                        } else {
                            *row -= evicted;
                            true
                        }
                    });
                    prompts_changed = true;
                }
            }
        }

        for event in events {
            match event {
                OscEvent::Title(title) => {
                    self.meta.title = Some(title);
                }
                OscEvent::Cwd(cwd) => {
                    self.meta.cwd = Some(cwd);
                }
                OscEvent::Notification { title, body } => {
                    self.meta.needs_attention = true;
                    self.meta.attention_kind = Some(AttentionKind::Notification);
                    let toast = match title.as_deref().filter(|t| !t.is_empty()) {
                        Some(t) if !body.is_empty() => format!("{t}: {body}"),
                        Some(t) => t.to_string(),
                        None => body,
                    };
                    self.meta.status_msg = Some(toast.clone());
                    outcome.attention_toast = Some(toast);
                }
                OscEvent::Progress { state, pct } => match state {
                    ProgressState::Clear | ProgressState::Indeterminate => {
                        self.meta.progress = None;
                    }
                    ProgressState::Normal | ProgressState::Error | ProgressState::Paused => {
                        self.meta.progress = pct;
                    }
                },
                OscEvent::PromptZone(zone) => match zone {
                    PromptZone::PromptStart => {
                        if !is_ris && !self.is_alt_screen() {
                            let grid = self.term.grid();
                            let phys_row = grid
                                .history_size()
                                .saturating_add(grid.cursor.point.line.0.max(0) as usize);
                            if let Err(pos) = self.prompt_phys_rows.binary_search(&phys_row) {
                                self.prompt_phys_rows.insert(pos, phys_row);
                                prompts_changed = true;
                            }
                        }
                    }
                    PromptZone::CommandEnd { exit_code } => {
                        self.meta.last_exit_code = exit_code;
                    }
                    PromptZone::PromptEnd | PromptZone::CommandStart => {}
                },
                OscEvent::AgentStatus(status) => {
                    if self.meta.kind == BufferKind::Terminal {
                        self.meta.kind = BufferKind::Agent;
                    }
                    if status.clear {
                        self.meta.status = AgentState::Idle;
                        self.meta.attention_kind = None;
                        self.meta.status_msg = None;
                        self.meta.progress = None;
                        self.meta.needs_attention = false;
                        continue;
                    }

                    if let Some(title) = status.title {
                        self.meta.title = Some(title);
                    }
                    if let Some(msg) = status.msg {
                        self.meta.status_msg = Some(msg);
                    }
                    if let Some(progress) = status.progress {
                        self.meta.progress = Some(progress);
                    }
                    if let Some(kind) = status.kind {
                        self.meta.attention_kind = Some(kind);
                    }
                    if let Some(state) = status.state {
                        self.meta.status = state;
                        match state {
                            AgentState::Blocked | AgentState::Error => {
                                self.meta.needs_attention = true;
                                let toast = self
                                    .meta
                                    .status_msg
                                    .clone()
                                    .or_else(|| self.meta.title.clone())
                                    .unwrap_or_else(|| {
                                        format!("{}: {state:?}", self.meta.display_title())
                                    });
                                outcome.attention_toast = Some(toast);
                            }
                            AgentState::Working | AgentState::Done | AgentState::Idle => {
                                self.meta.needs_attention = false;
                                if status.kind.is_none() {
                                    self.meta.attention_kind = None;
                                }
                            }
                        }
                    }
                }
                OscEvent::Resume(payload) => {
                    const OSC7577_MAX_SKEW_SECS: u64 = 60;
                    if verify_osc7577_mac(&payload.raw_body, &payload.mac, &self.osc7577_token)
                        && now_epoch_secs.abs_diff(payload.time) <= OSC7577_MAX_SKEW_SECS
                    {
                        if payload.clear {
                            self.meta.resume = None;
                        } else if !payload.argv.is_empty() && !payload.argv[0].is_empty() {
                            self.meta.resume = Some(ResumeMetadata {
                                argv: payload.argv,
                                cwd: payload.cwd,
                                app: payload.app,
                                session_id: payload.session_id,
                                updated_at: payload.time,
                            });
                        }
                    }
                }
            }
        }

        if prompts_changed && !self.is_alt_screen() {
            self.sync_primary_prompt_lines();
        }
    }

    /// Non-blockingly drain pending PTY bytes (up to `MAX_BYTES_PER_POLL`) and update exit status.
    pub fn poll(&mut self) -> PollOutcome {
        let mut outcome = std::mem::take(&mut self.pending_outcome);
        let mut pending_chunks = Vec::new();
        let mut bytes_processed = 0usize;
        let mut saw_eof = false;

        if let Some(rx) = self.rx.as_ref() {
            while bytes_processed < Self::MAX_BYTES_PER_POLL {
                match rx.try_recv() {
                    Ok(PtyMsg::Bytes(chunk)) => {
                        bytes_processed = bytes_processed.saturating_add(chunk.len());
                        pending_chunks.push(chunk);
                    }
                    Ok(PtyMsg::Eof) | Err(TryRecvError::Disconnected) => {
                        saw_eof = true;
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
        }

        let now = current_epoch_secs();
        for chunk in pending_chunks {
            let sub = self.feed_bytes_inner(&chunk, now);
            outcome.merge(sub);
        }

        if saw_eof {
            self.eof_seen = true;
            self.rx = None;
        }

        if self.meta.exited.is_none()
            && let Some(child) = self.child.as_mut()
            && let Ok(Some(status)) = child.try_wait()
        {
            let code = status.exit_code() as i32;
            self.meta.exited = Some(code);
            self.meta.last_exit_code = Some(code);
            outcome.exited = Some(code);
            outcome.dirty = true;
            self.child = None;
            self.writer_tx = None;
            if let Ok(mut guard) = self.event_writer_tx.lock() {
                *guard = None;
            }
            self.master = None;
        }

        outcome
    }

    /// Enqueue raw bytes to the PTY input stream without blocking the UI thread.
    pub fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        if let Some(writer_tx) = self.writer_tx.as_ref() {
            return match writer_tx.try_send(bytes.to_vec()) {
                Ok(()) => {
                    if let Some(captured) = self.captured_pty_writes.as_ref()
                        && let Ok(mut guard) = captured.lock()
                    {
                        guard.push(bytes.to_vec());
                    }
                    Ok(())
                }
                Err(TrySendError::Full(_)) => Err("Terminal input buffer full".to_string()),
                Err(TrySendError::Disconnected(_)) => {
                    Err("terminal session PTY writer closed".to_string())
                }
            };
        }
        if self.meta.exited.is_none()
            && let Some(captured) = self.captured_pty_writes.as_ref()
        {
            if let Ok(mut guard) = captured.lock() {
                guard.push(bytes.to_vec());
            }
            return Ok(());
        }
        Err("terminal session has no active PTY writer".to_string())
    }

    /// Resize both the terminal grid (with full scrollback reflow) and the PTY master.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        if cols == 0 || rows == 0 {
            return;
        }
        let cols = cols.max(2);
        let rows = rows.max(1);
        if cols == self.cols && rows == self.rows {
            return;
        }
        let in_alt = self.is_alt_screen();
        let logical_prompts_before = if !in_alt && !self.prompt_phys_rows.is_empty() {
            Some(self.compute_logical_prompt_lines())
        } else {
            None
        };
        let logical_comments_before = if !in_alt
            && (!self.comment_anchors.is_empty() || self.pending_comment_anchor.is_some())
        {
            Some(self.compute_logical_comment_rows())
        } else {
            None
        };
        self.cols = cols;
        self.rows = rows;
        let dims = TerminalDimensions::new(cols as usize, rows as usize);
        self.term.resize(dims);
        self.output_rev = self.output_rev.wrapping_add(1);
        if in_alt {
            // Do not read alt-screen grid dimensions into primary prompt/comment tracking;
            // alacritty_terminal reflowed the hidden primary grid, so defer remapping
            // until we return to the primary screen.
            if !self.primary_logical_prompts.is_empty() || !self.prompt_phys_rows.is_empty() {
                self.primary_prompts_need_remap = true;
            }
            if self
                .comment_anchors
                .iter()
                .any(|a| !a.detached && !a.in_alt_screen)
                || self
                    .pending_comment_anchor
                    .is_some_and(|p| !p.detached && !p.in_alt_screen)
            {
                self.primary_comments_need_remap = true;
            }
        } else {
            if let Some(logical_prompts) = logical_prompts_before {
                self.remap_prompt_rows_from_logical(&logical_prompts);
                self.primary_prompts_need_remap = false;
            }
            if let Some((logical_comments, pending_logical)) = logical_comments_before {
                self.remap_comment_anchors_from_logical(&logical_comments, pending_logical);
                self.primary_comments_need_remap = false;
            }
        }
        if let Some(master) = self.master.as_ref() {
            let _ = master.resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            });
        }
    }

    /// Capture an immutable snapshot of the currently visible screen cells and cursor state.
    /// Lightweight O(1) cursor position getter (row, col) clamped to visible screen bounds.
    pub fn cursor_pos(&self) -> (usize, usize) {
        let grid = self.term.grid();
        let rows = grid.screen_lines();
        let cols = grid.columns();
        let cursor_pt = grid.cursor.point;
        let cursor_row = (cursor_pt.line.0.max(0) as usize).min(rows.saturating_sub(1));
        let cursor_col = cursor_pt.column.0.min(cols.saturating_sub(1));
        (cursor_row, cursor_col)
    }

    /// Lightweight O(1) Vi cursor position getter `(abs_row, col)` across scrollback + screen.
    pub fn vi_cursor_abs_pos(&self) -> (usize, usize) {
        if !self.term.mode().contains(TermMode::VI) {
            return self.cursor_pos();
        }
        let grid = self.term.grid();
        let cols = grid.columns();
        let vi_pt = self.term.vi_mode_cursor.point;
        let abs_row = (grid.history_size() as i32 + vi_pt.line.0).max(0) as usize;
        let col = vi_pt.column.0.min(cols.saturating_sub(1));
        (abs_row, col)
    }

    pub fn snapshot(&self) -> TermSnapshot {
        let grid = self.term.grid();
        let rows = grid.screen_lines();
        let cols = grid.columns();
        let display_offset = grid.display_offset();
        let history_size = grid.history_size();
        let topmost = grid.topmost_line().0;
        let bottommost = rows as i32 - 1;
        let selection_range = self
            .term
            .selection
            .as_ref()
            .and_then(|s| s.to_range(&self.term));
        let search_lower = self
            .search_query
            .as_deref()
            .filter(|q| !q.is_empty())
            .map(str::to_lowercase);
        let mut vis_search = if rows > 0 && cols > 0 && search_lower.is_some() {
            vec![vec![false; cols]; rows]
        } else {
            Vec::new()
        };
        if rows > 0
            && cols > 0
            && let Some(needle) = search_lower.as_deref()
        {
            let vis_top = (-(display_offset as i32)).clamp(topmost, bottommost);
            let vis_bottom = (rows as i32 - 1 - display_offset as i32).clamp(topmost, bottommost);
            // Bound off-screen WRAPLINE overhang scanning to the maximum number of rows
            // the query can actually span, preventing O(history_size) redraw stalls on
            // unbroken multi-thousand-row wrapped output.
            let needle_chars = needle.chars().count();
            let min_chars_per_row = (cols / 2).max(1);
            let max_overhang = (needle_chars / min_chars_per_row)
                .saturating_add(1)
                .min(256) as i32;
            let min_scan = (vis_top - max_overhang).max(topmost);
            let max_scan = (vis_bottom + max_overhang).min(bottommost);
            let mut scan_start = vis_top;
            while scan_start > min_scan && row_wraps(grid, Line(scan_start - 1), cols) {
                scan_start -= 1;
            }
            let mut scan_end = vis_bottom;
            while scan_end < max_scan && row_wraps(grid, Line(scan_end), cols) {
                scan_end += 1;
            }
            let mut line_idx = scan_start;
            while line_idx <= scan_end {
                let log_start = line_idx;
                while line_idx < scan_end && row_wraps(grid, Line(line_idx), cols) {
                    line_idx += 1;
                }
                let log_end = line_idx;
                for_each_logical_line_match(grid, log_start, log_end, cols, needle, |pts| {
                    for &pt in pts {
                        let vis_row = pt.line.0 + display_offset as i32;
                        if vis_row >= 0 && (vis_row as usize) < rows {
                            let r = vis_row as usize;
                            let c = pt.column.0;
                            if c < cols {
                                vis_search[r][c] = true;
                                if grid[pt.line][Column(c)].flags.contains(Flags::WIDE_CHAR)
                                    && c + 1 < cols
                                {
                                    vis_search[r][c + 1] = true;
                                }
                            }
                        }
                    }
                });
                line_idx += 1;
            }
        }

        let mut cells = Vec::with_capacity(rows);

        for row_idx in 0..rows {
            let raw_line = row_idx as i32 - display_offset as i32;
            let grid_line = Line(raw_line.clamp(topmost, bottommost));
            let grid_row = &grid[grid_line];

            let mut row_cells = Vec::with_capacity(cols);
            let mut last_hyperlink: Option<std::sync::Arc<str>> = None;
            for col_idx in 0..cols {
                let cell = &grid_row[Column(col_idx)];
                let flags = cell.flags;
                let ch = if cell.c == '\0' { ' ' } else { cell.c };
                let zerowidth = if cell.c == '\0' {
                    None
                } else {
                    cell.zerowidth()
                        .filter(|zw| !zw.is_empty())
                        .map(<[char]>::to_vec)
                };
                let pt = Point::new(grid_line, Column(col_idx));
                let selected = selection_range.is_some_and(|r| {
                    r.contains(pt)
                        || (flags.contains(Flags::WIDE_CHAR)
                            && col_idx + 1 < cols
                            && r.contains(Point::new(grid_line, Column(col_idx + 1))))
                });
                let search_match = vis_search
                    .get(row_idx)
                    .and_then(|row| row.get(col_idx))
                    .copied()
                    .unwrap_or(false);
                let hyperlink = cell.hyperlink().map(|h| {
                    let uri = h.uri();
                    if let Some(prev) = last_hyperlink.as_ref()
                        && prev.as_ref() == uri
                    {
                        std::sync::Arc::clone(prev)
                    } else {
                        let arc: std::sync::Arc<str> = std::sync::Arc::from(uri);
                        last_hyperlink = Some(std::sync::Arc::clone(&arc));
                        arc
                    }
                });
                if hyperlink.is_none() {
                    last_hyperlink = None;
                }
                let has_hyperlink = hyperlink.is_some();
                row_cells.push(TermCell {
                    ch,
                    zerowidth,
                    fg: map_ansi_color(cell.fg),
                    bg: map_ansi_color(cell.bg),
                    bold: flags.contains(Flags::BOLD),
                    italic: flags.contains(Flags::ITALIC),
                    underline: flags.intersects(Flags::ALL_UNDERLINES) || has_hyperlink,
                    dim: flags.contains(Flags::DIM),
                    inverse: flags.contains(Flags::INVERSE),
                    wide_spacer: flags.contains(Flags::WIDE_CHAR_SPACER),
                    selected,
                    search_match,
                    hyperlink,
                });
            }
            cells.push(row_cells);
        }

        let cursor_pt = grid.cursor.point;
        let cursor_vis_row = cursor_pt.line.0 + display_offset as i32;
        let cursor_in_viewport = cursor_vis_row >= 0 && cursor_vis_row < rows as i32;
        let cursor_row = (cursor_vis_row.max(0) as usize).min(rows.saturating_sub(1));
        let cursor_col = cursor_pt.column.0.min(cols.saturating_sub(1));
        let mode = *self.term.mode();
        let vi_mode = mode.contains(TermMode::VI);
        let vi_cursor = if vi_mode && rows > 0 && cols > 0 {
            let vi_pt = self.term.vi_mode_cursor.point;
            let vis_row = vi_pt.line.0 + display_offset as i32;
            if vis_row >= 0 && vis_row < rows as i32 {
                Some((vis_row as usize, vi_pt.column.0.min(cols - 1)))
            } else {
                None
            }
        } else {
            None
        };

        TermSnapshot {
            rows,
            cols,
            cells,
            cursor: (cursor_row, cursor_col),
            cursor_visible: mode.contains(TermMode::SHOW_CURSOR) && cursor_in_viewport,
            in_alt_screen: mode.contains(TermMode::ALT_SCREEN),
            display_offset,
            history_size,
            vi_mode,
            vi_cursor,
        }
    }

    fn normalize_prompt_rows(&mut self) {
        let total_lines = self.term.grid().total_lines();
        self.prompt_phys_rows.retain(|&p| p < total_lines);
        self.prompt_phys_rows.sort_unstable();
        self.prompt_phys_rows.dedup();
    }

    fn sync_primary_prompt_lines(&mut self) {
        self.normalize_prompt_rows();
        let logical = self.compute_logical_prompt_lines();
        self.primary_logical_prompts = logical.clone();
        self.meta.prompt_lines = logical;
    }

    fn remap_prompt_rows_from_logical(&mut self, logical_prompts: &[usize]) {
        let grid = self.term.grid();
        let g_cols = grid.columns();
        let top = grid.topmost_line().0;
        let bottom = grid.screen_lines() as i32 - 1;
        let mut logical_to_first_phys = Vec::new();
        let mut at_logical_start = true;
        for (phys_idx, line_idx) in (top..=bottom).enumerate() {
            if at_logical_start {
                logical_to_first_phys.push(phys_idx);
            }
            let row = &grid[Line(line_idx)];
            let wraps = g_cols > 0 && row[Column(g_cols - 1)].flags.contains(Flags::WRAPLINE);
            at_logical_start = !wraps;
        }
        self.prompt_phys_rows = logical_prompts
            .iter()
            .copied()
            .filter_map(|lp| logical_to_first_phys.get(lp).copied())
            .collect();
        self.sync_primary_prompt_lines();
    }

    fn compute_logical_prompt_lines(&self) -> Vec<usize> {
        if self.prompt_phys_rows.is_empty() {
            return Vec::new();
        }
        let grid = self.term.grid();
        let cols = grid.columns();
        let top = grid.topmost_line().0;
        let bottom = grid.screen_lines() as i32 - 1;
        let phys_count = (bottom - top + 1).max(0) as usize;
        let mut phys_to_logical = Vec::with_capacity(phys_count);
        let mut logical_idx = 0usize;
        for line_idx in top..=bottom {
            phys_to_logical.push(logical_idx);
            let row = &grid[Line(line_idx)];
            let wraps = cols > 0 && row[Column(cols - 1)].flags.contains(Flags::WRAPLINE);
            if !wraps {
                logical_idx += 1;
            }
        }
        let mut prompt_lines: Vec<usize> = self
            .prompt_phys_rows
            .iter()
            .filter_map(|&phys| phys_to_logical.get(phys).copied())
            .collect();
        prompt_lines.sort_unstable();
        prompt_lines.dedup();
        prompt_lines
    }

    fn sync_primary_comment_logical_rows(&mut self) {
        let (anchors, pending) = self.compute_logical_comment_rows();
        self.primary_comment_logical_rows = anchors;
        self.primary_pending_comment_logical_rows = pending;
    }

    fn compute_logical_comment_rows(
        &self,
    ) -> (Vec<(u64, LogicalCommentSpan)>, Option<LogicalCommentSpan>) {
        let has_primary = self
            .comment_anchors
            .iter()
            .any(|a| !a.detached && !a.in_alt_screen)
            || self
                .pending_comment_anchor
                .is_some_and(|p| !p.detached && !p.in_alt_screen);
        if !has_primary {
            return (Vec::new(), None);
        }
        let grid = self.term.grid();
        let cols = grid.columns();
        let top = grid.topmost_line().0;
        let bottom = grid.screen_lines() as i32 - 1;
        let phys_count = (bottom - top + 1).max(0) as usize;
        let mut phys_to_logical = Vec::with_capacity(phys_count);
        let mut logical_idx = 0usize;
        for line_idx in top..=bottom {
            phys_to_logical.push(logical_idx);
            let row = &grid[Line(line_idx)];
            let wraps = cols > 0 && row[Column(cols - 1)].flags.contains(Flags::WRAPLINE);
            if !wraps {
                logical_idx += 1;
            }
        }
        let evicted = self.evicted_rows as u64;
        let span_for = |mono: u64, end_mono: u64| -> LogicalCommentSpan {
            let start_lp = mono
                .checked_sub(evicted)
                .and_then(|p| phys_to_logical.get(p as usize).copied());
            let end_lp = end_mono
                .checked_sub(evicted)
                .and_then(|p| phys_to_logical.get(p as usize).copied())
                .or(start_lp);
            LogicalCommentSpan { start_lp, end_lp }
        };
        let anchors = self
            .comment_anchors
            .iter()
            .filter(|a| !a.detached && !a.in_alt_screen)
            .map(|a| (a.comment_id, span_for(a.monotonic_row, a.end_monotonic_row)))
            .collect();
        let pending = self
            .pending_comment_anchor
            .filter(|p| !p.detached && !p.in_alt_screen)
            .map(|p| span_for(p.monotonic_row, p.end_monotonic_row));
        (anchors, pending)
    }

    fn remap_comment_anchors_from_logical(
        &mut self,
        logical_comments: &[(u64, LogicalCommentSpan)],
        pending_logical: Option<LogicalCommentSpan>,
    ) {
        if logical_comments.is_empty() && pending_logical.is_none() {
            return;
        }
        let grid = self.term.grid();
        let g_cols = grid.columns();
        let top = grid.topmost_line().0;
        let bottom = grid.screen_lines() as i32 - 1;
        let mut logical_to_first_phys = Vec::new();
        let mut logical_to_last_phys = Vec::new();
        let mut at_logical_start = true;
        for (phys_idx, line_idx) in (top..=bottom).enumerate() {
            if at_logical_start {
                logical_to_first_phys.push(phys_idx);
                logical_to_last_phys.push(phys_idx);
            } else if let Some(last) = logical_to_last_phys.last_mut() {
                *last = phys_idx;
            }
            let row = &grid[Line(line_idx)];
            let wraps = g_cols > 0 && row[Column(g_cols - 1)].flags.contains(Flags::WRAPLINE);
            at_logical_start = !wraps;
        }

        let evicted = self.evicted_rows as u64;
        let remap_span = |span: LogicalCommentSpan| -> Option<(u64, u64)> {
            let &new_start_phys = span.start_lp.and_then(|lp| logical_to_first_phys.get(lp))?;
            let mono = evicted.saturating_add(new_start_phys as u64);
            let end_mono = if span.end_lp == span.start_lp {
                mono
            } else if let Some(&new_end_phys) =
                span.end_lp.and_then(|lp| logical_to_last_phys.get(lp))
            {
                evicted.saturating_add(new_end_phys.max(new_start_phys) as u64)
            } else {
                mono
            };
            Some((mono, end_mono))
        };

        for &(comment_id, span) in logical_comments {
            let Some(anchor) = self
                .comment_anchors
                .iter_mut()
                .find(|a| a.comment_id == comment_id && !a.detached && !a.in_alt_screen)
            else {
                continue;
            };
            if let Some((mono, end_mono)) = remap_span(span) {
                anchor.monotonic_row = mono;
                anchor.end_monotonic_row = end_mono;
            } else {
                anchor.detached = true;
            }
        }

        if let Some(span) = pending_logical
            && let Some(pending) = self
                .pending_comment_anchor
                .as_mut()
                .filter(|p| !p.detached && !p.in_alt_screen)
        {
            if let Some((mono, end_mono)) = remap_span(span) {
                pending.monotonic_row = mono;
                pending.end_monotonic_row = end_mono;
            } else {
                pending.detached = true;
            }
        }
        self.sync_primary_comment_logical_rows();
    }

    /// Export full scrollback + visible screen as logical lines for Vim Normal mode navigation.
    ///
    /// Lines whose rightmost cell carries `Flags::WRAPLINE` are joined back into a single
    /// logical line, trailing spaces per logical line are trimmed, and trailing empty lines
    /// strictly below the cursor are removed.
    pub fn scrollback_text(&self) -> String {
        self.scrollback_text_with_prompts().0
    }

    /// Export full scrollback + visible screen along with exact logical line indices of
    /// `OSC 133;A` prompt markers mapped across wrapped rows and scrollback eviction.
    pub fn scrollback_text_with_prompts(&self) -> (String, Vec<usize>) {
        let grid = self.term.grid();
        let cols = grid.columns();
        let top = grid.topmost_line().0;
        let bottom = grid.screen_lines() as i32 - 1;
        let cursor_line = grid.cursor.point.line;

        let mut logical_lines: Vec<String> = Vec::new();
        let mut current_line = String::new();
        let mut cursor_logical_idx: usize = 0;
        let phys_count = (bottom - top + 1).max(0) as usize;
        let mut phys_to_logical: Vec<usize> = Vec::with_capacity(phys_count);

        for line_idx in top..=bottom {
            let line = Line(line_idx);
            let row = &grid[line];
            let wraps = cols > 0 && row[Column(cols - 1)].flags.contains(Flags::WRAPLINE);
            let cur_logical = logical_lines.len();
            phys_to_logical.push(cur_logical);

            for col_idx in 0..cols {
                let cell = &row[Column(col_idx)];
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER)
                    || cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                let ch = if cell.c == '\0' { ' ' } else { cell.c };
                current_line.push(ch);
                if let Some(zw) = cell.zerowidth() {
                    for &extra in zw {
                        current_line.push(extra);
                    }
                }
            }

            if line == cursor_line {
                cursor_logical_idx = cur_logical;
            }

            if !wraps {
                let trimmed = current_line.trim_end_matches(' ').to_string();
                logical_lines.push(trimmed);
                current_line.clear();
            }
        }

        if !current_line.is_empty() {
            logical_lines.push(current_line.trim_end_matches(' ').to_string());
        }

        while logical_lines.len() > cursor_logical_idx + 1
            && logical_lines.last().is_some_and(String::is_empty)
        {
            logical_lines.pop();
        }

        let final_line_count = logical_lines.len();
        if self.is_alt_screen() {
            return (logical_lines.join("\n"), Vec::new());
        }
        let mut prompt_lines: Vec<usize> = self
            .prompt_phys_rows
            .iter()
            .filter_map(|&phys| phys_to_logical.get(phys).copied())
            .filter(|&logical| logical < final_line_count)
            .collect();
        prompt_lines.sort_unstable();
        prompt_lines.dedup();

        (logical_lines.join("\n"), prompt_lines)
    }

    /// Capture an unwrapped logical-line snapshot of scrollback + visible screen (or alt-screen)
    /// with O(log N) byte-offset-to-`(abs_phys_row, phys_col)` mapping for unified search.
    pub fn search_snapshot(&self) -> TerminalSearchSnapshot {
        let grid = self.term.grid();
        let cols = grid.columns();
        let history_size = grid.history_size();
        let top = grid.topmost_line().0;
        let bottom = grid.screen_lines() as i32 - 1;
        let cursor_line = grid.cursor.point.line;

        let mut lines: Vec<TermLogicalLine> = Vec::new();
        let mut current_text = String::new();
        let mut current_segments: Vec<TermRowSegment> = Vec::new();
        let mut cursor_logical_idx: usize = 0;

        let finalize_line =
            |lines: &mut Vec<TermLogicalLine>,
             current_text: &mut String,
             current_segments: &mut Vec<TermRowSegment>| {
                let trimmed_len = current_text.trim_end_matches(' ').len();
                current_text.truncate(trimmed_len);

                let mut kept_segments = Vec::with_capacity(current_segments.len());
                for (idx, mut seg) in current_segments.drain(..).enumerate() {
                    if seg.byte_start < trimmed_len {
                        seg.byte_end = seg.byte_end.min(trimmed_len);
                        let seg_len = seg.byte_end - seg.byte_start;
                        if let Some(ref mut map) = seg.col_map {
                            map.retain(|&(rel_b, _)| rel_b < seg_len);
                        }
                        kept_segments.push(seg);
                    } else if idx == 0 {
                        seg.byte_start = 0;
                        seg.byte_end = 0;
                        seg.col_map = None;
                        kept_segments.push(seg);
                    }
                }

                let logical_idx = lines.len();
                lines.push(TermLogicalLine {
                    logical_idx,
                    text: std::mem::take(current_text),
                    segments: kept_segments,
                });
            };

        for line_idx in top..=bottom {
            let line = Line(line_idx);
            let abs_phys_row = (line_idx - top).max(0) as usize;
            let row = &grid[line];
            let wraps = cols > 0 && row[Column(cols - 1)].flags.contains(Flags::WRAPLINE);
            let cur_logical = lines.len();

            let seg_byte_start = current_text.len();
            let mut col_map: Option<Vec<(usize, u16)>> = None;

            for col_idx in 0..cols {
                let cell = &row[Column(col_idx)];
                let flags = cell.flags;
                if flags.contains(Flags::WIDE_CHAR_SPACER)
                    || flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                let ch = if cell.c == '\0' { ' ' } else { cell.c };
                let zw = if cell.c == '\0' {
                    None
                } else {
                    cell.zerowidth().filter(|z| !z.is_empty())
                };
                let rel_byte = current_text.len() - seg_byte_start;
                let needs_map = col_map.is_some()
                    || col_idx != rel_byte
                    || ch.len_utf8() > 1
                    || flags.contains(Flags::WIDE_CHAR)
                    || zw.is_some();
                if needs_map {
                    let map = col_map.get_or_insert_with(|| {
                        let mut v = Vec::with_capacity(cols);
                        for i in 0..rel_byte {
                            v.push((i, i.min(u16::MAX as usize) as u16));
                        }
                        v
                    });
                    map.push((rel_byte, col_idx.min(u16::MAX as usize) as u16));
                }

                current_text.push(ch);
                if let Some(extra_chars) = zw {
                    for &extra in extra_chars {
                        current_text.push(extra);
                    }
                }
            }

            let seg_byte_end = current_text.len();
            current_segments.push(TermRowSegment {
                byte_start: seg_byte_start,
                byte_end: seg_byte_end,
                abs_phys_row,
                col_map,
            });

            if line == cursor_line {
                cursor_logical_idx = cur_logical;
            }

            if !wraps {
                finalize_line(&mut lines, &mut current_text, &mut current_segments);
            }
        }

        if !current_segments.is_empty() {
            finalize_line(&mut lines, &mut current_text, &mut current_segments);
        }

        while lines.len() > cursor_logical_idx + 1
            && lines.last().is_some_and(|l| l.text.is_empty())
        {
            lines.pop();
        }

        TerminalSearchSnapshot {
            output_rev: self.output_rev,
            history_size,
            evicted_at_capture: self.evicted_rows,
            in_alt_screen: self.is_alt_screen(),
            cols,
            lines,
        }
    }

    /// Gracefully terminate any running PTY child process and release PTY handles.
    pub fn kill(&mut self) {
        // Kill and reap the child process FIRST before dropping the writer channel or
        // master PTY so portable-pty's writer-drop EOT write cannot deadlock on a paused child.
        if let Some(mut child) = self.child.take() {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let code = status.exit_code() as i32;
                    self.meta.exited.get_or_insert(code);
                    self.meta.last_exit_code.get_or_insert(code);
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    self.meta.exited.get_or_insert(-1);
                }
            }
        }
        self.writer_tx = None;
        if let Ok(mut guard) = self.event_writer_tx.lock() {
            *guard = None;
        }
        self.master = None;
        self.rx = None;
        self.eof_seen = true;
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Translate a logical editor `KeyEvent` into standard VT/xterm PTY input bytes
/// assuming normal cursor key mode (`DECCKM` off).
pub fn encode_key_for_pty(event: KeyEvent) -> Option<Vec<u8>> {
    encode_key_for_pty_with_mode(event, false)
}

/// Translate a logical editor `KeyEvent` into VT/xterm PTY input bytes, honoring
/// `DECCKM` (`TermMode::APP_CURSOR`) for unmodified cursor/Home/End keys.
pub fn encode_key_for_pty_with_mode(event: KeyEvent, app_cursor: bool) -> Option<Vec<u8>> {
    let mods = event.modifiers;
    let mod_bits = u8::from(mods.shift) | (u8::from(mods.alt) << 1) | (u8::from(mods.ctrl) << 2);
    let xterm_mod = 1 + mod_bits;

    match event.code {
        KeyCode::Enter => {
            if mods.alt {
                Some(vec![0x1b, b'\r'])
            } else {
                Some(vec![b'\r'])
            }
        }
        KeyCode::Backspace => {
            if mods.alt {
                Some(vec![0x1b, 0x7f])
            } else if mods.ctrl {
                Some(vec![0x08])
            } else {
                Some(vec![0x7f])
            }
        }
        KeyCode::Tab => {
            if mods.shift {
                Some(b"\x1b[Z".to_vec())
            } else {
                Some(vec![b'\t'])
            }
        }
        KeyCode::BackTab => Some(b"\x1b[Z".to_vec()),
        KeyCode::Esc => Some(vec![0x1b]),
        KeyCode::Up => Some(encode_cursor_key(b'A', mod_bits, xterm_mod, app_cursor)),
        KeyCode::Down => Some(encode_cursor_key(b'B', mod_bits, xterm_mod, app_cursor)),
        KeyCode::Right => Some(encode_cursor_key(b'C', mod_bits, xterm_mod, app_cursor)),
        KeyCode::Left => Some(encode_cursor_key(b'D', mod_bits, xterm_mod, app_cursor)),
        KeyCode::Home => Some(encode_cursor_key(b'H', mod_bits, xterm_mod, app_cursor)),
        KeyCode::End => Some(encode_cursor_key(b'F', mod_bits, xterm_mod, app_cursor)),
        KeyCode::PageUp => Some(encode_csi_tilde(5, mod_bits, xterm_mod)),
        KeyCode::PageDown => Some(encode_csi_tilde(6, mod_bits, xterm_mod)),
        KeyCode::Delete => Some(encode_csi_tilde(3, mod_bits, xterm_mod)),
        KeyCode::F(n) => encode_function_key(n, mod_bits, xterm_mod),
        KeyCode::Char(c) => {
            if mods.ctrl {
                let ctrl_byte = match c {
                    'a'..='z' => Some((c as u8) - b'a' + 1),
                    'A'..='Z' => Some((c as u8) - b'A' + 1),
                    '@' | ' ' => Some(0x00),
                    '[' => Some(0x1b),
                    '\\' => Some(0x1c),
                    ']' => Some(0x1d),
                    '^' => Some(0x1e),
                    '_' => Some(0x1f),
                    '?' => Some(0x7f),
                    _ => None,
                }?;
                if mods.alt {
                    Some(vec![0x1b, ctrl_byte])
                } else {
                    Some(vec![ctrl_byte])
                }
            } else if mods.alt {
                let mut out = Vec::with_capacity(5);
                out.push(0x1b);
                let mut utf8 = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut utf8).as_bytes());
                Some(out)
            } else {
                let mut utf8 = [0u8; 4];
                Some(c.encode_utf8(&mut utf8).as_bytes().to_vec())
            }
        }
    }
}

/// Encode pasted text for PTY delivery, wrapping in bracketed-paste markers (`CSI 200~` /
/// `CSI 201~`) when enabled and stripping any embedded `\x1b[201~` breakout sequences.
pub fn encode_paste_for_pty(text: &str, bracketed: bool) -> Vec<u8> {
    if !bracketed {
        return text.as_bytes().to_vec();
    }
    const START_MARKER: &[u8] = b"\x1b[200~";
    const END_MARKER: &[u8] = b"\x1b[201~";
    let mut out = Vec::with_capacity(text.len() + START_MARKER.len() + END_MARKER.len());
    out.extend_from_slice(START_MARKER);
    let body_start = out.len();
    for &b in text.as_bytes() {
        out.push(b);
        if out.len() - body_start >= END_MARKER.len() && out.ends_with(END_MARKER) {
            out.truncate(out.len() - END_MARKER.len());
        }
    }
    out.extend_from_slice(END_MARKER);
    out
}

/// Encode a mouse event into SGR 1006 (`\x1b[<{cb};{col};{row}M|m`) or X10 (`\x1b[M...`) PTY bytes.
pub fn encode_mouse_for_pty(
    kind: MouseKind,
    col_1based: u16,
    row_1based: u16,
    modifiers: Modifiers,
    sgr: bool,
) -> Option<Vec<u8>> {
    let base_cb: u8 = match kind {
        MouseKind::Down(MouseButton::Left) => 0,
        MouseKind::Down(MouseButton::Middle) => 1,
        MouseKind::Down(MouseButton::Right) => 2,
        MouseKind::Up(btn) => {
            if sgr {
                match btn {
                    MouseButton::Left => 0,
                    MouseButton::Middle => 1,
                    MouseButton::Right => 2,
                }
            } else {
                3
            }
        }
        MouseKind::Drag(MouseButton::Left) => 32,
        MouseKind::Drag(MouseButton::Middle) => 33,
        MouseKind::Drag(MouseButton::Right) => 34,
        MouseKind::ScrollUp => 64,
        MouseKind::ScrollDown => 65,
    };

    let mut cb = base_cb;
    if modifiers.shift {
        cb |= 4;
    }
    if modifiers.alt {
        cb |= 8;
    }
    if modifiers.ctrl {
        cb |= 16;
    }

    if sgr {
        let col = col_1based.max(1);
        let row = row_1based.max(1);
        let suffix = if matches!(kind, MouseKind::Up(_)) {
            'm'
        } else {
            'M'
        };
        Some(format!("\x1b[<{cb};{col};{row}{suffix}").into_bytes())
    } else {
        let col = col_1based.clamp(1, 223) as u8;
        let row = row_1based.clamp(1, 223) as u8;
        Some(vec![0x1b, b'[', b'M', cb + 32, col + 32, row + 32])
    }
}

fn encode_cursor_key(final_byte: u8, mod_bits: u8, xterm_mod: u8, app_cursor: bool) -> Vec<u8> {
    if mod_bits == 0 {
        if app_cursor {
            vec![0x1b, b'O', final_byte]
        } else {
            vec![0x1b, b'[', final_byte]
        }
    } else {
        format!("\x1b[1;{xterm_mod}{}", final_byte as char).into_bytes()
    }
}

fn encode_csi_tilde(code: u8, mod_bits: u8, xterm_mod: u8) -> Vec<u8> {
    if mod_bits == 0 {
        format!("\x1b[{code}~").into_bytes()
    } else {
        format!("\x1b[{code};{xterm_mod}~").into_bytes()
    }
}

fn encode_function_key(n: u8, mod_bits: u8, xterm_mod: u8) -> Option<Vec<u8>> {
    match n {
        1..=4 => {
            let suffix = match n {
                1 => 'P',
                2 => 'Q',
                3 => 'R',
                4 => 'S',
                _ => unreachable!(),
            };
            if mod_bits == 0 {
                Some(format!("\x1bO{suffix}").into_bytes())
            } else {
                Some(format!("\x1b[1;{xterm_mod}{suffix}").into_bytes())
            }
        }
        5 => Some(encode_csi_tilde(15, mod_bits, xterm_mod)),
        6 => Some(encode_csi_tilde(17, mod_bits, xterm_mod)),
        7 => Some(encode_csi_tilde(18, mod_bits, xterm_mod)),
        8 => Some(encode_csi_tilde(19, mod_bits, xterm_mod)),
        9 => Some(encode_csi_tilde(20, mod_bits, xterm_mod)),
        10 => Some(encode_csi_tilde(21, mod_bits, xterm_mod)),
        11 => Some(encode_csi_tilde(23, mod_bits, xterm_mod)),
        12 => Some(encode_csi_tilde(24, mod_bits, xterm_mod)),
        _ => None,
    }
}

fn hash_grid_row(
    grid: &alacritty_terminal::grid::Grid<alacritty_terminal::term::cell::Cell>,
    line: Line,
    cols: usize,
) -> u64 {
    // 64-bit FNV-1a over each cell's character, flags, and zero-width combining code points.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |h: &mut u64, v: u64| {
        *h ^= v;
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    let row = &grid[line];
    for col_idx in 0..cols {
        let cell = &row[Column(col_idx)];
        mix(&mut hash, cell.c as u64);
        mix(&mut hash, u64::from(cell.flags.bits()));
        if let Some(zw) = cell.zerowidth() {
            for &extra in zw {
                mix(&mut hash, extra as u64);
            }
        }
    }
    hash
}

fn row_wraps(
    grid: &alacritty_terminal::grid::Grid<alacritty_terminal::term::cell::Cell>,
    line: Line,
    cols: usize,
) -> bool {
    cols > 0 && grid[line][Column(cols - 1)].flags.contains(Flags::WRAPLINE)
}

fn parse_markdown_link_at(
    logical: &str,
    byte_pos: usize,
    fallback_roots: &[&Path],
) -> Option<TerminalFileTarget> {
    let mut search_from = 0usize;
    while let Some(open_rel) = logical[search_from..].find('[') {
        let open = search_from + open_rel;
        if open > byte_pos {
            break;
        }
        let Some(mid_rel) = logical[open..].find("](") else {
            break;
        };
        let mid = open + mid_rel;
        // Skip false-positive spans where `[` is closed by an earlier `]` (e.g. `[INFO] see [file](...)`).
        if logical[open + 1..mid].contains(']') || logical[open + 1..mid].contains('[') {
            search_from = open + 1;
            continue;
        }
        let target_start = mid + 2;
        let mut depth = 1usize;
        let mut escaped = false;
        let mut close_opt = None;
        for (off, ch) in logical[target_start..].char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            match ch {
                '\\' => escaped = true,
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close_opt = Some(target_start + off);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(close) = close_opt else {
            break;
        };
        if byte_pos >= open && byte_pos <= close {
            let link_target = logical[target_start..close].trim();
            if let Some(parsed) = parse_file_reference_token(link_target, fallback_roots) {
                return Some(parsed);
            }
        }
        search_from = close + 1;
    }
    None
}

pub(crate) fn parse_file_reference_token(
    raw: &str,
    fallback_roots: &[&Path],
) -> Option<TerminalFileTarget> {
    parse_file_reference_token_inner(raw, fallback_roots, true)
}

fn parse_file_reference_token_inner(
    raw: &str,
    fallback_roots: &[&Path],
    strip_prose_punct: bool,
) -> Option<TerminalFileTarget> {
    let trimmed = if strip_prose_punct {
        raw.trim_matches(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '<' | '>' | '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';'
                )
        })
    } else {
        raw.trim()
    };
    if trimmed.is_empty() {
        return None;
    }

    let is_file_uri = trimmed.starts_with("file://");
    let without_scheme = if let Some(rest) = trimmed.strip_prefix("file://") {
        let after_host = rest.strip_prefix("localhost").unwrap_or(rest);
        if after_host.starts_with('/') {
            after_host
        } else {
            return None;
        }
    } else if trimmed.contains("://") {
        return None;
    } else {
        trimmed
    };

    let (path_part, line, col) = split_path_and_line_col(without_scheme);
    let decoded_path = if is_file_uri {
        percent_decode_uri_path(path_part)
    } else {
        path_part.to_string()
    };
    let clean_path = decoded_path.trim_end_matches(':');
    if clean_path.is_empty() {
        return None;
    }

    let resolved = resolve_candidate_file(clean_path, fallback_roots)?;
    Some(TerminalFileTarget {
        path: resolved,
        line,
        col,
    })
}

fn split_path_and_line_col(s: &str) -> (&str, Option<usize>, Option<usize>) {
    if let Some((path_part, frag)) = s.rsplit_once('#')
        && let Some((line, col)) = parse_hash_line_col(frag)
    {
        return (path_part, Some(line), col);
    }

    let stripped = s.trim_end_matches(':');
    let parts: Vec<&str> = stripped.rsplitn(3, ':').collect();
    if parts.len() == 3
        && let (Ok(col), Ok(line)) = (parts[0].parse::<usize>(), parts[1].parse::<usize>())
        && line > 0
        && !parts[2].is_empty()
    {
        let end = stripped.len() - parts[0].len() - parts[1].len() - 2;
        return (&stripped[..end], Some(line), (col > 0).then_some(col));
    }
    if parts.len() >= 2
        && let Ok(line) = parts[0].parse::<usize>()
        && line > 0
    {
        let end = stripped.len() - parts[0].len() - 1;
        if end > 0 {
            return (&stripped[..end], Some(line), None);
        }
    }
    (stripped, None, None)
}

fn parse_hash_line_col(frag: &str) -> Option<(usize, Option<usize>)> {
    let rest = frag.strip_prefix('L').or_else(|| frag.strip_prefix('l'))?;
    let line_end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    if line_end == 0 {
        return None;
    }
    let line = rest[..line_end].parse::<usize>().ok()?;
    if line == 0 {
        return None;
    }
    let after = &rest[line_end..];
    let col = if let Some(col_rest) = after
        .strip_prefix('C')
        .or_else(|| after.strip_prefix('c'))
        .or_else(|| after.strip_prefix(':'))
    {
        let col_end = col_rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(col_rest.len());
        if col_end > 0 {
            col_rest[..col_end].parse::<usize>().ok().filter(|&c| c > 0)
        } else {
            None
        }
    } else {
        None
    };
    Some((line, col))
}

fn percent_decode_uri_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn resolve_candidate_file(raw_path: &str, fallback_roots: &[&Path]) -> Option<PathBuf> {
    let candidates: [&str; 2] = [
        raw_path,
        raw_path
            .strip_prefix("a/")
            .or_else(|| raw_path.strip_prefix("b/"))
            .unwrap_or(raw_path),
    ];

    for (idx, cand) in candidates.iter().enumerate() {
        if idx == 1 && *cand == candidates[0] {
            continue;
        }
        let p = Path::new(cand);
        if p.is_absolute() {
            if p.is_file() {
                return Some(std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()));
            }
            continue;
        }
        for root in fallback_roots {
            let joined = root.join(p);
            if joined.is_file() {
                return Some(std::fs::canonicalize(&joined).unwrap_or(joined));
            }
        }
    }
    None
}

fn for_each_logical_line_match(
    grid: &alacritty_terminal::grid::Grid<alacritty_terminal::term::cell::Cell>,
    start_line_idx: i32,
    end_line_idx: i32,
    cols: usize,
    needle_lower: &str,
    mut on_match: impl FnMut(&[Point]),
) {
    if needle_lower.is_empty() || cols == 0 || start_line_idx > end_line_idx {
        return;
    }
    let row_span = (end_line_idx - start_line_idx + 1) as usize;
    let mut logical_lower = String::with_capacity(cols.saturating_mul(row_span));
    let mut byte_to_point: Vec<Point> = Vec::with_capacity(cols.saturating_mul(row_span));
    for line_idx in start_line_idx..=end_line_idx {
        let line = Line(line_idx);
        let grid_row = &grid[line];
        for col_idx in 0..cols {
            let cell = &grid_row[Column(col_idx)];
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER)
                || cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            let pt = Point::new(line, Column(col_idx));
            let ch = if cell.c == '\0' { ' ' } else { cell.c };
            for lc in ch.to_lowercase() {
                let mut utf8 = [0u8; 4];
                let s = lc.encode_utf8(&mut utf8);
                logical_lower.push_str(s);
                for _ in 0..s.len() {
                    byte_to_point.push(pt);
                }
            }
            if let Some(zw) = cell.zerowidth() {
                for &extra in zw {
                    for lc in extra.to_lowercase() {
                        let mut utf8 = [0u8; 4];
                        let s = lc.encode_utf8(&mut utf8);
                        logical_lower.push_str(s);
                        for _ in 0..s.len() {
                            byte_to_point.push(pt);
                        }
                    }
                }
            }
        }
    }

    let mut search_from = 0usize;
    while search_from < logical_lower.len() {
        let Some(rel) = logical_lower[search_from..].find(needle_lower) else {
            break;
        };
        let match_start = search_from + rel;
        let match_end = match_start + needle_lower.len();
        if match_end > match_start && match_end <= byte_to_point.len() {
            on_match(&byte_to_point[match_start..match_end]);
        }
        search_from = match_end;
    }
}

fn map_ansi_color(color: AnsiColor) -> TermColor {
    match color {
        AnsiColor::Spec(rgb) => TermColor::Rgb(rgb.r, rgb.g, rgb.b),
        AnsiColor::Indexed(idx) => TermColor::Indexed(idx),
        AnsiColor::Named(named) => match named {
            NamedColor::Black | NamedColor::DimBlack => TermColor::Named(0),
            NamedColor::Red | NamedColor::DimRed => TermColor::Named(1),
            NamedColor::Green | NamedColor::DimGreen => TermColor::Named(2),
            NamedColor::Yellow | NamedColor::DimYellow => TermColor::Named(3),
            NamedColor::Blue | NamedColor::DimBlue => TermColor::Named(4),
            NamedColor::Magenta | NamedColor::DimMagenta => TermColor::Named(5),
            NamedColor::Cyan | NamedColor::DimCyan => TermColor::Named(6),
            NamedColor::White | NamedColor::DimWhite => TermColor::Named(7),
            NamedColor::BrightBlack => TermColor::Named(8),
            NamedColor::BrightRed => TermColor::Named(9),
            NamedColor::BrightGreen => TermColor::Named(10),
            NamedColor::BrightYellow => TermColor::Named(11),
            NamedColor::BrightBlue => TermColor::Named(12),
            NamedColor::BrightMagenta => TermColor::Named(13),
            NamedColor::BrightCyan => TermColor::Named(14),
            NamedColor::BrightWhite => TermColor::Named(15),
            NamedColor::Foreground
            | NamedColor::Background
            | NamedColor::Cursor
            | NamedColor::BrightForeground
            | NamedColor::DimForeground => TermColor::Default,
        },
    }
}

fn command_basename(command: &str) -> Option<String> {
    let first = split_shell_words(command)
        .ok()
        .and_then(|words| words.into_iter().next())
        .or_else(|| command.split_whitespace().next().map(str::to_string))?;
    Path::new(&first)
        .file_name()
        .map(|os| os.to_string_lossy().into_owned())
}

fn is_known_agent_command(command: &str) -> bool {
    const KNOWN_AGENTS: &[&str] = &["claude", "agy", "codex", "aider", "opencode"];
    let Some(base) = command_basename(command) else {
        return false;
    };
    let lower = base.to_ascii_lowercase();
    KNOWN_AGENTS.contains(&lower.as_str())
}

fn current_epoch_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn generate_osc7577_token() -> String {
    let mut bytes = [0u8; 32];
    let got_urandom = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .is_ok();
    if !got_urandom {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};
        use std::sync::atomic::{AtomicU64, Ordering};

        static COUNTER: AtomicU64 = AtomicU64::new(1);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id();
        let mut seed = Vec::with_capacity(64);
        seed.extend_from_slice(&nanos.to_le_bytes());
        seed.extend_from_slice(&pid.to_le_bytes());
        seed.extend_from_slice(&seq.to_le_bytes());
        seed.extend_from_slice(&(&bytes as *const _ as usize).to_le_bytes());
        for i in 0u64..4 {
            let mut h = RandomState::new().build_hasher();
            h.write_u64(i);
            h.write_u64(seq);
            seed.extend_from_slice(&h.finish().to_le_bytes());
        }
        bytes = crate::osc::sha256(&seed);
    }
    crate::osc::hex_encode_lower(&bytes)
}

fn build_pty_command(command: Option<&str>) -> (CommandBuilder, String) {
    let trimmed = command.map(str::trim).filter(|s| !s.is_empty());
    let Some(cmd_str) = trimmed else {
        let shell = std::env::var("SHELL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "/bin/sh".to_string());
        return (CommandBuilder::new(&shell), shell);
    };

    if has_unquoted_shell_operators(cmd_str) {
        let mut builder = CommandBuilder::new("/bin/sh");
        builder.args(["-lc", cmd_str]);
        return (builder, cmd_str.to_string());
    }

    match split_shell_words(cmd_str) {
        Ok(words) if !words.is_empty() => {
            let mut builder = CommandBuilder::new(&words[0]);
            if words.len() > 1 {
                builder.args(&words[1..]);
            }
            (builder, cmd_str.to_string())
        }
        _ => {
            let mut builder = CommandBuilder::new("/bin/sh");
            builder.args(["-lc", cmd_str]);
            (builder, cmd_str.to_string())
        }
    }
}

fn has_unquoted_shell_operators(input: &str) -> bool {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;

    for ch in input.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if !in_single => escaped = true,
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '|' | '&' | ';' | '<' | '>' | '$' | '`' | '(' | ')' if !in_single && !in_double => {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// Minimal POSIX-style word splitter supporting single quotes, double quotes, and escapes.
fn split_shell_words(input: &str) -> Result<Vec<String>, ()> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                current.push(ch);
            }
            continue;
        }
        if in_double {
            match ch {
                '"' => in_double = false,
                '\\' => match chars.peek().copied() {
                    Some(next @ ('"' | '\\' | '$' | '`')) => {
                        chars.next();
                        current.push(next);
                    }
                    _ => current.push('\\'),
                },
                _ => current.push(ch),
            }
            continue;
        }

        match ch {
            '\'' => {
                in_single = true;
                in_token = true;
            }
            '"' => {
                in_double = true;
                in_token = true;
            }
            '\\' => {
                in_token = true;
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            c if c.is_ascii_whitespace() => {
                if in_token {
                    words.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            _ => {
                in_token = true;
                current.push(ch);
            }
        }
    }

    if in_single || in_double {
        return Err(());
    }
    if in_token {
        words.push(current);
    }
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key::Modifiers;
    use std::time::{Duration, Instant};

    #[test]
    fn headless_ansi_colors_attributes_and_wide_cjk() {
        let mut session = TerminalSession::new_headless(20, 4, "/bin/sh", BufferKind::Terminal);
        // Bold red RGB fg + CJK characters ("你好")
        let outcome =
            session.feed_bytes("\x1b[1;38;2;255;100;50mHi\x1b[0m \u{4f60}\u{597d}".as_bytes());
        assert!(outcome.dirty);

        let snap = session.snapshot();
        assert_eq!(snap.rows, 4);
        assert_eq!(snap.cols, 20);
        assert_eq!(snap.cells[0][0].ch, 'H');
        assert!(snap.cells[0][0].bold);
        assert_eq!(snap.cells[0][0].fg, TermColor::Rgb(255, 100, 50));
        assert_eq!(snap.cells[0][1].ch, 'i');
        assert_eq!(snap.cells[0][2].ch, ' ');
        // Wide CJK chars occupy 2 columns each: char cell + wide_spacer cell
        assert_eq!(snap.cells[0][3].ch, '你');
        assert!(!snap.cells[0][3].wide_spacer);
        assert!(snap.cells[0][4].wide_spacer);
        assert_eq!(snap.cells[0][5].ch, '好');
        assert!(snap.cells[0][6].wide_spacer);

        // scrollback_text skips wide spacers so CJK text is clean
        assert_eq!(session.scrollback_text(), "Hi 你好");
    }

    #[test]
    fn headless_osc7501_auto_promotes_and_triggers_attention() {
        let mut session = TerminalSession::new_headless(40, 6, "/bin/zsh", BufferKind::Terminal);
        assert_eq!(session.meta.kind, BufferKind::Terminal);
        assert_eq!(session.meta.display_title(), "zsh");

        // Auto-promote from Terminal -> Agent via OSC 7501
        let out = session.feed_bytes(
            b"\x1b]7501;state=blocked:kind=permission:progress=60:title=Q2xhdWRl:msg=QWxsb3cgdG9vbD8=\x07",
        );
        assert_eq!(session.meta.kind, BufferKind::Agent);
        assert_eq!(session.meta.status, AgentState::Blocked);
        assert_eq!(session.meta.attention_kind, Some(AttentionKind::Permission));
        assert_eq!(session.meta.progress, Some(60));
        assert_eq!(session.meta.title.as_deref(), Some("Claude"));
        assert_eq!(session.meta.display_title(), "Claude");
        assert!(session.meta.needs_attention);
        assert_eq!(out.attention_toast.as_deref(), Some("Allow tool?"));

        // Custom name overrides OSC title
        session.meta.custom_name = Some("Refactor Agent".into());
        assert_eq!(session.meta.display_title(), "Refactor Agent");

        // Transition Blocked -> Working clears attention
        let working = session.feed_bytes(b"\x1b]7501;state=working:progress=80\x07");
        assert_eq!(session.meta.status, AgentState::Working);
        assert!(!session.meta.needs_attention);
        assert_eq!(session.meta.attention_kind, None);
        assert_eq!(session.meta.progress, Some(80));
        assert_eq!(working.attention_toast, None);

        // Clear resets agent fields cleanly
        session.feed_bytes(b"\x1b]7501;state=clear\x07");
        assert_eq!(session.meta.status, AgentState::Idle);
        assert_eq!(session.meta.progress, None);
        assert_eq!(session.meta.status_msg, None);
        assert!(!session.meta.needs_attention);

        // Known agent command auto-promotes at creation time
        let agent_session = TerminalSession::new_headless(
            40,
            6,
            "/usr/local/bin/claude --resume",
            BufferKind::Terminal,
        );
        assert_eq!(agent_session.meta.kind, BufferKind::Agent);
        assert_eq!(agent_session.meta.display_title(), "claude");
    }

    #[test]
    fn headless_resize_reflow_and_scrollback_logical_lines() {
        let mut session = TerminalSession::new_headless(10, 4, "/bin/sh", BufferKind::Terminal);
        session.feed_bytes(b"abcdefghijklmno\r\nsecond");
        // At 10 cols, "abcdefghijklmno" wraps across row 0 and row 1,
        // yet scrollback_text must join wrapped rows into one logical line.
        assert_eq!(session.scrollback_text(), "abcdefghijklmno\nsecond");

        // Resize wider -> alacritty_terminal reflows the wrapped line back onto row 0
        session.resize(20, 4);
        assert_eq!(session.cols(), 20);
        assert_eq!(session.rows(), 4);
        let snap = session.snapshot();
        let first_row: String = snap.cells[0].iter().map(|c| c.ch).collect();
        assert!(first_row.starts_with("abcdefghijklmno"));
        assert_eq!(session.scrollback_text(), "abcdefghijklmno\nsecond");
    }

    #[test]
    fn headless_osc133_prompt_lines_and_exit_code() {
        let mut session = TerminalSession::new_headless(40, 6, "/bin/sh", BufferKind::Terminal);
        session.feed_bytes(b"\x1b]133;A\x07$ echo hi\r\nhi\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ ");
        assert_eq!(session.meta.last_exit_code, Some(0));
        assert_eq!(session.meta.prompt_lines, vec![0, 2]);
    }

    #[test]
    fn encode_key_for_pty_standard_vt_sequences() {
        assert_eq!(
            encode_key_for_pty(KeyEvent::plain(KeyCode::Enter)),
            Some(b"\r".to_vec())
        );
        assert_eq!(
            encode_key_for_pty(KeyEvent::plain(KeyCode::Backspace)),
            Some(vec![0x7f])
        );
        assert_eq!(
            encode_key_for_pty(KeyEvent::plain(KeyCode::Tab)),
            Some(b"\t".to_vec())
        );
        assert_eq!(
            encode_key_for_pty(KeyEvent::plain(KeyCode::BackTab)),
            Some(b"\x1b[Z".to_vec())
        );
        assert_eq!(
            encode_key_for_pty(KeyEvent::plain(KeyCode::Esc)),
            Some(vec![0x1b])
        );
        assert_eq!(
            encode_key_for_pty(KeyEvent::plain(KeyCode::Up)),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            encode_key_for_pty(KeyEvent::new(KeyCode::Right, Modifiers::CTRL)),
            Some(b"\x1b[1;5C".to_vec())
        );
        assert_eq!(
            encode_key_for_pty(KeyEvent::plain(KeyCode::Home)),
            Some(b"\x1b[H".to_vec())
        );
        assert_eq!(
            encode_key_for_pty(KeyEvent::plain(KeyCode::End)),
            Some(b"\x1b[F".to_vec())
        );
        assert_eq!(
            encode_key_for_pty(KeyEvent::plain(KeyCode::Delete)),
            Some(b"\x1b[3~".to_vec())
        );
        assert_eq!(
            encode_key_for_pty(KeyEvent::new(KeyCode::Char('c'), Modifiers::CTRL)),
            Some(vec![0x03])
        );
        assert_eq!(
            encode_key_for_pty(KeyEvent::new(KeyCode::Char('['), Modifiers::CTRL)),
            Some(vec![0x1b])
        );
        assert_eq!(
            encode_key_for_pty(KeyEvent::new(KeyCode::Char(']'), Modifiers::CTRL)),
            Some(vec![0x1d])
        );
        assert_eq!(
            encode_key_for_pty(KeyEvent::new(KeyCode::Char('\\'), Modifiers::CTRL)),
            Some(vec![0x1c])
        );
        assert_eq!(
            encode_key_for_pty(KeyEvent::new(KeyCode::Char('x'), Modifiers::ALT)),
            Some(b"\x1bx".to_vec())
        );
        assert_eq!(
            encode_key_for_pty(KeyEvent::plain(KeyCode::Char('λ'))),
            Some("λ".as_bytes().to_vec())
        );
    }

    #[test]
    fn real_pty_smoke_test_bounded_timeout() {
        let mut session = TerminalSession::spawn(
            Some("/bin/sh -c \"printf 'hello_vix_pty\\n'\""),
            None,
            80,
            24,
            BufferKind::Terminal,
        )
        .expect("spawn PTY");

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut saw_output = false;
        let mut saw_exit = false;

        while Instant::now() < deadline {
            let outcome = session.poll();
            if session.scrollback_text().contains("hello_vix_pty") {
                saw_output = true;
            }
            if outcome.exited.is_some() || session.meta.exited.is_some() {
                saw_exit = true;
            }
            if saw_output && saw_exit {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }

        assert!(
            saw_output,
            "expected 'hello_vix_pty' in PTY scrollback, got: {:?}",
            session.scrollback_text()
        );
        assert!(
            saw_exit,
            "expected PTY child to exit cleanly within timeout"
        );
        assert_eq!(session.meta.exited, Some(0));
    }

    #[test]
    fn is_live_tracks_child_exit_and_pty_eof() {
        let mut headless = TerminalSession::new_headless(40, 6, "/bin/sh", BufferKind::Terminal);
        assert!(headless.is_live());
        headless.meta.exited = Some(0);
        assert!(!headless.is_live());

        let mut session = TerminalSession::spawn(
            Some("/bin/sh -c \"printf 'fast_exit_output\\n'\""),
            None,
            80,
            24,
            BufferKind::Terminal,
        )
        .expect("spawn PTY");
        assert!(session.is_live());

        let deadline = Instant::now() + Duration::from_secs(3);
        while session.is_live() && Instant::now() < deadline {
            let _ = session.poll();
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(
            !session.is_live(),
            "expected fast-exiting PTY session to finish both exit and EOF"
        );
        assert_eq!(session.meta.exited, Some(0));
        assert!(session.scrollback_text().contains("fast_exit_output"));
    }

    #[test]
    fn poll_enforces_per_poll_byte_budget() {
        let mut session = TerminalSession::new_headless(80, 24, "/bin/sh", BufferKind::Terminal);
        let (tx, rx) = mpsc::sync_channel::<PtyMsg>(TerminalSession::PTY_OUTPUT_QUEUE_CAPACITY);
        session.rx = Some(rx);

        // Enqueue 70 chunks of 4 KiB (280 KiB > 256 KiB MAX_BYTES_PER_POLL) followed by a marker.
        let chunk = vec![b'x'; 4096];
        for _ in 0..70 {
            tx.send(PtyMsg::Bytes(chunk.clone())).unwrap();
        }
        tx.send(PtyMsg::Bytes(b"\r\nTAIL_MARKER\r\n".to_vec()))
            .unwrap();
        tx.send(PtyMsg::Eof).unwrap();

        let first = session.poll();
        assert!(first.dirty);
        assert!(
            !session.scrollback_text().contains("TAIL_MARKER"),
            "first poll should stop at MAX_BYTES_PER_POLL before draining tail marker"
        );
        assert!(!session.eof_seen);

        let second = session.poll();
        assert!(second.dirty);
        assert!(
            session.scrollback_text().contains("TAIL_MARKER"),
            "second poll should drain remaining queued bytes"
        );
        assert!(session.eof_seen);
    }

    #[test]
    fn write_bytes_is_non_blocking_when_input_buffer_is_full() {
        let mut session = TerminalSession::new_headless(80, 24, "/bin/sh", BufferKind::Terminal);
        let (tx, _rx) = mpsc::sync_channel::<Vec<u8>>(1);
        session.writer_tx = Some(tx);

        assert!(session.write_bytes(b"first").is_ok());
        let err = session
            .write_bytes(b"second")
            .expect_err("expected bounded channel full error");
        assert_eq!(err, "Terminal input buffer full");
    }

    #[test]
    fn kill_and_cleanup_guard_reap_child_without_deadlock() {
        let mut session = TerminalSession::spawn(
            Some("/bin/sh -c \"sleep 30\""),
            None,
            80,
            24,
            BufferKind::Terminal,
        )
        .expect("spawn sleeping child");
        assert!(session.is_live());
        let start = Instant::now();
        session.kill();
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "kill() should terminate & reap child promptly without writer-drop deadlock"
        );
        assert!(session.meta.exited.is_some());
        assert!(!session.is_live());

        // Verify ChildCleanupGuard kills and reaps a live child when dropped on startup error.
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("openpty");
        let mut cmd = CommandBuilder::new("/bin/sh");
        cmd.args(["-c", "sleep 30"]);
        let child = pair.slave.spawn_command(cmd).expect("spawn");
        drop(pair.slave);
        let guard_start = Instant::now();
        {
            let _guard = ChildCleanupGuard::new(child);
        }
        assert!(
            guard_start.elapsed() < Duration::from_secs(2),
            "ChildCleanupGuard drop should kill and reap child promptly"
        );
    }

    #[test]
    fn forwards_csi_6n_and_da_pty_write_replies() {
        let mut session = TerminalSession::new_headless(40, 10, "/bin/sh", BufferKind::Terminal);
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(8);
        *session.event_writer_tx.lock().unwrap() = Some(tx);

        // Print "abc" (cursor moves to row 1, col 4 in 1-based VT coordinates) then send DSR CSI 6n
        session.feed_bytes(b"abc\x1b[6n");
        let captured = session.drain_captured_pty_writes();
        assert_eq!(captured, vec![b"\x1b[1;4R".to_vec()]);
        assert_eq!(rx.try_recv().unwrap(), b"\x1b[1;4R".to_vec());

        // Primary Device Attributes query CSI c
        session.feed_bytes(b"\x1b[c");
        let da_captured = session.drain_captured_pty_writes();
        assert_eq!(da_captured.len(), 1);
        assert!(
            da_captured[0].starts_with(b"\x1b[?"),
            "expected DA1 reply starting with CSI ?, got {:?}",
            String::from_utf8_lossy(&da_captured[0])
        );
        assert_eq!(rx.try_recv().unwrap(), da_captured[0]);
    }

    #[test]
    fn minimum_two_columns_prevents_wide_char_panic() {
        assert_eq!(
            TerminalDimensions::new(0, 0),
            TerminalDimensions { cols: 2, rows: 1 }
        );
        assert_eq!(
            TerminalDimensions::new(1, 1),
            TerminalDimensions { cols: 2, rows: 1 }
        );

        let mut session = TerminalSession::new_headless(1, 1, "/bin/sh", BufferKind::Terminal);
        assert_eq!(session.cols(), 2);
        assert_eq!(session.rows(), 1);
        session.feed_bytes("你好".as_bytes());
        let snap = session.snapshot();
        assert_eq!(snap.cols, 2);
        assert_eq!(snap.rows, 1);

        // Resizing down to 1 column must clamp to 2 and stay panic-free on wide chars
        session.resize(10, 4);
        assert_eq!(session.cols(), 10);
        session.resize(1, 2);
        assert_eq!(session.cols(), 2);
        assert_eq!(session.rows(), 2);
        session.feed_bytes("界".as_bytes());
    }

    #[test]
    fn app_cursor_mode_decckm_encoding() {
        let mut session = TerminalSession::new_headless(40, 10, "/bin/sh", BufferKind::Terminal);
        assert!(!session.app_cursor_mode());
        session.feed_bytes(b"\x1b[?1h");
        assert!(session.app_cursor_mode());

        // Unmodified cursor / Home / End emit SS3 (ESC O ...) in DECCKM mode
        assert_eq!(
            encode_key_for_pty_with_mode(KeyEvent::plain(KeyCode::Up), true),
            Some(b"\x1bOA".to_vec())
        );
        assert_eq!(
            encode_key_for_pty_with_mode(KeyEvent::plain(KeyCode::Down), true),
            Some(b"\x1bOB".to_vec())
        );
        assert_eq!(
            encode_key_for_pty_with_mode(KeyEvent::plain(KeyCode::Right), true),
            Some(b"\x1bOC".to_vec())
        );
        assert_eq!(
            encode_key_for_pty_with_mode(KeyEvent::plain(KeyCode::Left), true),
            Some(b"\x1bOD".to_vec())
        );
        assert_eq!(
            encode_key_for_pty_with_mode(KeyEvent::plain(KeyCode::Home), true),
            Some(b"\x1bOH".to_vec())
        );
        assert_eq!(
            encode_key_for_pty_with_mode(KeyEvent::plain(KeyCode::End), true),
            Some(b"\x1bOF".to_vec())
        );

        // Modified cursor keys always use CSI 1;<mod><final> even in DECCKM mode
        assert_eq!(
            encode_key_for_pty_with_mode(KeyEvent::new(KeyCode::Up, Modifiers::CTRL), true),
            Some(b"\x1b[1;5A".to_vec())
        );
        assert_eq!(
            encode_key_for_pty_with_mode(KeyEvent::new(KeyCode::Left, Modifiers::SHIFT), true),
            Some(b"\x1b[1;2D".to_vec())
        );

        session.feed_bytes(b"\x1b[?1l");
        assert!(!session.app_cursor_mode());
        assert_eq!(
            encode_key_for_pty_with_mode(KeyEvent::plain(KeyCode::Up), false),
            Some(b"\x1b[A".to_vec())
        );
    }

    #[test]
    fn bracketed_paste_mode_and_sanitization() {
        let mut session = TerminalSession::new_headless(40, 10, "/bin/sh", BufferKind::Terminal);
        assert!(!session.bracketed_paste_mode());
        session.feed_bytes(b"\x1b[?2004h");
        assert!(session.bracketed_paste_mode());

        assert_eq!(encode_paste_for_pty("hello", false), b"hello".to_vec());
        assert_eq!(
            encode_paste_for_pty("hello", true),
            b"\x1b[200~hello\x1b[201~".to_vec()
        );
        // Embedded end-of-paste marker must be stripped to prevent breakout injection
        assert_eq!(
            encode_paste_for_pty("safe\x1b[201~rm -rf /", true),
            b"\x1b[200~saferm -rf /\x1b[201~".to_vec()
        );
        // Nested breakout attempt must also be completely neutralized
        assert_eq!(
            encode_paste_for_pty("a\x1b[20\x1b[201~1~b", true),
            b"\x1b[200~ab\x1b[201~".to_vec()
        );
        // Deeply nested breakout attempts collapse in a single linear pass
        let deeply_nested = format!("{}{}", "\x1b[20".repeat(200), "1~".repeat(200));
        assert_eq!(
            encode_paste_for_pty(&deeply_nested, true),
            b"\x1b[200~\x1b[201~".to_vec()
        );

        session.feed_bytes(b"\x1b[?2004l");
        assert!(!session.bracketed_paste_mode());
    }

    #[test]
    fn snapshot_preserves_combining_zerowidth_characters() {
        let mut session = TerminalSession::new_headless(20, 4, "/bin/sh", BufferKind::Terminal);
        session.feed_bytes("e\u{0301}x".as_bytes());

        let snap = session.snapshot();
        assert_eq!(snap.cells[0][0].ch, 'e');
        assert_eq!(snap.cells[0][0].zerowidth, Some(vec!['\u{0301}']));
        assert_eq!(snap.cells[0][0].symbol(), "e\u{0301}");
        assert_eq!(snap.cells[0][1].ch, 'x');
        assert_eq!(snap.cells[0][1].zerowidth, None);
        assert_eq!(snap.cells[0][1].symbol(), "x");
    }

    #[test]
    fn osc133_prompt_markers_map_to_logical_lines_across_wrap_resize_and_eviction() {
        // 10 cols wide: "0123456789abcdefghijklmno" (25 chars) wraps onto 3 physical rows!
        let mut session = TerminalSession::new_headless(10, 6, "/bin/sh", BufferKind::Terminal);
        session.feed_bytes(
            b"\x1b]133;A\x07$ first\r\n0123456789abcdefghijklmno\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ second",
        );

        let (text, prompts) = session.scrollback_text_with_prompts();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines,
            vec!["$ first", "0123456789abcdefghijklmno", "$ second"]
        );
        assert_eq!(prompts, vec![0, 2]);
        assert_eq!(session.meta.prompt_lines, vec![0, 2]);

        // Resizing wider reflows the wrapped output line, yet logical prompt indices stay exact.
        session.resize(20, 6);
        let (text_after, prompts_after) = session.scrollback_text_with_prompts();
        assert_eq!(text_after, "$ first\n0123456789abcdefghijklmno\n$ second");
        assert_eq!(prompts_after, vec![0, 2]);
        assert_eq!(session.meta.prompt_lines, vec![0, 2]);

        // Eviction test: small scrollback limit = 2, rows = 3 -> total capacity = 5 rows.
        let mut bounded = TerminalSession::new_headless_with_scrollback(
            20,
            3,
            2,
            "/bin/sh",
            BufferKind::Terminal,
        );
        bounded.feed_bytes(b"\x1b]133;A\x07$ old_prompt\r\n");
        bounded.feed_bytes(b"line1\r\nline2\r\nline3\r\nline4\r\nline5\r\n");
        bounded.feed_bytes(b"\x1b]133;A\x07$ live_prompt");

        let (evicted_text, evicted_prompts) = bounded.scrollback_text_with_prompts();
        let evicted_lines: Vec<&str> = evicted_text.lines().collect();
        let expected_idx = evicted_lines
            .iter()
            .position(|&l| l == "$ live_prompt")
            .expect("live_prompt present in scrollback");
        assert_eq!(
            evicted_prompts,
            vec![expected_idx],
            "evicted old prompt should be dropped and surviving prompt should map to exact line; lines={evicted_lines:?}"
        );
    }

    #[test]
    fn encode_key_for_pty_page_up_and_page_down_with_modifiers() {
        assert_eq!(
            encode_key_for_pty(KeyEvent::plain(KeyCode::PageUp)),
            Some(b"\x1b[5~".to_vec())
        );
        assert_eq!(
            encode_key_for_pty(KeyEvent::plain(KeyCode::PageDown)),
            Some(b"\x1b[6~".to_vec())
        );
        assert_eq!(
            encode_key_for_pty(KeyEvent::new(KeyCode::PageUp, Modifiers::SHIFT)),
            Some(b"\x1b[5;2~".to_vec())
        );
        assert_eq!(
            encode_key_for_pty(KeyEvent::new(KeyCode::PageDown, Modifiers::CTRL)),
            Some(b"\x1b[6;5~".to_vec())
        );
        assert_eq!(
            encode_key_for_pty_with_mode(KeyEvent::plain(KeyCode::PageUp), true),
            Some(b"\x1b[5~".to_vec())
        );
    }

    #[test]
    fn colored_snapshot_at_display_offset_preserves_rgb_and_ansi_colors() {
        let mut session = TerminalSession::new_headless(40, 6, "/bin/sh", BufferKind::Terminal);
        for i in 0..120u8 {
            let line = format!("\x1b[1;38;2;{};{};200mline_{i:03}\x1b[0m\r\n", i, 255 - i);
            session.feed_bytes(line.as_bytes());
        }

        let live = session.snapshot();
        assert_eq!(live.display_offset, 0);
        assert!(live.history_size >= 100, "history={}", live.history_size);

        // Scroll all the way to the top of scrollback and confirm RGB color & bold survive!
        session.scroll_top();
        let top = session.snapshot();
        assert_eq!(top.display_offset, top.history_size);
        let row0: String = top.cells[0].iter().take(8).map(|c| c.ch).collect();
        assert_eq!(row0, "line_000");
        assert_eq!(top.cells[0][0].fg, TermColor::Rgb(0, 255, 200));
        assert!(top.cells[0][0].bold);

        // Scroll down a page and verify offset decreased
        session.scroll_page(false);
        let mid = session.snapshot();
        assert_eq!(mid.display_offset, top.history_size.saturating_sub(6));
        let row0_mid: String = mid.cells[0].iter().take(8).map(|c| c.ch).collect();
        assert_eq!(row0_mid, "line_006");
        assert_eq!(mid.cells[0][0].fg, TermColor::Rgb(6, 249, 200));

        // Snap back to bottom
        session.scroll_bottom();
        assert_eq!(session.snapshot().display_offset, 0);
    }

    #[test]
    fn terminal_vi_align_viewport_zz_zt_zb_centers_tops_bottoms_and_clamps() {
        let mut session = TerminalSession::new_headless(40, 10, "/bin/sh", BufferKind::Terminal);
        for i in 1..=60 {
            session.feed_bytes(format!("line_{i:02}\r\n").as_bytes());
        }
        session.feed_bytes(b"live_bottom");

        session.enter_vi_mode();
        assert!(session.is_vi_mode());
        let history_size = session.history_size();
        assert!(history_size > 30);

        // Move vi_mode_cursor 20 lines into scrollback (line = -20).
        session.term.vi_mode_cursor.point.line = Line(-20);
        session.scroll_display(20);

        // zz -> center row (rows / 2 = 5)
        session.vi_align_viewport(crate::command::ViewportAlign::Center);
        assert_eq!(session.snapshot().vi_cursor.unwrap().0, 5);
        assert_eq!(session.display_offset(), 25);

        // zt -> top row (0)
        session.vi_align_viewport(crate::command::ViewportAlign::Top);
        assert_eq!(session.snapshot().vi_cursor.unwrap().0, 0);
        assert_eq!(session.display_offset(), 20);

        // zb -> bottom row (9)
        session.vi_align_viewport(crate::command::ViewportAlign::Bottom);
        assert_eq!(session.snapshot().vi_cursor.unwrap().0, 9);
        assert_eq!(session.display_offset(), 29);

        // Clamp near live bottom (line = 8): zz/zt clamp display_offset to 0, zb shifts to 1.
        session.term.vi_mode_cursor.point.line = Line(8);
        session.vi_align_viewport(crate::command::ViewportAlign::Center);
        assert_eq!(session.display_offset(), 0);
        session.vi_align_viewport(crate::command::ViewportAlign::Top);
        assert_eq!(session.display_offset(), 0);
        session.vi_align_viewport(crate::command::ViewportAlign::Bottom);
        assert_eq!(session.display_offset(), 1);
        assert_eq!(session.snapshot().vi_cursor.unwrap().0, 9);

        // Clamp at scrollback top (line = -history_size): all align to display_offset == history_size.
        session.term.vi_mode_cursor.point.line = Line(-(history_size as i32));
        session.vi_align_viewport(crate::command::ViewportAlign::Center);
        assert_eq!(session.display_offset(), history_size);
        session.vi_align_viewport(crate::command::ViewportAlign::Bottom);
        assert_eq!(session.display_offset(), history_size);
        session.vi_align_viewport(crate::command::ViewportAlign::Top);
        assert_eq!(session.display_offset(), history_size);
        assert_eq!(session.snapshot().vi_cursor.unwrap().0, 0);

        // Zero-row headless session must not panic on vi_align_viewport.
        let mut zero_rows = TerminalSession::new_headless(40, 0, "/bin/sh", BufferKind::Terminal);
        zero_rows.vi_align_viewport(crate::command::ViewportAlign::Center);
        zero_rows.vi_align_viewport(crate::command::ViewportAlign::Top);
        zero_rows.vi_align_viewport(crate::command::ViewportAlign::Bottom);
    }

    #[test]
    fn terminal_vi_align_viewport_preserves_visual_selection() {
        let mut session = TerminalSession::new_headless(40, 10, "/bin/sh", BufferKind::Terminal);
        for i in 1..=40 {
            session.feed_bytes(format!("row_{i:02}_target\r\n").as_bytes());
        }
        session.feed_bytes(b"live_bottom");

        session.enter_vi_mode();
        session.term.vi_mode_cursor.point.line = Line(-15);
        session.term.vi_mode_cursor.point.column = Column(0);
        session.scroll_display(15);

        session.vi_start_selection(VisualKind::Char);
        session.vi_move_dir(Direction::Right, 5).unwrap();

        // zz must preserve active Visual selection so yank still copies the selected text.
        session.vi_align_viewport(crate::command::ViewportAlign::Center);
        assert_eq!(session.vi_yank_selection().as_deref(), Some("row_17"));
    }

    #[test]
    fn vi_mode_motions_selections_search_and_prompt_jump_in_scrollback() {
        let mut session = TerminalSession::new_headless(30, 6, "/bin/sh", BufferKind::Terminal);
        session.feed_bytes(b"\x1b]133;A\x07$ prompt_zero\r\n");
        for i in 1..=60 {
            if i == 10 {
                session.feed_bytes(b"\x1b[38;2;255;0;0mNEEDLE_ALPHA target\x1b[0m\r\n");
            } else if i == 30 {
                session.feed_bytes(b"\x1b]133;A\x07$ prompt_mid\r\n");
            } else {
                session.feed_bytes(format!("row_{i:02} alpha beta\r\n").as_bytes());
            }
        }
        session.feed_bytes(b"\x1b]133;A\x07$ prompt_live");

        session.enter_vi_mode();
        assert!(session.is_vi_mode());
        let snap0 = session.snapshot();
        assert!(snap0.vi_mode);
        assert!(snap0.vi_cursor.is_some());

        // gg jumps to top of scrollback
        session.vi_apply_motion(Motion::FileStart, 1).unwrap();
        let top = session.snapshot();
        assert_eq!(top.display_offset, top.history_size);
        assert_eq!(top.vi_cursor, Some((0, 0)));
        let top_row: String = top.cells[0].iter().take(13).map(|c| c.ch).collect();
        assert_eq!(top_row, "$ prompt_zero");

        // G jumps back to bottom
        session.vi_apply_motion(Motion::FileEnd, 1).unwrap();
        assert_eq!(session.display_offset(), 0);

        // Case-insensitive search jumps into scrollback & highlights cells
        assert!(session.vi_search("needle_alpha", true));
        let found_snap = session.snapshot();
        assert!(found_snap.display_offset > 0);
        let (vrow, vcol) = found_snap.vi_cursor.expect("vi_cursor visible on match");
        assert_eq!(vcol, 0);
        assert!(found_snap.cells[vrow][0].search_match);
        assert!(found_snap.cells[vrow][11].search_match);
        assert!(!found_snap.cells[vrow][12].search_match);
        assert_eq!(found_snap.cells[vrow][0].fg, TermColor::Rgb(255, 0, 0));

        // Visual Char selection + yank extracts exact slice and sets cell.selected
        session.vi_start_selection(VisualKind::Char);
        session.vi_move_dir(Direction::Right, 5).unwrap();
        let sel_snap = session.snapshot();
        assert!(sel_snap.cells[vrow][0].selected);
        assert!(sel_snap.cells[vrow][5].selected);
        assert!(!sel_snap.cells[vrow][6].selected);
        assert_eq!(session.vi_yank_selection().as_deref(), Some("NEEDLE"));
        assert!(!session.snapshot().cells[vrow][0].selected);

        // Prompt jump forward -> $ prompt_mid, backward -> $ prompt_zero
        assert!(session.vi_jump_prompt(true));
        let mid_snap = session.snapshot();
        let (mrow, _) = mid_snap.vi_cursor.unwrap();
        let mid_txt: String = mid_snap.cells[mrow].iter().take(12).map(|c| c.ch).collect();
        assert_eq!(mid_txt, "$ prompt_mid");

        assert!(session.vi_jump_prompt(false));
        let zero_snap = session.snapshot();
        let (zrow, _) = zero_snap.vi_cursor.unwrap();
        let zero_txt: String = zero_snap.cells[zrow]
            .iter()
            .take(13)
            .map(|c| c.ch)
            .collect();
        assert_eq!(zero_txt, "$ prompt_zero");

        // exit_vi_mode clears search & selection and snaps to Scroll::Bottom
        session.exit_vi_mode();
        assert!(!session.is_vi_mode());
        let exited = session.snapshot();
        assert_eq!(exited.display_offset, 0);
        assert_eq!(exited.vi_cursor, None);
    }

    #[test]
    fn encode_mouse_for_pty_sgr_1006_and_x10_fallback() {
        // SGR 1006 press / release / drag / wheel
        assert_eq!(
            encode_mouse_for_pty(
                MouseKind::Down(MouseButton::Left),
                12,
                5,
                Modifiers::NONE,
                true
            ),
            Some(b"\x1b[<0;12;5M".to_vec())
        );
        assert_eq!(
            encode_mouse_for_pty(
                MouseKind::Down(MouseButton::Middle),
                1,
                1,
                Modifiers::NONE,
                true
            ),
            Some(b"\x1b[<1;1;1M".to_vec())
        );
        assert_eq!(
            encode_mouse_for_pty(
                MouseKind::Down(MouseButton::Right),
                300,
                250,
                Modifiers::NONE,
                true
            ),
            Some(b"\x1b[<2;300;250M".to_vec())
        );
        assert_eq!(
            encode_mouse_for_pty(
                MouseKind::Up(MouseButton::Left),
                12,
                5,
                Modifiers::NONE,
                true
            ),
            Some(b"\x1b[<0;12;5m".to_vec())
        );
        assert_eq!(
            encode_mouse_for_pty(
                MouseKind::Up(MouseButton::Right),
                12,
                5,
                Modifiers::NONE,
                true
            ),
            Some(b"\x1b[<2;12;5m".to_vec())
        );
        assert_eq!(
            encode_mouse_for_pty(
                MouseKind::Drag(MouseButton::Left),
                15,
                8,
                Modifiers::NONE,
                true
            ),
            Some(b"\x1b[<32;15;8M".to_vec())
        );
        assert_eq!(
            encode_mouse_for_pty(
                MouseKind::Drag(MouseButton::Middle),
                15,
                8,
                Modifiers::NONE,
                true
            ),
            Some(b"\x1b[<33;15;8M".to_vec())
        );
        assert_eq!(
            encode_mouse_for_pty(
                MouseKind::Drag(MouseButton::Right),
                15,
                8,
                Modifiers::NONE,
                true
            ),
            Some(b"\x1b[<34;15;8M".to_vec())
        );
        assert_eq!(
            encode_mouse_for_pty(MouseKind::ScrollUp, 40, 10, Modifiers::NONE, true),
            Some(b"\x1b[<64;40;10M".to_vec())
        );
        assert_eq!(
            encode_mouse_for_pty(MouseKind::ScrollDown, 40, 10, Modifiers::NONE, true),
            Some(b"\x1b[<65;40;10M".to_vec())
        );

        // SGR 1006 modifiers (Shift=+4, Alt=+8, Ctrl=+16) and 0-coordinate clamping to 1
        assert_eq!(
            encode_mouse_for_pty(
                MouseKind::Down(MouseButton::Left),
                0,
                0,
                Modifiers {
                    shift: true,
                    alt: true,
                    ctrl: true,
                    super_key: false,
                },
                true
            ),
            Some(b"\x1b[<28;1;1M".to_vec())
        );
        assert_eq!(
            encode_mouse_for_pty(MouseKind::ScrollUp, 10, 20, Modifiers::CTRL, true),
            Some(b"\x1b[<80;10;20M".to_vec())
        );

        // X10 fallback: button+32, col+32, row+32; release uses button 3; coords clamped to 1..=223
        assert_eq!(
            encode_mouse_for_pty(
                MouseKind::Down(MouseButton::Left),
                1,
                2,
                Modifiers::NONE,
                false
            ),
            Some(vec![0x1b, b'[', b'M', 32, 33, 34])
        );
        assert_eq!(
            encode_mouse_for_pty(
                MouseKind::Up(MouseButton::Right),
                1,
                2,
                Modifiers::SHIFT,
                false
            ),
            Some(vec![0x1b, b'[', b'M', 3 + 4 + 32, 33, 34])
        );
        assert_eq!(
            encode_mouse_for_pty(MouseKind::ScrollDown, 500, 0, Modifiers::ALT, false),
            Some(vec![0x1b, b'[', b'M', 65 + 8 + 32, 223 + 32, 1 + 32])
        );
    }

    #[test]
    fn handle_mouse_event_routes_sgr_alt_scroll_and_primary_scrollback() {
        // 1. SGR 1006 mouse tracking (CSI ?1000h + CSI ?1006h) forwards wheel/click and drops drag
        let mut session = TerminalSession::new_headless(80, 24, "pi", BufferKind::Agent);
        assert!(!session.mouse_tracking_active());
        assert!(!session.sgr_mouse_mode());
        session.feed_bytes(b"\x1b[?1049h\x1b[?1000h\x1b[?1006h");
        assert!(session.is_alt_screen());
        assert!(session.mouse_tracking_active());
        assert!(session.sgr_mouse_mode());

        assert_eq!(
            session.handle_mouse_event(MouseKind::ScrollUp, 10, 5, Modifiers::NONE, true),
            Ok(true)
        );
        assert_eq!(
            session.handle_mouse_event(MouseKind::ScrollDown, 10, 5, Modifiers::NONE, true),
            Ok(true)
        );
        assert_eq!(
            session.handle_mouse_event(
                MouseKind::Down(MouseButton::Left),
                12,
                3,
                Modifiers::NONE,
                true
            ),
            Ok(true)
        );
        // Drag is dropped when only ?1000h click-tracking is active
        assert_eq!(
            session.handle_mouse_event(
                MouseKind::Drag(MouseButton::Left),
                13,
                3,
                Modifiers::NONE,
                true
            ),
            Ok(false)
        );
        assert_eq!(
            session.drain_captured_pty_writes(),
            vec![
                b"\x1b[<64;10;5M".to_vec(),
                b"\x1b[<65;10;5M".to_vec(),
                b"\x1b[<0;12;3M".to_vec(),
            ]
        );

        // Enabling ?1002h button-event drag tracking forwards Drag events
        session.feed_bytes(b"\x1b[?1002h");
        assert_eq!(
            session.handle_mouse_event(
                MouseKind::Drag(MouseButton::Left),
                13,
                3,
                Modifiers::NONE,
                true
            ),
            Ok(true)
        );
        assert_eq!(
            session.drain_captured_pty_writes(),
            vec![b"\x1b[<32;13;3M".to_vec()]
        );

        // 2. ALT_SCREEN + ALTERNATE_SCROLL (mouse tracking off) translates wheel to 3x Up/Down
        session.feed_bytes(b"\x1b[?1002l\x1b[?1000l\x1b[?1006l\x1b[?1007h");
        assert!(!session.mouse_tracking_active());
        assert!(session.alternate_scroll_mode());

        // Normal cursor mode (DECCKM off): \x1b[A / \x1b[B
        assert_eq!(
            session.handle_mouse_event(MouseKind::ScrollUp, 5, 5, Modifiers::NONE, true),
            Ok(true)
        );
        assert_eq!(
            session.handle_mouse_event(MouseKind::ScrollDown, 5, 5, Modifiers::NONE, true),
            Ok(true)
        );
        assert_eq!(
            session.drain_captured_pty_writes(),
            vec![
                b"\x1b[A\x1b[A\x1b[A".to_vec(),
                b"\x1b[B\x1b[B\x1b[B".to_vec()
            ]
        );

        // Application cursor mode (DECCKM on): \x1bOA / \x1bOB
        session.feed_bytes(b"\x1b[?1h");
        assert!(session.app_cursor_mode());
        assert_eq!(
            session.handle_mouse_event(MouseKind::ScrollUp, 5, 5, Modifiers::NONE, true),
            Ok(true)
        );
        assert_eq!(
            session.handle_mouse_event(MouseKind::ScrollDown, 5, 5, Modifiers::NONE, true),
            Ok(true)
        );
        assert_eq!(
            session.drain_captured_pty_writes(),
            vec![
                b"\x1bOA\x1bOA\x1bOA".to_vec(),
                b"\x1bOB\x1bOB\x1bOB".to_vec()
            ]
        );

        // 3. Primary screen OR Vi Copy mode scrolls colored scrollback by +/-3 lines
        let mut primary = TerminalSession::new_headless(40, 6, "/bin/zsh", BufferKind::Terminal);
        for i in 0..30 {
            primary.feed_bytes(format!("\x1b[38;2;0;200;100mline_{i:02}\x1b[0m\r\n").as_bytes());
        }
        assert_eq!(primary.display_offset(), 0);

        // Live primary screen without mouse tracking scrolls local grid
        assert_eq!(
            primary.handle_mouse_event(MouseKind::ScrollUp, 5, 3, Modifiers::NONE, true),
            Ok(true)
        );
        assert_eq!(primary.display_offset(), 3);
        assert!(primary.drain_captured_pty_writes().is_empty());

        // Even with mouse tracking enabled, Vi Copy Mode (in_terminal_mode = false) scrolls locally!
        primary.feed_bytes(b"\x1b[?1000h\x1b[?1006h");
        primary.enter_vi_mode();
        assert_eq!(
            primary.handle_mouse_event(MouseKind::ScrollUp, 5, 3, Modifiers::NONE, false),
            Ok(true)
        );
        assert_eq!(primary.display_offset(), 6);
        assert!(primary.drain_captured_pty_writes().is_empty());

        assert_eq!(
            primary.handle_mouse_event(MouseKind::ScrollDown, 5, 3, Modifiers::NONE, false),
            Ok(true)
        );
        assert_eq!(primary.display_offset(), 3);
        // Preserves RGB color on scrolled snapshot
        assert_eq!(
            primary.snapshot().cells[0][0].fg,
            TermColor::Rgb(0, 200, 100)
        );
    }

    #[test]
    fn alt_screen_normal_mode_scroll_forwards_sgr_wheel_and_respects_selection() {
        let mut session = TerminalSession::new_headless(80, 20, "pi", BufferKind::Agent);
        session.feed_bytes(b"\x1b[?1049h\x1b[?1000h\x1b[?1006h");
        session.enter_vi_mode();
        assert!(session.is_alt_screen());
        assert!(session.is_vi_mode());
        let _ = session.drain_captured_pty_writes();

        // Moving inside the visible page moves the Vi cursor locally without sending PTY bytes.
        session.vi_apply_motion(Motion::FileStart, 1).unwrap();
        session.vi_move_dir(Direction::Down, 2).unwrap(); // now at row 2
        assert_eq!(session.snapshot().vi_cursor.map(|(r, _)| r), Some(2));
        assert!(session.drain_captured_pty_writes().is_empty());

        // 5k from row 2 moves 2 rows locally to row 0, then forwards 3 SGR wheel-up ticks at center (40, 10).
        session.vi_move_dir(Direction::Up, 5).unwrap();
        assert_eq!(session.snapshot().vi_cursor.map(|(r, _)| r), Some(0));
        assert_eq!(
            session.drain_captured_pty_writes(),
            vec![b"\x1b[<64;40;10M\x1b[<64;40;10M\x1b[<64;40;10M".to_vec()]
        );

        // Single k at row 0 emits 1 SGR wheel-up tick.
        session.vi_move_dir(Direction::Up, 1).unwrap();
        assert_eq!(
            session.drain_captured_pty_writes(),
            vec![b"\x1b[<64;40;10M".to_vec()]
        );

        // Move to bottom row (G) -> j at bottom edge emits 1 SGR wheel-down tick.
        session.vi_apply_motion(Motion::FileEnd, 1).unwrap();
        assert_eq!(session.snapshot().vi_cursor.map(|(r, _)| r), Some(19));
        assert!(session.drain_captured_pty_writes().is_empty());
        session.vi_move_dir(Direction::Down, 1).unwrap();
        assert_eq!(
            session.drain_captured_pty_writes(),
            vec![b"\x1b[<65;40;10M".to_vec()]
        );

        // HalfPageUp/HalfPageDown emit 3 ticks; PageUp/PageDown emit 6 ticks; huge counts cap at 20.
        session.vi_apply_motion(Motion::HalfPageUp, 1).unwrap();
        session.vi_apply_motion(Motion::HalfPageDown, 1).unwrap();
        session.vi_apply_motion(Motion::PageUp, 1).unwrap();
        session.vi_apply_motion(Motion::PageDown, 10).unwrap();
        let writes = session.drain_captured_pty_writes();
        assert_eq!(writes.len(), 4);
        assert_eq!(writes[0], b"\x1b[<64;40;10M".repeat(3));
        assert_eq!(writes[1], b"\x1b[<65;40;10M".repeat(3));
        assert_eq!(writes[2], b"\x1b[<64;40;10M".repeat(6));
        assert_eq!(writes[3], b"\x1b[<65;40;10M".repeat(20));

        // Mouse wheel while in Normal mode (in_terminal_mode = false) forwards SGR wheel at clicked coords.
        assert_eq!(
            session.handle_mouse_event(MouseKind::ScrollUp, 15, 7, Modifiers::NONE, false),
            Ok(true)
        );
        assert_eq!(
            session.drain_captured_pty_writes(),
            vec![b"\x1b[<64;15;7M".to_vec()]
        );

        // `{` (ParagraphBackward) and `}` (ParagraphForward) jump locally within visible screen,
        // then forward 3 SGR wheel ticks per remaining count once at top/bottom edge.
        session.vi_apply_motion(Motion::FileStart, 1).unwrap();
        session
            .vi_apply_motion(Motion::ParagraphBackward, 1)
            .unwrap();
        session
            .vi_apply_motion(Motion::ParagraphBackward, 2)
            .unwrap();
        session.vi_apply_motion(Motion::FileEnd, 1).unwrap();
        session
            .vi_apply_motion(Motion::ParagraphForward, 1)
            .unwrap();
        let para_writes = session.drain_captured_pty_writes();
        assert_eq!(
            para_writes,
            vec![
                b"\x1b[<64;40;10M".repeat(3),
                b"\x1b[<64;40;10M".repeat(6),
                b"\x1b[<65;40;10M".repeat(3),
            ]
        );

        // Active Visual selection protects the viewport from scrolling out from under the selection
        // and reports AltScreenVisualBoundary when hitting the top/bottom visible edge.
        session.vi_apply_motion(Motion::FileStart, 1).unwrap();
        session.vi_start_selection(VisualKind::Line);
        assert_eq!(
            session.vi_move_dir(Direction::Up, 3).unwrap(),
            ViMotionOutcome::AltScreenVisualBoundary
        );
        assert_eq!(
            session.vi_apply_motion(Motion::HalfPageUp, 1).unwrap(),
            ViMotionOutcome::AltScreenVisualBoundary
        );
        assert_eq!(
            session.vi_apply_motion(Motion::PageDown, 1).unwrap(),
            ViMotionOutcome::AltScreenVisualBoundary
        );
        assert_eq!(
            session
                .vi_apply_motion(Motion::ParagraphForward, 1)
                .unwrap(),
            ViMotionOutcome::AltScreenVisualBoundary
        );
        session.vi_apply_motion(Motion::FileStart, 1).unwrap();
        assert_eq!(
            session
                .vi_apply_motion(Motion::ParagraphBackward, 1)
                .unwrap(),
            ViMotionOutcome::AltScreenVisualBoundary
        );
        assert_eq!(
            session.handle_mouse_event(MouseKind::ScrollUp, 15, 7, Modifiers::NONE, false),
            Ok(false)
        );
        assert!(session.drain_captured_pty_writes().is_empty());
        session.vi_clear_selection();

        // Primary-screen `{` / `}` scrolls across paragraphs into scrollback history.
        let mut primary = TerminalSession::new_headless(40, 6, "/bin/zsh", BufferKind::Terminal);
        for p in 0..10 {
            primary.feed_bytes(format!("para_{p}_a\r\npara_{p}_b\r\n\r\n").as_bytes());
        }
        primary.enter_vi_mode();
        assert_eq!(primary.display_offset(), 0);
        primary
            .vi_apply_motion(Motion::ParagraphBackward, 4)
            .unwrap();
        assert!(primary.display_offset() > 0);
        let offset_up = primary.display_offset();
        primary
            .vi_apply_motion(Motion::ParagraphForward, 4)
            .unwrap();
        assert!(primary.display_offset() < offset_up);

        // ALTERNATE_SCROLL fallback (alt-screen with mouse tracking off) emits Up/Down arrows (respecting DECCKM).
        session.feed_bytes(b"\x1b[?1000l\x1b[?1006l\x1b[?1007h\x1b[?1h");
        session.vi_apply_motion(Motion::FileStart, 1).unwrap();
        session.vi_move_dir(Direction::Up, 2).unwrap();
        session.vi_apply_motion(Motion::HalfPageDown, 1).unwrap();
        assert_eq!(
            session.handle_mouse_event(MouseKind::ScrollUp, 5, 5, Modifiers::NONE, false),
            Ok(true)
        );
        assert_eq!(
            session.drain_captured_pty_writes(),
            vec![
                b"\x1bOA\x1bOA".to_vec(),
                b"\x1bOB\x1bOB\x1bOB".to_vec(),
                b"\x1bOA\x1bOA\x1bOA".to_vec(),
            ]
        );

        // Dead/exited alt-screen session must NOT emit PTY bytes and falls back to local Vi cursor motion.
        session.meta.exited = Some(0);
        session.vi_apply_motion(Motion::FileStart, 1).unwrap();
        session.vi_apply_motion(Motion::HalfPageDown, 1).unwrap();
        assert!(session.drain_captured_pty_writes().is_empty());
        assert!(session.snapshot().vi_cursor.map(|(r, _)| r).unwrap_or(0) > 0);
    }

    #[test]
    fn vi_search_and_snapshot_highlight_across_wrapline_and_partial_viewport() {
        // 10-col, 4-row terminal so 16-char lines soft-wrap across 2 physical rows.
        let mut session = TerminalSession::new_headless(10, 4, "/bin/zsh", BufferKind::Terminal);
        // Logical 0 (phys 0..=1): "12345678hello_world" -> "12345678he" | "llo_world "
        // Logical 1 (phys 2):     "middle_row"
        // Logical 2 (phys 3..=4): "zzzzzzHELLO_WORLD"   -> "zzzzzzHELL" | "O_WORLD   "
        // Logical 3 (phys 5):     "pad1"
        // Logical 4 (phys 6):     "pad2"
        // Logical 5 (phys 7):     "pad3"
        session.feed_bytes(
            b"12345678hello_world\r\nmiddle_row\r\nzzzzzzHELLO_WORLD\r\npad1\r\npad2\r\npad3",
        );
        session.enter_vi_mode();
        session.vi_apply_motion(Motion::FileStart, 1).unwrap();

        // Forward search finds first wrapped match at (phys 0, col 8)
        assert!(session.vi_search("hello_world", true));
        let snap1 = session.snapshot();
        assert_eq!(snap1.vi_cursor, Some((0, 8)));
        // Row 0 cols 8..=9 ("he") AND Row 1 cols 0..=8 ("llo_world") must ALL be highlighted.
        assert!(!snap1.cells[0][7].search_match);
        assert!(snap1.cells[0][8].search_match);
        assert!(snap1.cells[0][9].search_match);
        for (c, cell) in snap1.cells[1].iter().enumerate().take(9) {
            assert!(
                cell.search_match,
                "expected row 1 col {c} to be highlighted"
            );
        }
        assert!(!snap1.cells[1][9].search_match);

        // Partial-viewport bottom overhang: visible rows are phys 0..=3, and phys 3 ("zzzzzzHELL")
        // wraps into off-screen phys 4 ("O_WORLD"). Row 3 cols 6..=9 ("HELL") MUST be highlighted!
        assert!(!snap1.cells[3][5].search_match);
        for (c, cell) in snap1.cells[3].iter().enumerate().take(10).skip(6) {
            assert!(
                cell.search_match,
                "expected bottom-overhang wrapped match at row 3 col {c} to be highlighted"
            );
        }

        // Next forward search jumps to second wrapped match at phys 3, col 6
        assert!(session.vi_search("hello_world", true));
        assert_eq!(session.vi_cursor_abs_pos(), (3, 6));

        // Forward search wraps cleanly back to first match at phys 0, col 8
        assert!(session.vi_search("hello_world", true));
        assert_eq!(session.vi_cursor_abs_pos(), (0, 8));

        // Backward search wraps cleanly to second match at phys 3, col 6
        assert!(session.vi_search("hello_world", false));
        assert_eq!(session.vi_cursor_abs_pos(), (3, 6));

        // Partial-viewport top overhang: scroll viewport so phys 4 ("O_WORLD") is visible row 0
        // (phys 3 "zzzzzzHELL" is just above the viewport!). Row 0 cols 0..=6 ("O_WORLD") MUST highlight!
        session.scroll_bottom();
        // Visible rows are phys 4..=7 (total 8 phys rows, screen_lines = 4, display_offset = 0)
        let snap_bottom = session.snapshot();
        assert_eq!(snap_bottom.cells[0][0].ch, 'O');
        for (c, cell) in snap_bottom.cells[0].iter().enumerate().take(7) {
            assert!(
                cell.search_match,
                "expected top-overhang wrapped match at visible row 0 col {c} to be highlighted"
            );
        }
        assert!(!snap_bottom.cells[0][7].search_match);
    }

    #[test]
    fn vi_search_and_highlight_wide_chars_across_wrap_boundary() {
        // Width 6: "abcde" (5 cols) + "界" (2 cols -> LEADING_WIDE_CHAR_SPACER at col 5, "界" at next row col 0..1) + "z" (col 2)
        let mut session = TerminalSession::new_headless(6, 4, "/bin/zsh", BufferKind::Terminal);
        session.feed_bytes("abcde界z\r\nend".as_bytes());
        session.enter_vi_mode();
        session.vi_apply_motion(Motion::FileEnd, 1).unwrap();

        assert!(session.vi_search("de界z", true));
        let snap = session.snapshot();
        assert_eq!(snap.vi_cursor, Some((0, 3)));
        // Row 0: cols 3 ('d'), 4 ('e') highlighted; col 5 is leading spacer (not highlighted)
        assert!(!snap.cells[0][2].search_match);
        assert!(snap.cells[0][3].search_match);
        assert!(snap.cells[0][4].search_match);
        // Row 1: col 0 ('界' WIDE_CHAR), col 1 (WIDE_CHAR_SPACER), col 2 ('z') MUST ALL be highlighted!
        assert!(snap.cells[1][0].search_match);
        assert!(snap.cells[1][1].search_match);
        assert!(snap.cells[1][2].search_match);
        assert!(!snap.cells[1][3].search_match);
    }

    #[test]
    fn vi_yank_lines_counts_logical_wrapped_lines() {
        // 10-col terminal: each 14-char line wraps across 2 physical rows.
        let mut session = TerminalSession::new_headless(10, 8, "/bin/zsh", BufferKind::Terminal);
        session.feed_bytes(b"FIRST_LINE_123\r\nSECOND_LINE_45\r\nTHIRD\r\n");
        session.enter_vi_mode();
        session.vi_apply_motion(Motion::FileStart, 1).unwrap();

        // `yy` on physical row 0 yanks full logical line 1 (joined across WRAPLINE)
        let y1 = session.vi_yank_lines(1).unwrap();
        assert_eq!(y1.trim_end_matches('\n'), "FIRST_LINE_123");

        // `yy` from continuation physical row 1 MUST walk back to logical line start and yank full line 1
        session.vi_move_dir(Direction::Down, 1).unwrap();
        assert_eq!(session.vi_cursor_abs_pos().0, 1);
        let y1_cont = session.vi_yank_lines(1).unwrap();
        assert_eq!(y1_cont.trim_end_matches('\n'), "FIRST_LINE_123");

        // `2yy` from physical row 0 yanks 2 FULL logical lines (phys rows 0..=3), not 2 physical rows!
        session.vi_apply_motion(Motion::FileStart, 1).unwrap();
        let y2 = session.vi_yank_lines(2).unwrap();
        assert_eq!(y2.trim_end_matches('\n'), "FIRST_LINE_123\nSECOND_LINE_45");

        // `2yy` from continuation row 1 of logical line 1 also yanks logical lines 1 and 2
        session.vi_move_dir(Direction::Down, 1).unwrap();
        let y2_cont = session.vi_yank_lines(2).unwrap();
        assert_eq!(
            y2_cont.trim_end_matches('\n'),
            "FIRST_LINE_123\nSECOND_LINE_45"
        );

        // `3yy` from logical line 1 yanks all 3 logical lines
        session.vi_apply_motion(Motion::FileStart, 1).unwrap();
        let y3 = session.vi_yank_lines(3).unwrap();
        assert_eq!(
            y3.trim_end_matches('\n'),
            "FIRST_LINE_123\nSECOND_LINE_45\nTHIRD"
        );
    }

    #[test]
    fn vi_char_find_counted_till_repeats_and_exclusive_backward_yank() {
        // Indices: 0:a 1:a 2:_ 3:b 4:b 5:_ 6:c 7:c 8:_ 9:d 10:d
        let mut session = TerminalSession::new_headless(20, 4, "/bin/zsh", BufferKind::Terminal);
        session.feed_bytes(b"aa_bb_cc_dd");
        session.enter_vi_mode();
        session.vi_apply_motion(Motion::LineStart, 1).unwrap();

        // `0t_` -> col 1 (adjacent to `_` at col 2)
        assert!(session.vi_char_find(CharFindKind::TillForward, '_', 1, false));
        assert_eq!(session.vi_cursor_abs_pos().1, 1);

        // `2;` counts the adjacent `_` at col 2 as #1 and `_` at col 5 as #2 -> col 4
        assert!(session.vi_char_find(CharFindKind::TillForward, '_', 2, true));
        assert_eq!(session.vi_cursor_abs_pos().1, 4);

        // Single `;` skips adjacent `_` at col 5 -> col 7 (before `_` at col 8)
        assert!(session.vi_char_find(CharFindKind::TillForward, '_', 1, true));
        assert_eq!(session.vi_cursor_abs_pos().1, 7);

        // Single `,` reverses to TillBackward from col 7 -> col 6 (just after `_` at col 5)
        assert!(session.vi_char_find(CharFindKind::TillBackward, '_', 1, true));
        assert_eq!(session.vi_cursor_abs_pos().1, 6);

        // `2,` from col 6 (adjacent to `_` at col 5) counts col 5 as #1 and col 2 as #2 -> col 3
        assert!(session.vi_char_find(CharFindKind::TillBackward, '_', 2, true));
        assert_eq!(session.vi_cursor_abs_pos().1, 3);

        // Backward repeat yank excludes origin cell: `0f_;y,` copies `"_bb"` (cols 2..5), not `"_bb_"`
        session.vi_apply_motion(Motion::LineStart, 1).unwrap();
        assert!(session.vi_char_find(CharFindKind::FindForward, '_', 1, false));
        assert!(session.vi_char_find(CharFindKind::FindForward, '_', 1, true));
        assert_eq!(session.vi_cursor_abs_pos().1, 5);
        assert_eq!(
            session.vi_yank_char_find(CharFindKind::FindBackward, '_', 1, true),
            Some(("_bb".to_string(), false))
        );
        // Backward till yank from col 8 (`_`) via `yT_` copies `"cc"` (cols 6..8)
        assert!(session.vi_char_find(CharFindKind::FindForward, '_', 1, true));
        assert_eq!(session.vi_cursor_abs_pos().1, 8);
        assert_eq!(
            session.vi_yank_char_find(CharFindKind::TillBackward, '_', 1, false),
            Some(("cc".to_string(), false))
        );
    }

    #[test]
    fn osc133_prompt_jump_sorted_deduped_and_nearest_after_cursor_reposition() {
        let mut session = TerminalSession::new_headless(40, 8, "/bin/sh", BufferKind::Terminal);
        // Emit prompts out of row order using cursor addressing (row 0, row 5, row 2, duplicate row 0)
        session.feed_bytes(b"\x1b]133;A\x07$ prompt_row0");
        session.feed_bytes(b"\x1b[6;1H\x1b]133;A\x07$ prompt_row5");
        session.feed_bytes(b"\x1b[3;1H\x1b]133;A\x07$ prompt_row2");
        session.feed_bytes(b"\x1b[1;1H\x1b]133;A\x07$ prompt_row0");

        assert_eq!(session.prompt_phys_rows, vec![0, 2, 5]);
        assert_eq!(session.meta.prompt_lines, vec![0, 2, 5]);

        session.enter_vi_mode();
        // Start at row 1 -> ]c must jump to nearest next (row 2), then row 5, then false
        session.vi_apply_motion(Motion::FileStart, 1).unwrap();
        session.vi_move_dir(Direction::Down, 1).unwrap();
        assert_eq!(session.vi_cursor_abs_pos().0, 1);

        assert!(session.vi_jump_prompt(true));
        assert_eq!(session.vi_cursor_abs_pos().0, 2);
        assert!(session.vi_jump_prompt(true));
        assert_eq!(session.vi_cursor_abs_pos().0, 5);
        assert!(!session.vi_jump_prompt(true));

        // Move to row 7 -> [c must jump to nearest prev (row 5), then row 2, then row 0, then false
        session.vi_apply_motion(Motion::FileEnd, 1).unwrap();
        assert_eq!(session.vi_cursor_abs_pos().0, 7);

        assert!(session.vi_jump_prompt(false));
        assert_eq!(session.vi_cursor_abs_pos().0, 5);
        assert!(session.vi_jump_prompt(false));
        assert_eq!(session.vi_cursor_abs_pos().0, 2);
        assert!(session.vi_jump_prompt(false));
        assert_eq!(session.vi_cursor_abs_pos().0, 0);
        assert!(!session.vi_jump_prompt(false));
    }

    #[test]
    fn osc133_csi_3j_clear_scrollback_and_full_clear_rebase_prompts() {
        // Case 1: Standalone `CSI 3 J` clears scrollback while preserving & rebasing visible-screen prompts
        let mut session = TerminalSession::new_headless(40, 6, "/bin/sh", BufferKind::Terminal);
        session.feed_bytes(b"\x1b]133;A\x07$ old_in_scrollback\r\n");
        for i in 0..12 {
            session.feed_bytes(format!("out_{i:02}\r\n").as_bytes());
        }
        session.feed_bytes(b"\x1b]133;A\x07$ visible_p1\r\nout_a\r\n\x1b]133;A\x07$ visible_p2");
        assert!(session.history_size() > 0);
        assert_eq!(session.prompt_phys_rows.len(), 3);

        // Emit standalone CSI 3 J (clear scrollback only)
        session.feed_bytes(b"\x1b[3J");
        assert_eq!(session.history_size(), 0);
        // Scrollback prompt was pruned; both visible prompts remain at their exact screen rows
        assert_eq!(session.prompt_phys_rows.len(), 2);
        let snap = session.snapshot();
        for &row in &session.prompt_phys_rows {
            assert!(row < snap.rows);
            let line: String = snap.cells[row].iter().take(10).map(|c| c.ch).collect();
            assert!(
                line.starts_with("$ visible_"),
                "expected rebased prompt at row {row}, got {line:?}"
            );
        }

        session.enter_vi_mode();
        // FileEnd lands on row 5 (`$ visible_p2`), so `[c` jumps to row 3 (`$ visible_p1`),
        // another `[c` returns false, and `]c` jumps back forward to row 5 (`$ visible_p2`).
        session.vi_apply_motion(Motion::FileEnd, 1).unwrap();
        assert_eq!(session.vi_cursor_abs_pos().0, session.prompt_phys_rows[1]);
        assert!(session.vi_jump_prompt(false));
        assert_eq!(session.vi_cursor_abs_pos().0, session.prompt_phys_rows[0]);
        assert!(!session.vi_jump_prompt(false));
        assert!(session.vi_jump_prompt(true));
        assert_eq!(session.vi_cursor_abs_pos().0, session.prompt_phys_rows[1]);
        assert!(!session.vi_jump_prompt(true));
        session.exit_vi_mode();

        // Case 2: Standard shell `clear` (`ESC[H ESC[2J ESC[3J`) followed by a fresh prompt in one chunk
        session.feed_bytes(b"\x1b[H\x1b[2J\x1b[3J\x1b]133;A\x07$ after_clear");
        assert_eq!(session.history_size(), 0);
        assert_eq!(session.prompt_phys_rows, vec![0]);
        assert_eq!(session.meta.prompt_lines, vec![0]);

        session.enter_vi_mode();
        session.vi_apply_motion(Motion::FileEnd, 1).unwrap();
        assert!(session.vi_jump_prompt(false));
        assert_eq!(session.vi_cursor_abs_pos().0, 0);
        assert!(!session.vi_jump_prompt(false));
        assert!(!session.vi_jump_prompt(true));

        // Case 3: Full `clear` when scrollback is already saturated at scrollback_limit
        let mut bounded = TerminalSession::new_headless_with_scrollback(
            30,
            4,
            4,
            "/bin/sh",
            BufferKind::Terminal,
        );
        for i in 0..8 {
            bounded.feed_bytes(format!("\x1b]133;A\x07$ p{i}\r\n").as_bytes());
        }
        assert_eq!(bounded.history_size(), 4);
        bounded.feed_bytes(b"\x1b[H\x1b[2J\x1b[3J\x1b]133;A\x07$ fresh");
        assert_eq!(bounded.history_size(), 0);
        assert_eq!(bounded.prompt_phys_rows, vec![0]);
        assert_eq!(bounded.meta.prompt_lines, vec![0]);
    }

    #[test]
    fn osc133_primary_prompts_survive_alt_screen_resize_and_ignore_alt_prompts() {
        // Start narrow (10x6) so the middle line wraps across 3 physical rows:
        // logical 0 -> phys 0 ("$ first")
        // logical 1 -> phys 1..=3 ("0123456789abcdefghijklmno")
        // logical 2 -> phys 4 ("$ second")
        let mut session = TerminalSession::new_headless(10, 6, "/bin/sh", BufferKind::Terminal);
        session.feed_bytes(
            b"\x1b]133;A\x07$ first\r\n0123456789abcdefghijklmno\r\n\x1b]133;A\x07$ second\r\n",
        );
        assert_eq!(session.prompt_phys_rows, vec![0, 4]);
        assert_eq!(session.meta.prompt_lines, vec![0, 2]);

        // Enter alt-screen (`?1049h`)
        session.feed_bytes(b"\x1b[?1049h");
        assert!(session.is_alt_screen());

        // Emit OSC 133;A inside alt-screen -> must NOT pollute primary prompt markers
        session.feed_bytes(b"\x1b[2;1H\x1b]133;A\x07alt_ui_line");
        assert_eq!(
            session.scrollback_text_with_prompts().1,
            Vec::<usize>::new()
        );
        // vi_jump_prompt is a clean no-op while in alt-screen
        session.enter_vi_mode();
        assert!(!session.vi_jump_prompt(false));
        assert!(!session.vi_jump_prompt(true));
        session.exit_vi_mode();

        // Resize while in alt-screen (first tiny 4x3, then wider 30x6 so the 25-char line unwraps to 1 row!)
        session.resize(4, 3);
        session.resize(30, 6);

        // Exit alt-screen (`?1049l`) -> primary prompts remap accurately onto reflowed primary grid!
        session.feed_bytes(b"\x1b[?1049l");
        assert!(!session.is_alt_screen());
        assert_eq!(session.meta.prompt_lines, vec![0, 2]);
        assert_eq!(session.prompt_phys_rows, vec![0, 2]);

        // Verify `[c` / `]c` land on exact primary prompt lines ("$ second" at row 2, "$ first" at row 0)
        session.enter_vi_mode();
        session.vi_apply_motion(Motion::FileEnd, 1).unwrap();
        assert!(session.vi_jump_prompt(false));
        let snap_second = session.snapshot();
        let (r2, _) = snap_second.vi_cursor.unwrap();
        let txt2: String = snap_second.cells[r2].iter().take(8).map(|c| c.ch).collect();
        assert_eq!(txt2, "$ second");

        assert!(session.vi_jump_prompt(false));
        let snap_first = session.snapshot();
        let (r1, _) = snap_first.vi_cursor.unwrap();
        let txt1: String = snap_first.cells[r1].iter().take(7).map(|c| c.ch).collect();
        assert_eq!(txt1, "$ first");

        assert!(session.vi_jump_prompt(true));
        assert_eq!(session.vi_cursor_abs_pos().0, 2);
    }

    #[test]
    fn vt_scanner_avoids_false_2j_handles_split_csi_and_compound_alt_modes() {
        // (a) Plain text "2Jan" and OSC title "\x1b]2;Branch 2J\x07" on saturated scrollback
        // must NEVER falsely trigger clear_viewport_scroll or shift prompt_phys_rows.
        let mut sat = TerminalSession::new_headless_with_scrollback(
            30,
            4,
            4,
            "/bin/sh",
            BufferKind::Terminal,
        );
        for i in 0..8 {
            sat.feed_bytes(format!("\x1b]133;A\x07$ p{i}\r\n").as_bytes());
        }
        assert_eq!(sat.history_size(), 4);
        let rows_before = sat.prompt_phys_rows.clone();
        let logical_before = sat.meta.prompt_lines.clone();
        assert!(!rows_before.is_empty());

        // Plain stdout containing "2J", stray 8-bit C1 byte `\x9b2J`, and OSC 2 title ending with "2J"
        // must NEVER falsely trigger clear_viewport_scroll or shift prompt_phys_rows.
        sat.feed_bytes(b"2J");
        sat.feed_bytes(b"2Jan");
        sat.feed_bytes(b"\x9b2J");
        sat.feed_bytes(b"\x1b]2;Branch 2J\x07");
        assert_eq!(sat.meta.title.as_deref(), Some("Branch 2J"));
        assert_eq!(
            sat.prompt_phys_rows, rows_before,
            "plain text '2Jan', stray 0x9b2J, and OSC title 'Branch 2J' must not shift prompt_phys_rows"
        );
        assert_eq!(sat.meta.prompt_lines, logical_before);

        // (b) Chunk-split `ESC[H ESC[2` + `J ESC[3J OSC133;A $ fresh` on saturated scrollback
        // must detect CSI 2 J across the split boundary and leave zero ghost prompts.
        sat.feed_bytes(b"\x1b[H\x1b[2");
        sat.feed_bytes(b"J\x1b[3J\x1b]133;A\x07$ fresh");
        assert_eq!(sat.history_size(), 0);
        assert_eq!(sat.prompt_phys_rows, vec![0]);
        assert_eq!(sat.meta.prompt_lines, vec![0]);

        // (c) Preceding newlines before a compound private mode (`?1049;2004h` / `?1049;1000l`)
        // must flush on the primary screen BEFORE entering alt-screen so primary scrollback
        // prompt alignment stays exact across alt-screen enter -> resize -> exit.
        let mut comp = TerminalSession::new_headless_with_scrollback(
            20,
            4,
            4,
            "/bin/sh",
            BufferKind::Terminal,
        );
        comp.feed_bytes(b"\x1b]133;A\x07$ p0\r\n");
        comp.feed_bytes(b"\x1b]133;A\x07$ p1\r\n");
        comp.feed_bytes(b"a\r\nb\r\nc\r\n");
        comp.feed_bytes(b"\x1b]133;A\x07$ p_keep\r\n");
        // Now feed newlines that evict oldest primary lines immediately followed by compound ?1049;2004h
        comp.feed_bytes(b"out1\r\nout2\r\n\x1b[?1049;2004h\x1b]133;A\x07alt_line\x1b[?1049;1000l");
        assert!(!comp.is_alt_screen());

        let (text, prompts) = comp.scrollback_text_with_prompts();
        let lines: Vec<&str> = text.lines().collect();
        let p1_idx = lines
            .iter()
            .position(|&l| l == "$ p1")
            .expect("$ p1 must remain in primary scrollback");
        let p_keep_idx = lines
            .iter()
            .position(|&l| l == "$ p_keep")
            .expect("$ p_keep must remain in primary scrollback");
        assert_eq!(
            prompts,
            vec![p1_idx, p_keep_idx],
            "expected prompt alignment on '$ p1' and '$ p_keep'; lines={lines:?}"
        );
        assert_eq!(comp.meta.prompt_lines, vec![p1_idx, p_keep_idx]);

        // (d) Preceding newlines before `CSI 2 J` + `CSI 3 J` flush first so eviction + clear stay exact
        // (without `CSI H`, cursor remains on row 3 so `$ clean` lands at row 3 with zero ghost prompts)
        comp.feed_bytes(b"n1\r\nn2\r\n\x1b[2J\x1b[3J\x1b]133;A\x07$ clean");
        assert_eq!(comp.history_size(), 0);
        assert_eq!(comp.prompt_phys_rows, vec![3]);
        assert_eq!(comp.meta.prompt_lines, vec![3]);

        // With `CSI H` preceding `CSI 2 J` + `CSI 3 J`, cursor homes to row 0 with zero ghost prompts
        comp.feed_bytes(b"\r\nn3\r\n\x1b[H\x1b[2J\x1b[3J\x1b]133;A\x07$ home");
        assert_eq!(comp.history_size(), 0);
        assert_eq!(comp.prompt_phys_rows, vec![0]);
        assert_eq!(comp.meta.prompt_lines, vec![0]);
    }

    #[test]
    fn osc133_prompt_refreshes_logical_index_when_text_wraps_above_before_alt_screen() {
        // 10-col terminal: mark prompt on row 2 (initially logical line 2), then move cursor home
        // and write 11 chars without newline so rows 0-1 merge via WRAPLINE into logical line 0
        // (shifting the prompt on row 2 to logical line 1). Entering alt-screen, resizing to 20 cols
        // (unwrapping rows 0-1 onto row 0 and moving the prompt to row 1), and exiting alt-screen
        // must remap `[c`/`]c` onto row 1 (`$ prompt`).
        let mut session = TerminalSession::new_headless(10, 6, "/bin/sh", BufferKind::Terminal);
        session.feed_bytes(b"\x1b[3;1H\x1b]133;A\x07$ prompt");
        assert_eq!(session.prompt_phys_rows, vec![2]);
        assert_eq!(session.meta.prompt_lines, vec![2]);

        // Wrap row 0 into row 1 and immediately enter alt-screen in the same chunk
        session.feed_bytes(b"\x1b[1;1H0123456789A\x1b[?1049h");
        assert!(session.is_alt_screen());

        // Resize to 20 cols while in alt-screen, then return to primary screen
        session.resize(20, 6);
        session.feed_bytes(b"\x1b[?1049l");
        assert!(!session.is_alt_screen());
        assert_eq!(session.prompt_phys_rows, vec![1]);
        assert_eq!(session.meta.prompt_lines, vec![1]);

        session.enter_vi_mode();
        session.vi_apply_motion(Motion::FileEnd, 1).unwrap();
        assert!(session.vi_jump_prompt(false));
        let snap = session.snapshot();
        let (vrow, _) = snap.vi_cursor.expect("vi cursor visible");
        assert_eq!(vrow, 1);
        let row_txt: String = snap.cells[vrow].iter().take(8).map(|c| c.ch).collect();
        assert_eq!(row_txt, "$ prompt");
        assert!(!session.vi_jump_prompt(false));
    }

    #[test]
    fn vi_jump_prompt_alt_screen_guard_ris_reset_and_csi_ed_cup_edge_cases() {
        // 1. vi_jump_prompt on alt-screen returns false WITHOUT enabling TermMode::VI
        let mut session = TerminalSession::new_headless(30, 6, "/bin/sh", BufferKind::Terminal);
        session.feed_bytes(b"\x1b]133;A\x07$ p0\r\n\x1b]133;A\x07$ p1\r\n\x1b[?1049h");
        assert!(session.is_alt_screen());
        assert!(!session.is_vi_mode());
        assert!(!session.vi_jump_prompt(false));
        assert!(!session.vi_jump_prompt(true));
        assert!(
            !session.is_vi_mode(),
            "vi_jump_prompt on alt-screen must not enable TermMode::VI"
        );

        // 2. RIS (`ESC c`) from alt-screen resets all primary prompt markers instead of restoring them
        session.feed_bytes(b"\x1bc");
        assert!(!session.is_alt_screen());
        assert!(session.prompt_phys_rows.is_empty());
        assert!(session.primary_logical_prompts.is_empty());
        assert!(session.meta.prompt_lines.is_empty());
        assert!(!session.vi_jump_prompt(false));
        session.exit_vi_mode();

        // 3. `CSI 2;0 J` and `CSI <70 zeroes>2 J` on saturated scrollback clear viewport cleanly
        for seq in [
            "\x1b[H\x1b[2;0J\x1b[3J\x1b]133;A\x07$ ok".to_string(),
            format!("\x1b[H\x1b[{}2J\x1b[3J\x1b]133;A\x07$ ok", "0".repeat(70)),
        ] {
            let mut sat = TerminalSession::new_headless_with_scrollback(
                30,
                4,
                4,
                "/bin/sh",
                BufferKind::Terminal,
            );
            for i in 0..8 {
                sat.feed_bytes(format!("\x1b]133;A\x07$ p{i}\r\n").as_bytes());
            }
            assert_eq!(sat.history_size(), 4);
            sat.feed_bytes(seq.as_bytes());
            assert_eq!(sat.history_size(), 0);
            assert_eq!(sat.prompt_phys_rows, vec![0]);
            assert_eq!(sat.meta.prompt_lines, vec![0]);
        }

        // 4. `b"\x1b[1;1H\n"` on saturated scrollback in one read vs split read must behave
        // identically (LF runs after CUP moves cursor to row 0, so zero lines scroll/evict).
        let make_sat = || {
            let mut s = TerminalSession::new_headless_with_scrollback(
                30,
                4,
                4,
                "/bin/sh",
                BufferKind::Terminal,
            );
            for i in 0..8 {
                s.feed_bytes(format!("\x1b]133;A\x07$ p{i}\r\n").as_bytes());
            }
            s
        };
        let mut combined = make_sat();
        let mut split = make_sat();
        let before = combined.prompt_phys_rows.clone();
        assert_eq!(combined.history_size(), 4);

        combined.feed_bytes(b"\x1b[1;1H\n");
        split.feed_bytes(b"\x1b[1;1H");
        split.feed_bytes(b"\n");

        assert_eq!(combined.prompt_phys_rows, before);
        assert_eq!(combined.prompt_phys_rows, split.prompt_phys_rows);
        assert_eq!(combined.meta.prompt_lines, split.meta.prompt_lines);

        // 5. Non-alt-screen private modes (`CSI ?25h`) must NOT trigger alt-screen rescan,
        // while compound `CSI ?1049;2004h` MUST.
        let mut scanner = VtSliceScanner::new();
        let actions_cursor: Vec<VtBoundaryAction> =
            b"\x1b[?25h".iter().map(|&b| scanner.step(b)).collect();
        assert!(actions_cursor.iter().all(|a| !matches!(
            a,
            VtBoundaryAction::FlushAfter {
                is_alt_screen_mode: true,
                ..
            }
        )));
        let actions_compound: Vec<VtBoundaryAction> = b"\x1b[?1049;2004h"
            .iter()
            .map(|&b| scanner.step(b))
            .collect();
        assert!(actions_compound.iter().any(|a| matches!(
            a,
            VtBoundaryAction::FlushAfter {
                is_alt_screen_mode: true,
                ..
            }
        )));

        // 6. Over-limit CSI (>32 param slots) is ignored by vte 0.15 and must NOT rebase prompts.
        let mut sat_over = make_sat();
        let over_before = sat_over.prompt_phys_rows.clone();
        let over_limit = format!("\x1b[2{}J", ";0".repeat(32));
        sat_over.feed_bytes(over_limit.as_bytes());
        assert_eq!(sat_over.prompt_phys_rows, over_before);

        // 7. RIS terminating an OSC or DCS string from alt-screen clears stale primary prompts.
        for seq in [b"\x1b]2;title\x1bc".as_slice(), b"\x1bP1$q\x1bc".as_slice()] {
            let mut s = TerminalSession::new_headless(30, 6, "/bin/sh", BufferKind::Terminal);
            s.feed_bytes(b"\x1b]133;A\x07$ p0\r\n\x1b[?1049h");
            assert!(s.is_alt_screen());
            s.feed_bytes(seq);
            assert!(!s.is_alt_screen());
            assert!(s.prompt_phys_rows.is_empty());
            assert!(s.meta.prompt_lines.is_empty());
        }
    }

    #[test]
    fn output_rev_search_snapshot_wrapline_unicode_alt_screen_and_vi_goto_abs_pos() {
        let mut session = TerminalSession::new_headless(10, 4, "/bin/sh", BufferKind::Terminal);
        assert_eq!(session.output_rev(), 0);

        // Empty feed and no-op resize do NOT bump output_rev.
        session.feed_bytes(b"");
        assert_eq!(session.output_rev(), 0);
        session.resize(10, 4);
        assert_eq!(session.output_rev(), 0);

        // Wrapped ASCII line across 2 physical rows (width 10):
        // row 0: "0123456789" (WRAPLINE)
        // row 1: "WRAP_TOKEN"
        // row 2: "a界e\u{0301}Z" (wide CJK + combining mark)
        // plus scrollback push so row 0 scrolls into history.
        session.feed_bytes("0123456789WRAP_TOKEN\r\na界e\u{0301}Z\r\nL3\r\nL4\r\nL5".as_bytes());
        let rev_after_feed = session.output_rev();
        assert!(rev_after_feed > 0);

        let snap = session.search_snapshot();
        assert_eq!(snap.output_rev, rev_after_feed);
        assert!(snap.history_size > 0);

        // Logical line 0 joined across 2 ASCII physical rows using zero-alloc fast path (`col_map: None`)
        assert_eq!(snap.lines[0].text, "0123456789WRAP_TOKEN");
        assert_eq!(snap.lines[0].segments.len(), 2);
        assert!(snap.lines[0].segments[0].col_map.is_none());
        assert!(snap.lines[0].segments[1].col_map.is_none());
        // Byte offset 10 ("WRAP_TOKEN") maps to (abs_phys_row=1, col=0), offset 15 ("TOKEN") -> (1, 5)
        assert_eq!(snap.lines[0].byte_offset_to_abs_pos(10), (1, 0));
        assert_eq!(snap.lines[0].byte_offset_to_abs_pos(15), (1, 5));

        // Logical line 1 has wide CJK `界` (cols 1..=2) + combining `e\u{0301}` (col 3) + `Z` (col 4)
        assert_eq!(snap.lines[1].text, "a界e\u{0301}Z");
        assert!(snap.lines[1].segments[0].col_map.is_some());
        let z_byte = snap.lines[1].text.find('Z').unwrap();
        assert_eq!(snap.lines[1].byte_offset_to_abs_pos(z_byte), (2, 4));

        // `vi_goto_abs_pos` jumps directly to wrapped row 1, col 5 with highlight active
        session.vi_goto_abs_pos(1, 5, Some("TOKEN"));
        assert!(session.is_vi_mode());
        assert_eq!(session.vi_cursor_abs_pos(), (1, 5));
        let rendered = session.snapshot();
        assert!(rendered.cells.iter().flatten().any(|c| c.search_match));

        // Out-of-bounds clamping never panics
        session.vi_goto_abs_pos(999_999, 999_999, None);
        assert!(session.is_vi_mode());

        // Resize bumps output_rev
        session.resize(12, 4);
        assert!(session.output_rev() > rev_after_feed);

        // Alt-screen agent (`history_size == 0`) works identically
        let mut agent = TerminalSession::new_headless(20, 4, "claude", BufferKind::Agent);
        agent.feed_bytes(b"\x1b[?1049h\x1b[2;1Halt_agent_match");
        assert!(agent.is_alt_screen());
        let alt_snap = agent.search_snapshot();
        assert_eq!(alt_snap.history_size, 0);
        let hit_line = alt_snap
            .lines
            .iter()
            .find(|l| l.text.contains("alt_agent_match"))
            .expect("alt-screen line should appear in snapshot");
        let off = hit_line.text.find("match").unwrap();
        let (r, c) = hit_line.byte_offset_to_abs_pos(off);
        assert_eq!((r, c), (1, 10));
        agent.vi_goto_abs_pos(r, c, Some("match"));
        assert_eq!(agent.vi_cursor_abs_pos(), (1, 10));
    }

    #[test]
    fn restart_ignores_osc7_overwritten_cwd_and_uses_launch_cwd() {
        let base =
            std::env::temp_dir().join(format!("vix_restart_launch_cwd_{}", std::process::id()));
        let orig_dir = base.join("orig");
        let spoof_dir = base.join("spoof");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&orig_dir).unwrap();
        std::fs::create_dir_all(&spoof_dir).unwrap();
        let orig_canon = std::fs::canonicalize(&orig_dir).unwrap();

        let mut session = TerminalSession::spawn(
            Some("sh -c \"pwd\""),
            Some(&orig_dir),
            80,
            24,
            BufferKind::Terminal,
        )
        .expect("spawn initial sh");
        // Wait for initial process exit and PTY reader EOF.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while session.is_live() && std::time::Instant::now() < deadline {
            let _ = session.poll();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(session.meta.exited.is_some());

        // Untrusted child output attempts to redirect cwd via OSC 7.
        let osc7 = format!("\x1b]7;file://{}\x07", spoof_dir.display());
        session.feed_bytes(osc7.as_bytes());
        assert_eq!(session.meta.cwd.as_deref(), Some(spoof_dir.as_path()));
        assert_eq!(session.meta.launch_cwd.as_deref(), Some(orig_dir.as_path()));

        // Restart must respawn in `launch_cwd`, not the OSC-7 spoofed path.
        session.restart(80, 24, false).expect("restart sh");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while session.is_live() && std::time::Instant::now() < deadline {
            let _ = session.poll();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(session.meta.exited.is_some());
        let out = session.scrollback_text();
        assert!(
            out.contains(&orig_canon.to_string_lossy().to_string())
                || out.contains(&orig_dir.to_string_lossy().to_string()),
            "expected restarted pwd to match orig dir ({orig_canon:?}), got: {out:?}"
        );
        assert!(
            !out.contains("spoof"),
            "restarted process must not run in OSC-7 spoofed directory: {out:?}"
        );
        assert_eq!(session.meta.launch_cwd.as_deref(), Some(orig_dir.as_path()));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn osc7577_session_mac_replay_window_clear_and_forged_rejection() {
        use crate::osc::{encode_osc7577, encode_osc7577_clear};

        let mut session = TerminalSession::new_headless(40, 8, "claude", BufferKind::Agent);
        session.set_osc7577_token("test-session-token-64");
        let now = 1_700_000_500u64;

        // 1. Forged MAC (wrong token) is silently ignored
        let forged = encode_osc7577(
            100,
            now,
            &["evil", "--pwn"],
            None,
            Some("evil"),
            None,
            "wrong-token",
        );
        session.feed_bytes_at(forged.as_bytes(), now);
        assert!(session.meta.resume.is_none());

        // 2. Stale timestamp (>60s in past or future) is silently ignored
        let stale_past = encode_osc7577(
            100,
            now - 61,
            &["claude", "--resume", "old"],
            None,
            Some("claude"),
            Some("old"),
            "test-session-token-64",
        );
        session.feed_bytes_at(stale_past.as_bytes(), now);
        assert!(session.meta.resume.is_none());

        let stale_future = encode_osc7577(
            100,
            now + 61,
            &["claude", "--resume", "future"],
            None,
            Some("claude"),
            Some("future"),
            "test-session-token-64",
        );
        session.feed_bytes_at(stale_future.as_bytes(), now);
        assert!(session.meta.resume.is_none());

        // 3. Exact 60s boundary with valid MAC is accepted
        let valid_edge = encode_osc7577(
            100,
            now - 60,
            &["claude", "--resume", "sess-edge"],
            Some(Path::new("/tmp/repo")),
            Some("claude"),
            Some("sess-edge"),
            "test-session-token-64",
        );
        session.feed_bytes_at(valid_edge.as_bytes(), now);
        assert_eq!(
            session.meta.resume,
            Some(ResumeMetadata {
                argv: vec!["claude".into(), "--resume".into(), "sess-edge".into()],
                cwd: Some(PathBuf::from("/tmp/repo")),
                app: Some("claude".into()),
                session_id: Some("sess-edge".into()),
                updated_at: now - 60,
            })
        );

        // 4. Forged clear=1 does NOT clear valid resume metadata
        let forged_clear = encode_osc7577_clear(100, now, "wrong-token");
        session.feed_bytes_at(forged_clear.as_bytes(), now);
        assert!(session.meta.resume.is_some());

        // 5. Stale clear=1 does NOT clear valid resume metadata
        let stale_clear = encode_osc7577_clear(100, now - 61, "test-session-token-64");
        session.feed_bytes_at(stale_clear.as_bytes(), now);
        assert!(session.meta.resume.is_some());

        // 6. Valid clear=1 clears resume metadata
        let valid_clear = encode_osc7577_clear(100, now, "test-session-token-64");
        session.feed_bytes_at(valid_clear.as_bytes(), now);
        assert!(session.meta.resume.is_none());
    }

    #[test]
    fn osc7577_pty_env_injection_direct_argv_resume_and_token_rotation() {
        use crate::osc::encode_osc7577;
        use std::time::{Duration, Instant};

        // 1. Spawn a real PTY that prints OSC7577_TOKEN and VIX_TERMINAL
        let mut session = TerminalSession::spawn(
            Some(
                "sh -c \"printf 'TOK=%s|VIX=%s\\n' \\\"$OSC7577_TOKEN\\\" \\\"$VIX_TERMINAL\\\"\"",
            ),
            None,
            120,
            8,
            BufferKind::Agent,
        )
        .expect("spawn PTY");
        let initial_token = session.osc7577_token().to_string();
        assert_eq!(initial_token.len(), 64);
        assert!(
            initial_token
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        );

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            session.poll();
            if session.meta.exited.is_some() && session.scrollback_text().contains(&initial_token) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let text = session.scrollback_text();
        assert!(
            text.contains(&format!("TOK={initial_token}|VIX=1")),
            "child PTY must receive OSC7577_TOKEN and VIX_TERMINAL=1, got: {text:?}"
        );
        assert_eq!(session.meta.exited, Some(0));

        // 2. Feed an authenticated OSC 7577 resume record whose argv contains spaces & semicolons
        //    so we prove direct CommandBuilder exec (NEVER via `/bin/sh -lc`)!
        let tmp_dir = std::env::temp_dir();
        let now = current_epoch_secs();
        let resume_wire = encode_osc7577(
            1234,
            now,
            &[
                "printf",
                "DIRECT=[%s]|[%s]\\n",
                "hello world; echo SHELL_INJECTED",
                "a && b | c",
            ],
            Some(&tmp_dir),
            Some("test-agent"),
            Some("sess-direct"),
            &initial_token,
        );
        session.feed_bytes_at(resume_wire.as_bytes(), now);
        assert!(session.meta.resume.is_some());

        // 3. Restart with force_fresh = false -> executes resume.argv directly and rotates token!
        session
            .restart(120, 8, false)
            .expect("resumed restart should succeed");
        let rotated_token = session.osc7577_token().to_string();
        assert_eq!(rotated_token.len(), 64);
        assert_ne!(
            rotated_token, initial_token,
            "OSC7577_TOKEN must rotate on every restart"
        );
        assert!(session.meta.exited.is_none());
        assert!(session.meta.resume.is_none());

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            session.poll();
            if session.meta.exited.is_some()
                && session
                    .scrollback_text()
                    .contains("DIRECT=[hello world; echo SHELL_INJECTED]|[a && b | c]")
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let resumed_text = session.scrollback_text();
        assert!(
            resumed_text.contains("DIRECT=[hello world; echo SHELL_INJECTED]|[a && b | c]"),
            "resume must exec argv directly without shell parsing, got: {resumed_text:?}"
        );
        session.kill();
    }

    #[test]
    fn comment_anchors_scrollback_eviction_csi3j_ris_resize_and_jump() {
        // Small scrollback limit (6) so eviction is deterministic
        let mut session =
            TerminalSession::new_headless_with_scrollback(20, 4, 6, "claude", BufferKind::Agent);
        for i in 0..8 {
            session.feed_bytes(format!("line_{i:02}\r\n").as_bytes());
        }
        assert_eq!(session.evicted_rows(), 0);
        // Line 0 is in scrollback at abs_row = 0; line 5 is at abs_row = 5
        assert_eq!(session.vi_line_text_at_abs_row(0), "line_00");
        assert_eq!(session.vi_line_text_at_abs_row(5), "line_05");

        session.add_comment_anchor(TerminalCommentAnchor {
            comment_id: 1,
            monotonic_row: 0,
            end_monotonic_row: 0,
            detached: false,
            in_alt_screen: false,
            line_text: "line_00".to_string(),
            body: "first comment".to_string(),
            resolved: false,
            delivered: false,
            author: "human".to_string(),
            store_path: None,
        });
        session.add_comment_anchor(TerminalCommentAnchor {
            comment_id: 2,
            monotonic_row: 5,
            end_monotonic_row: 5,
            detached: false,
            in_alt_screen: false,
            line_text: "line_05".to_string(),
            body: "second comment".to_string(),
            resolved: false,
            delivered: false,
            author: "human".to_string(),
            store_path: None,
        });

        assert_eq!(session.comment_at_abs_row(0).unwrap().comment_id, 1);
        assert_eq!(session.comment_at_abs_row(5).unwrap().comment_id, 2);
        assert_eq!(session.detached_comment_count(), 0);

        // Visible comments at bottom vs scrolled to top
        session.enter_vi_mode();
        session.scroll_top();
        let vis_top = session.visible_comments_for_snapshot();
        assert_eq!(vis_top.len(), 1);
        assert_eq!(vis_top[0].0, 0);
        assert_eq!(vis_top[0].1.comment_id, 1);

        // Jump forward & backward across anchored rows
        session.vi_goto_abs_pos(0, 0, None);
        assert!(session.vi_jump_comment(true));
        assert_eq!(session.vi_cursor_abs_pos().0, 5);
        // Forward wraps back to 0
        assert!(session.vi_jump_comment(true));
        assert_eq!(session.vi_cursor_abs_pos().0, 0);
        // Backward wraps to 5
        assert!(session.vi_jump_comment(false));
        assert_eq!(session.vi_cursor_abs_pos().0, 5);
        assert!(session.vi_jump_comment(false));
        assert_eq!(session.vi_cursor_abs_pos().0, 0);

        // Push past scrollback_limit (6): evicts line_00 (monotonic_row = 0), keeps line_05 (monotonic_row = 5)
        for i in 8..11 {
            session.feed_bytes(format!("line_{i:02}\r\n").as_bytes());
        }
        assert!(session.evicted_rows() >= 2);
        assert_eq!(
            session.comments().len(),
            2,
            "eviction must never delete comments"
        );
        assert!(session.comment_by_id(1).unwrap().detached);
        assert!(!session.comment_by_id(2).unwrap().detached);
        assert_eq!(session.detached_comment_count(), 1);
        let live_row_2 = session
            .comment_anchor_abs_row(session.comment_by_id(2).unwrap())
            .unwrap();
        assert_eq!(session.vi_line_text_at_abs_row(live_row_2), "line_05");

        // CSI 3 J detaches remaining primary comment without deleting it
        session.feed_bytes(b"\x1b[3J");
        assert_eq!(session.comments().len(), 2);
        assert!(session.comment_by_id(2).unwrap().detached);
        assert_eq!(session.detached_comment_count(), 2);
        assert!(!session.vi_jump_comment(true));

        // Resize logical-line remap (direct primary screen + deferred alt-screen resize)
        let mut resizable = TerminalSession::new_headless(40, 6, "claude", BufferKind::Agent);
        resizable.feed_bytes(b"0123456789abcdefghij0123456789\r\nTARGET_LINE\r\nAFTER_LINE\r\n");
        let target_row = (0..6)
            .find(|&r| resizable.vi_line_text_at_abs_row(r) == "TARGET_LINE")
            .unwrap();
        assert_eq!(target_row, 1);
        resizable.add_comment_anchor(TerminalCommentAnchor {
            comment_id: 10,
            monotonic_row: target_row as u64,
            end_monotonic_row: target_row as u64,
            detached: false,
            in_alt_screen: false,
            line_text: "TARGET_LINE".to_string(),
            body: "tracks across reflow".to_string(),
            resolved: false,
            delivered: false,
            author: "human".to_string(),
            store_path: None,
        });
        // Narrow to 10 cols: logical line 0 (30 chars) wraps into 3 physical rows -> TARGET_LINE moves to row 3
        resizable.resize(10, 6);
        let remapped = resizable
            .comment_anchor_abs_row(resizable.comment_by_id(10).unwrap())
            .expect("comment should stay attached after width resize");
        assert_eq!(remapped, 3);
        assert_eq!(resizable.vi_line_text_at_abs_row(remapped), "TARGET_LINE");

        // Enter alt-screen, widen back to 40 cols, exit alt-screen -> deferred remap moves back to row 1
        resizable.feed_bytes(b"\x1b[?1049h");
        assert!(resizable.is_alt_screen());
        resizable.resize(40, 6);
        resizable.feed_bytes(b"\x1b[?1049l");
        assert!(!resizable.is_alt_screen());
        let restored = resizable
            .comment_anchor_abs_row(resizable.comment_by_id(10).unwrap())
            .expect("comment should remap upon returning from alt-screen");
        assert_eq!(restored, 1);
        assert_eq!(resizable.vi_line_text_at_abs_row(restored), "TARGET_LINE");

        // RIS (`ESC c`) detaches without deleting
        resizable.feed_bytes(b"\x1bc");
        assert_eq!(resizable.comments().len(), 1);
        assert!(resizable.comment_by_id(10).unwrap().detached);
    }

    #[test]
    fn extract_file_target_parses_colon_line_col_hash_l_diff_prefixes_markdown_and_osc8_hyperlinks()
    {
        let base = std::env::temp_dir().join(format!(
            "vix_file_target_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let app_rs = base.join("crates/vix-core/src/app.rs");
        let main_rs = base.join("src/main.rs");
        let nested_rs = base.join("src/deeply/nested/module.rs");
        for p in [&app_rs, &main_rs, &nested_rs] {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "fn main() {}\n").unwrap();
        }
        let app_canon = std::fs::canonicalize(&app_rs).unwrap();
        let main_canon = std::fs::canonicalize(&main_rs).unwrap();
        let nested_canon = std::fs::canonicalize(&nested_rs).unwrap();
        let roots: [&Path; 1] = [base.as_path()];

        let mut session = TerminalSession::new_headless(120, 12, "agent", BufferKind::Agent);
        session.feed_bytes(b"crates/vix-core/src/app.rs:146:12\r\n");
        session.feed_bytes(b"b/src/main.rs:42\r\n");
        let md_link = format!("[main.rs](file://{}#L18-L24)\r\n", main_canon.display());
        session.feed_bytes(md_link.as_bytes());
        let osc8 = format!(
            "\x1b]8;;file://{}#L9C4\x1b\\main.rs\x1b]8;;\x1b\\\r\n",
            main_canon.display()
        );
        session.feed_bytes(osc8.as_bytes());
        session.feed_bytes(b"error: failed 12:34:56 /nonexistent/foo.rs\r\n");

        // 1. colon line:col
        let t1 = session.file_target_at_viewport(5, 1, &roots).unwrap();
        assert_eq!(t1.path, app_canon);
        assert_eq!(t1.line, Some(146));
        assert_eq!(t1.col, Some(12));

        // 2. diff prefix b/
        let t2 = session.file_target_at_viewport(4, 2, &roots).unwrap();
        assert_eq!(t2.path, main_canon);
        assert_eq!(t2.line, Some(42));
        assert_eq!(t2.col, None);

        // 3. markdown file:// link with #L18-L24
        let t3 = session.file_target_at_viewport(3, 3, &roots).unwrap();
        assert_eq!(t3.path, main_canon);
        assert_eq!(t3.line, Some(18));
        assert_eq!(t3.col, None);

        // 4. OSC 8 hyperlink with #L9C4 + TermCell.underline == true
        let t4 = session.file_target_at_viewport(2, 4, &roots).unwrap();
        assert_eq!(t4.path, main_canon);
        assert_eq!(t4.line, Some(9));
        assert_eq!(t4.col, Some(4));
        let snap = session.snapshot();
        assert!(snap.cells[3][0].underline);
        assert!(snap.cells[3][0].hyperlink.is_some());

        // 5. Non-existent tokens -> None
        assert_eq!(session.file_target_at_viewport(2, 5, &roots), None);
        assert_eq!(session.file_target_at_viewport(16, 5, &roots), None);
        assert_eq!(session.file_target_at_viewport(26, 5, &roots), None);

        // 6. Soft-wrapped path across narrow 24-col terminal
        let mut narrow = TerminalSession::new_headless(24, 6, "agent", BufferKind::Agent);
        narrow.feed_bytes(b"src/deeply/nested/module.rs:17");
        let w_top = narrow.file_target_at_viewport(5, 1, &roots).unwrap();
        let w_bot = narrow.file_target_at_viewport(3, 2, &roots).unwrap();
        assert_eq!(w_top.path, nested_canon);
        assert_eq!(w_top.line, Some(17));
        assert_eq!(w_top.col, None);
        assert_eq!(w_bot, w_top);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn file_target_handles_wide_char_spacer_cells_without_panic_and_skips_false_markdown_spans() {
        let base = std::env::temp_dir().join(format!(
            "vix_file_target_wide_md_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let cjk_main = base.join("日本語/main.rs");
        let plain_main = base.join("src/main.rs");
        for p in [&cjk_main, &plain_main] {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "fn main() {}\n").unwrap();
        }
        let cjk_canon = std::fs::canonicalize(&cjk_main).unwrap();
        let plain_canon = std::fs::canonicalize(&plain_main).unwrap();
        let roots: [&Path; 1] = [base.as_path()];

        let mut session = TerminalSession::new_headless(120, 8, "agent", BufferKind::Agent);
        session.feed_bytes("日本語/main.rs:7\r\n".as_bytes());
        session.feed_bytes("🔥 prose\r\n".as_bytes());
        let line = format!(
            "[INFO] see [src/main.rs](file://{}#L18)\r\n",
            plain_canon.display()
        );
        session.feed_bytes(line.as_bytes());

        // Wide CJK cells occupy cols 1..=2, 3..=4, 5..=6 (1-based)
        for col in 1..=6u16 {
            let t = session
                .file_target_at_viewport(col, 1, &roots)
                .expect("both lead and spacer cells of wide CJK path should resolve");
            assert_eq!(t.path, cjk_canon);
            assert_eq!(t.line, Some(7));
            assert_eq!(t.col, None);
        }

        // Wide emoji lead (col 1) and spacer (col 2) must not panic
        assert_eq!(session.file_target_at_viewport(1, 2, &roots), None);
        assert_eq!(session.file_target_at_viewport(2, 2, &roots), None);

        // False-positive earlier `[INFO]` and `see` must return None; actual link resolves
        assert_eq!(session.file_target_at_viewport(3, 3, &roots), None); // inside `[INFO]`
        assert_eq!(session.file_target_at_viewport(9, 3, &roots), None); // inside `see`
        let linked = session
            .file_target_at_viewport(15, 3, &roots)
            .expect("clicking inside real markdown link should resolve");
        assert_eq!(linked.path, plain_canon);
        assert_eq!(linked.line, Some(18));
        assert_eq!(linked.col, None);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn parse_markdown_link_supports_balanced_parens_and_osc8_preserves_semicolon() {
        let base =
            std::env::temp_dir().join(format!("vix_term_link_parens_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let route = base.join("app/(auth)/page.tsx");
        let semi = base.join("report;");
        std::fs::create_dir_all(route.parent().unwrap()).unwrap();
        std::fs::write(&route, "export default function Page() {}\n").unwrap();
        std::fs::write(&semi, "ok\n").unwrap();
        let route_canon = std::fs::canonicalize(&route).unwrap();
        let semi_canon = std::fs::canonicalize(&semi).unwrap();
        let roots: [&Path; 1] = [base.as_path()];

        let mut session = TerminalSession::new_headless(120, 4, "agent", BufferKind::Agent);
        session.feed_bytes(b"[route](app/(auth)/page.tsx)\r\n");
        let osc8 = format!(
            "\x1b]8;;file://{}\x1b\\open\x1b]8;;\x1b\\\r\n",
            semi_canon.display()
        );
        session.feed_bytes(osc8.as_bytes());

        let md_target = session
            .file_target_at_viewport(3, 1, &roots)
            .expect("markdown link with balanced parens should resolve");
        assert_eq!(md_target.path, route_canon);

        let osc_target = session
            .file_target_at_viewport(2, 2, &roots)
            .expect("OSC 8 file:// URI with trailing semicolon should resolve");
        assert_eq!(osc_target.path, semi_canon);

        let _ = std::fs::remove_dir_all(&base);
    }
}
