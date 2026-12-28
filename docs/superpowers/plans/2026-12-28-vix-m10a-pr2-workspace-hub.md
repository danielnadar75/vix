# Vix Milestone 10a (PR 2) — `AppState.root_dir`, `WorkspaceHub`, Persistence & `<leader>fw` Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Eliminate process-global `std::env::current_dir()` assumptions via per-instance `AppState.root_dir`, introduce `WorkspaceHub` for instant multi-project switching with live background PTY/LSP parking and atomic `workspaces.json` persistence, and wire `<leader>fw`, `]w`/`[w`, `:ws` Ex commands, Top Bar workspace status, and startup screen recent workspaces.

**Architecture:** Each `AppState` owns its canonical `root_dir: PathBuf` and resolves all relative file opens, saves, splits, pickers, searches, formatters, PTY spawns, and Ex path completions against `self.root_dir`. `WorkspaceHub` wraps one `active: AppState`, a `parked: BTreeMap<WorkspaceId, AppState>` of live background workspaces, a stable `open_order: Vec<WorkspaceId>` ring, and cold `WorkspaceRecord` metadata persisted atomically to `$XDG_STATE_HOME/vix/workspaces.json` (`None` in tests). `AppState` communicates workspace-level intents (`PendingWorkspaceAction`) and renders lightweight `WorkspaceUiSnapshot` fields synced by `WorkspaceHub`, keeping `AppState` 100% standalone-compatible for single-workspace tests while enabling full multi-workspace orchestration in `vix-tui` and `vix`.

**Tech Stack:** Rust 2024, `serde` + `serde_json` (already in `vix-core`), `ratatui 0.30`, `crossterm 0.29` (zero new external crate dependencies).

**Spec:** `docs/superpowers/specs/2026-12-28-vix-milestone-10a-workspaces-ui-design.md` (§6.1–§6.3, §6.4 picker/Ex/`]w` subset, §7 PR 2)

## Global Constraints

- `crates/vix-core` MUST have ZERO TUI dependencies (`ratatui`/`crossterm` forbidden) and ZERO `println!`, `eprintln!`, or `dbg!` in non-test code.
- `--no-default-features` MUST compile and pass tests across all 3 crates with zero `tree-sitter` dependencies (`cargo tree -p vix --no-default-features --locked` must contain zero `tree-sitter` lines).
- Never add `#![allow(clippy::...)]` to silence lints; zero `unsafe` blocks.
- Never mutate real `~/.vixrc`, real `~/.local/state/vix/workspaces.json`, or host git config in tests — `WorkspaceHub::from_single` MUST set `store_path: None`, and persistence tests MUST use isolated temporary directories.
- Never mention third-party competitor product names anywhere in code, comments, docs, or commit messages.
- `crates/vix-tui` MUST never panic on narrow/tiny terminals (`0x0`, `width == 0`, `height <= 2`, `1x1`, `4x2`) or multi-byte/wide Unicode (CJK, ZWJ emoji, combining diacritics).
- All PTY child processes (`TerminalSession`) and LSP child servers (`LspManager`) across both `active` and `parked` workspaces MUST be cleanly killed and reaped on `Drop`.

## Review Focus

