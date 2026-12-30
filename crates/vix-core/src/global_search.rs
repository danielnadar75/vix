//! Unified streaming global search engine (`vix-core`).
//!
//! Searches live open `Rope` buffers, live Agents & Terminals (via `output_rev`-cached
//! `TerminalSearchSnapshot`s), and project disk files (via `ignore::WalkParallel` +
//! `grep-searcher` + `grep-regex`) with zero TUI dependencies.

use crate::buffer::Buffer;
use crate::layout_tree::DocId;
use crate::prompt::PromptState;
use crate::terminal_buf::{BufferKind, TerminalSearchSnapshot, TerminalSession};
use grep_matcher::Matcher;
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use grep_searcher::{BinaryDetection, MmapChoice, Searcher, SearcherBuilder, Sink, SinkMatch};
use ignore::{WalkBuilder, WalkState};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Hard cap on total hits streamed for a single search query.
pub const MAX_HITS: usize = 1_000;
/// Streaming batch size sent over the bounded worker channel.
pub const BATCH_SIZE: usize = 32;
/// Typing debounce delay (milliseconds) before launching a new background search.
pub const DEBOUNCE_MS: u64 = 45;
/// Bounded channel capacity between search worker threads and the UI state.
const RESULT_CHANNEL_CAPACITY: usize = 64;
/// Maximum byte length of a single hit snippet (UTF-8 char-boundary safe).
const MAX_SNIPPET_BYTES: usize = 240;
/// Maximum byte length of `GlobalSearchHit::matched_text` for post-jump highlighting.
const MAX_MATCHED_TEXT_BYTES: usize = 128;
/// Number of context lines shown above and below the match in `SearchPreview`.
const PREVIEW_CONTEXT_LINES: usize = 6;
/// Maximum bytes read around `line_byte_offset` when building a disk-file preview.
const PREVIEW_DISK_READ_BYTES: usize = 6 * 1024;
/// Maximum per-line heap buffer allowed in `grep-searcher` (4 MiB) to prevent OOM on
/// multi-GB single-line files without NUL bytes.
const SEARCHER_HEAP_LIMIT_BYTES: usize = 4 * 1024 * 1024;
/// Line byte-length threshold above which `DiskHitSink::matched` slices a bounded UTF-8 window
/// around the match instead of allocating a lossy string over the entire line.
const BOUNDED_LINE_WINDOW_THRESHOLD: usize = 4096;
/// Byte context retained on each side of a match when slicing huge lines before UTF-8 conversion.
const BOUNDED_LINE_CONTEXT_BYTES: usize = 512;

/// Scope filter controlling which sources participate in unified global search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum GlobalSearchFilter {
    #[default]
    All,
    Files,
    Buffers,
    Agents,
    Terminals,
}

impl GlobalSearchFilter {
    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Files,
            Self::Files => Self::Buffers,
            Self::Buffers => Self::Agents,
            Self::Agents => Self::Terminals,
            Self::Terminals => Self::All,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::All => Self::Terminals,
            Self::Files => Self::All,
            Self::Buffers => Self::Files,
            Self::Agents => Self::Buffers,
            Self::Terminals => Self::Agents,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Files => "Files",
            Self::Buffers => "Buffers",
            Self::Agents => "Agents",
            Self::Terminals => "Terminals",
        }
    }
}

/// Case-sensitivity mode for unified global search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SearchCaseMode {
    #[default]
    Smart,
    Sensitive,
    Insensitive,
}

impl SearchCaseMode {
    pub fn next(self) -> Self {
        match self {
            Self::Smart => Self::Sensitive,
            Self::Sensitive => Self::Insensitive,
            Self::Insensitive => Self::Smart,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Smart => "Smart",
            Self::Sensitive => "Exact",
            Self::Insensitive => "Ignore",
        }
    }
}

/// Destination metadata for a unified search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchTarget {
    DiskFile {
        path: PathBuf,
        rel_path: String,
        line_byte_offset: u64,
    },
    OpenBuffer {
        doc_id: DocId,
        display_name: String,
        path: Option<PathBuf>,
        is_dirty: bool,
    },
    Terminal {
        doc_id: DocId,
        kind: BufferKind,
        title: String,
        abs_phys_row: usize,
        phys_col: usize,
        history_at_capture: usize,
        evicted_at_capture: usize,
        in_alt_screen: bool,
    },
}

/// A single unified search hit across disk files, open buffers, agents, or terminals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalSearchHit {
    pub target: SearchTarget,
    /// 0-based line index (file line, buffer line, or terminal logical line).
    pub line: usize,
    /// Byte range `(start, end)` of the match relative to `line_text`.
    pub match_byte_range: (usize, usize),
    /// UTF-8-safe display snippet capped at ~240 bytes centered around the match.
    pub line_text: String,
    /// Byte offset in the full original line where `line_text` starts.
    pub snippet_byte_offset: usize,
    /// Bounded literal excerpt of the matched text for post-jump highlighting.
    pub matched_text: String,
}

impl GlobalSearchHit {
    /// Original byte start offset of the match within the full unwindowed line.
    pub fn orig_match_byte_start(&self) -> usize {
        self.snippet_byte_offset
            .saturating_add(self.match_byte_range.0)
    }

    /// Original byte end offset of the match within the full unwindowed line.
    pub fn orig_match_byte_end(&self) -> usize {
        self.snippet_byte_offset
            .saturating_add(self.match_byte_range.1)
    }
}

/// One line inside the cached preview pane for the currently selected search hit.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PreviewLine {
    /// 1-based line number for display.
    pub line_num: usize,
    pub text: String,
    pub is_match: bool,
    pub match_byte_range: Option<(usize, usize)>,
}

/// Pre-computed preview payload cached in `GlobalSearchState` so TUI rendering does zero I/O.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchPreview {
    pub title: String,
    pub lines: Vec<PreviewLine>,
}

/// Live open buffer snapshot (cheap O(1) `Rope::clone()`) supplied to the search worker.
#[derive(Debug, Clone)]
pub struct OpenBufferInput {
    pub doc_id: DocId,
    pub display_name: String,
    pub path: Option<PathBuf>,
    pub canon_path: Option<PathBuf>,
    pub is_dirty: bool,
    pub rope: ropey::Rope,
}

/// Live terminal/agent snapshot supplied to the search worker.
#[derive(Debug, Clone)]
pub struct TerminalInput {
    pub doc_id: DocId,
    pub kind: BufferKind,
    pub title: String,
    pub snapshot: Arc<TerminalSearchSnapshot>,
}

/// Immutable search request dispatched to the background coordinator or synchronous runner.
#[derive(Debug, Clone)]
pub struct SearchRequest {
    pub generation: u64,
    pub query: String,
    pub root: PathBuf,
    pub filter: GlobalSearchFilter,
    pub case_mode: SearchCaseMode,
    pub regex_mode: bool,
    pub include_hidden: bool,
    pub open_buffers: Vec<OpenBufferInput>,
    pub terminals: Vec<TerminalInput>,
}

/// Result returned by [`run_search_sync`] for deterministic unit testing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SearchSyncResult {
    pub hits: Vec<GlobalSearchHit>,
    pub truncated: bool,
    pub files_searched: usize,
    pub error: Option<String>,
}

enum SearchMessage {
    Batch {
        generation: u64,
        hits: Vec<GlobalSearchHit>,
    },
    Done {
        generation: u64,
        truncated: bool,
        files_searched: usize,
    },
    Error {
        generation: u64,
        message: String,
    },
}

/// Stateful streaming search controller owned by `AppState` while `Mode::GlobalSearch` is open.
pub struct GlobalSearchState {
    pub prompt: PromptState,
    pub root: PathBuf,
    pub filter: GlobalSearchFilter,
    pub case_mode: SearchCaseMode,
    pub regex_mode: bool,
    pub include_hidden: bool,
    pub hits: Vec<GlobalSearchHit>,
    pub selected: usize,
    pub scroll_offset: usize,
    pub nav_mode: bool,
    pub searching: bool,
    pub truncated: bool,
    pub files_searched: usize,
    pub error: Option<String>,
    pub preview: Option<SearchPreview>,

    generation: Arc<AtomicU64>,
    current_gen: u64,
    pending_debounce: Option<Instant>,
    req_tx: Option<Sender<SearchRequest>>,
    msg_rx: Option<Receiver<SearchMessage>>,
    worker: Option<JoinHandle<()>>,
    terminal_cache: HashMap<DocId, (u64, Arc<TerminalSearchSnapshot>)>,
    preview_key: Option<(u64, usize)>,
}

impl std::fmt::Debug for GlobalSearchState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GlobalSearchState")
            .field("query", &self.prompt.input())
            .field("root", &self.root)
            .field("filter", &self.filter)
            .field("case_mode", &self.case_mode)
            .field("regex_mode", &self.regex_mode)
            .field("include_hidden", &self.include_hidden)
            .field("hits_len", &self.hits.len())
            .field("selected", &self.selected)
            .field("nav_mode", &self.nav_mode)
            .field("searching", &self.searching)
            .field("truncated", &self.truncated)
            .field("files_searched", &self.files_searched)
            .field("error", &self.error)
            .finish()
    }
}

