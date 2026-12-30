# `vix` v0.8.0 — Local Background Daemon (`vixd`) & Semantic `UiFrame` Protocol Design

## 1. Intent & Why

Today `vix` runs strictly in-process: if the user closes their terminal window, accidentally drops a Ghostty tab, or wants to step out of the editor and come back later, every running coding agent (`claude`, `codex`, `opencode`), interactive shell PTY, active LSP server, and unsaved buffer dies with the TUI process. This forces users to run an external terminal multiplexer *outside* `vix`, duplicating tabs, splits, and session management across two tools.

**`v0.8.0` eliminates the need for an external local multiplexer** by turning the single `vix` binary into both a lightweight stateless TUI client and a persistent background session daemon (`vix --daemon`, referred to architecturally as **`vixd`**), connected over a local Unix domain socket using a **viewport-scoped, revision-delta semantic `UiFrame` protocol**:

1. **Session survival:** Closing Ghostty (`SIGHUP` / socket EOF) or pressing `<leader>D` (`:detach`) detaches the TUI client in <1ms while `vixd` keeps all open & parked workspaces, Task Tabs, Split Blocks, live PTY/agent sessions, LSP servers, and unsaved `Rope` buffers alive in the background.
2. **Instant reattach:** Running `vix` (or `vix attach`) reconnects to `vixd` in <2ms right where you left off — including any agent status changes (`OSC 7501` / `OSC 99` attention badges and Global Agent Inbox updates) that happened while no client was attached.
3. **Zero-chrome Pure Editor fast path preserved:** `vix <single_file>` and `$EDITOR` invocations (`git commit`, `git rebase -i`) bypass `vixd` completely and run in-process so blocking editor workflows (`git commit` waiting for `:wq` exit) and quick single-file edits stay <5ms with zero daemon overhead.
4. **Industry-standard headless split for `v0.9.0` SSH & future clients:** Keeping `vixd` 100% inside pure `vix-core` (zero `ratatui` / `crossterm` dependencies) and streaming viewport-scoped semantic `UiFrame` deltas means `v0.9.0` Remote SSH (`ssh host vix --server --stdio`) and any future native desktop GUI client reuse the exact same protocol and state engine without rewriting the server.

---

## 2. Goals, Non-Goals & Anti-Goals

### Goals
- **Single binary, zero new external runtime daemons, zero new Cargo dependencies:** Ship `vixd` inside the existing `vix` binary (`vix --daemon`) using Rust `std::os::unix::net::UnixListener`/`UnixStream`, `serde`, and `serde_json` length-prefixed framing.
- **`vix-core` owns layout geometry, mouse hit-testing, and `UiFrame`:** Move pure `LayoutRect` area math (`compute_workspace_areas_full`, `compute_sidebar_layout`, `compute_pane_layout_with_header`, `sidebar_tab_at_col`, `should_show_pane_header`) and mouse hit-testing into `vix-core` so `vix-core` has a single mathematical source of truth for viewport sizing, mouse routing, and `UiFrame` generation — while keeping **zero TUI dependencies** in `vix-core`.
- **Stateless `vix-tui` renderer (`fn render_ui_frame(frame, &UiFrame, &Theme)`):** Refactor `vix-tui` to render `&UiFrame` both in-process (`vix <file>`, `vix --no-daemon`, and unit tests) and over `vixd.sock`, keeping all existing `vix-tui` render, Unicode, and tiny-terminal tests green.
- **Per-pane revision delta compression:** Gate editor and terminal pane payloads in `UiFrameDelta` by monotonic `(PaneId, u64)` revisions so unchanged splits transmit a 16-byte `PaneFrameDelta::Unchanged` token instead of re-sending text or terminal grids.
- **Secure, race-free local Unix socket lifecycle:** `0700` socket directory, `0600` socket file, advisory lockfile (`vixd.lock`) preventing concurrent auto-spawn races, stale-socket cleanup, readiness pipe on background spawn, and protocol/version handshake (`vix --update` safe).
- **Ergonomic CLI & Ex controls:** Auto-attach on `vix` / `vix <dir>`, `--no-daemon` standalone flag, `vix attach [target]` (`vix a`), `vix ls [--json]`, `vix kill-server [--force]`, `<leader>D` / `:detach` (`:det`), and `:kill-server[!]`.