1. **Zero process-`cwd` leakage across two in-memory workspaces:** Two `AppState` instances with distinct `root_dir`s in the same process (without mutating `std::env::current_dir()`) must resolve `:e rel.txt`, `:w out.txt`, `:vsp sub/a.rs`, `<leader>ff`, `<leader>fg`, Ex Tab path completion, and `:term` spawn `cwd` strictly inside their own `root_dir` (pinned in Task 1).
2. **Corrupt / truncated `workspaces.json` & `$EDITOR` temp-file hygiene:** Corrupt JSON in `workspaces.json` must never crash startup (starts with clean registry + non-fatal warning message), and editing `.git/COMMIT_EDITMSG` or `/tmp` ad-hoc files must not pollute `workspaces.json` while explicit `vix <dir>` or Git repo launches persist cleanly with a 25-entry unpinned MRU eviction cap that never evicts `pinned: true` workspaces (pinned in Task 2 & Task 4).
3. **Cross-workspace dirty-buffer & live-terminal quit guards (`:q`, `:qa`, `:qa!`, `:wqa`):** Typing `:qa` via `Mode::Command` when a *parked* workspace has an unsaved buffer must NOT exit — it must surface `"E37: Unsaved changes in workspace '<name>' (<buf>) — <leader>fw to review or :qa! to override"`, `:qa!` must override cleanly, `:wqa` must save dirty named buffers across both `active` and `parked` workspaces before quitting, and `:q` on an clean active workspace with a live terminal while another workspace is parked must park (not kill!) the workspace and switch to the parked workspace (pinned in Task 2 & Task 3).
4. **Shared session state continuity across workspace switches:** Switching from Workspace A to Workspace B (cold or parked) must carry `theme_name`, `icon_style`, `tabline`, `transparent_bg`, `clipboard` mode, `registers` (`y` in A -> `p` in B), and `global_search_history` without losing Workspace B's own buffers, split layout, undo history, or live PTYs (pinned in Task 2).
5. **Welcome screen `1`–`5` quick-open vs Vim numeric counts & tiny terminal safety:** Pressing `1`–`5` on the welcome screen switches to that recent workspace ONLY when `show_welcome()` is true, `mode == Mode::Normal`, no count/operator/prefix is pending in `KeyMapper`, and `index <= recent_workspaces_snapshot.len()`; otherwise normal Vim count accumulation works unchanged, and rendering long CJK/emoji workspace names or paths at widths `0..30` never panics (pinned in Task 3 & Task 4).

---

### Task 1: `AppState.root_dir`, `resolve_path`, Lightweight Git Root/Branch Discovery & Eliminating All `current_dir()` Assumptions (`vix-core` + `vix-tui`)

**Files:**
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/prompt.rs`
- Modify: `crates/vix-core/src/lib.rs`
- Modify: `crates/vix-tui/src/render.rs`

**Interfaces:**
- Consumes: `Buffer::expand_tilde`, `ExplorerState::new`, `LspManager::new`
- Produces:
  - `pub root_dir: PathBuf` on `AppState`
  - `AppState::new_in(root_dir: PathBuf, buffers: Vec<Buffer>, config: &Config) -> Self` (`AppState::new` and `AppState::from_buffers` resolve `std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))` once and delegate to `Self::new_in`)
  - `pub fn resolve_path(&self, path: &Path) -> PathBuf` on `AppState` (expands `~` via `expand_tilde(path)`, returns `expanded` if `expanded.is_absolute()`, else `self.root_dir.join(expanded)`)
  - `pub fn discover_git_workspace_root(start: &Path) -> Option<PathBuf>` and `pub fn read_git_head_branch(root: &Path) -> Option<String>` in `crates/vix-core/src/app.rs` (or a small helper module re-exported from `vix-core`): pure `std::fs` walk/read with zero subprocesses; handles both standard `.git/` directories and linked worktree `.git` files (`gitdir: <path>`), ignoring paths inside `.git/` itself (e.g. `.git/COMMIT_EDITMSG`).
  - `pub fn complete_ex_command_in(input: &str, base_dir: &Path) -> Option<Vec<String>>` and `pub fn complete_ex_path_in(input: &str, base_dir: &Path) -> Option<Vec<String>>` in `crates/vix-core/src/prompt.rs` (`complete_ex_command` / `complete_ex_path` delegate with `Path::new(".")` for existing callers; `AppState` calls `complete_ex_command_in(input, &self.root_dir)`).

- [ ] **Step 1: Write failing multi-root isolation tests in `crates/vix-core/src/app.rs` and `crates/vix-core/src/prompt.rs`**

Add unit tests creating two isolated temp directories `dir_a` and `dir_b` **without** changing `std::env::current_dir()`:
- `app_root_dir_isolates_open_save_split_picker_and_completion`:
  - `app_a = AppState::new_in(dir_a.clone(), vec![Buffer::empty()], &Config::default())`
  - `app_b = AppState::new_in(dir_b.clone(), vec![Buffer::empty()], &Config::default())`
  - Dispatch `Command::OpenFile(PathBuf::from("alpha.txt"))`, insert `"from A"`, `Command::SaveFile { path: None, force: false }` on `app_a` -> asserts `dir_a.join("alpha.txt")` exists with `"from A"` and `dir_b.join("alpha.txt")` does NOT exist.
  - Dispatch `Command::SaveFile { path: Some(PathBuf::from("saved_rel.txt")), force: false }` on `app_b` -> asserts `dir_b.join("saved_rel.txt")` exists inside `dir_b`.
  - Dispatch `Command::SplitPane { axis: SplitAxis::Vertical, file: Some(PathBuf::from("split_b.txt")) }` on `app_b` -> asserts new pane buffer path is `dir_b.join("split_b.txt")`.
  - Dispatch `Command::OpenPicker(PickerKind::Files)` on `app_a` -> asserts picker lists `"alpha.txt"` from `dir_a`, not `"saved_rel.txt"` from `dir_b`.
  - Tab-complete `:e al` on `app_a` -> completes to `":e alpha.txt"` using `app_a.root_dir`.
- `git_workspace_root_and_head_branch_pure_fs`:
  - Tests `discover_git_workspace_root` from nested `repo/crates/foo` -> `Some(repo)`, from `.git/COMMIT_EDITMSG` -> `None`, from a `.git` file (`gitdir: ...`) worktree -> `Some(worktree_dir)`, and `read_git_head_branch` for `ref: refs/heads/feat/m10a` -> `Some("feat/m10a".into())` and detached SHA -> short 7-char SHA.
- Also refactor `prompt.rs`'s existing `set_current_dir` test to use `complete_ex_path_in(..., &path)` so no test mutates process-wide `current_dir`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core root_dir --locked`
Expected: FAIL (`new_in`, `root_dir`, `discover_git_workspace_root`, `complete_ex_command_in` undefined).

