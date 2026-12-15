//! Terminal & agent buffer engine backed by `alacritty_terminal` and `portable-pty`.
//!
//! Designed strictly inside `vix-core` with zero TUI/rendering crate dependencies.
//! PTY reads run on a dedicated lightweight thread feeding an `mpsc` channel so
//! UI rendering and polling never contend on a mutex.

use crate::key::{KeyCode, KeyEvent};
use crate::osc::{AgentState, AttentionKind, OscEvent, OscInterceptor, ProgressState, PromptZone};
use alacritty_terminal::event::{Event as TermEvent, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config as TermConfig, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color as AnsiColor, NamedColor, Processor};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex};

/// Kind of buffer managed by the workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BufferKind {
    #[default]
    File,
    Terminal,
    Agent,
}

/// Metadata tracked for a terminal or agent buffer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalMeta {
    pub kind: BufferKind,
    pub title: Option<String>,
    pub custom_name: Option<String>,
    pub cwd: Option<PathBuf>,
    pub command: String,
    pub status: AgentState,
    pub attention_kind: Option<AttentionKind>,
    pub status_msg: Option<String>,
    pub progress: Option<u8>,
    pub needs_attention: bool,
    pub exited: Option<i32>,
    pub last_exit_code: Option<i32>,
    pub prompt_lines: Vec<usize>,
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
        Self {
            kind: promoted_kind,
            title: None,
            custom_name: None,
            cwd,
            command,
            status: AgentState::Idle,
            attention_kind: None,
            status_msg: None,
            progress: None,
            needs_attention: false,
            exited: None,
            last_exit_code: None,
            prompt_lines: Vec::new(),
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TermColor {
    #[default]
    Default,
    Named(u8),
    Indexed(u8),
    Rgb(u8, u8, u8),
}

/// Single rendered cell snapshot from the terminal grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermCell {
    pub ch: char,
    pub zerowidth: Option<Vec<char>>,
    pub fg: TermColor,
    pub bg: TermColor,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub dim: bool,
    pub inverse: bool,
    pub wide_spacer: bool,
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
        }
    }
}

/// Immutable snapshot of the visible terminal grid for rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermSnapshot {
    pub rows: usize,
    pub cols: usize,
    pub cells: Vec<Vec<TermCell>>,
    pub cursor: (usize, usize),
    pub cursor_visible: bool,
    pub in_alt_screen: bool,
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

/// Live or headless terminal/agent session wrapping `alacritty_terminal::Term` and an optional PTY.
pub struct TerminalSession {
    term: Term<PtyEventListener>,
    processor: Processor,
    osc: OscInterceptor,
    pub meta: TerminalMeta,
    cols: u16,
    rows: u16,
    scrollback_limit: usize,
    prompt_phys_rows: Vec<usize>,
    master: Option<Box<dyn MasterPty + Send>>,
    writer_tx: Option<SyncSender<Vec<u8>>>,
    event_writer_tx: Arc<Mutex<Option<SyncSender<Vec<u8>>>>>,
    captured_pty_writes: Option<Arc<Mutex<Vec<Vec<u8>>>>>,
    child: Option<Box<dyn Child + Send + Sync>>,
    rx: Option<Receiver<PtyMsg>>,
    eof_seen: bool,
    pending_outcome: PollOutcome,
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

