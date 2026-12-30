# `vix` v0.8.0 PR 2 — `vixd` Background Daemon Engine, Unix Socket Security & `vix-tui` Attached Client Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Implement the `vixd` background session server in pure `vix-core` (`crates/vix-core/src/daemon/`) with `0700`/`0600` Unix domain socket security, `vixd.lock` single-instance coordination, non-blocking latest-frame coalescing, active-input multi-client sizing, `<leader>D` / `:detach` / `:kill-server[!]` commands, and the stateless `vix-tui` attached client (`crates/vix-tui/src/client.rs`).

**Architecture:** `vix-core::daemon` owns the length-prefixed JSON wire codec (`<= 16 MiB`), socket path/permission guards, advisory lockfile (`std::fs::File::try_lock`), and deterministic `DaemonServer` hosting `WorkspaceHub` with zero TUI dependencies and zero `unsafe`. `vix-tui::client` provides exponential-backoff socket connection (`5ms..2s`), pre-alt-screen version handshake, `ClientSession` (`ClientFrameCache` + OSC 52 forwarding), and `run_attached_client` rendering `&UiFrame` via `render_ui_frame`.

**Tech Stack:** Rust 2024 edition (`vix-core`, `vix-tui`), `std::os::unix::net::{UnixListener, UnixStream}`, `std::fs::File::try_lock`, `serde` + `serde_json`, `ratatui` + `crossterm` (`vix-tui` only).

**Spec:** `docs/superpowers/specs/2026-12-30-vix-v080-vixd-local-daemon-design.md`

## Global Constraints

- `crates/vix-core` MUST have ZERO TUI dependencies (`ratatui` or `crossterm` must never appear in `crates/vix-core/Cargo.toml`), ZERO new Cargo dependencies (`Cargo.toml` and `Cargo.lock` unchanged), and ZERO `println!`, `eprintln!`, or `dbg!` in non-test code.
- Never add `#![allow(clippy::...)]` or `#[allow(clippy::...)]` to silence lints; zero `unsafe`.
- Keep `--no-default-features` compiling and passing with zero `tree-sitter` dependencies (`cargo tree -p vix --no-default-features --locked` must never contain `tree-sitter`).
- `crates/vix-tui` MUST never panic on tiny/zero-sized terminals (`0x0`, `width == 0`, `height <= 2`) or multi-byte/wide Unicode (CJK, ZWJ emoji, combining diacritics).
- Never mention third-party competitor or file-tree plugin names anywhere in code, comments, commit messages, or docs.
- Never mutate `~/.vixrc`, `$XDG_RUNTIME_DIR/vix`, or `~/.local/state/vix` in tests — always use isolated temporary directories (and ensure socket paths in tests stay `< 96` bytes under `/tmp`).

## Review Focus

1. **Oversized / malformed IPC length header DoS & partial-read framing:** An untrusted or corrupted peer sending a `u32` length header `> MAX_IPC_FRAME_BYTES` (`16 MiB`) must be rejected immediately upon reading the 4-byte header *before* allocating a buffer, and partial byte deliveries (e.g., 1–7 bytes at a time) must reassemble cleanly without dropping or corrupting frames. (Pinned in Task 1.)
2. **Socket directory/file permission & symlink TOCTOU + `SUN_PATH` overflow:** Socket parent directories that are symlinks, owned by a different `uid`, or group/world-accessible (`mode & 0o077 != 0`) must be rejected on both `bind` and `connect`; socket paths exceeding `96` bytes must deterministically fall back to `/tmp/vix-<uid>/vixd.sock`; and concurrent `DaemonServer::bind` calls on the same socket path must return `DaemonBindOutcome::AlreadyRunning` via `vixd.lock` without unlinking the live winner's `vixd.sock`! (Pinned in Task 1 & Task 2.)
3. **Non-blocking outbound backpressure & single-slot latest-frame coalescing:** A suspended/unreading client whose kernel socket send buffer fills (`WouldBlock`) must NEVER block `DaemonServer` or freeze a healthy second client; intermediate UI ticks must coalesce into `frame_dirty = true` without advancing that stalled client's `DaemonFrameEncoder` (preventing `ClientFrameCache` `Unchanged` rev desync when the client resumes!), and a client stalled beyond `write_stall_timeout` (`5s` default) must be evicted cleanly. (Pinned in Task 2.)
4. **Passive multi-client `SIGWINCH` resize ping-pong:** When two clients are attached (`120x40` active, `80x24` passive), a passive `ClientToDaemon::Resize { cols: 60, rows: 20 }` from Client B must NOT shrink `WorkspaceHub`'s active PTY/editor viewport, whereas `InputKey` from Client B promotes Client B to active sizing owner and resizes `WorkspaceHub` to `60x20`. (Pinned in Task 2.)
5. **Pre-alt-screen version rejection & SIGHUP/EOF session survival:** Connecting with a mismatched `protocol_version` or `binary_version` must return `ClientExitOutcome::Rejected { has_live_state, .. }` cleanly without entering raw terminal mode or killing live sessions, and dropping/disconnecting an attached client (`EOF` / `Detach`) must leave unsaved `Rope` edits and headless agent PTY output + `OSC 7501` status updates intact upon reattach. (Pinned in Task 2 & Task 3.)