impl GlobalSearchState {
    /// Construct a new streaming global search state rooted at `root` and spawn its worker thread.
    pub fn new(root: PathBuf, prompt: PromptState) -> Self {
        let generation = Arc::new(AtomicU64::new(0));
        let (req_tx, req_rx) = mpsc::channel::<SearchRequest>();
        let (msg_tx, msg_rx) = mpsc::sync_channel::<SearchMessage>(RESULT_CHANNEL_CAPACITY);

        let worker_gen = Arc::clone(&generation);
        let worker = thread::Builder::new()
            .name("vix-global-search".into())
            .spawn(move || search_worker_loop(req_rx, msg_tx, worker_gen))
            .ok();
        let req_tx = worker.as_ref().map(|_| req_tx);
        let msg_rx = worker.as_ref().map(|_| msg_rx);

        Self {
            prompt,
            root,
            filter: GlobalSearchFilter::All,
            case_mode: SearchCaseMode::Smart,
            regex_mode: false,
            include_hidden: false,
            hits: Vec::new(),
            selected: 0,
            scroll_offset: 0,
            nav_mode: false,
            searching: false,
            truncated: false,
            files_searched: 0,
            error: None,
            preview: None,
            generation,
            current_gen: 0,
            pending_debounce: None,
            req_tx,
            msg_rx,
            worker,
            terminal_cache: HashMap::new(),
            preview_key: None,
        }
    }

    pub fn query(&self) -> &str {
        self.prompt.input()
    }

    pub fn selected_hit(&self) -> Option<&GlobalSearchHit> {
        if self.pending_debounce.is_some() {
            return None;
        }
        self.hits.get(self.selected)
    }

    /// Returns `true` while a background search is running or a typing debounce is pending.
    pub fn needs_poll(&self) -> bool {
        self.searching || self.pending_debounce.is_some()
    }

    /// Returns `true` when a pending typing debounce has elapsed and should be dispatched now.
    pub fn debounce_ready(&self) -> bool {
        self.pending_debounce
            .is_some_and(|deadline| Instant::now() >= deadline)
    }

    /// Schedule a debounced search (`DEBOUNCE_MS`) after a prompt edit, clearing stale hits so
    /// pressing Enter during debounce can never jump to results from the previous query.
    pub fn schedule_debounced(&mut self) {
        if self.prompt.input().is_empty() {
            self.cancel_and_clear();
            return;
        }
        self.bump_generation();
        self.searching = false;
        self.hits.clear();
        self.selected = 0;
        self.scroll_offset = 0;
        self.truncated = false;
        self.files_searched = 0;
        self.error = None;
        self.preview = None;
        self.preview_key = None;
        self.pending_debounce = Some(Instant::now() + Duration::from_millis(DEBOUNCE_MS));
    }

    /// Cancel any in-flight search and clear all current hits/errors/previews.
    pub fn cancel_and_clear(&mut self) {
        self.bump_generation();
        self.pending_debounce = None;
        self.searching = false;
        self.hits.clear();
        self.selected = 0;
        self.scroll_offset = 0;
        self.truncated = false;
        self.files_searched = 0;
        self.error = None;
        self.preview = None;
        self.preview_key = None;
    }

    /// Immediately dispatch a search request (0 ms delay) using the current query and toggles.
    pub fn dispatch_now(
        &mut self,
        open_buffers: Vec<OpenBufferInput>,
        terminals: Vec<TerminalInput>,
    ) {
        self.pending_debounce = None;
        let query = self.prompt.input().to_string();
        if query.is_empty() {
            self.cancel_and_clear();
            return;
        }

        let req_gen = self.bump_generation();
        self.hits.clear();
        self.selected = 0;
        self.scroll_offset = 0;
        self.truncated = false;
        self.files_searched = 0;
        self.error = None;
        self.preview = None;
        self.preview_key = None;

        let req = SearchRequest {
            generation: req_gen,
            query,
            root: self.root.clone(),
            filter: self.filter,
            case_mode: self.case_mode,
            regex_mode: self.regex_mode,
            include_hidden: self.include_hidden,
            open_buffers,
            terminals,
        };

        if let Some(tx) = self.req_tx.as_ref() {
            if tx.send(req).is_ok() {
                self.searching = true;
            } else {
                self.searching = false;
                self.error = Some("Search worker unavailable".to_string());
            }
        } else {
            // Fallback: run synchronously if worker failed to spawn.
            let res = run_search_sync(req);
            self.hits = res.hits;
            self.truncated = res.truncated;
            self.files_searched = res.files_searched;
            self.error = res.error;
            self.searching = false;
        }
    }

    /// Non-blockingly drain ready search batches/status messages from the worker channel.
    ///
    /// Returns `true` if any visible state changed (hits added, search finished, or error set).
    pub fn poll_messages(&mut self) -> bool {
        let Some(rx) = self.msg_rx.as_ref() else {
            return false;
        };

        let mut changed = false;
        loop {
            match rx.try_recv() {
                Ok(SearchMessage::Batch { generation, hits }) => {
                    if generation != self.current_gen {
                        continue;
                    }
                    if !hits.is_empty() {
                        let remaining = MAX_HITS.saturating_sub(self.hits.len());
                        if remaining > 0 {
                            self.hits.extend(hits.into_iter().take(remaining));
                            changed = true;
                        }
                    }
                }
                Ok(SearchMessage::Done {
                    generation,
                    truncated,
                    files_searched,
                }) => {
                    if generation != self.current_gen {
                        continue;
                    }
                    self.searching = false;
                    self.truncated = truncated;
                    self.files_searched = files_searched;
                    changed = true;
                }
                Ok(SearchMessage::Error {
                    generation,
                    message,
                }) => {
                    if generation != self.current_gen {
                        continue;
                    }
                    self.searching = false;
                    self.error = Some(message);
                    changed = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if self.searching {
                        self.searching = false;
                        changed = true;
                    }
                    break;
                }
            }
        }

        if self.hits.is_empty() {
            self.selected = 0;
            self.scroll_offset = 0;
        } else if self.selected >= self.hits.len() {
            self.selected = self.hits.len() - 1;
        }

        changed
    }

    pub fn move_up(&mut self) {
        let len = self.hits.len();
        if len > 0 {
            self.selected = (self.selected + len - 1) % len;
        }
    }

    pub fn move_down(&mut self) {
        let len = self.hits.len();
        if len > 0 {
            self.selected = (self.selected + 1) % len;
        }
    }

    pub fn move_top(&mut self) {
        self.selected = 0;
    }

    pub fn move_bottom(&mut self) {
        if !self.hits.is_empty() {
            self.selected = self.hits.len() - 1;
        }
    }

    pub fn page_up(&mut self, step: usize) {
        if !self.hits.is_empty() {
            self.selected = self.selected.saturating_sub(step.max(1));
        }
    }

    pub fn page_down(&mut self, step: usize) {
        if !self.hits.is_empty() {
            self.selected = (self.selected.saturating_add(step.max(1))).min(self.hits.len() - 1);
        }
    }

    pub fn cycle_filter(&mut self, reverse: bool) {
        self.filter = if reverse {
            self.filter.prev()
        } else {
            self.filter.next()
        };
    }

    pub fn cycle_case(&mut self) {
        self.case_mode = self.case_mode.next();
    }

    pub fn toggle_regex(&mut self) {
        self.regex_mode = !self.regex_mode;
    }

    pub fn toggle_hidden(&mut self) {
        self.include_hidden = !self.include_hidden;
    }

    /// Return a cached `TerminalSearchSnapshot` for `doc_id` when `output_rev` matches,
    /// otherwise capture a fresh snapshot and update the cache.
    pub fn cached_terminal_snapshot(
        &mut self,
        doc_id: DocId,
        session: &TerminalSession,
    ) -> Arc<TerminalSearchSnapshot> {
        let rev = session.output_rev();
        if let Some((cached_rev, snap)) = self.terminal_cache.get(&doc_id)
            && *cached_rev == rev
        {
            return Arc::clone(snap);
        }
        let snap = Arc::new(session.search_snapshot());
        self.terminal_cache.insert(doc_id, (rev, Arc::clone(&snap)));
        snap
    }

    /// Remove cached terminal snapshots whose documents have been closed.
    pub fn prune_terminal_cache(&mut self, live_doc_ids: &HashSet<DocId>) {
        self.terminal_cache
            .retain(|id, _| live_doc_ids.contains(id));
    }

    /// Recompute `self.preview` for `self.hits.get(self.selected)` if stale so `vix-tui::render`
    /// never performs disk or grid I/O during draw frames.
    pub fn refresh_preview<'a, F>(&mut self, lookup_buffer: F)
    where
        F: Fn(DocId) -> Option<&'a Buffer>,
    {
        let Some(hit) = self.hits.get(self.selected) else {
            self.preview = None;
            self.preview_key = None;
            return;
        };

        let key = (self.current_gen, self.selected);
        if self.preview_key == Some(key) && self.preview.is_some() {
            return;
        }

        self.preview = match &hit.target {
            SearchTarget::DiskFile {
                path,
                rel_path,
                line_byte_offset,
            } => build_disk_preview(path, rel_path, *line_byte_offset, hit),
            SearchTarget::OpenBuffer {
                doc_id,
                display_name,
                ..
            } => lookup_buffer(*doc_id).map(|buf| build_buffer_preview(buf, display_name, hit)),
            SearchTarget::Terminal { doc_id, title, .. } => self
                .terminal_cache
                .get(doc_id)
                .map(|(_, snap)| build_terminal_preview(snap, title, hit)),
        };
        self.preview_key = Some(key);
    }