### Non-Goals (Scheduled for Subsequent Milestones)
- **Remote SSH transport (`ssh://host/path` workspaces, SSH ControlMaster, network reconnect):** Deferred to **`v0.9.0`** once local `vixd` is battle-tested in daily use.
- **External agent automation RPC (`vix ctl` / MCP server mutations):** Deferred to **`v0.9.x` / M10c** (though the JSON control framing on `vixd.sock` is designed to host `vix ctl` cleanly).
- **Windows named pipes:** `vix` targets macOS and Linux (`AGENTS.md`); Unix domain sockets (`std::os::unix::net`) are supported natively on both.

### Anti-Goals (Failure Conditions Even If Technically Working)
- **Breaking `$EDITOR="vix"` (`git commit`):** `vix COMMIT_EDITMSG` or `vix file.rs` must NEVER hand off to `vixd` and exit `0` prematurely before the user saves and quits.
- **Killing live agents on terminal close or version mismatch:** Closing Ghostty (`SIGHUP` / broken pipe) or running a newer `vix` binary after `vix --update` must NEVER kill live background PTYs/agents or discard unsaved buffers without explicit `--force` / `!`.
- **Adding `ratatui` or `crossterm` to `vix-core`:** Strictly forbidden by `AGENTS.md`.
- **Layout / viewport drift or tiny-terminal panics:** `0×0`, `1×1`, `width == 0`, `height <= 2`, CJK wide chars, and ZWJ emoji clusters must never panic on either client or daemon.

---

## 3. Architectural Approaches Considered

| Approach | Summary | Trade-offs & Why Chosen / Rejected |
| :--- | :--- | :--- |
| **1. Raw Terminal-Cell Frame Stream (terminal-multiplexer style)** | Link `vix-tui` into `vixd`, rasterize into `ratatui::Buffer` on the daemon, and stream dirty character cells over `vixd.sock`. | Smallest short-term diff, **but** forces presentation dependencies into the server, couples wire frames to fixed character cells + server-side theme/icon settings, complicates multi-size clients & `v0.9.0` local+remote workspace compositing, and is a dead end for a native GUI client. **Rejected.** |
| **2. Per-Workspace Daemon (`1 socket per repo`)** | Run a separate `vixd-<ws_id>.sock` process per repository; client switches sockets on workspace switch. | Per-repo crash isolation, **but** breaks detached background `Global Agent Inbox` aggregation (`OSC 7501`/`OSC 99` urgency across parked workspaces) and requires N sockets to poll `]a`. **Rejected.** |
| **3. Single Per-User `vixd` (`WorkspaceHub` in pure `vix-core`) + Viewport-Scoped Semantic `UiFrameDelta` (Chosen)** | One per-user `vixd` hosts `WorkspaceHub` in pure `vix-core`, computes `LayoutRect` viewports, and streams viewport-scoped semantic `UiFrameDelta`s + OSC 52 events to stateless `vix-tui` clients. | Industry-standard headless editor split (embedded headless UI-RPC architectures and modern remote-capable editors): pure `vix-core` daemon, ~150–400B keystroke deltas, local client theme/icon rendering, multi-client friendly, `v0.9.0` SSH ready, and validated against all 135 existing `vix-tui` tests in PR 1 before adding sockets. **Chosen.** |

---

## 4. Detailed Design

### 4.1 Unified Geometry & Mouse Routing in `vix-core`
To let `vixd` size panes/PTYs and route mouse input without `ratatui`:
- Move pure `LayoutRect` layout functions into `crates/vix-core/src/ui_layout.rs` (re-exported from `vix_core` and wrapped by `crates/vix-tui/src/layout.rs` converting `LayoutRect <-> ratatui::layout::Rect` so existing `vix-tui` callers stay source-compatible):
  - `WorkspaceAreasRect { tabline: Option<LayoutRect>, explorer: Option<LayoutRect>, workspace: LayoutRect, status: LayoutRect, command: LayoutRect }`
  - `SidebarLayoutRect`, `PaneInnerLayoutRect`, `SIDEBAR_TABS`, `sidebar_tab_at_col`, `should_show_pane_header`, `compute_tabline_hit_layout` (using `unicode-width`, which is already in `vix-core`).