- [ ] **Step 3: Implement `AppState.root_dir`, `resolve_path`, `complete_ex_command_in`, and replace all 12 `current_dir()` + relative-path sites**

Update every site listed in Spec §6.1:
1. `crates/vix-core/src/app.rs` LSP external-file check (`!path.starts_with(&self.root_dir)`).
2. `ExplorerState::new(root_dir.clone())` and `open_explorer_at(dir)` updating `self.root_dir = dir.clone()` only when explicitly opening a directory at startup or keeping `explorer.root` synced on workspace init.
3. `LspManager::new(config.lsp.clone(), root_dir.clone())`.
4. `resolve_abs_path(&self, path)` using `&self.root_dir`.
5. `resolve_terminal_review_store_path` fallback `&self.root_dir`.
6. `Command::ToggleGit` fallback `self.root_dir.clone()`.
7. `Command::OpenFile(path)`: `let resolved = self.resolve_path(&path);` before `canonicalize` AND pass `&resolved` to `Buffer::open_or_new(&resolved)`.
8. `Command::SplitPane { axis, file: Some(p) }`: `let resolved = self.resolve_path(&p);` before `canonicalize` AND pass `&resolved` to `Buffer::open_or_new(&resolved)`.
9. `PickerKind::Files`: `let root = self.root_dir.clone(); self.open_file_picker_in(&root);`.
10. `Command::OpenGlobalSearch`: `self.open_global_search_in(self.root_dir.clone(), initial_query)`.
11. `format_full_buffer_for_path`: CLI formatter `cwd = self.root_dir.clone()`.
12. `crates/vix-tui/src/render.rs`: `render_lsp_picker(..., Some(state.root_dir.as_path()))` (zero `std::env::current_dir()` in `vix-tui` and `vix-core/src/app.rs`!).
13. Implicit relative-path sites:
    - `Command::SaveFile`: resolve `save_path` via `self.resolve_path(p)` (both for `dest_path` language detection and `self.buffer.save_as(Some(&resolved))`!).
    - `export_terminal_scrollback`: resolve `dest` via `self.resolve_path(dest)`.
    - `Command::OpenTerminal`: fallback `cwd` uses `self.explorer.root` if `.is_dir()`, else `self.root_dir` if `.is_dir()`, else `None`.
    - `Mode::Command` Tab completion in `app.rs`: call `crate::prompt::complete_ex_command_in(input, &self.root_dir)`.