    fn bump_generation(&mut self) -> u64 {
        let next = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.current_gen = next;
        // Drain any queued messages from older generations so a previously blocked
        // worker `sync_channel::send` unblocks immediately.
        if let Some(rx) = self.msg_rx.as_ref() {
            while rx.try_recv().is_ok() {}
        }
        next
    }
}

impl Drop for GlobalSearchState {
    fn drop(&mut self) {
        // 1. Cancel any active parallel walk via atomic generation bump.
        self.generation.fetch_add(1, Ordering::SeqCst);
        // 2. Drop `msg_rx` FIRST to immediately unblock any worker blocked on `sync_channel::send`.
        drop(self.msg_rx.take());
        // 3. Drop `req_tx` so the coordinator exits its `req_rx.recv()` loop.
        drop(self.req_tx.take());
        // 4. Cleanly join the coordinator thread (which joins all WalkParallel threads before exit).
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

/// Deterministic synchronous search entrypoint (identical Phase 1 + Phase 2 logic to the worker).
pub(crate) fn run_search_sync(req: SearchRequest) -> SearchSyncResult {
    let gen_counter = Arc::new(AtomicU64::new(req.generation));
    let (msg_tx, msg_rx) = mpsc::sync_channel::<SearchMessage>(256);

    // Drain on a collector thread only if channel could fill; with MAX_HITS=1000 and
    // BATCH_SIZE=32, at most ~32-40 batches + 1 Done message are ever produced, well under 256.
    execute_search(req, &msg_tx, &gen_counter);
    drop(msg_tx);

    let mut hits = Vec::new();
    let mut truncated = false;
    let mut files_searched = 0usize;
    let mut error = None;

    for msg in msg_rx {
        match msg {
            SearchMessage::Batch {
                hits: mut batch, ..
            } => {
                hits.append(&mut batch);
            }
            SearchMessage::Done {
                truncated: t,
                files_searched: fs,
                ..
            } => {
                truncated = t;
                files_searched = fs;
            }
            SearchMessage::Error { message, .. } => {
                error = Some(message);
            }
        }
    }

    SearchSyncResult {
        hits,
        truncated,
        files_searched,
        error,
    }
}

fn search_worker_loop(
    req_rx: Receiver<SearchRequest>,
    msg_tx: SyncSender<SearchMessage>,
    generation: Arc<AtomicU64>,
) {
    while let Ok(mut req) = req_rx.recv() {
        // Coalesce burst requests so we only run the newest generation.
        while let Ok(newer) = req_rx.try_recv() {
            req = newer;
        }
        if generation.load(Ordering::Acquire) != req.generation {
            continue;
        }
        execute_search(req, &msg_tx, &generation);
    }
}

fn build_matcher(
    query: &str,
    regex_mode: bool,
    case_mode: SearchCaseMode,
) -> Result<RegexMatcher, String> {
    let mut builder = RegexMatcherBuilder::new();
    builder
        .fixed_strings(!regex_mode)
        .multi_line(true)
        .crlf(true)
        .line_terminator(None);
    match case_mode {
        SearchCaseMode::Smart => {
            builder.case_smart(true);
        }
        SearchCaseMode::Sensitive => {
            builder.case_insensitive(false).case_smart(false);
        }
        SearchCaseMode::Insensitive => {
            builder.case_insensitive(true);
        }
    }
    builder.build(query).map_err(|e| e.to_string())
}

fn execute_search(
    req: SearchRequest,
    msg_tx: &SyncSender<SearchMessage>,
    generation: &Arc<AtomicU64>,
) {
    let req_gen = req.generation;
    let matcher = match build_matcher(&req.query, req.regex_mode, req.case_mode) {
        Ok(m) => m,
        Err(message) => {
            let _ = msg_tx.send(SearchMessage::Error {
                generation: req_gen,
                message,
            });
            return;
        }
    };

    let hit_count = Arc::new(AtomicUsize::new(0));
    let truncated = Arc::new(AtomicBool::new(false));
    let files_searched = Arc::new(AtomicUsize::new(0));

    let ctx = Phase1Ctx {
        matcher: &matcher,
        req_gen,
        generation,
        hit_count: &hit_count,
        truncated: &truncated,
        msg_tx,
    };

    // ---- Phase 1 (instant, <2ms on coordinator thread): live open buffers, agents, terminals ----
    let mut phase1_batch = Vec::with_capacity(BATCH_SIZE);

    let search_open_buffers = matches!(
        req.filter,
        GlobalSearchFilter::All | GlobalSearchFilter::Files | GlobalSearchFilter::Buffers
    );
    if search_open_buffers {
        for buf in &req.open_buffers {
            if generation.load(Ordering::Acquire) != req_gen {
                return;
            }
            if req.filter == GlobalSearchFilter::Files && buf.path.is_none() {
                continue;
            }
            search_rope_buffer(buf, &ctx, &mut phase1_batch);
            if truncated.load(Ordering::Acquire) || generation.load(Ordering::Acquire) != req_gen {
                break;
            }
        }
    }

    let search_terminals = matches!(
        req.filter,
        GlobalSearchFilter::All | GlobalSearchFilter::Agents | GlobalSearchFilter::Terminals
    );
    if search_terminals
        && !truncated.load(Ordering::Acquire)
        && generation.load(Ordering::Acquire) == req_gen
    {
        for term in &req.terminals {
            if generation.load(Ordering::Acquire) != req_gen {
                return;
            }
            match req.filter {
                GlobalSearchFilter::Agents if term.kind != BufferKind::Agent => continue,
                GlobalSearchFilter::Terminals if term.kind != BufferKind::Terminal => continue,
                _ => {}
            }
            search_terminal_snapshot(term, &ctx, &mut phase1_batch);
            if truncated.load(Ordering::Acquire) || generation.load(Ordering::Acquire) != req_gen {
                break;
            }
        }
    }

    // Flush Phase 1 hits immediately so live buffers/agents/terminals appear before disk walk finishes.
    if !phase1_batch.is_empty() && generation.load(Ordering::Acquire) == req_gen {
        let batch = std::mem::take(&mut phase1_batch);
        if msg_tx
            .send(SearchMessage::Batch {
                generation: req_gen,
                hits: batch,
            })
            .is_err()
        {
            return;
        }
    }

    // ---- Phase 2: Parallel disk walk (deduped against canonical open buffer paths) ----
    let search_disk = matches!(
        req.filter,
        GlobalSearchFilter::All | GlobalSearchFilter::Files
    );
    if search_disk
        && !truncated.load(Ordering::Acquire)
        && generation.load(Ordering::Acquire) == req_gen
    {
        let mut open_canon_paths: HashSet<PathBuf> = HashSet::new();
        for buf in &req.open_buffers {
            if let Some(canon) = buf.canon_path.as_ref() {
                open_canon_paths.insert(canon.clone());
            } else if let Some(p) = buf.path.as_ref() {
                open_canon_paths.insert(p.clone());
            }
        }
        let open_canon_paths = Arc::new(open_canon_paths);

        let walk_root = std::fs::canonicalize(&req.root).unwrap_or_else(|_| req.root.clone());
        let walk_root_arc = Arc::new(walk_root.clone());

        let num_threads = thread::available_parallelism()
            .map(|n| n.get().min(8))
            .unwrap_or(4);

        let walker = WalkBuilder::new(&walk_root)
            .hidden(!req.include_hidden)
            .git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            .parents(true)
            .filter_entry(|entry| entry.file_name() != ".git")
            .threads(num_threads)
            .build_parallel();

        let matcher_arc = Arc::new(matcher);
        let msg_tx_shared = Arc::new(msg_tx.clone());
        let sent_any = Arc::new(AtomicBool::new(false));
        let aborted = Arc::new(AtomicBool::new(false));

        walker.run(|| {
            let matcher = Arc::clone(&matcher_arc);
            let generation = Arc::clone(generation);
            let hit_count = Arc::clone(&hit_count);
            let truncated = Arc::clone(&truncated);
            let files_searched = Arc::clone(&files_searched);
            let open_canon_paths = Arc::clone(&open_canon_paths);
            let walk_root = Arc::clone(&walk_root_arc);
            let msg_tx = Arc::clone(&msg_tx_shared);
            let sent_any = Arc::clone(&sent_any);
            let aborted = Arc::clone(&aborted);

            let mut searcher = SearcherBuilder::new()
                .binary_detection(BinaryDetection::quit(b'\x00'))
                .bom_sniffing(false)
                .memory_map(MmapChoice::never())
                .heap_limit(Some(SEARCHER_HEAP_LIMIT_BYTES))
                .line_number(true)
                .build();

            let batch_guard = Arc::new(Mutex::new(BatchFlusher {
                generation: req_gen,
                gen_counter: Arc::clone(&generation),
                tx: Arc::clone(&msg_tx),
                batch: Vec::with_capacity(BATCH_SIZE),
                aborted: Arc::clone(&aborted),
            }));

            Box::new(move |entry_res| {
                if aborted.load(Ordering::Acquire) || generation.load(Ordering::Acquire) != req_gen
                {
                    return WalkState::Quit;
                }
                if truncated.load(Ordering::Acquire) {
                    return WalkState::Quit;
                }

                let Ok(entry) = entry_res else {
                    return WalkState::Continue;
                };
                if !entry.file_type().is_some_and(|ft| ft.is_file()) {
                    return WalkState::Continue;
                }

                let path = entry.path();
                if !open_canon_paths.is_empty() {
                    if open_canon_paths.contains(path) {
                        return WalkState::Continue;
                    }
                    if entry.path_is_symlink()
                        && let Ok(canon) = std::fs::canonicalize(path)
                        && open_canon_paths.contains(&canon)
                    {
                        return WalkState::Continue;
                    }
                }

                files_searched.fetch_add(1, Ordering::Relaxed);

                let rel_path = path
                    .strip_prefix(walk_root.as_path())
                    .unwrap_or(path)
                    .to_string_lossy()
                    .into_owned();

                let mut sink = DiskHitSink {
                    path,
                    rel_path: &rel_path,
                    matcher: &matcher,
                    req_gen,
                    generation: &generation,
                    hit_count: &hit_count,
                    truncated: &truncated,
                    flusher: &batch_guard,
                    aborted: &aborted,
                };

                let Ok(file) = File::open(path) else {
                    return WalkState::Continue;
                };
                let reader = CancellableReader {
                    inner: file,
                    req_gen,
                    generation: Arc::clone(&generation),
                    aborted: Arc::clone(&aborted),
                };

                let _ = searcher.search_reader(&*matcher, reader, &mut sink);

                if aborted.load(Ordering::Acquire) || generation.load(Ordering::Acquire) != req_gen
                {
                    return WalkState::Quit;
                }

                // Stream the very first disk hits immediately instead of waiting for a full batch.
                if !sent_any.load(Ordering::Acquire)
                    && let Ok(mut guard) = batch_guard.lock()
                    && !guard.batch.is_empty()
                {
                    sent_any.store(true, Ordering::Release);
                    if !guard.flush() {
                        return WalkState::Quit;
                    }
                }

                if truncated.load(Ordering::Acquire) {
                    WalkState::Quit
                } else {
                    WalkState::Continue
                }
            })
        });
    }

    if generation.load(Ordering::Acquire) == req_gen {
        let _ = msg_tx.send(SearchMessage::Done {
            generation: req_gen,
            truncated: truncated.load(Ordering::Acquire),
            files_searched: files_searched.load(Ordering::Relaxed),
        });
    }
}

struct BatchFlusher {
    generation: u64,
    gen_counter: Arc<AtomicU64>,
    tx: Arc<SyncSender<SearchMessage>>,
    batch: Vec<GlobalSearchHit>,
    aborted: Arc<AtomicBool>,
}

impl BatchFlusher {
    fn push(&mut self, hit: GlobalSearchHit) -> bool {
        self.batch.push(hit);
        if self.batch.len() >= BATCH_SIZE {
            self.flush()
        } else {
            true
        }
    }

    fn flush(&mut self) -> bool {
        if self.batch.is_empty() {
            return true;
        }
        if self.gen_counter.load(Ordering::Acquire) != self.generation {
            self.batch.clear();
            self.aborted.store(true, Ordering::Release);
            return false;
        }
        let hits = std::mem::take(&mut self.batch);
        if self
            .tx
            .send(SearchMessage::Batch {
                generation: self.generation,
                hits,
            })
            .is_err()
        {
            self.aborted.store(true, Ordering::Release);
            return false;
        }
        true
    }
}

impl Drop for BatchFlusher {
    fn drop(&mut self) {
        if !self.aborted.load(Ordering::Acquire) {
            let _ = self.flush();
        }
    }
}

struct CancellableReader<R> {
    inner: R,
    req_gen: u64,
    generation: Arc<AtomicU64>,
    aborted: Arc<AtomicBool>,
}

impl<R: Read> Read for CancellableReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.aborted.load(Ordering::Relaxed)
            || self.generation.load(Ordering::Relaxed) != self.req_gen
        {
            self.aborted.store(true, Ordering::Relaxed);
            // Note: do NOT use `ErrorKind::Interrupted` here — `grep-searcher` retries
            // `Interrupted` errors in a loop instead of aborting the read.
            return Err(io::Error::other("search cancelled"));
        }
        self.inner.read(buf)
    }
}

