# Milestone 5.2 — Zero-Dep Flight Recorder, Hang Watchdog & `:perf` Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:subagent-driven-development` to implement this plan task-by-task.

**Goal:** Add zero-dep in-memory performance metrics (`:perf` read-only virtual buffer), opt-in JSONL Flight Recorder (`--log <path>` / `VIX_LOG`), and a Condvar-based Hang Watchdog that diagnoses >2s freezes down to the exact `Command`.

**Spec:** `docs/superpowers/specs/2026-12-13-vix-milestone-5-2-design.md`

---

## Global Constraints

- Zero new external crates in any `Cargo.toml`.
- `crates/vix-core` MUST have zero dependency on `ratatui` or `crossterm`, and `vix-core/src/telemetry.rs` MUST perform zero file I/O.
- No `println!`, `eprintln!`, or `dbg!` anywhere in `vix-core` or `vix-tui` (including tests).
- Always run Cargo with `PATH="/home/user/.cargo/bin:$PATH"` and `--offline`.
- Every task MUST leave `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings`, and `cargo test --workspace --offline` 100% clean.
- Do NOT leave stray helper scripts (`*.py`, `*.sh`, `*.patch`, `scratch/`) in the repository.

---

### Task 1: Pure `PerfRecorder` (`crates/vix-core/src/telemetry.rs`), `:perf` Ex Command & Help Topic

**Files:**
- Create: `crates/vix-core/src/telemetry.rs`
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/help.rs`
- Modify: `crates/vix-core/src/lib.rs`
- Modify: `crates/vix-core/src/app.rs` (minimal exhaustive arms so workspace compiles cleanly)

**Interfaces:**
- Produces:
  - `telemetry::{RING_CAP, CMD_CAP, SLOW_THRESHOLD_US, CommandRecord, PerfStats, PerfRecorder}` (`record_dispatch`, `record_render`, `stats`, `recent_commands`, `last_command`, `format_report`)
  - `ExCommand::Perf` (`:perf`) & `Command::OpenPerf` (covered in `command_serde_round_trip`)
  - `*perf*` / `*telemetry*` help section & sorted `HELP_TOPICS` entries in `help.rs`
  - Public re-exports in `lib.rs`

- [ ] **Step 1: Write failing unit tests in `telemetry.rs`, `command.rs`, and `help.rs`**
  - `telemetry.rs`: empty stats return 0 (no panic), p50/p95/p99/max accuracy on known distributions, ring buffer eviction past `RING_CAP` and `CMD_CAP`, slow threshold counting (`> 16_000us`), UTF-8 safe truncation of huge command summaries, `format_report` includes percentiles, workspace counts, log path, and recent commands.
  - `command.rs`: `:perf` parses to `ExCommand::Perf`, `Command::OpenPerf` passes `command_serde_round_trip`.
  - `help.rs`: `find_help_topic_line("perf")` & `find_help_topic_line("telemetry")` resolve cleanly.
- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement Task 1 cleanly**
- [ ] **Step 4: Verify `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test --workspace --offline`**
- [ ] **Step 5: Commit** (`feat(vix-core): add zero-dep PerfRecorder, :perf Ex command, and telemetry help topic`)

---

### Task 2: Wire Top-Level Dispatch Timing & `:perf` Virtual Split Buffer into `AppState` (`app.rs`)

**Files:**
- Modify: `crates/vix-core/src/app.rs`

**Interfaces:**
- Consumes: Task 1 (`PerfRecorder`, `ExCommand::Perf`, `Command::OpenPerf`)
- Produces:
  - `AppState.perf: PerfRecorder`, `AppState.log_path: Option<String>`, `AppState::record_render_us(&mut self, duration_us: u64)`
  - Top-level `dispatch_depth` guard measuring wall-clock `dispatch` duration once per top-level command (no recursive double-counting!)
  - `Command::OpenPerf` opening/refreshing a read-only virtual `[Perf]` horizontal split buffer (reusing existing `[Perf]` pane if visible, refreshing snapshot in-place, protected by `E21`, closing cleanly with `:q`).

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/app.rs`**
  - Dispatching top-level commands (including recursive `SubmitCommandLine` -> `ExecuteExCommand`) increments `perf.stats().total_dispatches` accurately without double-counting, and `record_render_us` updates render stats.
  - `:perf` opens read-only `[Perf]` split buffer containing stats & recent commands; editing `[Perf]` returns `E21`; running `:perf` again reuses the existing `[Perf]` pane (pane count stays 2) and refreshes its content; `:q` closes `[Perf]` cleanly without `E37`.
- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement Task 2 cleanly in `crates/vix-core/src/app.rs`**
- [ ] **Step 4: Verify `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test --workspace --offline`**
- [ ] **Step 5: Commit** (`feat(vix-core): instrument top-level AppState dispatch and wire :perf virtual split`)

---

### Task 3: JSONL `FlightRecorder` + Condvar `HangWatchdog` (`vix-tui`), CLI `--log` / `VIX_LOG` (`vix`), and Docs

**Files:**
- Create: `crates/vix-tui/src/telemetry.rs`
- Modify: `crates/vix-tui/src/lib.rs`
- Modify: `crates/vix/src/main.rs`
- Modify: `crates/vix/tests/cli.rs`
- Modify: `man/vix.1`
- Modify: `README.md`

**Interfaces:**
- Produces:
  - `vix_tui::telemetry::{json_escape, FlightRecorder, DEFAULT_HANG_THRESHOLD}`
  - `vix_tui::run_with_log(state: AppState, log_path: Option<&Path>) -> io::Result<()>` (with `run(state)` delegating to `run_with_log(state, None)`)
  - CLI `--log <PATH>` / `--log=<PATH>` and `VIX_LOG` env var support in `crates/vix/src/main.rs`
  - Updated `--help`, `man/vix.1`, and `README.md` documenting `--log`, `VIX_LOG`, and `:perf`.

- [ ] **Step 1: Write failing unit tests in `crates/vix-tui/src/telemetry.rs` and `crates/vix/tests/cli.rs`**
  - `telemetry.rs`:
    1. `json_escape` escapes quotes, backslashes, newlines, tabs, control chars, and preserves Unicode cleanly.
    2. `FlightRecorder` writes valid JSONL lines (`session_start`, `dispatch`, `render`, `session_end`) with accurate `slow` flags to a unique temp file (verified line-by-line & cleaned up!).
    3. **Fast Hang Watchdog test:** open `FlightRecorder` with `hang_threshold = Duration::from_millis(40)`, call `begin_op("CharFind('z')", "Normal", &["Move"])`, sleep `90ms`, call `end_op`, drop recorder (assert drop completes in <100ms!), and assert `"event":"hang_detected"` + `"CharFind('z')"` was flushed to the JSONL file!
  - `cli.rs`: `--log` without a value exits non-zero (code 2); `--help` mentions `--log`, `VIX_LOG`, and `:perf`.
- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement `crates/vix-tui/src/telemetry.rs`, `lib.rs`, `crates/vix/src/main.rs`, `man/vix.1`, and `README.md`**
- [ ] **Step 4: Run full workspace verification:**
  ```bash
  PATH="/home/user/.cargo/bin:$PATH" cargo fmt --all -- --check
  PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings
  PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline
  PATH="/home/user/.cargo/bin:$PATH" cargo build --release --offline
  ```
- [ ] **Step 5: Commit** (`feat(vix-tui,vix): add JSONL FlightRecorder, HangWatchdog, --log/VIX_LOG CLI, and docs`)