---

### Task 1: `vixd` Wire Protocol, Framing, `0700`/`0600` Socket & Lock Guards, and `<leader>D` / `:detach` / `:kill-server[!]` Commands

**Files:**
- Create: `crates/vix-core/src/daemon/mod.rs`
- Create: `crates/vix-core/src/daemon/protocol.rs`
- Modify: `crates/vix-core/src/lib.rs`
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/workspace_hub.rs`

**Interfaces:**
- Consumes: `KeyEvent`, `MouseEvent`, `UiFrameDelta`, `WorkspaceHub`, `AppState`, `Command`, `ExCommand`.
- Produces:
  - In `vix_core::daemon` (re-exported from `vix_core`):
    - `DAEMON_PROTOCOL_VERSION: u32 = 1`, `MAX_IPC_FRAME_BYTES: usize = 16 * 1024 * 1024`, `MAX_UNIX_SOCKET_PATH_BYTES: usize = 96`
    - `ClientToDaemon` (`Attach`, `InputKey`, `InputMouse`, `InputPaste`, `Resize`, `Detach`, `ListSessions`, `KillServer { force: bool }`)
    - `DaemonToClient` (`AttachAck`, `AttachRejected`, `Frame(Box<UiFrameDelta>)`, `ClipboardOsc52(String)`, `Detached { workspace_count: usize, live_session_count: usize }`, `SessionEnded`, `SessionsReport(DaemonStatusReport)`, `KillServerAck { ok: bool, message: String }`)
    - `DaemonStatusReport` & `DaemonWorkspaceSummary`
    - `encode_ipc_frame<T: Serialize>(msg: &T) -> Result<Vec<u8>, String>`
    - `IpcReadBuffer` (`new()`, `push_bytes(&mut self, chunk: &[u8]) -> Result<(), String>`, `next_frame<T: DeserializeOwned>(&mut self) -> Result<Option<T>, String>`)
    - `write_ipc_message<W: Write, T: Serialize>(writer: &mut W, msg: &T) -> io::Result<()>` and `read_ipc_message<R: Read, T: DeserializeOwned>(reader: &mut R) -> io::Result<Option<T>>` (`Ok(None)` on clean 0-byte EOF before frame start; `Err(UnexpectedEof)` mid-frame; `Err(InvalidData)` on `> MAX_IPC_FRAME_BYTES` or bad JSON)
    - `current_effective_uid() -> u32` (100% safe `std`: reads `/proc/self` metadata `.uid()` on Linux, falling back on macOS/other Unix to a `OnceLock<u32>` 0-byte `create_new(true)` probe file in `std::env::temp_dir()`)
    - `resolve_default_socket_path() -> PathBuf` and `resolve_socket_path_with(vix_socket: Option<&OsStr>, xdg_runtime_dir: Option<&OsStr>, state_dir: &Path, uid: u32) -> PathBuf` (`VIX_SOCKET` -> `$XDG_RUNTIME_DIR/vix/vixd.sock` -> `<state_dir>/run/vixd.sock`, falling back to `/tmp/vix-<uid>/vixd.sock` when resolved path length exceeds `MAX_UNIX_SOCKET_PATH_BYTES`, except explicit `VIX_SOCKET` which is returned verbatim and validated on bind/connect)
    - `ensure_secure_socket_parent(sock_path: &Path) -> io::Result<PathBuf>` and `verify_secure_socket_for_connect(sock_path: &Path) -> io::Result<()>`
    - `DaemonLockGuard::try_acquire(sock_dir: &Path) -> io::Result<Option<DaemonLockGuard>>` (locks `<sock_dir>/vixd.lock` with `0600` via `std::fs::File::try_lock()`)
  - In `vix_core::{Command, ExCommand, WorkspaceHub}`:
    - `Command::DetachClient`, `Command::KillServer { force: bool }`
    - `ExCommand::Detach` (`:detach`, `:det`), `ExCommand::KillServer { force: bool }` (`:kill-server[!]`, `:killserver[!]`)
    - `<leader>D` mapped to `Command::DetachClient` in `Normal`/`Visual`, `Explorer`, `GitSidebar`, `GitDiff`, `AgentsSidebar`, and `WorkspacesSidebar`
    - `HubDaemonRequest { DetachActiveClient, KillServer { force: bool } }`
    - `WorkspaceHub::set_daemon_mode(&mut self, enabled: bool)`, `WorkspaceHub::is_daemon_mode(&self) -> bool`, `WorkspaceHub::take_daemon_request(&mut self) -> Option<HubDaemonRequest>`, `WorkspaceHub::any_dirty_or_live(&self) -> Option<String>`, `WorkspaceHub::live_session_count(&self) -> usize`, `WorkspaceHub::open_workspace_count(&self) -> usize`, and `WorkspaceHub::status_report(&self, socket_path: &Path, attached_clients: usize) -> DaemonStatusReport`

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/daemon/protocol.rs` and `crates/vix-core/src/workspace_hub.rs`**