struct DiskHitSink<'a> {
    path: &'a Path,
    rel_path: &'a str,
    matcher: &'a RegexMatcher,
    req_gen: u64,
    generation: &'a AtomicU64,
    hit_count: &'a AtomicUsize,
    truncated: &'a AtomicBool,
    flusher: &'a Mutex<BatchFlusher>,
    aborted: &'a AtomicBool,
}

impl Sink for DiskHitSink<'_> {
    type Error = io::Error;

    fn matched(&mut self, _searcher: &Searcher, mat: &SinkMatch<'_>) -> Result<bool, Self::Error> {
        if self.aborted.load(Ordering::Acquire)
            || self.generation.load(Ordering::Acquire) != self.req_gen
        {
            return Ok(false);
        }

        let raw_bytes = strip_line_endings(mat.bytes());
        let (m_start, m_end) = match self.matcher.find(raw_bytes) {
            Ok(Some(m)) => (m.start(), m.end()),
            Ok(None) | Err(_) => (0, 0),
        };

        let prev = self.hit_count.fetch_add(1, Ordering::AcqRel);
        if prev >= MAX_HITS {
            self.truncated.store(true, Ordering::Release);
            return Ok(false);
        }

        let (line_text, snippet_byte_offset, match_byte_range, matched_text) =
            extract_bounded_hit_snippet(raw_bytes, m_start, m_end);
        let line_0based = mat.line_number().unwrap_or(1).saturating_sub(1) as usize;

        let hit = GlobalSearchHit {
            target: SearchTarget::DiskFile {
                path: self.path.to_path_buf(),
                rel_path: self.rel_path.to_string(),
                line_byte_offset: mat.absolute_byte_offset(),
            },
            line: line_0based,
            match_byte_range,
            line_text,
            snippet_byte_offset,
            matched_text,
        };

        if let Ok(mut guard) = self.flusher.lock()
            && !guard.push(hit)
        {
            return Ok(false);
        }

        Ok(true)
    }
}

/// Extract a bounded UTF-8 display snippet and matched excerpt from raw line bytes without
/// allocating a full-line `String::from_utf8_lossy` on huge (e.g. multi-MB minified) lines.
fn extract_bounded_hit_snippet(
    raw_bytes: &[u8],
    m_start: usize,
    m_end: usize,
) -> (String, usize, (usize, usize), String) {
    if raw_bytes.len() <= BOUNDED_LINE_WINDOW_THRESHOLD {
        let line_cow = String::from_utf8_lossy(raw_bytes);
        let line_str = line_cow.as_ref();
        let (line_text, snippet_byte_offset, match_byte_range) =
            window_line_snippet(line_str, m_start, m_end, MAX_SNIPPET_BYTES);
        let matched_text = extract_matched_text(line_str, m_start, m_end);
        return (
            line_text,
            snippet_byte_offset,
            match_byte_range,
            matched_text,
        );
    }

    let ms = m_start.min(raw_bytes.len());
    let me = m_end.max(ms).min(raw_bytes.len());
    let bounded_me = me.min(ms.saturating_add(MAX_SNIPPET_BYTES.max(MAX_MATCHED_TEXT_BYTES)));

    let mut slice_start = ms.saturating_sub(BOUNDED_LINE_CONTEXT_BYTES);
    let mut left_steps = 0usize;
    while slice_start < ms
        && left_steps < 3
        && (raw_bytes[slice_start] & 0b1100_0000) == 0b1000_0000
    {
        slice_start += 1;
        left_steps += 1;
    }

    let mut slice_end = bounded_me
        .saturating_add(BOUNDED_LINE_CONTEXT_BYTES)
        .min(raw_bytes.len());
    let mut right_steps = 0usize;
    while slice_end < raw_bytes.len()
        && slice_end > bounded_me
        && right_steps < 3
        && (raw_bytes[slice_end] & 0b1100_0000) == 0b1000_0000
    {
        slice_end -= 1;
        right_steps += 1;
    }

    let slice_cow = String::from_utf8_lossy(&raw_bytes[slice_start..slice_end]);
    let slice_str = slice_cow.as_ref();
    let rel_ms = ms.saturating_sub(slice_start);
    let rel_me = bounded_me.saturating_sub(slice_start);

    let (line_text, sub_offset, match_byte_range) =
        window_line_snippet(slice_str, rel_ms, rel_me, MAX_SNIPPET_BYTES);
    let matched_text = extract_matched_text(slice_str, rel_ms, rel_me);

    (
        line_text,
        slice_start.saturating_add(sub_offset),
        match_byte_range,
        matched_text,
    )
}

struct Phase1Ctx<'a> {
    matcher: &'a RegexMatcher,
    req_gen: u64,
    generation: &'a AtomicU64,
    hit_count: &'a AtomicUsize,
    truncated: &'a AtomicBool,
    msg_tx: &'a SyncSender<SearchMessage>,
}

