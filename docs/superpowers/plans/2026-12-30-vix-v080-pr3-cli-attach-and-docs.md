# `vix` v0.8.0 PR 3 — CLI Auto-Spawn/Attach (`--daemon`, `attach`, `ls`, `kill-server`), `$EDITOR` Fast Path & Documentation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Wire the `vix` CLI to auto-spawn and attach to local `vixd` (`--daemon`, `--no-daemon`, `--socket`, `attach`/`a`, `ls [--json]`, `kill-server [--force]`, clean version-mismatch upgrade, and isolated in-process `$EDITOR` / single-file fast path) and update all built-in help and user documentation for `v0.8.0`.

**Architecture:** `crates/vix/src/daemon_cli.rs` encapsulates background `vix --daemon` spawning (`CommandExt::process_group(0)` + `/dev/null` stdio), `connect_to_daemon_with_backoff`, one-time clean version-mismatch restart, and `ls` / `kill-server` / `attach` subcommands, while single-file `vix <file>` and ephemeral Git files (`COMMIT_EDITMSG`, `git-rebase-todo`) run 100% in-process without probing or starting `vixd`.

**Tech Stack:** Rust 2024 edition (`vix`, `vix-tui`, `vix-core`), `std::os::unix::process::CommandExt`, `serde_json`.

**Spec:** `docs/superpowers/specs/2026-12-30-vix-v080-vixd-local-daemon-design.md`

## Global Constraints

- `crates/vix-core` MUST have ZERO TUI dependencies (`ratatui` or `crossterm` must never appear in `crates/vix-core/Cargo.toml`), ZERO new Cargo dependencies (`Cargo.toml` and `Cargo.lock` unchanged), and ZERO `println!`, `eprintln!`, or `dbg!` in non-test code.
- Never add `#![allow(clippy::...)]` or `#[allow(clippy::...)]` to silence lints; zero `unsafe`.
- Keep `--no-default-features` compiling and passing with zero `tree-sitter` dependencies (`cargo tree -p vix --no-default-features --locked` must never contain `tree-sitter`).
- Never mention third-party competitor or file-tree plugin names anywhere in code, comments, commit messages, or docs.
- Never mutate `~/.vixrc`, `$XDG_RUNTIME_DIR/vix`, or `~/.local/state/vix` in tests — always pass isolated `VIX_SOCKET` and `VIX_STATE_DIR` in short `/tmp` directories with RAII `Drop` cleanup (and ensure every test-spawned `vix --daemon` process is stopped on `Drop` so no background daemon lingers after `cargo test`!).

## Review Focus

1. **Orphan test daemons or `$EDITOR` / single-file accidentally spawning `vixd`:** Running `vix file.rs` or `vix .git/COMMIT_EDITMSG` must NEVER spawn `vixd` or touch `vixd.sock`, and every integration test in `crates/vix/tests/cli.rs` that spawns a real `vix --daemon` subprocess must guarantee teardown via an RAII `Drop` guard (`kill-server --force` / child kill) even on assertion panic. (Pinned in Task 1.)
2. **Concurrent auto-spawn stampede:** Launching 4 concurrent auto-spawn attempts against the same cold `VIX_SOCKET` path must result in exactly 1 running `vixd` server (`AlreadyRunning` losers exit `0`) and all 4 clients connecting cleanly via `connect_to_daemon_with_backoff` without `ConnectionRefused` failures. (Pinned in Task 1.)
3. **Version-mismatch upgrade safety (`has_live_state: false` vs `true`):** When an attached client encounters `ClientExitOutcome::Rejected` with `has_live_state == false`, it must gracefully stop the idle old daemon once and spawn the current binary; when `has_live_state == true`, it must exit non-zero with an actionable stderr message (`vix kill-server` / `vix --no-daemon`) without harming the running daemon's dirty buffers or live PTYs. (Pinned in Task 1.)
4. **`vix <dir>` Explorer open on attach & multi-file error pre-validation:** `vix <dir>` attaching to `vixd` must open Explorer at `<dir>` in the target workspace (`open_explorer_dir`), while invalid multi-file invocations like `vix /tmp other.txt` (directory among file args) or invalid UTF-8 files must fail fast with non-zero exit and stderr *before* spawning `vixd`. (Pinned in Task 1.)
5. **`HELP_TOPICS` alphabetical invariant & `SKILL.md` size budget:** Adding `"daemon"`, `"detach"`, and `"vixd"` to `HELP_TOPICS` must keep `HELP_TOPICS` strictly sorted alphabetically and all topics resolving via `find_help_topic_line`, and `skills/vix/SKILL.md` (if touched) must stay `<= 80` lines and `<= 3500` bytes. (Pinned in Task 2.)

---

### Task 1: `vix` CLI Daemon Subcommands (`--daemon`, `--no-daemon`, `--socket`, `attach`, `ls`, `kill-server`), Auto-Spawn & `$EDITOR` Fast Path