Add unit tests verifying:
1. `ipc_framing_reassembles_byte_by_byte_chunks_and_rejects_oversized_header_without_allocating`:
   - Round-trips `ClientToDaemon` and `DaemonToClient` through `encode_ipc_frame` -> `IpcReadBuffer` fed 3 bytes at a time.
   - Feeding a 4-byte header `(MAX_IPC_FRAME_BYTES as u32 + 1).to_be_bytes()` returns `Err(...)` immediately on the 4-byte header without waiting for payload bytes.
   - `read_ipc_message` returns `Ok(None)` on clean 0-byte EOF and `Err(UnexpectedEof)` on truncated mid-frame EOF.
2. `socket_path_resolution_permissions_symlink_and_lock_guard_invariants`:
   - Precedence `VIX_SOCKET` > `XDG_RUNTIME_DIR` > `<state_dir>/run/vixd.sock`, and `> 96`-byte `state_dir` falls back to `/tmp/vix-<uid>/vixd.sock`.
   - `ensure_secure_socket_parent` creates missing leaf dir with `0700`, rejects pre-existing `0755`/`0777` dirs, and rejects symlink dirs.
   - `DaemonLockGuard::try_acquire` succeeds once (`Ok(Some(_))`), returns `Ok(None)` on a second handle in the same directory while held, and succeeds again once the first guard drops.
3. `leader_big_d_and_ex_detach_kill_server_commands_route_cleanly_in_standalone_and_daemon_modes`:
   - `<Space>D` and `:detach` / `:det` and `:kill-server` / `:kill-server!` parse and map to `Command::DetachClient` and `Command::KillServer { force }`.
   - In standalone `WorkspaceHub` (`daemon_mode == false`), both keep `DispatchOutcome::Continue` and show a clear status message without quitting.
   - In `daemon_mode == true`, `take_daemon_request()` yields `Some(HubDaemonRequest::DetachActiveClient)` / `Some(HubDaemonRequest::KillServer { force })`, and non-force `:q` on the last open workspace with a live headless terminal returns `DispatchOutcome::Continue` with a warning instead of killing the live session.

- [ ] **Step 2: Run targeted tests to verify RED failure**

Run: `cargo test -p vix-core daemon --locked`
Expected: FAIL (`daemon` module not found).