- [ ] **Step 4: Run verification**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo clippy --workspace --all-targets --locked -- -D warnings && CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core --locked && CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-tui --locked`
Expected: PASS (`0` warnings, `0` failures, and `rg 'env::current_dir' crates/vix-core/src/app.rs crates/vix-tui/src` returns nothing).

- [ ] **Step 5: Commit**

Commit as: `feat(vix-core): replace process current_dir assumptions with AppState.root_dir`

---

### Task 2: `WorkspaceHub` Engine, Cold/Live Slots, Shared State Sync, Cross-Workspace Polling & Atomic `workspaces.json` Persistence (`vix-core`)

**Files:**
- Create: `crates/vix-core/src/workspace_hub.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/lib.rs`

**Interfaces:**
- Consumes: `AppState::new_in`, `discover_git_workspace_root`, `read_git_head_branch`, `crate::osc::sha256_hex`, `AttentionToast`, `AgentState`, `Config`
- Produces (re-exported from `vix_core`):
  - `WorkspaceId(pub String)` (`WorkspaceId::from_path(canonical_root: &Path) -> Self` -> `format!("ws_{}", &sha256_hex(canonical_root.to_string_lossy().as_bytes())[..8])`)
  - `WorkspaceKind` (`Local`, `Worktree { parent_repo: PathBuf }`)
  - `WorkspaceRecord { pub id: WorkspaceId, pub name: String, pub root_dir: PathBuf, pub kind: WorkspaceKind, pub branch_hint: Option<String>, pub pinned: bool, pub last_opened_unix: u64 }`
  - `RecentWorkspaceEntry { pub id: WorkspaceId, pub name: String, pub root_dir: PathBuf, pub branch_hint: Option<String>, pub waiting_count: usize, pub is_active: bool, pub is_live: bool }`
  - `GlobalAttentionToast { pub workspace_id: WorkspaceId, pub workspace_name: String, pub toast: AttentionToast }`
  - `pub fn default_workspaces_store_path() -> Option<PathBuf>` (`$XDG_STATE_HOME/vix/workspaces.json` if non-empty, else `$HOME/.local/state/vix/workspaces.json`)
  - `WorkspaceHub` with methods:
    - `from_single(state: AppState) -> Self` (`store_path: None`, zero disk I/O)
    - `open_startup(initial_state: AppState, config: Config, store_path: Option<PathBuf>, persist_startup: bool) -> Self`
    - `active(&self) -> &AppState`, `active_mut(&mut self) -> &mut AppState`, `active_id(&self) -> &WorkspaceId`
    - `records(&self) -> &[WorkspaceRecord]`, `open_order(&self) -> &[WorkspaceId]`, `parked_count(&self) -> usize`
    - `global_toast(&self) -> Option<&GlobalAttentionToast>`, `clear_global_toast(&mut self)`
    - `switch_to_id(&mut self, id: &WorkspaceId) -> Result<(), String>`
    - `add_and_switch(&mut self, dir: &Path) -> Result<WorkspaceId, String>`
    - `switch_or_add(&mut self, target: &str) -> Result<WorkspaceId, String>` (matches open/saved workspace `name` case-insensitively first, else resolves path via `expand_tilde` / `active.root_dir` and calls `add_and_switch` if it is an existing directory)
    - `next_workspace(&mut self) -> bool` / `prev_workspace(&mut self) -> bool` (cycles `self.open_order` in stable ring order without waking cold `records`)
    - `close_active_workspace(&mut self, force: bool) -> DispatchOutcome`
    - `quit_all(&mut self, force: bool) -> DispatchOutcome`
    - `write_quit_all(&mut self) -> DispatchOutcome`
    - `reload_config(&mut self, config: &Config)`
    - `needs_background_poll(&self) -> bool` & `poll_background(&mut self) -> bool`
    - `sync_active_ui_snapshot(&mut self)` (populates `active.workspace_display_name`, `active.workspace_slot_pos`, `active.cross_workspace_urgent_count`, `active.recent_workspaces_snapshot`, `active.has_parked_workspaces`)

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/workspace_hub.rs`**

