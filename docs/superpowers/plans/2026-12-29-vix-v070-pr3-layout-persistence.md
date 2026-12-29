# `vix` v0.7.0 PR 3 — Per-Workspace Layout Persistence & Documentation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Persist and restore per-workspace Task Tab & Split Block layouts (`layouts/<ws_id>.json`) across restarts and cold workspace switches, and update all built-in help, CLI `--help`, `README.md`, `man/vix.1`, `vixrc.example`, and the mastery guide for `v0.7.0`.

**Architecture:** A focused `layout_persistence` module in `vix-core` serializes `AppState`'s `tabs`, custom titles, `SplitNode` ratios, zoomed state, file paths + cursors, and terminal/agent metadata (`cwd`, `title`, `kind`) atomically under `<store_dir>/layouts/<ws_id>.json`. Restored terminal/agent panes materialize as safe exited `TerminalSession` placeholders in their saved `cwd` (resumable via `R` / `:TermRestart` without spawning surprise background processes on startup), and `single_file_launch` sessions (`vix <file>`) bypass layout load/save completely.

**Tech Stack:** Rust 2024 edition (`vix-core`, `vix-tui`, `vix`), `serde` + `serde_json`.

**Spec:** `docs/superpowers/specs/2026-12-29-vix-v070-task-tabs-blocks-design.md`

## Global Constraints

- `crates/vix-core` MUST have ZERO TUI dependencies (`ratatui`/`crossterm`) and ZERO `println!`/`eprintln!`/`dbg!` in non-test code.
- Never add `#![allow(clippy::...)]` or `#[allow(clippy::...)]` to silence lints; zero `unsafe`.
- Keep `--no-default-features` compiling and passing with zero `tree-sitter` dependencies (`cargo tree -p vix --no-default-features` must never contain `tree-sitter`).
- Never mention third-party competitor or plugin names in code, comments, commit messages, or docs.
- Never mutate `~/.vixrc` or `~/.local/state/vix` in tests — derive `layouts/<ws_id>.json` from `WorkspaceHub`'s `store_path` and use isolated temporary directories in every test.
- Use portable `cargo` commands in documentation and plans.

## Review Focus

1. **`vix <single_file>` Pure Editor mode must never clobber a workspace's saved layout:** Opening `vix src/lib.rs` inside an existing Git repo that has a 3-tab `layouts/<ws_id>.json` and quitting with `:wq` must leave the existing 3-tab `layouts/<ws_id>.json` completely untouched! (Pinned in Task 1.)
2. **Deleted/shortened files & corrupt JSON on restore:** If a persisted file was shortened from 100 lines to 3 lines (or its parent directory was removed on branch switch), or if `layouts/<ws_id>.json` is corrupt/wrong-version JSON, startup must clamp `(line, col)` within bounds (`cursor.line < line_count()`, `cursor.col <= max_col_for_mode`) and fall back gracefully without panicking. (Pinned in Task 1.)
3. **Cold workspace switch & unregister cleanup in `WorkspaceHub`:** Switching from Workspace A -> Workspace B saves A's layout; cold-loading Workspace B from disk restores B's multi-tab split layout; and unregistering/removing a workspace removes its `layouts/<ws_id>.json` file. (Pinned in Task 1.)
4. **Restored terminal/agent placeholder restartability (`R` / `:TermRestart`):** A restored `Terminal` or `Agent` pane must carry `exited = Some(0)`, `launch_cwd = Some(saved_cwd)`, and the saved `BufferKind` + custom title so `TabSummary` and split headers display the right icon/title and `:TermRestart` knows its exact working directory, while spawning zero child processes during `open_startup`. (Pinned in Task 1.)
5. **Help topic & Ex/key accuracy across `help.rs`, `main.rs`, `README.md`, `man/vix.1`, `vixrc.example`:** Every documented keybinding and Ex command must match the actual parser in `command.rs` and mapper in `key.rs` (e.g. `<leader>1..9`, `<leader>h`/`l`, `gt`/`gT`, `]t`/`[t` for Task Tabs; `]b`/`[b`, `<leader>b`, `<leader>fb`, `Ctrl+^`/`Ctrl+6`, `:b#` for Buffers; `<leader>c`, `<leader>T`, `<leader>z`, `Ctrl+w T/z/>/</+/-/=`). (Pinned in Task 2.)

---

### Task 1: Per-Workspace Layout Persistence Engine (`layout_persistence.rs`, `app.rs`, `workspace_hub.rs`, `vix-tui/src/lib.rs`)

**Files:**
- Create: `crates/vix-core/src/layout_persistence.rs`
- Modify: `crates/vix-core/src/lib.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/workspace_hub.rs`
- Modify: `crates/vix-tui/src/lib.rs`