- Move `MouseDragState` and `route_mouse_event_with_drag` into `vix-core` (`AppState::handle_mouse_event(&mut self, m: MouseEvent, terminal_area: LayoutRect, drag: &mut MouseDragState) -> bool` and `WorkspaceHub::handle_mouse_event(...)`), plus `AppState::sync_viewport_area(&mut self, terminal_area: LayoutRect)` (performing the exact explorer/git/agents/workspaces sidebar height updates, `set_pane_viewport_size`, and `sync_terminal_sizes` currently in `vix-tui/src/terminal.rs::sync_viewport`).

### 4.2 Viewport-Scoped Semantic `UiFrame` & `UiFrameDelta` (`crates/vix-core/src/ui_frame.rs`)
Every rendered frame is represented by a `serde`-serializable `UiFrame` in `vix-core`, containing **only visible viewport data** (never full `Rope` buffers or full 10k-line scrollbacks):
- **Top-level chrome & preferences:**
  - `theme_name: String`, `transparent_bg: bool`, `icon_style: String` (client resolves `Theme::by_name(&frame.theme_name).with_transparency(frame.transparent_bg)` locally — live `:theme` preview works seamlessly!).
  - `mode: Mode`, `leader_pending: bool`, `tabline_visible: bool`.
  - `tabline: Option<TablineFrame>` (`workspace_name`, `branch_hint`, `open_workspace_count`, `global_urgent_count`, `tabs: Vec<TabSummary>`).
  - `sidebar: Option<SidebarFrame>` (active `SidebarKind`, filter bar state + cursor, global inbox unread indicator, and the visible body rows + scroll window for `Workspaces` | `Files` | `Git` | `Agents`).
- **Workspace content (`WorkspaceContentFrame`):**
  - `GitDiff(GitDiffFrame)` when `git.active` is full-workspace continuous diff (visible diff lines, inline review comment strips, hunk/file headers, cursor).
  - `Panes { panes: Vec<PaneFrame>, dividers: Vec<(SplitAxis, LayoutRect)> }`:
    - Each `PaneFrame` carries `pane_id: PaneId`, `rect: LayoutRect`, `is_active: bool`, `is_zoomed: bool`, `is_preview: bool`, `header: Option<PaneHeaderFrame>`, `rev: u64`, and `body: PaneBodyFrame`:
      - `PaneBodyFrame::Welcome(WelcomeFrame)` (recent workspaces `1..=5`, version).
      - `PaneBodyFrame::Editor(EditorPaneFrame)` — **only the visible screen rows** (`<= rect.height`, pre-sliced for soft-wrap or horizontal scroll!) with line numbers, diagnostic gutter severity, git diff sign, `Vec<StyledSegment>` syntax/search/visual spans, matching-bracket cell, and pane-relative cursor.
      - `PaneBodyFrame::Terminal(TerminalPaneFrame)` — visible `TermSnapshot` (`cols × rows`), live vs Copy Mode cursor/selection, and visible inline terminal comment strips.
- **Overlays & Popups (`OverlayFrame`):**
  - `AttentionToast` (active workspace or cross-workspace `GlobalAttentionToast`), `HoverPopup`, `PickerModal` (visible ~25 items + preview lines), `GlobalSearchModal` (query, filter badges, visible hits + preview lines), `LspPickerModal`, and floating input/confirmation modals (`Explorer`, `Git` commit/discard/comment, `Workspaces` new-worktree/remove, `Agents` spawn/rename/kill, `TerminalComment`).
- **Status & Command rows + Hardware Cursor:**
  - `status_bar: StatusBarFrame`, `command_bar: CommandBarFrame`, and `cursor: Option<ScreenCursor>` (`x: u16, y: u16, shape: CursorShape { SteadyBlock | SteadyBar }`).