**Files:**
- Modify: `crates/vix-core/src/daemon/protocol.rs` (add optional `#[serde(default, skip_serializing_if = "Option::is_none")] pub open_explorer_dir: Option<PathBuf>` to `ClientToDaemon::Attach`)
- Modify: `crates/vix-core/src/daemon/server.rs` (honor `open_explorer_dir` on `Attach` by calling `hub.active_mut().open_explorer_at(dir)`)
- Modify: `crates/vix-tui/src/client.rs` (expose `pub open_explorer_dir: Option<PathBuf>` on `AttachOptions` and pass it in `ClientToDaemon::Attach`)
- Create: `crates/vix/src/daemon_cli.rs`
- Modify: `crates/vix/src/main.rs`
- Modify: `crates/vix/tests/cli.rs`

**Interfaces:**
- Consumes: `DaemonServer`, `DaemonBindOutcome`, `resolve_default_socket_path`, `AttachOptions`, `ClientExitOutcome`, `connect_to_daemon_with_backoff`, `query_daemon_sessions`, `request_kill_server`, `run_attached_client`.
- Produces (in `vix` binary CLI):
  - `vix --daemon [--socket <PATH>]`
  - `vix --no-daemon [--socket <PATH>] [FILE ...]`
  - `vix [--socket <PATH>] [--log <PATH>] [FILE ...]` (single-file & ephemeral Git files run in-process; empty args, `<dir>`, and 2+ files auto-spawn & attach `vixd`)
  - `vix attach [target]` / `vix a [target]` (accepts `--socket <PATH>` and `--log <PATH>`; errors with exit `1` and `"No vixd server running"` if no server is active)
  - `vix ls [--json] [--socket <PATH>]` (prints `"No vixd server running."` and exits `0` when inactive; prints human table or JSON with `"running": true` + `DaemonStatusReport` fields when active)
  - `vix kill-server [--force | -f] [--socket <PATH>]` (exits `0` when inactive or cleanly stopped; exits `1` with stderr listing active/dirty reason when refused without `--force`)
  - Clean detach stdout banner: `[detached from vixd · N workspace(s), M active session(s) — run 'vix attach' to resume]`

- [ ] **Step 1: Write failing CLI unit & E2E integration tests in `crates/vix/src/main.rs` and `crates/vix/tests/cli.rs`**

Add tests verifying:
1. `cli_routing_classification_preserves_single_file_and_git_editor_in_process_bypass` (`crates/vix/src/main.rs`):
   - `vix foo.rs`, `vix new_file.txt`, `vix .git/COMMIT_EDITMSG`, `vix git-rebase-todo`, and `vix --no-daemon` classify as `LaunchMode::InProcess`.
   - `vix`, `vix .`, `vix src/`, and `vix a.rs b.rs` classify as `LaunchMode::DaemonAttach` (with `open_explorer_dir: Some(...)` for `vix .` / `vix src/`).
   - `--` end-of-options (`vix -- attach`) treats `"attach"` as a single file (`LaunchMode::InProcess`).
2. `cli_daemon_e2e_spawn_ls_concurrent_race_dirty_guard_and_kill_server` (`crates/vix/tests/cli.rs`):
   - Against an isolated `/tmp` socket (`DaemonTestGuard` ensuring `kill-server --force` on `Drop`):
   - `vix ls` before start prints `"No vixd server running."` (exit `0`), and `vix ls --json` prints valid JSON with `"running": false` (exit `0`).
   - `vix attach` before start exits `1` with stderr mentioning `"No vixd server running"`.
   - Spawning 4 concurrent `vix --daemon --socket <sock>` processes exits `0` on the 3 losers while keeping 1 live `vixd` listening, and `vix ls --json` reports `"running": true` with `pid` and workspace summary!
   - Attaching a programmatic client over `UnixStream` (`ClientToDaemon::Attach` with `open_explorer_dir: Some(dir)`), verifying Explorer is visible, dirtying a buffer (`i` + `'x'`), disconnecting:
     - `vix ls` reports `dirty: 1`.
     - `vix kill-server --socket <sock>` exits `1` with stderr refusing due to unsaved buffers while `vixd` stays alive!
     - `vix kill-server --force --socket <sock>` exits `0`, stops `vixd`, unlinks `<sock>`, and subsequent `vix ls` prints `"No vixd server running."`!
3. `version_mismatch_auto_restarts_clean_daemon_and_preserves_dirty_daemon` (`crates/vix/src/daemon_cli.rs` unit test):
   - Exercises the version-mismatch handler helper when `Rejected { has_live_state: false, .. }` (calls `request_kill_server(..., false)` and respawns) vs `Rejected { has_live_state: true, .. }` (returns actionable error without stopping the live daemon).

- [ ] **Step 2: Run targeted tests to verify RED failure**