- [ ] **Step 3: Implement `daemon/protocol.rs`, `daemon/mod.rs`, and `<leader>D` / `:detach` / `:kill-server[!]` hub plumbing**

Implement all types, framing, permission/symlink/lock guards, keybindings, Ex commands, and `WorkspaceHub` daemon helpers cleanly with zero `unsafe` and zero `#[allow(clippy::...)]`.

- [ ] **Step 4: Run `vix-core` tests and workspace clippy to verify GREEN**

Run: `cargo test -p vix-core --locked && cargo test -p vix-core --no-default-features --locked && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: PASS with 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core
git commit -m "feat(vix-core): add vixd IPC protocol, socket security guards, and detach commands"
```

---

### Task 2: `DaemonServer` Event Loop, Non-Blocking Latest-Frame Coalescing & Multi-Client Sizing (`crates/vix-core/src/daemon/server.rs`)

**Files:**
- Create: `crates/vix-core/src/daemon/server.rs`
- Modify: `crates/vix-core/src/daemon/mod.rs`
- Modify: `crates/vix-core/src/lib.rs`

**Interfaces:**
- Consumes: Task 1 `vix_core::daemon::protocol::*`, `DaemonFrameEncoder`, `UiFrameDelta`, `WorkspaceHub`, `HubDaemonRequest`, `MouseDragState`.
- Produces (in `vix_core::daemon`, re-exported from `vix_core`):
  - `DaemonBindOutcome { Bound(DaemonServer), AlreadyRunning }`
  - `DaemonServer`:
    - `pub fn bind(socket_path: PathBuf, hub: WorkspaceHub) -> io::Result<DaemonBindOutcome>`
    - `pub fn socket_path(&self) -> &Path`
    - `pub fn set_write_stall_timeout(&mut self, timeout: Duration)` (default `Duration::from_secs(5)`)
    - `pub fn run(&mut self) -> io::Result<()>` (runs until `:q`/`:qa!`/`:kill-server` closes the server or `shutdown()` is triggered)
    - `pub fn spawn_in_thread(mut self) -> DaemonServerHandle` (`DaemonServerHandle { socket_path, shutdown(), join() }` for deterministic multi-client & CLI tests)

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/daemon/server.rs`**

Add unit tests over real Unix sockets in isolated short `/tmp` directories (`TempDirGuard`) verifying:
1. `concurrent_bind_respects_lockfile_without_unlinking_live_socket_and_stale_socket_is_recovered`:
   - Binding `server1` succeeds (`Bound`) with socket mode `0600` inside `0700` dir.
   - Binding `server2` at the same path while `server1` is alive returns `Ok(DaemonBindOutcome::AlreadyRunning)` AND `server1`'s socket still accepts `ListSessions`!
   - After `server1` shuts down, leaving a stale dummy file at `vixd.sock` (with `vixd.lock` unlocked) is cleaned up and rebound cleanly by `server3`.
2. `multi_client_active_input_sizing_and_passive_resize_isolation`:
   - Client A attaches at `120x40` -> active sizing owner (`hub` viewport is `120x40`).
   - Client B attaches at `80x24` -> `Attach` promotes Client B (`80x24`), both clients receive frames.
   - Client A sends `InputKey` (`l`) -> Client A reclaims active sizing (`120x40`).
   - Client B sends passive `Resize { cols: 60, rows: 20 }` -> `WorkspaceHub` active PTY/editor viewport remains `120x40` (no ping-pong!), then when Client B sends `InputKey`, `WorkspaceHub` resizes to `60x20`.
3. `nonblocking_backpressure_coalesces_frames_without_blocking_healthy_peer_or_desyncing_cache_and_evicts_stalled_client`:
   - Connect Slow Client (never reads from its `UnixStream`, filling kernel socket buffer with large frame updates until `WouldBlock`) + Healthy Client (actively reading & applying `UiFrameDelta` into `ClientFrameCache`).
   - Dispatch 200 buffer/terminal updates while Slow Client isn't reading -> Healthy Client continues receiving updates in `<200ms` without blocking, and if Slow Client drains before `write_stall_timeout`, its `ClientFrameCache` reconstructs the exact latest `UiFrame` with zero `Unchanged` rev mismatch; if Slow Client stays unread past a `120ms` `write_stall_timeout`, `DaemonServer` evicts Slow Client cleanly while Healthy Client stays connected!
4. `detach_eof_version_mismatch_list_sessions_and_kill_server_lifecycle`:
   - Dirty buffer + live headless agent PTY survive Client A socket drop (`EOF` / simulated `SIGHUP`) and `<Space>D` (`Detached { workspace_count: 1, live_session_count: 1 }`).
   - Connecting with mismatched `protocol_version: 999` receives `AttachRejected { has_live_state: true, .. }` without harming the live session.
   - `ListSessions` returns `SessionsReport` with accurate dirty/live counts.
   - `KillServer { force: false }` returns `KillServerAck { ok: false, .. }` while dirty/live state exists; `KillServer { force: true }` returns `KillServerAck { ok: true, .. }`, broadcasts `SessionEnded`, unlinks `vixd.sock`, and exits `DaemonServer::run` cleanly.

- [ ] **Step 2: Run targeted test to verify RED failure**

Run: `cargo test -p vix-core daemon::server --locked`
Expected: FAIL (`server` module not found).

- [ ] **Step 3: Implement `crates/vix-core/src/daemon/server.rs`**

- Acquire `DaemonLockGuard::try_acquire` *before* touching `vixd.sock`; if `None`, return `Ok(DaemonBindOutcome::AlreadyRunning)` immediately.
- Verify if an existing path at `vixd.sock` is a symlink or regular non-socket? Unlink stale socket inside the `0700` owned dir, `UnixListener::bind(&socket_path)`, immediately `set_permissions(&socket_path, Permissions::from_mode(0o600))`.
- Use an acceptor thread + per-client bounded reader channel (`sync_channel(128)`) feeding a single deterministic `DaemonServer` state thread (`0%` CPU block on `recv()` when idle with no live PTYs, `16ms` poll when live PTYs/LSP/search or `in_flight_write` draining is active, `500ms` when explorer is visible).
- Set outbound client writer stream `set_nonblocking(true)` and implement `in_flight_write: VecDeque<u8>` + `frame_dirty: bool` single-slot coalescing (calling `client.encoder.encode_delta(...)` only when `in_flight_write` and `pending_control` are empty!).
- Forward `hub.active_mut().take_pending_clipboard_write()` as `DaemonToClient::ClipboardOsc52` to the active input client.

- [ ] **Step 4: Run `vix-core` tests and workspace clippy to verify GREEN**

Run: `cargo test -p vix-core --locked && cargo test -p vix-core --no-default-features --locked && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: PASS with 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core
git commit -m "feat(vix-core): implement DaemonServer with non-blocking frame coalescing and multi-client sizing"
```

---

### Task 3: Stateless `vix-tui` Attached Client (`crates/vix-tui/src/client.rs`), Connect Backoff & End-to-End Parity Suite

**Files:**
- Create: `crates/vix-tui/src/client.rs`
- Modify: `crates/vix-tui/src/lib.rs`

**Interfaces:**
- Consumes: Task 1 & Task 2 `vix_core::daemon::*`, `ClientFrameCache`, `UiFrame`, `render_ui_frame`, `cursor_style_for_ui_frame`, `TerminalGuard`, `write_osc52`, `map_crossterm_event_with_kitty`.
- Produces (in `vix_tui::client`, re-exported from `vix_tui`):
  - `AttachOptions { pub launch_cwd: PathBuf, pub target_workspace: Option<PathBuf>, pub open_files: Vec<PathBuf>, pub log_path: Option<PathBuf> }`
  - `ClientExitOutcome`:
    - `Detached { workspace_count: usize, live_session_count: usize }`
    - `SessionEnded`
    - `ConnectionLost(String)`
    - `Rejected { protocol_version: u32, binary_version: String, has_live_state: bool, reason: String }`
  - `pub fn connect_to_daemon_with_backoff(socket_path: &Path, timeout: Duration) -> std::io::Result<UnixStream>`
  - `pub fn query_daemon_sessions(socket_path: &Path) -> Result<Option<DaemonStatusReport>, String>`
  - `pub fn request_kill_server(socket_path: &Path, force: bool) -> Result<Option<(bool, String)>, String>`
  - `pub fn run_attached_client(stream: UnixStream, opts: AttachOptions) -> std::io::Result<ClientExitOutcome>`

- [ ] **Step 1: Write failing unit/integration tests in `crates/vix-tui/src/client.rs`**

Add unit/integration tests verifying:
1. `connect_with_backoff_retries_missing_or_refused_socket_and_fails_fast_on_insecure_dir`:
   - Spawn a background thread that waits `45ms` before calling `DaemonServer::bind` + `spawn_in_thread` -> `connect_to_daemon_with_backoff(&sock_path, Duration::from_secs(2))` succeeds cleanly!
   - Pointing `connect_to_daemon_with_backoff` at a `0755` insecure directory fails fast (`<50ms`) with `PermissionDenied` instead of sleeping for the full `2s` backoff!
2. `end_to_end_daemon_and_client_session_preserve_cell_for_cell_rendering_osc52_and_detach_reattach`:
   - Spin up a real `DaemonServer` thread hosting a `WorkspaceHub` in an isolated temp workspace.
   - Connect Client 1, complete handshake, edit a Rust file (`i` -> `"let x = 42;"` -> `Esc`), yank line (`yy` with `unnamedplus` -> verify `ClipboardOsc52` OSC 52 payload received!), render Client 1's `ClientFrameCache` into `ratatui::backend::TestBackend(100, 24)` via `render_ui_frame`, and assert cell-for-cell equality against an independent local `WorkspaceHub` given the same commands!
   - Detach Client 1 via `<Space>D` -> assert `Detached { workspace_count: 1, .. }`.
   - Reconnect Client 2 via `connect_to_daemon_with_backoff` (`target_workspace: None` so it attaches to the current active workspace!) -> assert first `Frame` immediately renders `"let x = 42;"` cell-for-cell, `query_daemon_sessions` reports `dirty_buffer_count == 1`, and `request_kill_server(..., true)` cleanly stops `vixd` (`SessionEnded`).

- [ ] **Step 2: Run targeted test to verify RED failure**

Run: `cargo test -p vix-tui client --locked`
Expected: FAIL (`client` module not found).

- [ ] **Step 3: Implement `crates/vix-tui/src/client.rs` and re-exports in `crates/vix-tui/src/lib.rs`**

- Perform initial `ClientToDaemon::Attach` -> `AttachAck` / `AttachRejected` handshake *before* calling `TerminalGuard::new()` so rejected attaches never toggle alt-screen/raw mode.
- Once `AttachAck` succeeds, enter `TerminalGuard::new()`, send `Resize` if actual terminal dimensions differ from the initial probe size, spawn a reader thread forwarding `DaemonToClient` frames over `mpsc::channel` while polling `crossterm::event::poll(16ms)` (or using a `crossterm` reader thread into the same `mpsc::channel` so incoming daemon frames wake redraw in `0ms` without 16ms polling latency!!), render via `ClientFrameCache::apply_delta` + `render_ui_frame`, write `ClipboardOsc52` via `write_osc52`, and drop `TerminalGuard` cleanly before returning `ClientExitOutcome`.

- [ ] **Step 4: Run all 8 workspace verification gates to verify GREEN**

Run:
```bash
cargo fmt --all -- --check && \
cargo clippy --workspace --all-targets --locked -- -D warnings && \
cargo test --workspace --locked && \
cargo test -p vix-core --no-default-features --locked && \
cargo test -p vix-tui --no-default-features --locked && \
cargo test -p vix --no-default-features --locked && \
vix_tree=$(cargo tree -p vix --no-default-features --locked) && \
! printf '%s\n' "$vix_tree" | grep -q tree-sitter && \
core_tree=$(cargo tree -p vix-core --locked) && \
! printf '%s\n' "$core_tree" | grep -qE 'ratatui|crossterm'
```
Expected: ALL 8 commands exit `0` with 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-tui
git commit -m "feat(vix-tui): add stateless attached daemon client with connect backoff and e2e parity tests"
```
