# `vix` Milestone 5.2 Design Spec — Zero-Dep Flight Recorder, Hang Watchdog & `:perf`

**Date:** 2026-12-13
**Goal:** Provide production-grade TUI observability with **zero new external crates** and **zero overhead when disabled**:
1. Always-on lightweight in-memory `PerfRecorder` + `:perf` read-only virtual split buffer (live p50/p95/p99/max dispatch & render timings, slow-op counts, workspace stats, recent command ring buffer).
2. Opt-in JSONL Flight Recorder (`vix --log <path>` or `VIX_LOG=<path>`) logging every input, dispatched command, render timing, and slow-op warning cleanly to a file (never stdout/stderr!).
3. Background **Hang Watchdog** (active only when logging is enabled) using `Condvar::wait_timeout` that writes `"event":"hang_detected"` with the stuck operation & recent command ring buffer if the main loop blocks beyond threshold (default `2000ms`), and joins instantaneously on exit.

**Constraints:** Zero new external crates; `vix-core` retains zero TUI deps and zero file I/O in `telemetry.rs`; no `println!`/`dbg!` in `vix-core` or `vix-tui`.

---

## 1. Pure In-Memory `PerfRecorder` (`crates/vix-core/src/telemetry.rs`)

- Constants:
  - `pub const RING_CAP: usize = 512;`
  - `pub const CMD_CAP: usize = 50;`
  - `pub const SLOW_THRESHOLD_US: u64 = 16_000;` (16ms, 60fps budget)
- Types:
  - `CommandRecord { pub seq: u64, pub command: String, pub duration_us: u64 }`
  - `PerfStats { pub total_dispatches: u64, pub total_renders: u64, pub slow_dispatches: u64, pub slow_renders: u64, pub dispatch_p50_us: u64, pub dispatch_p95_us: u64, pub dispatch_p99_us: u64, pub dispatch_max_us: u64, pub render_p50_us: u64, pub render_p95_us: u64, pub render_p99_us: u64, pub render_max_us: u64 }`
- `PerfRecorder`:
  - Bounded `VecDeque<u64>` (`RING_CAP`) for dispatch & render microsecond samples, bounded `VecDeque<CommandRecord>` (`CMD_CAP`) for recent commands, monotonic `next_seq: u64`, totals, slow counts, and maxes.
  - `record_dispatch(&mut self, command_summary: impl Into<String>, duration_us: u64)` (truncates summary safely at char boundary to <= 120 chars so large pastes never bloat memory).
  - `record_render(&mut self, duration_us: u64)`
  - `stats(&self) -> PerfStats` (exact nearest-rank percentile computation; returns 0 on empty samples).
  - `recent_commands(&self) -> &VecDeque<CommandRecord>`
  - `last_command(&self) -> Option<&CommandRecord>`
  - `format_report(&self, doc_count: usize, pane_count: usize, active_lines: usize, active_bytes: usize, log_path: Option<&str>) -> String`

---

## 2. `:perf` Virtual Split Buffer & Top-Level Timing (`command.rs`, `app.rs`, `help.rs`)

- `ExCommand::Perf` (`:perf`) & `Command::OpenPerf` (covered in `command_serde_round_trip`).
- `AppState`:
  - `pub perf: PerfRecorder`
  - `pub log_path: Option<String>`
  - `dispatch_depth: usize` (ensures top-level `dispatch` calls measure total wall-clock `Instant::now()` duration exactly once without double-counting recursive internal dispatches like `SubmitCommandLine` -> `ExecuteExCommand` -> `OpenHelp`!).
  - `pub fn record_render_us(&mut self, duration_us: u64)`
  - `Command::OpenPerf`: formats fresh report via `self.perf.format_report(...)`. If a `[Perf]` virtual document already exists, replaces its buffer content with the fresh snapshot and focuses/reuses its pane (or opens it in a horizontal split if not currently visible); otherwise creates a read-only virtual `[Perf]` buffer (`Buffer::from_read_only_virtual(&report, "[Perf]")`) in a horizontal split. Blocked from edits by `E21`, never triggers `E37`, closes cleanly with `:q`.
- `help.rs`: add `*perf*` / `*telemetry*` section & `"perf"` / `"telemetry"` to `HELP_TOPICS` (keeping `HELP_TOPICS` sorted!).

---

## 3. JSONL Flight Recorder & Hang Watchdog (`crates/vix-tui/src/telemetry.rs`, `lib.rs`, `main.rs`)

- **`crates/vix-tui/src/telemetry.rs` (zero new crates):**
  - Pure RFC 8259 `pub fn json_escape(s: &str) -> String` (escapes `"`, `\`, `\n`, `\r`, `\t`, and ASCII control chars `< 0x20` as `\u00XX`).
  - `FlightRecorder`:
    - `open(path: &Path, hang_threshold: Duration) -> std::io::Result<Self>` (append-mode `File` behind `Arc<Mutex<File>>`, spawns watchdog thread with `Arc<(Mutex<WatchdogState>, Condvar)>`).
    - `log_session_start(version, docs, panes)`
    - `begin_op(op_label: &str, mode: &str, recent_cmds: &[String])` -> marks watchdog `busy = true`, `op_started = Instant::now()`, `reported = false`.
    - `end_op(input_label: &str, cmd_label: Option<&str>, duration_us: u64)` -> marks `busy = false`, writes `{"ts_ms":...,"event":"dispatch","input":"...","cmd":"...","duration_us":...,"slow":...}\n` (flushing immediately if `slow`).
    - `log_render(mode: &str, panes: usize, duration_us: u64)` -> writes `{"ts_ms":...,"event":"render","mode":"...","panes":...,"duration_us":...,"slow":...}\n` (flushing immediately if `slow`).
    - `log_session_end(stats: &PerfStats)` -> writes summary JSONL line and flushes.
    - `Drop`: sets `shutdown = true`, calls `cvar.notify_all()`, joins watchdog thread immediately (<5ms).
  - **Watchdog thread:** loops on `cvar.wait_timeout(guard, check_interval)` (where `check_interval = (hang_threshold / 4).clamp(Duration::from_millis(10), Duration::from_millis(250))`); whenever `busy && !reported && op_started.elapsed() >= hang_threshold`, sets `reported = true` and writes `{"ts_ms":...,"event":"hang_detected","elapsed_ms":...,"op":"...","mode":"...","recent_commands":[...]}\n` + `flush()`!
- **`crates/vix-tui/src/lib.rs`:**
  - Keep `pub fn run(state: AppState) -> io::Result<()>` delegating to `run_with_log(state, None)`.
  - Add `pub fn run_with_log(mut state: AppState, log_path: Option<&Path>) -> io::Result<()>` integrating `FlightRecorder` (zero overhead when `log_path` is `None`!) and always calling `state.record_render_us(render_us)` after `draw_sync`!
- **`crates/vix/src/main.rs` & `crates/vix/tests/cli.rs`:**
  - Parse `--log <PATH>` and `--log=<PATH>` (validating missing arg -> exit code 2); fallback to `std::env::var_os("VIX_LOG")` when `--log` is not given.
  - Set `state.log_path = log_path.as_ref().map(|p| p.display().to_string())`.
  - Update `--help`, `man/vix.1`, and `README.md` with `--log <PATH>`, `VIX_LOG`, and `:perf`.