Run: `cargo test -p vix daemon --locked`
Expected: FAIL (`daemon_cli` / subcommands not implemented).

- [ ] **Step 3: Implement `open_explorer_dir` wire field, `crates/vix/src/daemon_cli.rs`, and `crates/vix/src/main.rs` CLI routing**

- Spawn `vix --daemon --socket <path>` using `Command::new(std::env::current_exe()?)` with `CommandExt::process_group(0)` and `Stdio::null()` on stdin/stdout/stderr, propagating `VIX_STATE_DIR` / `VIX_LOG` automatically via inherited env.
- Pre-validate `file_args` (`is_dir()` check when `file_args.len() > 1`, plus `Buffer::open_or_new` UTF-8/permission check) *before* auto-spawning `vixd` so invalid CLI invocations exit non-zero immediately without leaving an idle daemon behind.

- [ ] **Step 4: Run `vix`, `vix-tui`, and `vix-core` tests + clippy to verify GREEN**

Run: `cargo test --workspace --locked && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: PASS with 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core crates/vix-tui crates/vix
git commit -m "feat(vix): wire vixd auto-spawn, attach/ls/kill-server CLI, and single-file fast path"
```

---

### Task 2: Built-In `:help` (`*daemon* *vixd* *detach*`), `--help`, `README.md`, `man/vix.1`, and `vixrc.example` Documentation

**Files:**
- Modify: `crates/vix-core/src/help.rs`
- Modify: `crates/vix/src/main.rs` (`print_help` and `print_usage`)
- Modify: `README.md`
- Modify: `man/vix.1`
- Modify: `vixrc.example`

**Interfaces:**
- Consumes: Task 1 CLI flags & subcommands (`vix`, `vix attach` / `vix a`, `vix ls [--json]`, `vix kill-server [--force]`, `vix --no-daemon`, `vix --daemon`, `--socket <PATH>`, `VIX_SOCKET`, `<leader>D`, `:detach` / `:det`, `:kill-server[!]`).
- Produces: Updated `HELP_TOPICS` + `HELP_TEXT`, `--help` output, `README.md`, `man/vix.1`, and `vixrc.example`.

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/help.rs` and `crates/vix/tests/cli.rs`**

Add assertions verifying:
1. `help_topics_include_daemon_vixd_and_detach_sorted_and_resolved` (`crates/vix-core/src/help.rs`):
   - `HELP_TOPICS` remains strictly sorted alphabetically and contains `"daemon"`, `"detach"`, and `"vixd"`, all resolving via `find_help_topic_line`.
   - `HELP_TEXT` documents `<leader>D`, `:detach`, `:kill-server`, `vix attach`, `vix ls`, `vix kill-server`, `--no-daemon`, and `VIX_SOCKET`.
2. `cli_help_and_version_exit_zero` (`crates/vix/tests/cli.rs`):
   - `--help` stdout documents `attach`, `ls`, `kill-server`, `--no-daemon`, `<leader>D`, and `:detach`.

- [ ] **Step 2: Run targeted tests to verify RED failure**

Run: `cargo test -p vix-core help_topics_include_daemon --locked && cargo test -p vix --test cli cli_help_and_version_exit_zero --locked`
Expected: FAIL (missing `"daemon"` topic and `--help` entries).

- [ ] **Step 3: Update `help.rs`, `main.rs`, `README.md`, `man/vix.1`, and `vixrc.example`**

Document `vixd` persistent background sessions, `<leader>D` / `:detach` (`:det`), `:kill-server[!]`, `vix attach [target]` (`vix a`), `vix ls [--json]`, `vix kill-server [--force]`, `vix --no-daemon`, `--socket <PATH>` / `VIX_SOCKET`, and single-file / `$EDITOR` in-process mode concisely and accurately across all 5 files (zero third-party competitor/plugin names).

- [ ] **Step 4: Run all 9 workspace verification gates to verify GREEN**

Run:
```bash
cargo fmt --all -- --check && \
cargo clippy --workspace --all-targets --locked -- -D warnings && \
cargo test --workspace --locked && \
cargo test -p vix-core --no-default-features --locked && \
cargo test -p vix-tui --no-default-features --locked && \
cargo test -p vix --no-default-features --locked && \
vix_tree=$(cargo tree -p vix --no-default-features --locked) && \
! grep -q tree-sitter <<<"$vix_tree" && \
core_tree=$(cargo tree -p vix-core --locked) && \
! grep -qE 'ratatui|crossterm' <<<"$core_tree"
# Verify branch diff contains zero third-party editor, multiplexer, or plugin brand names
```
Expected: ALL 9 commands exit `0` with 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core/src/help.rs crates/vix/src/main.rs crates/vix/tests/cli.rs README.md man/vix.1 vixrc.example
git commit -m "docs(vix): document vixd persistent sessions, attach/ls/kill-server CLI, and <leader>D detach"
```