- **Delta Wire Compression (`UiFrameDelta`):**
  - Per client connection, `vixd` remembers `last_pane_revs: HashMap<PaneId, (LayoutRect, bool, bool, u64)>` (`(rect, is_active, is_zoomed, content_rev)` where `content_rev` combines buffer/syntax/cursor/viewport/search/diagnostic state for editor panes or `output_rev` + vi-cursor/selection/comments for terminal panes).
  - When a pane's tuple matches the client's last sent state, `UiFrameDelta` emits `PaneSlotDelta::Unchanged { pane_id, rev }` (~16 bytes); the client's `ClientFrameCache` reconstructs the full `UiFrame` in $O(1)$ and passes `&UiFrame` to `render_ui_frame`.
  - *(Engineering call — Pane-level vs. line-level granularity):* Active editor panes serialize at **visible-viewport pane granularity** (`<= 60–80` visible rows, ~4–8 KB JSON, ~20µs `serde_json` latency — >500× under the 16ms 60fps budget) rather than per-line sub-deltas in `v0.8.0`, keeping `UiFrameDelta` and `ClientFrameCache` simple and deterministic. Line-level sub-deltas remain an optional `v0.9.0` optimization if high-RTT SSH profiling ever requires it.

### 4.3 `vixd` Wire Protocol & Socket Security (`crates/vix-core/src/daemon.rs`)
- **Socket Location:**
  1. `VIX_SOCKET` env var if non-empty (used by tests and custom isolated daemons).
  2. `$XDG_RUNTIME_DIR/vix/vixd.sock` if `XDG_RUNTIME_DIR` is set and valid.
  3. Fallback: `<default_state_dir>/vixd.sock` (`$XDG_STATE_HOME/vix/vixd.sock` or `~/.local/state/vix/vixd.sock`); if total path length exceeds `96` bytes (`SUN_PATH` safety margin), fallback to `/tmp/vix-<uid>/vixd.sock`.
- **Filesystem Permissions (Zero TOCTOU):**
  - Parent directory (`.../vix` or `/tmp/vix-<uid>`) is created or verified with mode `0700` owned by current effective `uid` (refuse to bind/connect if owned by another `uid` or group/world-accessible!). Socket file permissions are set to `0600`.
- **Lockfile & Race-Free Auto-Spawn:**
  - `vixd` acquires a non-blocking exclusive `flock` on `<sock_dir>/vixd.lock` before unlinking any stale `vixd.sock` and binding `UnixListener`.
  - When `vix` auto-spawns `vix --daemon`: it spawns `current_exe()` with `--daemon --socket <path>` (detaching into its own session with `stdin`/`stdout`/`stderr` on `/dev/null` after signaling readiness). If another `vix` process won `vixd.lock` concurrently, the losing `--daemon` exits `0` immediately.
  - *(Engineering call — Concurrent auto-spawn connect backoff):* Both winning and losing `vix` clients connect via a bounded exponential backoff retry loop (`5ms, 10ms, 20ms, 40ms, 80ms...` up to a `2s` total deadline) whenever `UnixStream::connect` returns `NotFound` or `ConnectionRefused` during startup, guaranteeing deterministic attach even if the losing daemon exits before the winning daemon finishes `bind()` + `listen()`.
- **Non-Blocking Outbound Backpressure & Latest-Frame Coalescing *(Engineering call)*:**
  - `vixd` NEVER blocks on socket writes (`set_nonblocking(true)`). Each `ClientConnection` holds:
    1. An in-progress raw byte slice (`in_flight_write: VecDeque<u8>`, capped at `16 MiB`) so an already-started length-prefixed frame is never truncated mid-frame on `WouldBlock`.
    2. **Single-slot latest-frame coalescing:** If `in_flight_write` is non-empty when a new UI tick occurs, `vixd` simply sets `client.frame_dirty = true` instead of queueing intermediate frames, and only advances `client.last_pane_revs` when the next `UiFrameDelta` is actually serialized into `in_flight_write` — guaranteeing **zero OOM**, **zero `ClientFrameCache` desync**, and instant catch-up once a slow/resumed client drains its socket.
    3. A bounded control/clipboard queue (`<= 32` `ClipboardOsc52` / ack items). If a suspended or dead client fails to drain `in_flight_write` for `> 5s` while full, `vixd` drops that client connection cleanly without affecting any workspace or other client.
- **Framing:**
  - 4-byte big-endian `u32` payload length (`<= MAX_IPC_FRAME_BYTES = 16 MiB`) + UTF-8 `serde_json` payload, over non-blocking / poll-driven `UnixStream`.