fn search_rope_buffer(
    buf: &OpenBufferInput,
    ctx: &Phase1Ctx<'_>,
    batch: &mut Vec<GlobalSearchHit>,
) {
    let total_lines = rope_line_count(&buf.rope);
    for line_idx in 0..total_lines {
        if ctx.generation.load(Ordering::Acquire) != ctx.req_gen {
            return;
        }
        let slice = buf.rope.line(line_idx);
        let owned;
        let line_str: &str = match slice.as_str() {
            Some(s) => strip_str_line_endings(s),
            None => {
                owned = slice.to_string();
                strip_str_line_endings(&owned)
            }
        };

        let Ok(Some(m)) = ctx.matcher.find(line_str.as_bytes()) else {
            continue;
        };

        let prev = ctx.hit_count.fetch_add(1, Ordering::AcqRel);
        if prev >= MAX_HITS {
            ctx.truncated.store(true, Ordering::Release);
            return;
        }

        let (line_text, snippet_byte_offset, match_byte_range) =
            window_line_snippet(line_str, m.start(), m.end(), MAX_SNIPPET_BYTES);
        let matched_text = extract_matched_text(line_str, m.start(), m.end());

        batch.push(GlobalSearchHit {
            target: SearchTarget::OpenBuffer {
                doc_id: buf.doc_id,
                display_name: buf.display_name.clone(),
                path: buf.path.clone(),
                is_dirty: buf.is_dirty,
            },
            line: line_idx,
            match_byte_range,
            line_text,
            snippet_byte_offset,
            matched_text,
        });

        if batch.len() >= BATCH_SIZE {
            let flush = std::mem::take(batch);
            if ctx
                .msg_tx
                .send(SearchMessage::Batch {
                    generation: ctx.req_gen,
                    hits: flush,
                })
                .is_err()
            {
                return;
            }
        }
    }
}

fn search_terminal_snapshot(
    term: &TerminalInput,
    ctx: &Phase1Ctx<'_>,
    batch: &mut Vec<GlobalSearchHit>,
) {
    for logical in &term.snapshot.lines {
        if ctx.generation.load(Ordering::Acquire) != ctx.req_gen {
            return;
        }
        let Ok(Some(m)) = ctx.matcher.find(logical.text.as_bytes()) else {
            continue;
        };

        let prev = ctx.hit_count.fetch_add(1, Ordering::AcqRel);
        if prev >= MAX_HITS {
            ctx.truncated.store(true, Ordering::Release);
            return;
        }

        let (abs_phys_row, phys_col) = logical.byte_offset_to_abs_pos(m.start());
        let (line_text, snippet_byte_offset, match_byte_range) =
            window_line_snippet(&logical.text, m.start(), m.end(), MAX_SNIPPET_BYTES);
        let matched_text = extract_matched_text(&logical.text, m.start(), m.end());

        batch.push(GlobalSearchHit {
            target: SearchTarget::Terminal {
                doc_id: term.doc_id,
                kind: term.kind,
                title: term.title.clone(),
                abs_phys_row,
                phys_col,
                history_at_capture: term.snapshot.history_size,
                evicted_at_capture: term.snapshot.evicted_at_capture,
                in_alt_screen: term.snapshot.in_alt_screen,
            },
            line: logical.logical_idx,
            match_byte_range,
            line_text,
            snippet_byte_offset,
            matched_text,
        });

        if batch.len() >= BATCH_SIZE {
            let flush = std::mem::take(batch);
            if ctx
                .msg_tx
                .send(SearchMessage::Batch {
                    generation: ctx.req_gen,
                    hits: flush,
                })
                .is_err()
            {
                return;
            }
        }
    }
}

fn build_buffer_preview(buffer: &Buffer, title: &str, hit: &GlobalSearchHit) -> SearchPreview {
    let total = buffer.line_count();
    let start = hit.line.saturating_sub(PREVIEW_CONTEXT_LINES);
    let end = (hit.line + PREVIEW_CONTEXT_LINES).min(total.saturating_sub(1));
    let mut lines = Vec::with_capacity(end.saturating_sub(start) + 1);

    for l in start..=end {
        let raw = buffer.line_str(l);
        if l == hit.line {
            let (text, _, range) = window_line_snippet(
                raw.as_ref(),
                hit.orig_match_byte_start(),
                hit.orig_match_byte_end(),
                MAX_SNIPPET_BYTES,
            );
            lines.push(PreviewLine {
                line_num: l + 1,
                text,
                is_match: true,
                match_byte_range: Some(range),
            });
        } else {
            lines.push(PreviewLine {
                line_num: l + 1,
                text: truncate_utf8_prefix(raw.as_ref(), MAX_SNIPPET_BYTES),
                is_match: false,
                match_byte_range: None,
            });
        }
    }

    SearchPreview {
        title: title.to_string(),
        lines,
    }
}

fn build_terminal_preview(
    snap: &TerminalSearchSnapshot,
    title: &str,
    hit: &GlobalSearchHit,
) -> SearchPreview {
    let total = snap.lines.len();
    if total == 0 {
        return SearchPreview {
            title: title.to_string(),
            lines: Vec::new(),
        };
    }
    let match_line = hit.line.min(total - 1);
    let start = match_line.saturating_sub(PREVIEW_CONTEXT_LINES);
    let end = (match_line + PREVIEW_CONTEXT_LINES).min(total - 1);
    let mut lines = Vec::with_capacity(end - start + 1);

    for (l, logical) in snap.lines.iter().enumerate().take(end + 1).skip(start) {
        let raw = &logical.text;
        if l == match_line {
            let (text, _, range) = window_line_snippet(
                raw,
                hit.orig_match_byte_start(),
                hit.orig_match_byte_end(),
                MAX_SNIPPET_BYTES,
            );
            lines.push(PreviewLine {
                line_num: l + 1,
                text,
                is_match: true,
                match_byte_range: Some(range),
            });
        } else {
            lines.push(PreviewLine {
                line_num: l + 1,
                text: truncate_utf8_prefix(raw, MAX_SNIPPET_BYTES),
                is_match: false,
                match_byte_range: None,
            });
        }
    }

    SearchPreview {
        title: title.to_string(),
        lines,
    }
}