**Interfaces:**
- Consumes: `WorkspaceTab`, `SplitNode`, `SplitAxis`, `Pane`, `Document`, `TerminalSession`, `BufferKind`, `WorkspaceId`, `WorkspaceHub`.
- Produces:
  - `layout_persistence::{LAYOUT_VERSION, PersistedWorkspaceLayout, PersistedTab, PersistedSplitNode, PersistedPane, PersistedSessionKind, layout_file_path_for_store, save_workspace_layout, load_workspace_layout, remove_workspace_layout}` (re-exported from `vix_core`).
  - `AppState::export_persisted_layout(&self) -> PersistedWorkspaceLayout`
  - `AppState::apply_persisted_layout(&mut self, persisted: PersistedWorkspaceLayout)`
  - `AppState::can_restore_startup_layout(&self) -> bool` (`!self.single_file_launch && self.doc_count() == 1 && self.terminal.is_none() && self.buffer.path().is_none() && !self.buffer.is_virtual() && !self.is_dirty()`)
  - `WorkspaceHub::save_all_layouts(&mut self)` (called automatically on `Quit` outcomes in `WorkspaceHub::dispatch` / `handle_key`, on outgoing workspace in `switch_to_id` / `close_active_workspace`, and on clean loop exit in `vix-tui::run_hub_with_log`; skipped for any slot with `single_file_launch == true` or when `store_path.is_none()` / `!persist_enabled` and workspace is unregistered).

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/layout_persistence.rs` and `crates/vix-core/src/workspace_hub.rs`**

Add unit tests covering:
1. `round_trip_multi_tab_splits_zoom_cursors_and_terminal_placeholders`:
   - Build `AppState` in temp dir with:
     - Tab 1 (`custom_title: Some("agent + code")`, zoomed right split): left pane = headless `Agent` session (`title: "claude"`, `launch_cwd: sub_dir`), right pane = `src/main.rs` at `(line: 4, col: 2)` (active & zoomed).
     - Tab 2 (auto-titled): horizontal split of `src/lib.rs` at `(line: 1, col: 0)` and unnamed `[No Name]` buffer.
   - Export via `export_persisted_layout()`, save atomically to temp `layouts/ws_test.json`, load back, and `apply_persisted_layout` onto a fresh `AppState`.
   - Verify `tab_count() == 2`, Tab 1 `custom_title == Some("agent + code")`, `has_zoomed_pane() == true`, right pane active at `(4, 2)` on `src/main.rs`, left pane is an exited `BufferKind::Agent` placeholder with `launch_cwd == Some(sub_dir)` and `display_title()` containing `"claude"`, and Tab 2 preserves its horizontal split ratio!
2. `restore_clamps_shortened_files_handles_missing_dirs_and_rejects_corrupt_json`:
   - Shorten `src/main.rs` to 1 short line (`"hi"`) before `apply_persisted_layout` -> cursor clamps to `(0, 1)` without panic.
   - Corrupt JSON and `version: 99` return `Err(...)` warning string without panicking.
3. `workspace_hub_startup_switch_single_file_isolation_and_unregister_cleanup` in `workspace_hub.rs`:
   - Session 1: `WorkspaceHub::open_startup` on `ws_a` with isolated `store_path`, create 2 Task Tabs + vertical split (`ratio` adjusted via `ResizePane`), switch to `ws_b` (creates 3 Task Tabs), dispatch `QuitAll { force: true }` -> both `layouts/<id_a>.json` and `layouts/<id_b>.json` exist on disk.
   - Session 2 (`vix src/only.rs` single-file launch in `ws_a` with `single_file_launch = true`): `WorkspaceHub::open_startup` does NOT load `ws_a`'s 2-tab layout (`tab_count() == 1`, `tabline == false`), and quitting (`Quit { force: false }`) does NOT overwrite `layouts/<id_a>.json`!
   - Session 3 (normal `vix` launch in `ws_a`): `WorkspaceHub::open_startup` restores `ws_a`'s 2 Task Tabs + split ratio, cold-switching to `ws_b` restores `ws_b`'s 3 Task Tabs, and `unregister_workspace(&id_b)` deletes `layouts/<id_b>.json`!

- [ ] **Step 2: Run targeted tests to verify RED failure**

Run: `cargo test -p vix-core layout_persistence --locked`
Expected: FAIL (`layout_persistence` module not defined).

- [ ] **Step 3: Implement `layout_persistence.rs`, `AppState` export/apply, `WorkspaceHub` hooks, and `vix-tui` exit save**

- Implement atomic write (`tmp` file with PID+nanos in `<store_dir>/layouts/`, `write_all` + `sync_all`, `fs::rename`) in `crates/vix-core/src/layout_persistence.rs`.
- Deduplicate `DocId`s by canonical file path across panes/tabs when applying a persisted layout so two splits viewing the same file share one `DocId` in `AppState`!
- Restore `PersistedPane::Terminal` via `TerminalSession::new_restored_placeholder(80, 24, cwd, title, custom_name, kind)` (a small constructor on `TerminalSession` in `terminal_buf.rs` building a headless `TerminalSession` with `meta.exited = Some(0)`, `meta.launch_cwd = Some(cwd)`, `meta.title = Some(title)` when non-empty, `meta.custom_name = custom_name`, `meta.kind = kind`, feeding a clean dim status line so `R` / `:TermRestart` spawns a live shell in `cwd`).
- Wire `WorkspaceHub::open_startup`, `switch_to_id`, `close_active_workspace`, `unregister_workspace`, `remove_worktree_workspace`, `resolve_pending_workspace_action` (on `DispatchOutcome::Quit`), and `vix-tui/src/lib.rs::run_hub_with_log`.

- [ ] **Step 4: Run `vix-core` and `vix-tui` tests to verify GREEN**

Run: `cargo test -p vix-core --locked && cargo test -p vix-tui --locked && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: PASS with zero warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core crates/vix-tui/src/lib.rs
git commit -m "feat(vix-core): persist and restore per-workspace Task Tab and Split Block layouts"
```

---

### Task 2: Built-In `:help`, CLI `--help`, `README.md`, `man/vix.1` & `vixrc.example` Updates for `v0.7.0`

**Files:**
- Modify: `crates/vix-core/src/help.rs`
- Modify: `crates/vix/src/main.rs`
- Modify: `README.md`
- Modify: `man/vix.1`
- Modify: `vixrc.example`

**Interfaces:**
- Consumes: All `v0.7.0` PR 1–PR 3 commands, keybindings, entry modes, and layout persistence behavior.
- Produces:
  - Updated `HELP_TOPICS` (adding `"tabs"` and `"zoom"`, kept sorted alphabetically!) and `HELP_TEXT` in `crates/vix-core/src/help.rs` covering:
    - `*tabs* *tabline*`: Outer Task Tabs (`<leader>c` / `:tabnew [path]` / `:tabe [path]`, `<leader>T` / `:tabterm [cmd]` / `:tabagent [cmd]`, `<leader>1..9`, `<leader>h`/`<leader>l`, `gt`/`{count}gt`/`gT`, `]t`/`[t`, `:tabc[!]` / `:tabclose[!]`, `:tabo[!]` / `:tabonly[!]`, `:tabr [name]` / `:tabrename [name]`, `Ctrl+w T`, mouse click on Row 0 pills).
    - `*splits* *windows* *zoom*`: Split Blocks (`<leader>v`/`s`/`q`, `:vsp`/`:sp`/`:only`, `<leader>z` / `Ctrl+w z` Block Zoom toggle, `Ctrl+w >`/`<`/`+`/`-`/`=` & mouse divider drag resize, `Ctrl+w T` break Block to Task Tab).
    - `*buffers*`: Per-Block buffer switching (`]b`/`[b`, `<leader>b` / `<leader>fb`, `Ctrl+^`/`Ctrl+6` / `:b#` per-Block alternate buffer, `:e`, `:bn`, `:bp`, `:b <N>`, `:bd[!]`, `:ls`).
    - `*workspaces*` & `*options*`: Per-workspace layout persistence (`layouts/<ws_id>.json`) vs `vix <file>` zero-chrome Pure Editor mode (`tabline = false` until `:tabnew` or `:set tabline`).
  - Updated `print_help()` in `crates/vix/src/main.rs`, `README.md`, `man/vix.1`, and `vixrc.example`.

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/help.rs`**

Add unit tests verifying:
1. `HELP_TOPICS` is strictly sorted alphabetically and every topic in `HELP_TOPICS` (including `"tabs"` and `"zoom"`) resolves via `find_help_topic_line(topic).is_some()`.
2. `HELP_TEXT` documents `:tabnew`, `:tabrename`, `Ctrl+w T`, `<leader>z`, `]b` / `[b`, and `Ctrl+^`.

- [ ] **Step 2: Run targeted test to verify RED failure**

Run: `cargo test -p vix-core --lib help --locked`
Expected: FAIL (`"tabs"` / `"zoom"` missing).

- [ ] **Step 3: Update `help.rs`, `crates/vix/src/main.rs`, `README.md`, `man/vix.1`, and `vixrc.example`**

Ensure zero third-party competitor/plugin names appear anywhere and every keybinding/Ex command matches `key.rs` and `command.rs` verbatim.

- [ ] **Step 4: Run all 6 workspace verification gates to verify GREEN**

Run:
```bash
cargo fmt --all -- --check && \
cargo clippy --workspace --all-targets --locked -- -D warnings && \
cargo test --workspace --locked && \
cargo test -p vix-core --no-default-features --locked && \
cargo test -p vix-tui --no-default-features --locked && \
cargo test -p vix --no-default-features --locked
```
Expected: ALL 6 commands exit 0 with zero warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core/src/help.rs crates/vix/src/main.rs README.md man/vix.1 vixrc.example
git commit -m "docs: document v0.7.0 Task Tabs, Split Blocks, Zoom, Pure Editor mode, and layout persistence"
```