- **Messages (`ClientToDaemon` / `DaemonToClient`):**
  - `ClientToDaemon`:
    - `Attach { protocol_version: u32, binary_version: String, cols: u16, rows: u16, launch_cwd: PathBuf, target_workspace: Option<PathBuf>, open_files: Vec<PathBuf> }`
    - `InputKey(KeyEvent)`
    - `InputMouse(MouseEvent)`
    - `InputPaste(String)`
    - `Resize { cols: u16, rows: u16 }`
    - `Detach`
    - `ListSessions` (one-shot control request for `vix ls`)
    - `KillServer { force: bool }` (one-shot control request for `vix kill-server`)
  - `DaemonToClient`:
    - `AttachAck { protocol_version: u32, binary_version: String }`
    - `AttachRejected { protocol_version: u32, binary_version: String, has_live_state: bool, reason: String }`
    - `Frame(Box<UiFrameDelta>)`
    - `ClipboardOsc52(String)` (client writes OSC 52 to its own controlling terminal stdout!)
    - `Detached { workspace_count: usize, live_session_count: usize }`
    - `SessionEnded` (all workspaces closed via `:q` / `:qa` / `:kill-server`)
    - `SessionsReport(DaemonStatusReport)`
    - `KillServerAck { ok: bool, message: String }`
- **Version Handshake (`vix --update` Upgrade Flow):**
  - If `ClientToDaemon::Attach` has `protocol_version != DAEMON_PROTOCOL_VERSION` (or `binary_version != env!("CARGO_PKG_VERSION")`):
    - If `vixd` currently has **zero dirty buffers and zero live PTY/agent sessions**, the client automatically sends `KillServer { force: false }`, waits up to 1s for clean shutdown (preserving saved `layouts/<ws_id>.json`), and spawns the new `vixd` transparently!
    - If `vixd` **has dirty buffers or live PTY/agent sessions**, `AttachRejected { has_live_state: true, ... }` is returned and `vix` prints an actionable message to stderr (`vixd vX.Y.Z is running active sessions; finish & run 'vix kill-server' to upgrade daemon, or run 'vix --no-daemon'`) and exits non-zero without harming running agents.

### 4.4 Event Loop, Multi-Client Sizing & Detach/Quit Lifecycle
- **`vixd` Event Loop:**
  - Single-threaded deterministic state loop (matching current `run_hub_with_log` latency & safety): polls `UnixListener` + connected `UnixStream` clients + `hub.poll_background()` (16ms tick when any PTY/LSP/search is active; 500ms tick when explorer is visible; idle block on socket/timer otherwise — **0% CPU when idle with no live PTYs**!).
- **Multi-Client Policy (`latest-active`):**
  - Multiple terminals can attach at once. *(Engineering call — Preventing background resize ping-pong):* Only `Attach`, `InputKey`, `InputMouse`, or `InputPaste` promotes a client to the **active sizing client**; `Resize` (`SIGWINCH`) updates `WorkspaceHub`'s viewport only when sent by the currently active sizing client (passive secondary windows record their new `(cols, rows)` and re-claim active sizing the moment the user interacts with them). Broadcast frames go to all attached clients.
- **Detach vs. Quit Semantics:**
  - **Window close (`SIGHUP` / `SIGTERM` on client / socket EOF) or `<leader>D` / `:detach` (`:det`):** Detaches only that client. `vixd` saves layouts opportunistically and keeps all open & parked workspaces, live PTYs/agents, LSPs, and unsaved buffers running in memory. After leaving alt-screen on explicit detach, the client prints: `[detached from vixd · N workspace(s), M active session(s) — run 'vix attach' to resume]`.
  - **`:q` / `<leader>q` / `:wq` / `:qa`:** Works identically to `v0.7.0` (`Split Block → Task Tab → Workspace`). When the user closes the **final** open workspace (and `parked` is empty with zero live sessions/dirty buffers), `vixd` saves layouts, sends `SessionEnded` to attached clients, unlinks `vixd.sock`, and exits cleanly so no idle daemon lingers after an intentional full quit! (Conversely, if `:q` on the last workspace has a live agent/terminal and `!force`, in `vixd` mode `:q` offers/performs park-or-warn without killing the session; `:qa!` or `:kill-server!` force-terminates all sessions and exits.)