Pin all core `WorkspaceHub` invariants using `temp_dir` paths (`store_path = Some(tmp.join("workspaces.json"))` or `None`):
- `workspace_id_is_deterministic_8_hex_prefix`
- `cold_records_load_without_allocating_parked_appstate_and_activate_on_switch`
- `switching_workspaces_parks_live_state_and_syncs_theme_registers_and_search_history` (yank `"shared_yank"` in WS A, switch to WS B, paste `p` in WS B -> inserts `"shared_yank"`; switch back to WS A -> WS A's split layout, cursor, and undo history are intact!)
- `atomic_persistence_caps_unpinned_at_25_and_preserves_pinned_and_recovers_from_corrupt_json`
- `non_persistent_startup_runs_in_memory_without_polluting_workspaces_json`
- `quit_and_quit_all_and_write_quit_all_enforce_cross_workspace_dirty_and_live_session_guards` (dirty buffer in parked WS A blocks `quit_all(false)` with `"E37: Unsaved changes in workspace"` naming WS A and buffer, succeeds on `quit_all(true)`, and `write_quit_all()` writes parked WS A's file to disk and returns `DispatchOutcome::Quit`)
- `poll_background_promotes_parked_attention_toast_to_global_toast_and_updates_urgent_count` (feed headless `TerminalSession` OSC 7501 `Blocked` bytes in WS A, switch to WS B, call `hub.poll_background()` / inspect `global_toast` & `active.cross_workspace_urgent_count == 1`).

- [ ] **Step 2: Run tests to verify they fail**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core workspace_hub --locked`
Expected: FAIL (module not yet implemented).

- [ ] **Step 3: Implement `crates/vix-core/src/workspace_hub.rs` and UI snapshot fields on `AppState`**

Key details:
- Detect `WorkspaceKind::Worktree { parent_repo }` automatically when `<root>/.git` is a file containing `gitdir: <path>` whose parent chain has `<main_repo>/.git/worktrees/<name>`!
- Store JSON format: `{"version": 1, "records": [...]}` written via temp file `workspaces.json.tmp.<pid>` + `File::sync_all` + `std::fs::rename`.
- `AppState` helper `pub fn has_live_terminals(&self) -> bool` checks `self.terminal.as_ref().is_some_and(|t| t.meta.exited.is_none())` and `self.other_docs.values().any(|d| d.terminal.as_ref().is_some_and(|t| t.meta.exited.is_none()))`.
- `AppState` helper `pub fn first_dirty_buffer_name(&self) -> Option<String>` returns the display name of the first dirty file buffer in `self` (used in `quit_all` error message).
- `AppState` helper `pub fn urgent_session_count(&self, include_active_doc: bool) -> usize` counts sessions with `needs_attention || matches!(agent_status, Some(AgentState::Blocked | AgentState::Error))`.

- [ ] **Step 4: Run verification**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo clippy -p vix-core --all-targets --locked -- -D warnings && CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core --locked`
Expected: PASS (`0` warnings, all `workspace_hub` and existing `vix-core` tests green).

- [ ] **Step 5: Commit**

Commit as: `feat(vix-core): add WorkspaceHub multi-workspace engine and atomic persistence`

---

### Task 3: Workspace Commands, `:ws` Ex Grammar, `]w`/`[w`, `<leader>fw` (`PickerKind::Workspaces`), & Welcome Quick-Open (`1`–`5`) (`vix-core`)

**Files:**
- Modify: `crates/vix-core/src/picker.rs`
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/prompt.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/workspace_hub.rs`
- Modify: `crates/vix-tui/src/render.rs` (minimal `PickerKind::Workspaces` match arms so `--workspace` stays green at every commit; full wide preview lands in Task 4)

**Interfaces:**
- Consumes: `WorkspaceHub` from Task 2, `PickerState`, `Command`, `ExCommand`, `KeyMapper`
- Produces:
  - `PickerKind::Workspaces` in `crates/vix-core/src/picker.rs`, plus `pub workspace_id: Option<String>` and `pub detail: Option<String>` (default `None` for existing items, or constructor helper) on `PickerItem` so workspace rows carry their `WorkspaceId` and right-hand summary preview text!
  - `Command` variants (`serde`-serializable):
    - `NextWorkspace`
    - `PrevWorkspace`
    - `SwitchWorkspace { target: String }`
    - `AddWorkspace { path: PathBuf }`
    - `CloseWorkspace { force: bool }`
    - `OpenRecentWorkspace { index: usize }` (`1`-based `1..=5`)
  - `ExCommand` variants:
    - `WorkspacePicker` (`:ws`, `:workspace`)
    - `WorkspaceSwitchOrAdd(String)` (`:ws <name-or-path>`, `:workspace <name-or-path>`)
    - `WorkspaceAdd(PathBuf)` (`:ws add <path>`, `:workspace add <path>`)
    - `WorkspaceClose { force: bool }` (`:ws close`, `:ws close!`, `:workspace close`, `:workspace close!`)
  - `KeyMapper` Normal-mode bindings:
    - `<leader>fw` → `Command::OpenPicker(PickerKind::Workspaces)`
    - `]w` → `Command::NextWorkspace`
    - `[w` → `Command::PrevWorkspace`
  - `WorkspaceHub::handle_key(&mut self, key: KeyEvent) -> DispatchOutcome` and `WorkspaceHub::dispatch(&mut self, command: Command) -> DispatchOutcome`

- [ ] **Step 1: Write failing tests across `command.rs`, `key.rs`, and `workspace_hub.rs`**

Add tests pinning:
- `parse_ex_command_workspaces`: `:ws`, `:workspace`, `:ws vix-wt`, `:ws add ~/dev/other`, `:ws close`, `:ws close!` parse and round-trip through `serde_json`.
- `key_mapper_leader_fw_and_bracket_w`: `<Space>fw` emits `OpenPicker(PickerKind::Workspaces)`, `]w` emits `NextWorkspace`, `[w` emits `PrevWorkspace`.
- `workspace_hub_e2e_picker_ex_brackets_welcome_and_ex_quit_guards`:
  - Open `WorkspaceHub` with 3 workspaces (`ws1`, `ws2`, `ws3`, plus cold `ws4`).
  - Press `<Space>fw`, type `"ws4"`, press `Enter` -> activates cold `ws4`!
  - Press `]w` / `[w` -> cycles live open workspaces in stable `open_order` without ping-ponging!
  - Type `:ws close<Enter>` -> closes `ws4` and focuses MRU live workspace.
  - Dirty a buffer in `ws2`, switch to `ws1`, type `:qa<Enter>` via `hub.handle_key` -> does NOT quit (`DispatchOutcome::Continue`), sets `E37` status message naming `ws2`! Then type `:qa!<Enter>` -> returns `DispatchOutcome::Quit`.
  - On fresh startup state where `show_welcome() == true`, pressing `'2'` via `hub.handle_key` opens recent workspace #2, whereas pressing `'2'` after entering text (`show_welcome() == false`) accumulates count `2` so `'2'`, `'j'` moves down 2 lines!

- [ ] **Step 2: Run tests to verify they fail**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core workspace --locked`
Expected: FAIL (new `PickerKind`, `Command`, `ExCommand`, and `WorkspaceHub::handle_key` missing).

- [ ] **Step 3: Implement workspace commands, Ex parsing/completion, key chords, `<leader>fw` items, and `WorkspaceHub::handle_key` / `dispatch`**

Key details:
- Add `"ws"` and `"workspace"` to Ex command completion in `prompt.rs`, and support directory path completion for `:ws add <path>` / `:ws <path>` in `complete_ex_path_in`!
- `WorkspaceHub::sync_active_ui_snapshot()` populates `active.workspace_picker_entries` sorted by: `(waiting_count == 0, !is_active_or_pinned_mru)`: specifically, workspaces with `waiting_count > 0` sort to the very top, followed by `active`, `pinned` in MRU order, and remaining `records` in MRU order! Each `PickerItem` has `label = format!("{}  {}", record.name, short_tilde_path(&record.root_dir))`, `badge` showing `"[WAIT N]"` / `"[LIVE]"` / branch hint + `"*"` for active, `workspace_id = Some(record.id.0.clone())`, and multi-line `detail` summary (`Path`, `Branch`, `Status: Live / Cold`, `Open buffers`, `Sessions`).
- In `AppState`, when `has_parked_workspaces` is `true`, `Command::Quit` (when `pane_count() == 1`), `Command::QuitAll`, `Command::WriteQuitAll`, and `Command::ReloadConfig` record a `PendingWorkspaceAction` consumed immediately by `WorkspaceHub::handle_key` / `WorkspaceHub::dispatch`! When `has_parked_workspaces` is `false` (standalone `AppState`), `Quit`/`QuitAll`/`WriteQuitAll` behave 100% identically to before.
- In `WorkspaceHub::handle_key`, check welcome quick-open (`key` is plain `'1'..='5'` with `Modifiers::NONE`, `active.mode == Mode::Normal`, `active.show_welcome()`, `!active.key_mapper_has_pending()`, and `(digit - 1) < active.recent_workspaces_snapshot().len()`), dispatching `OpenRecentWorkspace { index: digit }`!

- [ ] **Step 4: Run verification**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo clippy --workspace --all-targets --locked -- -D warnings && CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core --locked`
Expected: PASS (`0` warnings, all `vix-core` tests green).

- [ ] **Step 5: Commit**

Commit as: `feat(vix-core): wire <leader>fw picker, :ws commands, ]w/[w ring, and welcome quick-open`

---

### Task 4: TUI Top Bar Workspace Pill, Workspace Picker Preview, Startup Recent Workspaces, Global Toast & CLI Integration (`vix-tui` + `vix`)

**Files:**
- Modify: `crates/vix-tui/src/render.rs`
- Modify: `crates/vix-tui/src/lib.rs`
- Modify: `crates/vix/src/main.rs`
- Modify: `crates/vix/tests/cli.rs`

**Interfaces:**
- Consumes: `WorkspaceHub`, `PickerKind::Workspaces`, `RecentWorkspaceEntry`, `GlobalAttentionToast`, `default_workspaces_store_path`, `discover_git_workspace_root`
- Produces:
  - `pub fn render_hub(frame: &mut Frame<'_>, hub: &WorkspaceHub, theme: &Theme)` in `crates/vix-tui/src/render.rs`
  - `pub fn run_hub(hub: WorkspaceHub) -> std::io::Result<()>` and `pub fn run_hub_with_log(hub: WorkspaceHub, log_path: Option<&Path>) -> std::io::Result<()>` in `crates/vix-tui/src/lib.rs` (`run` and `run_with_log` delegate via `WorkspaceHub::from_single(state)`)
  - CLI `build_startup_hub(file_args: &[String], config: &Config, store_path: Option<PathBuf>) -> Result<(WorkspaceHub, usize), String>` in `crates/vix/src/main.rs`

- [ ] **Step 1: Write failing render, event-loop, and CLI tests**

Add tests in `crates/vix-tui/src/render.rs`, `crates/vix-tui/src/lib.rs`, and `crates/vix/src/main.rs`:
- `render_tabline_shows_workspace_name_slot_count_and_cross_workspace_urgent_dot`:
  - With 2 live workspaces in `WorkspaceHub` where parked WS 1 has 1 blocked agent and active WS 2 is focused, top bar renders WS 2's name, `2/2` muted slot indicator, and `• 1` urgent dot in `command_accent`.
- `render_workspace_picker_modal_and_wide_summary_preview`:
  - Opening `<leader>fw` renders borderless `bg_elevated` `"Workspaces"` modal with two-tone footer (`↵ switch`, `esc cancel`), right-hand summary panel when `width >= 68`, and never panics at tiny sizes (`0x0`, `15x5`, `24x8`) or with CJK/ZWJ workspace names.
- `render_welcome_screen_lists_recent_workspaces_1_to_5`:
  - When `recent_workspaces_snapshot` has entries, welcome screen dynamically expands its centered borderless layout (clamped safely to `inner.text.height`) to render `1`–`5` recent workspace rows (`1  vix   ~/dev/vix   main` + `• 1 waiting` when >0) and `spc fw workspaces` hint.
- `render_hub_displays_cross_workspace_global_toast_banner`:
  - When `hub.global_toast()` is `Some(...)` and `hub.active().attention_toast` is `None`, `render_hub` renders the compact 2-row borderless `bg_surface0` banner with `[<ws_name>]` prefix and `<leader>fw:switch` hint.
- `test_startup_root_normalization_and_hygiene` (`crates/vix/src/main.rs`):
  - Launching from `repo/crates/sub` with relative file arg `"lib.rs"` opens `repo/crates/sub/lib.rs` while normalizing `state.root_dir` to `repo` (`persist_startup == true`).
  - Launching on `.git/COMMIT_EDITMSG` keeps `persist_startup == false` so `workspaces.json` is untouched!

- [ ] **Step 2: Run tests to verify they fail**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test --workspace workspace --locked`
Expected: FAIL (`render_hub`, `run_hub_with_log`, `PickerKind::Workspaces` arm in `render.rs`, and startup normalization missing).

- [ ] **Step 3: Implement TUI rendering, `run_hub_with_log` event loop, and CLI `WorkspaceHub` startup**

Key details:
- `render_tabline`: read `state.effective_workspace_name()` (`workspace_display_name` fallback `root_dir` basename), append muted ` [idx/total]` when `workspace_slot_pos` has `total > 1`, and add `state.cross_workspace_urgent_count` to `bg_urgent`.
- `render_picker_modal`: add `PickerKind::Workspaces` title `"Workspaces"` and footer `&[("↵", "switch"), ("esc", "cancel")]`. When `picker.kind == PickerKind::Workspaces && inner.width >= 68`, split the results area (`left_w = inner.width * 58 / 100`, 1-col `▏` `border_subtle` divider, `right_w` detail lines from the selected item's `detail` string!).
- `render_welcome`: replace `state.explorer.root` with `state.root_dir` (shortened with `~` when under `$HOME`), render up to 5 rows from `state.recent_workspaces_snapshot()` when `inner.text.height` permits (gracefully collapsing back to the compact 6-row layout on short terminals!), and update footer hints to `spc ff files   spc fg grep   spc fw workspaces   spc a inbox`.
- `lib.rs`: refactor `handle_tui_input` -> `handle_hub_tui_input(hub: &mut WorkspaceHub, ...)` (clearing `hub.clear_global_toast()` when user switches into that toast's workspace, writing `hub.active_mut().take_pending_clipboard_write()` to OSC 52, and routing mouse events through `hub.active_mut()`). Ensure CLI help text (`print_help` in `crates/vix/src/main.rs`) stays concise and tests in `crates/vix/tests/cli.rs` never touch real `~/.local/state/vix/workspaces.json` (support `VIX_STATE_DIR` or `XDG_STATE_HOME` in `default_workspaces_store_path()`!).

- [ ] **Step 4: Run full workspace verification suite**

Run all 6 required verification commands from `AGENTS.md` + zero `tree-sitter` check:
```bash
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo fmt --all -- --check
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo clippy --workspace --all-targets --locked -- -D warnings
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test --workspace --locked
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core --no-default-features --locked
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-tui --no-default-features --locked
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix --no-default-features --locked
! CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo tree -p vix --no-default-features --locked | grep -q tree-sitter
```
Expected: All 7 checks exit `0`.

- [ ] **Step 5: Commit**

Commit as: `feat(vix-tui): render workspace top bar, picker preview, welcome list, and CLI hub`