        let (mut cmd_builder, display_cmd) = build_pty_command(command);
        if let Some(dir) = cwd {
            cmd_builder.cwd(dir);
        }
        cmd_builder.env("TERM", "xterm-256color");
        cmd_builder.env("COLORTERM", "truecolor");
        cmd_builder.env("VIX_TERMINAL", "1");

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
            meta: TerminalMeta::new(display_cmd, kind, cwd.map(Path::to_path_buf)),
            cols,
            rows,
            scrollback_limit: Self::DEFAULT_SCROLLBACK,
            prompt_phys_rows: Vec::new(),
            master: Some(pair.master),
            writer_tx: Some(writer_tx),
            event_writer_tx,
            captured_pty_writes: None,
            child: Some(child),
            rx: Some(rx),
            eof_seen: false,
            pending_outcome: PollOutcome::default(),
        })
    }

    /// Create a headless terminal session with no spawned PTY (ideal for deterministic tests).
    pub fn new_headless(cols: u16, rows: u16, command: &str, kind: BufferKind) -> Self {
        Self::new_headless_with_scrollback(cols, rows, Self::DEFAULT_SCROLLBACK, command, kind)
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
            meta: TerminalMeta::new(command, kind, None),
            cols,
            rows,
            scrollback_limit,
            prompt_phys_rows: Vec::new(),
            master: None,
            writer_tx: None,
            event_writer_tx,
            captured_pty_writes: Some(captured_pty_writes),
            child: None,
            rx: None,
            eof_seen: false,
            pending_outcome: PollOutcome::default(),
        }
    }

    /// Returns `true` when DECCKM (Application Cursor Keys) mode is active.
    pub fn app_cursor_mode(&self) -> bool {
        self.term.mode().contains(TermMode::APP_CURSOR)
    }

    /// Returns `true` when bracketed paste mode (`CSI ? 2004 h`) is active.
    pub fn bracketed_paste_mode(&self) -> bool {
        self.term.mode().contains(TermMode::BRACKETED_PASTE)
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
        let outcome = self.feed_bytes_inner(bytes);
        self.pending_outcome.merge(outcome.clone());
        outcome
    }

    fn feed_bytes_inner(&mut self, bytes: &[u8]) -> PollOutcome {
        if bytes.is_empty() {
            return PollOutcome::default();
        }

        let mut outcome = PollOutcome {
            dirty: true,
            attention_toast: None,
            exited: None,
        };

        // Process slices bounded by OSC terminators (BEL `0x07`, 7-bit ST `\x1b\\`,
        // 8-bit ST `0x9c`) so cursor-relative events like `OSC 133;A` capture the
        // exact cursor row even when multiple prompts arrive in one PTY chunk.
        let mut start = 0;
        for (idx, &b) in bytes.iter().enumerate() {
            if matches!(b, 0x07 | 0x9c | b'\\') {
                self.feed_slice(&bytes[start..=idx], &mut outcome);
                start = idx + 1;
            }
        }
        if start < bytes.len() {
            self.feed_slice(&bytes[start..], &mut outcome);
        }

        outcome
    }

    fn feed_slice(&mut self, slice: &[u8], outcome: &mut PollOutcome) {
        let events = self.osc.feed(slice);
        let hist_before = self.term.grid().history_size();
        let in_alt_before = self.term.mode().contains(TermMode::ALT_SCREEN);
        let cursor_line_before = self.term.grid().cursor.point.line.0.max(0) as usize;
        let screen_lines = self.term.grid().screen_lines();

        self.processor.advance(&mut self.term, slice);

        let mut prompts_changed = false;
        if !in_alt_before
            && !self.term.mode().contains(TermMode::ALT_SCREEN)
            && !self.prompt_phys_rows.is_empty()
            && self.scrollback_limit > 0
        {
            let hist_after = self.term.grid().history_size();
            if hist_after == self.scrollback_limit {
                let grew = hist_after.saturating_sub(hist_before);
                let newlines = slice.iter().filter(|&&b| b == b'\n').count();
                let headroom = screen_lines
                    .saturating_sub(1)
                    .saturating_sub(cursor_line_before);
                let scrolled = newlines.saturating_sub(headroom);
                let evicted = scrolled.saturating_sub(grew);
                if evicted > 0 {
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
                        let grid = self.term.grid();
                        let phys_row = grid
                            .history_size()
                            .saturating_add(grid.cursor.point.line.0.max(0) as usize);
                        if self.prompt_phys_rows.last().copied() != Some(phys_row) {
                            self.prompt_phys_rows.push(phys_row);
                            prompts_changed = true;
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
            }
        }

        if prompts_changed {
            self.meta.prompt_lines = self.compute_logical_prompt_lines();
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

        for chunk in pending_chunks {
            let sub = self.feed_bytes_inner(&chunk);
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
        let Some(writer_tx) = self.writer_tx.as_ref() else {
            return Err("terminal session has no active PTY writer".to_string());
        };
        match writer_tx.try_send(bytes.to_vec()) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err("Terminal input buffer full".to_string()),
            Err(TrySendError::Disconnected(_)) => {
                Err("terminal session PTY writer closed".to_string())
            }
        }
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
        let logical_prompts_before = if !self.prompt_phys_rows.is_empty() {
            Some(self.compute_logical_prompt_lines())
        } else {
            None
        };
        self.cols = cols;
        self.rows = rows;
        let dims = TerminalDimensions::new(cols as usize, rows as usize);
        self.term.resize(dims);
        if let Some(logical_prompts) = logical_prompts_before {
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
                .into_iter()
                .filter_map(|lp| logical_to_first_phys.get(lp).copied())
                .collect();
            self.meta.prompt_lines = self.compute_logical_prompt_lines();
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

    pub fn snapshot(&self) -> TermSnapshot {
        let grid = self.term.grid();
        let rows = grid.screen_lines();
        let cols = grid.columns();
        let mut cells = Vec::with_capacity(rows);

        for row_idx in 0..rows {
            let grid_row = &grid[Line(row_idx as i32)];
            let mut row_cells = Vec::with_capacity(cols);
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
                row_cells.push(TermCell {
                    ch,
                    zerowidth,
                    fg: map_ansi_color(cell.fg),
                    bg: map_ansi_color(cell.bg),
                    bold: flags.contains(Flags::BOLD),
                    italic: flags.contains(Flags::ITALIC),
                    underline: flags.intersects(Flags::ALL_UNDERLINES),
                    dim: flags.contains(Flags::DIM),
                    inverse: flags.contains(Flags::INVERSE),
                    wide_spacer: flags.contains(Flags::WIDE_CHAR_SPACER),
                });
            }
            cells.push(row_cells);
        }

        let cursor_pt = grid.cursor.point;
        let cursor_row = (cursor_pt.line.0.max(0) as usize).min(rows.saturating_sub(1));
        let cursor_col = cursor_pt.column.0.min(cols.saturating_sub(1));
        let mode = *self.term.mode();

        TermSnapshot {
            rows,
            cols,
            cells,
            cursor: (cursor_row, cursor_col),
            cursor_visible: mode.contains(TermMode::SHOW_CURSOR),
            in_alt_screen: mode.contains(TermMode::ALT_SCREEN),
        }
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
}