- **CLI Routing Matrix:**
  - `vix` -> auto-spawn/attach `vixd`, switch to (or register & switch to) `cwd` workspace.
  - `vix <dir>` -> auto-spawn/attach `vixd`, switch to `<dir>` workspace with Explorer open.
  - `vix <file1> <file2> ...` (2+ files) -> auto-spawn/attach `vixd` in `cwd`, open files.
  - `vix <single_file>` or ephemeral Git file (`COMMIT_EDITMSG`, `MERGE_MSG`, `git-rebase-todo`, etc.) -> **in-process Pure Editor mode (zero `vixd`)**. *(Engineering call — Strict in-process isolation):* Pure Editor mode runs 100% isolated from `vixd` (zero socket probing or register/LSP sync; OS clipboard sharing works natively via OSC 52 / `unnamedplus`), keeping `$EDITOR` startup `<5ms` even if no daemon is running.
  - `vix --no-daemon [args...]` -> run in-process standalone `WorkspaceHub` (exact `v0.7.0` behavior).
  - `vix attach [path_or_name]` / `vix a [path_or_name]` -> attach to `vixd` at its current active workspace (without switching to `cwd`), or switch to `path_or_name` if provided.
  - `vix ls [--json]` -> print running `vixd` workspaces, Task Tab counts, dirty buffer counts, and agent/terminal statuses (if `vixd` is not running, print `No vixd server running.` and exit `0`).
  - `vix kill-server [--force]` -> gracefully stop `vixd` (refuses with exit `1` and lists dirty buffers / live sessions unless `--force`).

---

## 5. Planned 3-PR Delivery Breakdown (`v0.8.0`)

1. **PR 1 (`feat/v080-ui-frame`):** Move pure `LayoutRect` geometry & mouse hit-testing into `vix-core` (`ui_layout.rs`), build viewport-scoped `UiFrame` + `UiFrameDelta` + `ClientFrameCache` in `vix-core` (`ui_frame.rs`), and refactor `vix-tui` (`render.rs`, `terminal.rs`, `lib.rs`) to render `&UiFrame` statelessly with all 780+ workspace tests passing.
2. **PR 2 (`feat/v080-vixd-engine`):** Implement `crates/vix-core/src/daemon.rs` (`vixd` server loop, `0700`/`0600` Unix socket + `flock` lockfile, `ClientToDaemon`/`DaemonToClient` framing, multi-client broadcast, `ListSessions`, `KillServer`, version mismatch protection, `<leader>D` / `:detach` / `:kill-server[!]`) + thin `vix-tui::run_attached_client` loop and headless multi-client / crash / SIGHUP integration tests.
3. **PR 3 (`feat/v080-cli-attach-and-docs`):** Wire `vix` CLI auto-spawn/attach (`--daemon`, `--no-daemon`, `attach`/`a`, `ls`, `kill-server`, `$EDITOR` / single-file in-process guard, readiness pipe, auto-restart on clean version bump) and update `:help` (`*daemon* *vixd* *detach*`), `--help`, `README.md`, `man/vix.1`, `vixrc.example`, and `vix-mastery-guide.html`.

---

## 6. What Is Left to the Builder
- Exact internal sub-struct factoring inside `crates/vix-core/src/ui_frame.rs` and `crates/vix-tui/src/render.rs` (keeping file responsibilities clean and modular).
- Polling implementation details on `UnixListener`/`UnixStream` (`mio` — already in our dependency tree via `crossterm` — or `poll(2)` / non-blocking `read` with `16ms`/`500ms` ticks, without adding new external crates to `vix-core` unless already workspace-locked; note `std` non-blocking sockets + short idle wait or `libc`/`rustix` is zero-new-dep, and `vix-core` has `#![forbid(unsafe_code)]` / zero `unsafe` so pure safe `std::os::unix::net` non-blocking streams + `std::thread` channel bridge into a single `mpsc::Receiver<DaemonEvent>` gives **instant 0ms wakeup with 0% idle CPU and zero `unsafe`!**).