fn build_disk_preview(
    path: &Path,
    rel_path: &str,
    line_byte_offset: u64,
    hit: &GlobalSearchHit,
) -> Option<SearchPreview> {
    let mut file = File::open(path).ok()?;
    let half = (PREVIEW_DISK_READ_BYTES / 2) as u64;
    let start_pos = line_byte_offset.saturating_sub(half);
    file.seek(SeekFrom::Start(start_pos)).ok()?;

    let mut buf = vec![0u8; PREVIEW_DISK_READ_BYTES];
    let mut total_read = 0usize;
    while total_read < buf.len() {
        match file.read(&mut buf[total_read..]) {
            Ok(0) => break,
            Ok(n) => total_read += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    buf.truncate(total_read);

    let target_rel = (line_byte_offset - start_pos) as usize;
    if target_rel > buf.len() {
        return None;
    }

    // Collect up to PREVIEW_CONTEXT_LINES complete lines strictly before target_rel.
    let mut before_raw: Vec<&[u8]> = Vec::new();
    if target_rel > 0 {
        let mut before_slice = &buf[..target_rel];
        if before_slice.ends_with(b"\n") {
            before_slice = &before_slice[..before_slice.len() - 1];
        }
        let mut split: Vec<&[u8]> = before_slice.split(|&b| b == b'\n').collect();
        if start_pos > 0 && !split.is_empty() {
            // First element may start mid-line because we seeked into the file.
            split.remove(0);
        }
        let take_start = split.len().saturating_sub(PREVIEW_CONTEXT_LINES);
        before_raw.extend_from_slice(&split[take_start..]);
    }

    // Collect the match line + up to PREVIEW_CONTEXT_LINES lines after it.
    let after_slice = &buf[target_rel..];
    let mut after_split: Vec<&[u8]> = after_slice.split(|&b| b == b'\n').collect();
    let hit_eof_truncated = total_read == PREVIEW_DISK_READ_BYTES && !after_slice.ends_with(b"\n");
    if (hit_eof_truncated || after_slice.ends_with(b"\n")) && after_split.len() > 1 {
        after_split.pop();
    }

    let match_raw = after_split.first().copied().unwrap_or(&[]);
    let after_raw: &[&[u8]] = if after_split.len() > 1 {
        let end = (1 + PREVIEW_CONTEXT_LINES).min(after_split.len());
        &after_split[1..end]
    } else {
        &[]
    };

    let match_line_num_1based = hit.line + 1;
    let mut lines = Vec::with_capacity(before_raw.len() + 1 + after_raw.len());

    let before_count = before_raw.len();
    for (idx, raw) in before_raw.into_iter().enumerate() {
        let stripped = strip_line_endings(raw);
        let s = String::from_utf8_lossy(stripped);
        let line_num = match_line_num_1based.saturating_sub(before_count - idx);
        lines.push(PreviewLine {
            line_num,
            text: truncate_utf8_prefix(s.as_ref(), MAX_SNIPPET_BYTES),
            is_match: false,
            match_byte_range: None,
        });
    }

    {
        let stripped = strip_line_endings(match_raw);
        let s = String::from_utf8_lossy(stripped);
        let (text, range) = if hit.orig_match_byte_end() > s.len() {
            (hit.line_text.clone(), hit.match_byte_range)
        } else {
            let (text, _, range) = window_line_snippet(
                s.as_ref(),
                hit.orig_match_byte_start(),
                hit.orig_match_byte_end(),
                MAX_SNIPPET_BYTES,
            );
            (text, range)
        };
        lines.push(PreviewLine {
            line_num: match_line_num_1based,
            text,
            is_match: true,
            match_byte_range: Some(range),
        });
    }

    for (idx, raw) in after_raw.iter().enumerate() {
        let stripped = strip_line_endings(raw);
        let s = String::from_utf8_lossy(stripped);
        lines.push(PreviewLine {
            line_num: match_line_num_1based + 1 + idx,
            text: truncate_utf8_prefix(s.as_ref(), MAX_SNIPPET_BYTES),
            is_match: false,
            match_byte_range: None,
        });
    }

    Some(SearchPreview {
        title: rel_path.to_string(),
        lines,
    })
}

fn rope_line_count(rope: &ropey::Rope) -> usize {
    let lines = rope.len_lines();
    let bytes = rope.len_bytes();
    if bytes > 0 && rope.byte(bytes - 1) == b'\n' {
        lines.saturating_sub(1).max(1)
    } else {
        lines.max(1)
    }
}

fn strip_line_endings(mut bytes: &[u8]) -> &[u8] {
    if bytes.ends_with(b"\n") {
        bytes = &bytes[..bytes.len() - 1];
    }
    if bytes.ends_with(b"\r") {
        bytes = &bytes[..bytes.len() - 1];
    }
    bytes
}

fn strip_str_line_endings(s: &str) -> &str {
    let s = s.strip_suffix('\n').unwrap_or(s);
    s.strip_suffix('\r').unwrap_or(s)
}

fn floor_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn ceil_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

fn truncate_utf8_prefix(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let end = floor_char_boundary(s, max_bytes);
    s[..end].to_string()
}

fn extract_matched_text(line: &str, m_start: usize, m_end: usize) -> String {
    let s = floor_char_boundary(line, m_start);
    let e = floor_char_boundary(line, m_end.min(s.saturating_add(MAX_MATCHED_TEXT_BYTES)));
    line[s..e.max(s)].to_string()
}

/// Window a potentially huge (e.g. minified JS) line into a UTF-8 char-boundary-safe snippet
/// capped at `max_bytes` bytes centered around `[m_start, m_end)`.
///
/// Returns `(snippet, snippet_byte_offset, (rel_match_start, rel_match_end))` such that:
/// - `snippet.is_char_boundary(rel_match_start)` and `snippet.is_char_boundary(rel_match_end)`
/// - `snippet_byte_offset + rel_match_start == floor_char_boundary(line, m_start)`
pub fn window_line_snippet(
    line: &str,
    m_start: usize,
    m_end: usize,
    max_bytes: usize,
) -> (String, usize, (usize, usize)) {
    let ms = floor_char_boundary(line, m_start);
    let me = floor_char_boundary(line, m_end).max(ms);

    if line.len() <= max_bytes || max_bytes == 0 {
        return (line.to_string(), 0, (ms, me));
    }

    let left_context = max_bytes / 3;
    let raw_start = ms.saturating_sub(left_context);
    let win_start = ceil_char_boundary(line, raw_start).min(ms);

    let raw_end = win_start.saturating_add(max_bytes).min(line.len());
    let mut win_end = floor_char_boundary(line, raw_end);
    if win_end < ms {
        win_end = ms;
    }
    if win_end == win_start && win_start < line.len() {
        // Ensure at least one full UTF-8 character is included if a single char exceeds max_bytes.
        win_end = ceil_char_boundary(line, win_start + 1);
    }

    let snippet = &line[win_start..win_end];
    let rel_start = floor_char_boundary(snippet, ms.saturating_sub(win_start));
    let rel_end = floor_char_boundary(snippet, me.saturating_sub(win_start)).max(rel_start);

    (snippet.to_string(), win_start, (rel_start, rel_end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn make_temp_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "vix_global_search_{tag}_{}_{}_{}",
            std::process::id(),
            ts,
            id
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn base_request(root: PathBuf, query: &str) -> SearchRequest {
        SearchRequest {
            generation: 1,
            query: query.to_string(),
            root,
            filter: GlobalSearchFilter::All,
            case_mode: SearchCaseMode::Smart,
            regex_mode: false,
            include_hidden: false,
            open_buffers: Vec::new(),
            terminals: Vec::new(),
        }
    }

    #[test]
    fn respects_gitignore_and_skips_nul_binary_files() {
        let dir = make_temp_dir("gitignore_bin");
        // Initialize a `.git` folder so `ignore::WalkBuilder` honors `.gitignore`.
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::write(dir.join(".git/config"), "needle inside git dir\n").unwrap();
        fs::write(dir.join(".gitignore"), "ignored.txt\nignored_dir/\n").unwrap();
        fs::write(dir.join("visible.rs"), "let x = \"needle\";\n").unwrap();
        fs::write(dir.join("ignored.txt"), "needle in ignored file\n").unwrap();
        fs::create_dir_all(dir.join("ignored_dir")).unwrap();
        fs::write(dir.join("ignored_dir/sub.rs"), "needle in ignored dir\n").unwrap();
        fs::write(dir.join(".hidden.rs"), "needle in hidden file\n").unwrap();
        fs::write(dir.join("binary.bin"), b"\x00\x01\x02needle\x00binary").unwrap();

        let res = run_search_sync(base_request(dir.clone(), "needle"));
        assert!(res.error.is_none());
        assert_eq!(res.hits.len(), 1);
        match &res.hits[0].target {
            SearchTarget::DiskFile { rel_path, .. } => assert_eq!(rel_path, "visible.rs"),
            other => panic!("expected DiskFile, got {other:?}"),
        }

        // Enabling `include_hidden` includes `.hidden.rs`, but STILL ignores `.git/` and `.gitignore`!
        let mut req_hidden = base_request(dir.clone(), "needle");
        req_hidden.include_hidden = true;
        let res_hidden = run_search_sync(req_hidden);
        assert_eq!(res_hidden.hits.len(), 2);
        let mut rels: Vec<String> = res_hidden
            .hits
            .iter()
            .map(|h| match &h.target {
                SearchTarget::DiskFile { rel_path, .. } => rel_path.clone(),
                other => panic!("expected DiskFile, got {other:?}"),
            })
            .collect();
        rels.sort();
        assert_eq!(rels, vec![".hidden.rs", "visible.rs"]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_dirty_buffer_deduplicates_canonical_disk_path_across_filters() {
        let dir = make_temp_dir("dedup");
        let file_path = dir.join("app.rs");
        fs::write(&file_path, "old_disk_needle\nshared_needle\n").unwrap();
        fs::write(dir.join("other.rs"), "shared_needle\n").unwrap();
        let canon = fs::canonicalize(&file_path).unwrap();

        let dirty_buf = OpenBufferInput {
            doc_id: DocId(1),
            display_name: "app.rs".to_string(),
            path: Some(file_path.clone()),
            canon_path: Some(canon),
            is_dirty: true,
            rope: ropey::Rope::from_str("live_unsaved_needle\nshared_needle\n"),
        };
        let scratch_buf = OpenBufferInput {
            doc_id: DocId(2),
            display_name: "[No Name]".to_string(),
            path: None,
            canon_path: None,
            is_dirty: true,
            rope: ropey::Rope::from_str("shared_needle in scratch\n"),
        };

        // 1. Live unsaved text is found, stale disk text is NOT found!
        let mut req = base_request(dir.clone(), "live_unsaved_needle");
        req.open_buffers = vec![dirty_buf.clone(), scratch_buf.clone()];
        let res = run_search_sync(req);
        assert_eq!(res.hits.len(), 1);
        assert!(matches!(
            res.hits[0].target,
            SearchTarget::OpenBuffer {
                doc_id: DocId(1),
                is_dirty: true,
                ..
            }
        ));

        let mut req_stale = base_request(dir.clone(), "old_disk_needle");
        req_stale.open_buffers = vec![dirty_buf.clone(), scratch_buf.clone()];
        assert!(run_search_sync(req_stale).hits.is_empty());

        // 2. Filter::All -> OpenBuffer(1) + OpenBuffer(2) + DiskFile(other.rs) (no duplicate app.rs!)
        let mut req_all = base_request(dir.clone(), "shared_needle");
        req_all.filter = GlobalSearchFilter::All;
        req_all.open_buffers = vec![dirty_buf.clone(), scratch_buf.clone()];
        let res_all = run_search_sync(req_all);
        assert_eq!(res_all.hits.len(), 3);
        let disk_app_hits = res_all
            .hits
            .iter()
            .filter(|h| matches!(&h.target, SearchTarget::DiskFile { rel_path, .. } if rel_path == "app.rs"))
            .count();
        assert_eq!(disk_app_hits, 0, "app.rs must not be duplicated from disk");

        // 3. Filter::Files -> OpenBuffer(1) (file-backed) + DiskFile(other.rs); NO scratch buffer!
        let mut req_files = base_request(dir.clone(), "shared_needle");
        req_files.filter = GlobalSearchFilter::Files;
        req_files.open_buffers = vec![dirty_buf.clone(), scratch_buf.clone()];
        let res_files = run_search_sync(req_files);
        assert_eq!(res_files.hits.len(), 2);
        assert!(!res_files.hits.iter().any(|h| matches!(
            h.target,
            SearchTarget::OpenBuffer {
                doc_id: DocId(2),
                ..
            }
        )));

        // 4. Filter::Buffers -> OpenBuffer(1) + OpenBuffer(2); NO disk files!
        let mut req_bufs = base_request(dir.clone(), "shared_needle");
        req_bufs.filter = GlobalSearchFilter::Buffers;
        req_bufs.open_buffers = vec![dirty_buf, scratch_buf];
        let res_bufs = run_search_sync(req_bufs);
        assert_eq!(res_bufs.hits.len(), 2);
        assert!(
            res_bufs
                .hits
                .iter()
                .all(|h| matches!(h.target, SearchTarget::OpenBuffer { .. }))
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn case_modes_literal_regex_and_invalid_regex_error() {
        let dir = make_temp_dir("modes");
        fs::write(
            dir.join("sample.txt"),
            "hello world\nHello World\nHELLO WORLD\nfoo.bar[0]\nfn compute_42()\n",
        )
        .unwrap();

        // Smart-case lowercase -> case-insensitive (3 matches)
        let res_smart_lower = run_search_sync(base_request(dir.clone(), "hello"));
        assert_eq!(res_smart_lower.hits.len(), 3);

        // Smart-case with uppercase -> case-sensitive (1 match)
        let res_smart_upper = run_search_sync(base_request(dir.clone(), "Hello"));
        assert_eq!(res_smart_upper.hits.len(), 1);
        assert_eq!(res_smart_upper.hits[0].line, 1);

        // Sensitive lowercase -> exact match only (1 match)
        let mut req_exact = base_request(dir.clone(), "hello");
        req_exact.case_mode = SearchCaseMode::Sensitive;
        assert_eq!(run_search_sync(req_exact).hits.len(), 1);

        // Insensitive with uppercase -> all 3 matches
        let mut req_ins = base_request(dir.clone(), "Hello");
        req_ins.case_mode = SearchCaseMode::Insensitive;
        assert_eq!(run_search_sync(req_ins).hits.len(), 3);

        // Literal mode (default) treats regex metacharacters literally
        let res_lit = run_search_sync(base_request(dir.clone(), "foo.bar[0]"));
        assert_eq!(res_lit.hits.len(), 1);
        assert_eq!(res_lit.hits[0].matched_text, "foo.bar[0]");

        // Regex mode evaluates regex patterns
        let mut req_re = base_request(dir.clone(), r"fn\s+compute_\d+");
        req_re.regex_mode = true;
        let res_re = run_search_sync(req_re);
        assert_eq!(res_re.hits.len(), 1);
        assert_eq!(res_re.hits[0].matched_text, "fn compute_42");

        // Invalid regex returns clean error without panicking
        let mut req_bad = base_request(dir.clone(), "[unclosed");
        req_bad.regex_mode = true;
        let res_bad = run_search_sync(req_bad);
        assert!(res_bad.error.is_some());
        assert!(res_bad.hits.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn window_line_snippet_is_utf8_safe_on_minified_huge_lines() {
        // Multi-byte CJK + emoji + ASCII in a >10 KB minified line
        let prefix = "a界👍".repeat(600);
        let suffix = "z世🚀".repeat(600);
        let huge_line = format!("{prefix}TARGET_TOKEN{suffix}");
        let m_start = prefix.len();
        let m_end = m_start + "TARGET_TOKEN".len();

        let (snippet, offset, (rs, re)) =
            window_line_snippet(&huge_line, m_start, m_end, MAX_SNIPPET_BYTES);
        assert!(snippet.len() <= MAX_SNIPPET_BYTES);
        assert!(snippet.is_char_boundary(rs));
        assert!(snippet.is_char_boundary(re));
        assert_eq!(&snippet[rs..re], "TARGET_TOKEN");
        assert_eq!(offset + rs, m_start);
    }

    #[test]
    fn searches_terminals_and_agents_separately_and_maps_wrapline_hits() {
        let dir = make_temp_dir("term_filter");
        let mut term = TerminalSession::new_headless(10, 4, "sh", BufferKind::Terminal);
        // 16 chars wraps across 2 physical rows at width 10: row 0 ("0123456789") + row 1 ("NEEDLE")
        term.feed_bytes(b"0123456789NEEDLE\r\n");

        let mut agent = TerminalSession::new_headless(20, 4, "claude", BufferKind::Agent);
        agent.feed_bytes(b"agent found NEEDLE\r\n");

        let inputs = vec![
            TerminalInput {
                doc_id: DocId(10),
                kind: BufferKind::Terminal,
                title: "sh".to_string(),
                snapshot: Arc::new(term.search_snapshot()),
            },
            TerminalInput {
                doc_id: DocId(11),
                kind: BufferKind::Agent,
                title: "claude".to_string(),
                snapshot: Arc::new(agent.search_snapshot()),
            },
        ];

        // Agents filter returns ONLY agent hit
        let mut req_agents = base_request(dir.clone(), "NEEDLE");
        req_agents.filter = GlobalSearchFilter::Agents;
        req_agents.terminals = inputs.clone();
        let res_agents = run_search_sync(req_agents);
        assert_eq!(res_agents.hits.len(), 1);
        assert!(matches!(
            res_agents.hits[0].target,
            SearchTarget::Terminal {
                doc_id: DocId(11),
                kind: BufferKind::Agent,
                ..
            }
        ));

        // Terminals filter returns ONLY terminal hit with exact wrapped physical row/col!
        let mut req_terms = base_request(dir.clone(), "NEEDLE");
        req_terms.filter = GlobalSearchFilter::Terminals;
        req_terms.terminals = inputs;
        let res_terms = run_search_sync(req_terms);
        assert_eq!(res_terms.hits.len(), 1);
        match &res_terms.hits[0].target {
            SearchTarget::Terminal {
                doc_id,
                kind,
                abs_phys_row,
                phys_col,
                ..
            } => {
                assert_eq!(*doc_id, DocId(10));
                assert_eq!(*kind, BufferKind::Terminal);
                assert_eq!(*abs_phys_row, 1);
                assert_eq!(*phys_col, 0);
            }
            other => panic!("expected Terminal hit, got {other:?}"),
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn streaming_worker_cancellation_and_deadlock_free_drop() {
        let dir = make_temp_dir("worker_drop");
        for i in 0..40 {
            let mut content = String::new();
            for l in 0..60 {
                content.push_str(&format!("file_{i}_line_{l}_common_needle_value\n"));
            }
            fs::write(dir.join(format!("f_{i:02}.txt")), content).unwrap();
        }

        // Dispatch a search that hits MAX_HITS (filling batches), then immediately cancel and drop
        // WITHOUT draining msg_rx — Drop MUST not deadlock!
        let mut state = GlobalSearchState::new(dir.clone(), PromptState::new());
        state.prompt.open("common_needle");
        state.dispatch_now(Vec::new(), Vec::new());
        assert!(state.needs_poll());

        // Rapidly supersede with a second generation, then drop immediately.
        state.prompt.open("file_10_line_5");
        state.dispatch_now(Vec::new(), Vec::new());
        drop(state);

        // Also verify normal completion drains all hits and stops polling when idle.
        let mut state2 = GlobalSearchState::new(dir.clone(), PromptState::new());
        state2.prompt.open("file_10_line_5_common");
        state2.dispatch_now(Vec::new(), Vec::new());
        let deadline = Instant::now() + Duration::from_secs(5);
        while state2.needs_poll() && Instant::now() < deadline {
            state2.poll_messages();
            thread::sleep(Duration::from_millis(2));
        }
        assert!(!state2.needs_poll());
        assert_eq!(state2.hits.len(), 1);
        assert!(state2.error.is_none());

        // Verify disk preview builds cleanly with O(1) seek.
        state2.refresh_preview(|_| None);
        let preview = state2.preview.as_ref().expect("preview should be cached");
        assert!(preview.lines.iter().any(|l| l.is_match));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn max_hits_truncation_caps_results_cleanly() {
        let dir = make_temp_dir("max_hits");
        let mut big = String::new();
        for i in 0..(MAX_HITS + 250) {
            big.push_str(&format!("line {i} match_token\n"));
        }
        fs::write(dir.join("many.txt"), big).unwrap();

        let res = run_search_sync(base_request(dir.clone(), "match_token"));
        assert!(res.truncated);
        assert_eq!(res.hits.len(), MAX_HITS);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disk_preview_handles_minified_line_beyond_read_window() {
        let dir = make_temp_dir("minified_preview");
        // Line 0 is short, line 1 has >8 KB before the match (beyond the 3 KB after-slice read).
        let huge_prefix = "x".repeat(5_000);
        let huge_suffix = "y".repeat(3_500);
        let content =
            format!("intro_line\n{huge_prefix}MINIFIED_NEEDLE{huge_suffix}\noutro_line\n");
        fs::write(dir.join("bundle.min.js"), content).unwrap();

        let mut state = GlobalSearchState::new(dir.clone(), PromptState::new());
        state.prompt.open("MINIFIED_NEEDLE");
        state.dispatch_now(Vec::new(), Vec::new());
        let deadline = Instant::now() + Duration::from_secs(5);
        while state.needs_poll() && Instant::now() < deadline {
            state.poll_messages();
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(state.hits.len(), 1);
        assert!(state.hits[0].orig_match_byte_end() > PREVIEW_DISK_READ_BYTES / 2);

        state.refresh_preview(|_| None);
        let preview = state.preview.as_ref().expect("preview should be built");
        let match_line = preview
            .lines
            .iter()
            .find(|l| l.is_match)
            .expect("match line should be present in preview");
        let (rs, re) = match_line
            .match_byte_range
            .expect("match highlight range should be present");
        assert_eq!(&match_line.text[rs..re], "MINIFIED_NEEDLE");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cancellable_reader_aborts_mid_read_immediately_when_generation_changes() {
        struct CountingChunkReader {
            chunks_left: usize,
            reads_performed: Arc<AtomicUsize>,
            cancel_gen: Arc<AtomicU64>,
        }

        impl Read for CountingChunkReader {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if self.chunks_left == 0 {
                    return Ok(0);
                }
                self.chunks_left -= 1;
                let count = self.reads_performed.fetch_add(1, Ordering::SeqCst) + 1;
                // Cancel the search right after delivering the first chunk.
                if count == 1 {
                    self.cancel_gen.fetch_add(1, Ordering::SeqCst);
                }
                let fill = buf.len().min(4096);
                buf[..fill].fill(b'a');
                if fill > 0 {
                    buf[fill - 1] = b'\n';
                }
                Ok(fill)
            }
        }

        let reads_performed = Arc::new(AtomicUsize::new(0));
        let generation = Arc::new(AtomicU64::new(7));
        let aborted = Arc::new(AtomicBool::new(false));
        let inner = CountingChunkReader {
            chunks_left: 1000,
            reads_performed: Arc::clone(&reads_performed),
            cancel_gen: Arc::clone(&generation),
        };
        let reader = CancellableReader {
            inner,
            req_gen: 7,
            generation: Arc::clone(&generation),
            aborted: Arc::clone(&aborted),
        };

        let matcher = build_matcher("NEVER_MATCHES", false, SearchCaseMode::Sensitive).unwrap();
        let mut searcher = SearcherBuilder::new()
            .binary_detection(BinaryDetection::quit(b'\x00'))
            .bom_sniffing(false)
            .memory_map(MmapChoice::never())
            .heap_limit(Some(SEARCHER_HEAP_LIMIT_BYTES))
            .line_number(true)
            .build();

        struct NoopSink;
        impl Sink for NoopSink {
            type Error = io::Error;
            fn matched(&mut self, _: &Searcher, _: &SinkMatch<'_>) -> Result<bool, Self::Error> {
                Ok(true)
            }
        }

        let res = searcher.search_reader(&matcher, reader, NoopSink);
        assert!(res.is_err(), "cancelled reader should abort search_reader");
        assert!(aborted.load(Ordering::SeqCst));
        assert_eq!(
            reads_performed.load(Ordering::SeqCst),
            1,
            "must abort on the very next read after generation bump"
        );
    }

    #[test]
    fn huge_single_line_and_over_heap_limit_file_are_handled_safely() {
        let dir = make_temp_dir("huge_and_heap_limit");

        // 1. >80 KB single-line file with multi-byte UTF-8 and a match deep past 64 KB.
        let prefix = "a界👍".repeat(9_000); // 9_000 * 8 = 72_000 bytes
        let suffix = "z世🚀".repeat(2_000);
        let huge_ok = format!("{prefix}DEEP_BOUNDED_NEEDLE{suffix}\n");
        let expected_offset = prefix.len();
        fs::write(dir.join("a_huge_ok.txt"), &huge_ok).unwrap();

        // 2. Single-line file strictly larger than SEARCHER_HEAP_LIMIT_BYTES (no \n, no \0).
        let mut over_limit = vec![b'x'; SEARCHER_HEAP_LIMIT_BYTES + 16 * 1024];
        let token = b"DEEP_BOUNDED_NEEDLE";
        let mid = over_limit.len() / 2;
        over_limit[mid..mid + token.len()].copy_from_slice(token);
        fs::write(dir.join("b_over_limit.txt"), &over_limit).unwrap();

        // 3. Normal file after the over-limit file to verify the searcher recovers cleanly.
        fs::write(dir.join("c_after.txt"), "clean DEEP_BOUNDED_NEEDLE line\n").unwrap();

        let res = run_search_sync(base_request(dir.clone(), "DEEP_BOUNDED_NEEDLE"));
        assert!(res.error.is_none());
        // Must find both `a_huge_ok.txt` and `c_after.txt`, while skipping `b_over_limit.txt` safely!
        assert_eq!(res.hits.len(), 2);

        let huge_hit = res
            .hits
            .iter()
            .find(|h| matches!(&h.target, SearchTarget::DiskFile { rel_path, .. } if rel_path == "a_huge_ok.txt"))
            .expect("huge_ok hit should be found");
        assert!(huge_hit.line_text.len() <= MAX_SNIPPET_BYTES);
        let (rs, re) = huge_hit.match_byte_range;
        assert_eq!(&huge_hit.line_text[rs..re], "DEEP_BOUNDED_NEEDLE");
        assert_eq!(huge_hit.orig_match_byte_start(), expected_offset);
        assert_eq!(huge_hit.matched_text, "DEEP_BOUNDED_NEEDLE");

        assert!(
            res.hits
                .iter()
                .any(|h| matches!(&h.target, SearchTarget::DiskFile { rel_path, .. } if rel_path == "c_after.txt")),
            "subsequent files must still be searched after an over-heap_limit file"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn skips_utf16le_bom_files_while_searching_utf8_files() {
        let dir = make_temp_dir("utf16_bom");
        // UTF-16LE BOM + "needle" encoded in UTF-16LE (contains NUL bytes -> cannot open in UTF-8 Buffer).
        let mut utf16le = vec![0xFF, 0xFE];
        for ch in "needle\n".encode_utf16() {
            utf16le.extend_from_slice(&ch.to_le_bytes());
        }
        fs::write(dir.join("utf16.txt"), &utf16le).unwrap();
        fs::write(dir.join("utf8.txt"), "utf8 needle line\n").unwrap();

        let res = run_search_sync(base_request(dir.clone(), "needle"));
        assert!(res.error.is_none());
        assert_eq!(res.hits.len(), 1);
        match &res.hits[0].target {
            SearchTarget::DiskFile { rel_path, .. } => assert_eq!(rel_path, "utf8.txt"),
            other => panic!("expected DiskFile(utf8.txt), got {other:?}"),
        }

        // CRLF and LF lines both match anchored regex `^foo$` consistently on disk.
        fs::write(dir.join("crlf.txt"), "foo\r\nbar\r\nfoo\n").unwrap();
        let mut crlf_req = base_request(dir.clone(), "^foo$");
        crlf_req.regex_mode = true;
        let crlf_res = run_search_sync(crlf_req);
        assert!(crlf_res.error.is_none());
        assert_eq!(crlf_res.hits.len(), 2);
        assert_eq!(crlf_res.hits[0].line, 0);
        assert_eq!(crlf_res.hits[1].line, 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn terminal_regex_empty_line_matches_captured_blank_lines() {
        let dir = make_temp_dir("term_blank_regex");
        let mut term = TerminalSession::new_headless(20, 4, "/bin/sh", BufferKind::Terminal);
        term.feed_bytes(b"A\r\n\r\nB");

        let mut req = base_request(dir.clone(), "^$");
        req.filter = GlobalSearchFilter::Terminals;
        req.regex_mode = true;
        req.terminals = vec![TerminalInput {
            doc_id: DocId(1),
            kind: BufferKind::Terminal,
            title: "sh".to_string(),
            snapshot: Arc::new(term.search_snapshot()),
        }];

        let res = run_search_sync(req);
        assert!(res.error.is_none());
        assert_eq!(res.hits.len(), 1);
        assert_eq!(res.hits[0].line, 1);
        assert_eq!(res.hits[0].line_text, "");
        assert!(matches!(
            res.hits[0].target,
            SearchTarget::Terminal {
                abs_phys_row: 1,
                phys_col: 0,
                ..
            }
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn nav_mode_defaults_false_and_move_top_bottom_clamps() {
        let dir = make_temp_dir("nav_mode_top_bottom");
        let mut gs = GlobalSearchState::new(dir.clone(), PromptState::new());
        assert!(!gs.nav_mode);
        gs.move_top();
        gs.move_bottom();
        assert_eq!(gs.selected, 0);

        for line in 0..5 {
            gs.hits.push(GlobalSearchHit {
                target: SearchTarget::DiskFile {
                    path: dir.join("a.txt"),
                    rel_path: "a.txt".to_string(),
                    line_byte_offset: 0,
                },
                line,
                match_byte_range: (0, 1),
                line_text: "x".to_string(),
                snippet_byte_offset: 0,
                matched_text: "x".to_string(),
            });
        }
        gs.move_bottom();
        assert_eq!(gs.selected, 4);
        gs.move_top();
        assert_eq!(gs.selected, 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
