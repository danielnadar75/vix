# Milestone 5 — Native Multi-Buffer, Split Panes, `<leader>` & Opt-In Fuzzy Picker Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:subagent-driven-development` to implement this plan task-by-task.

**Goal:** Build Vim-native multi-buffer & binary split-pane workspace + `<leader>` keymaps + zero-dep built-in Fuzzy File & Buffer Picker (`<leader>ff`, `<leader>fb`) cleanly in `vix-core` and `vix-tui`.

**Architecture:** `vix-core` owns `SplitNode` (`layout_tree.rs`), `Document`/`Pane` (`workspace.rs`), and `PickerState` (`picker.rs`) with zero TUI deps and zero new external crates. `AppState` uses the swap-in-place active-slot invariant so every `DocId` exists in exactly one place (live sync across splits viewing the same file, zero duplicate buffers). `vix-tui` renders arbitrary nested panes, active vs inactive borders/titles, `[buf i/n]` status indicator when >1 buffer, and the centered fuzzy picker modal.

**Spec:** `docs/superpowers/specs/2026-12-13-vix-milestone-5-design.md`

---

## Global Constraints

- Zero new external crates in any `Cargo.toml`.
- `crates/vix-core` MUST have zero dependency on `ratatui` or `crossterm`.
- No `println!`, `eprintln!`, or `dbg!` anywhere in `vix-core` or `vix-tui` (including tests).
- Always run Cargo with `PATH="/home/user/.cargo/bin:$PATH"` and `--offline`.
- Every task MUST leave `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings`, and `cargo test --workspace --offline` 100% clean.
- Do NOT leave stray helper scripts (`*.py`, `*.patch`, `test.rs`, `scratch/`) in the repository.

---

### Task 1: `SplitNode` (`layout_tree.rs`) and `Document`/`Pane` (`workspace.rs`)

**Files:**
- Create: `crates/vix-core/src/layout_tree.rs`
- Create: `crates/vix-core/src/workspace.rs`
- Modify: `crates/vix-core/src/lib.rs`

**Interfaces:**
- Produces:
  - `layout_tree::{DocId, PaneId, SplitAxis, LayoutRect, SplitNode}` with `split`, `close`, `only`, `pane_ids`, `compute_rects`, `neighbor`.
  - `workspace::{Document, Pane, BufferSummary, PaneView}` (note: `Document` includes `last_cursor: (usize, usize)`).
  - Public re-exports in `crates/vix-core/src/lib.rs`.

- [ ] **Step 1: Write failing unit tests in `layout_tree.rs` and `workspace.rs`**
  - `layout_tree.rs`: nested vertical/horizontal splits, exact integer rect tiling (`sum == area`, zero gaps/overlaps, odd sizes, tiny 1×1/0×0 areas), `close` returning surviving sibling leaf & collapsing tree, `only`, `pane_ids` order, and `neighbor` across 2×2 grids & L-shaped asymmetric splits in all 4 directions (`Left`, `Right`, `Up`, `Down`) including boundary `None`.
  - `workspace.rs`: `Document::new`, `is_dirty()`, `Pane::new`.
- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement `layout_tree.rs`, `workspace.rs`, and `lib.rs` exports**
- [ ] **Step 4: Verify `cargo fmt --check`, `cargo clippy -- -D warnings`, and `cargo test --workspace --offline`**
- [ ] **Step 5: Commit** (`feat(vix-core): add SplitNode layout tree and Document/Pane workspace types`)

---

### Task 2: Zero-Dep Fuzzy Picker Engine (`crates/vix-core/src/picker.rs`)

**Files:**
- Create: `crates/vix-core/src/picker.rs`
- Modify: `crates/vix-core/src/lib.rs` (`pub mod picker;` + re-exports)

**Interfaces:**
- Produces:
  - `PickerKind::{Files, Buffers}` (`Serialize`, `Deserialize`)
  - `PickerItem { label: String, path: Option<PathBuf>, doc_id: Option<DocId>, badge: String }`
  - `FilteredItem { item_idx: usize, score: i32, matched_indices: Vec<usize> }`
  - `fuzzy_match(query: &str, candidate: &str) -> Option<(i32, Vec<usize>)>`
  - `collect_project_files(root: &Path, max_files: usize) -> Vec<PathBuf>`
  - `PickerState` (`new`, `push_char`, `backspace`, `move_up`, `move_down`, `selected_item`, `filtered`, `total_count`, `query`, `kind`, `selected_index`)

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/picker.rs`**
  - `fuzzy_match`: empty query matches all, case-insensitive subsequence, path-boundary / consecutive / camelCase bonuses outrank scattered matches, returns accurate matched char indices, rejects non-matching queries, handles multi-byte Unicode safely.
  - `collect_project_files`: temp directory with nested files, verifies `.git`, `target`, `node_modules`, `.superpowers` are skipped, `max_files` cap respected, sorted relative paths returned, temp dir cleaned up.
  - `PickerState`: live filter narrowing & widening on `push_char`/`backspace`, `move_up`/`move_down` clamping/wrapping, `selected_item` updates accurately when filter shrinks below previous `selected`.
- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement `crates/vix-core/src/picker.rs` and exports in `lib.rs`**
- [ ] **Step 4: Verify fmt, clippy, and tests**
- [ ] **Step 5: Commit** (`feat(vix-core): add zero-dep fuzzy file and buffer picker engine`)

---

### Task 3: Commands, Ex Commands, `<leader>` & `Ctrl+w` `KeyMapper`, Split Path Autocomplete & Exhaustive Arms

**Files:**
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/prompt.rs` (add `:sp`, `:split`, `:vsp`, `:vsplit` to `complete_ex_path`)
- Modify: `crates/vix-core/src/app.rs` (minimal exhaustive arms + pass `config.leader` to `KeyMapper::new`)
- Modify: `crates/vix-tui/src/theme.rs` (`Mode::Picker`)
- Modify: `crates/vix-tui/src/terminal.rs` (`Mode::Picker` cursor style)
- Modify: `crates/vix-tui/src/render.rs` (`Mode::Picker` placeholder arms)

**Interfaces:**
- Produces:
  - `Command` additions: `SplitPane { axis, path }`, `FocusPane(Direction)`, `FocusNextPane`, `ClosePane { force }`, `CloseOtherPanes`, `NextBuffer`, `PrevBuffer`, `SwitchBuffer(usize)`, `DeleteBuffer { force }`, `ListBuffers`, `QuitAll { force }`, `WriteAll`, `WriteQuitAll`, `OpenPicker`, `ClosePicker`, `PickerPushChar`, `PickerBackspace`, `PickerMoveUp`, `PickerMoveDown`, `PickerSelect`.
  - `ExCommand` additions: `Split { axis, path }`, `Only`, `NextBuffer`, `PrevBuffer`, `SwitchBuffer(usize)`, `DeleteBuffer { force }`, `ListBuffers`, `QuitAll { force }`, `WriteAll`, `WriteQuitAll`.
  - `KeyMapper::new(leader: char)` mapping `Ctrl+h/j/k/l`, `Ctrl+w h/j/k/l/w/Ctrl+w/v/s/q/c/o`, `<leader>v/s/q`, `<leader>ff`, `<leader>fb`, plus `Mode::Picker` keys (`Esc`, `Enter`, `Ctrl+v`, `Ctrl+s`, `Ctrl+x`, `Up`/`Ctrl+p`, `Down`/`Ctrl+n`, `Backspace`, `Char`).
  - `complete_ex_path` extended to support `:sp `, `:split `, `:vsp `, `:vsplit `.

- [ ] **Step 1: Write failing unit tests in `command.rs`, `key.rs`, and `prompt.rs`**
  - All new Ex commands (`:sp`, `:vsp foo.rs`, `:only`, `:bn`, `:bp`, `:b 2`, `:bd`, `:bd!`, `:ls`, `:qa`, `:qa!`, `:wa`, `:wqa`, `:xa`) + error cases (`:b abc`).
  - `command_serde_round_trip` covering EVERY new `Command` variant.
  - `KeyMapper` tests for custom leader (e.g. `,`), default `<space>` leader (`<leader>v/s/q`, `<leader>ff`/`<leader>fb`, unrecognized key cancelling cleanly), `Ctrl+h/j/k/l`, `Ctrl+w` sequences, and `Mode::Picker` keys.
  - `prompt.rs` test for `:vsp <dir>/` and `:sp <dir>/` autocomplete.
- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement Task 3 cleanly across the listed files**
- [ ] **Step 4: Verify fmt, clippy, and tests**
- [ ] **Step 5: Commit** (`feat: add M5 multi-buffer/split/picker commands, Ex parsers, and leader/Ctrl+w KeyMapper`)

---

### Task 4: Wire Multi-Buffer & Multi-Pane Workspace into `AppState` (`crates/vix-core/src/app.rs`)

**Files:**
- Modify: `crates/vix-core/src/app.rs`

**Interfaces:**
- Consumes: Task 1 (`SplitNode`, `Document`, `Pane`, `BufferSummary`, `PaneView`) & Task 3 (`Command`, `ExCommand`)
- Produces:
  - Swap-in-place active slot (`active_pane`, `active_doc`, `layout`, `workspace_area`, `other_docs`, `other_panes`)
  - Complete `AppState::dispatch` for `:e` (dedup + hidden buffers + scratch replacement), `:sp`/`:vsp`, `:bn`/`:bp`/`:b`/`:bd`/`:bd!`/`:ls`, `:q`/`:q!`/`:wq`/`:x`/`:qa`/`:qa!`/`:wa`/`:wqa`/`:only`, `Ctrl+h/j/k/l` (`FocusPane`), `Ctrl+w w` (`FocusNextPane`), `ClosePane`, `CloseOtherPanes`
  - Public workspace API: `from_buffers`, `doc_count`, `pane_count`, `buffer_summaries`, `buffer_for_doc`, `pane_view`, `set_pane_viewport_size`, `set_workspace_area`, `render_pane_styled_line`

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/app.rs`**
  - Shared `Document` live sync: `:vsp` creates 2 panes viewing the SAME buffer -> edit in pane 2 immediately visible via `pane_view(pane1)` -> `Ctrl+h` focuses pane 1 with clamped cursor and single `u` undoes!
  - Multi-buffer lifecycle: `from_buffers`, `:e` reusing already-open path without duplicate, `:e` replacing untouched empty `[No Name]`, `:bn`/`:bp` restoring `last_cursor`, `:b <n>` (`E86` on missing), `:ls` output, `:bd` (`E89` on dirty), `:bd!` rebinding inactive panes cleanly with reset cursor/viewport!
  - Multi-pane lifecycle: `:sp [file]` / `:vsp [file]` (error on missing dir doesn't split!), `Ctrl+h/j/k/l` geometric focus across 3-pane layout, `Ctrl+w w` cycling, `:only`, `:q` closing active split without quitting until last pane, `:q` on last pane checking ALL buffers for `E37`, `:qa`/`:qa!`, `:wa` (including `E32` on unnamed dirty), `:wqa`.
  - Transient mode exit safety: `Ctrl+h` while in Insert mode commits Insert undo group cleanly before switching pane!
- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement Task 4 cleanly in `crates/vix-core/src/app.rs`**
- [ ] **Step 4: Verify fmt, clippy, and tests**
- [ ] **Step 5: Commit** (`feat(vix-core): implement native multi-buffer and split-pane workspace in AppState`)

---

### Task 5: Wire Fuzzy Picker into `AppState`

**Files:**
- Modify: `crates/vix-core/src/app.rs`

**Interfaces:**
- Consumes: Task 2 (`PickerState`, `collect_project_files`, `PickerKind`) & Task 4 (multi-buffer/split dispatch)
- Produces:
  - `AppState.picker: Option<PickerState>` + `pub fn picker(&self) -> Option<&PickerState>`
  - Complete `AppState::dispatch` for `OpenPicker(Files | Buffers)`, `ClosePicker`, `PickerPushChar`, `PickerBackspace`, `PickerMoveUp`, `PickerMoveDown`, `PickerSelect { split }` (opening file or switching buffer in active pane or new horizontal/vertical split!).

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/app.rs`**
  - `<leader>fb` opens buffer picker listing open buffers with `[+]` badges, typing filters live, `Enter` switches buffer, `Ctrl+v` opens selected buffer in a vertical split!
  - `<leader>ff` opens file picker, typing filters, `Enter` opens selected file, `Ctrl+s` opens in horizontal split, `Esc` closes back to `Mode::Normal` without mutating buffer/layout!
- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement Task 5 cleanly in `crates/vix-core/src/app.rs`**
- [ ] **Step 4: Verify fmt, clippy, and tests**
- [ ] **Step 5: Commit** (`feat(vix-core): wire fuzzy file and buffer picker into AppState`)

---

### Task 6: Multi-Pane & Picker Rendering (`vix-tui`), Multi-File CLI (`vix`), and Updated `README.md`

**Files:**
- Modify: `crates/vix-tui/src/layout.rs`
- Modify: `crates/vix-tui/src/terminal.rs`
- Modify: `crates/vix-tui/src/render.rs`
- Modify: `crates/vix/src/main.rs`
- Modify: `crates/vix/tests/cli.rs` (add multi-file CLI test if appropriate)
- Modify: `README.md`

**Interfaces:**
- Consumes: Tasks 1–5 (`SplitNode::compute_rects`, `AppState::pane_view`, `render_pane_styled_line`, `set_pane_viewport_size`, `set_workspace_area`, `doc_count`, `AppState::picker`)
- Produces:
  - `layout::{WorkspaceAreas, PaneInnerLayout, compute_workspace_areas, compute_pane_layout}`
  - `terminal::sync_viewport` syncing workspace area + every pane's inner viewport dimensions
  - `render::render` rendering all panes in `state.layout`, active mode-colored border vs inactive muted border + pane titles when >1 pane, `[buf i/n]` status indicator when >1 buffer, and centered floating fuzzy picker modal (`Clear` + accent border + query + highlighted selected row + matched char accents + match count, tiny-terminal safe!)
  - Multi-file CLI `vix file1.rs file2.rs ...` in `crates/vix/src/main.rs`
  - Comprehensive `TestBackend` tests in `crates/vix-tui/src/render.rs` (multi-pane active/inactive borders & titles, live sync across splits, `[buf i/n]` badge, floating picker modal + tiny-terminal safety)
  - Updated `README.md` documenting M5 multi-buffer, splits, `<leader>`, and built-in fuzzy picker!

- [ ] **Step 1: Write failing `TestBackend` tests in `crates/vix-tui/src/render.rs` and `layout.rs`**
- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement `layout.rs`, `terminal.rs`, `render.rs`, `crates/vix/src/main.rs`, and update `README.md`**
- [ ] **Step 4: Run full workspace verification:**
  ```bash
  PATH="/home/user/.cargo/bin:$PATH" cargo fmt --all -- --check
  PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings
  PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline
  PATH="/home/user/.cargo/bin:$PATH" cargo build --release --offline
  ```
- [ ] **Step 5: Commit** (`feat(vix-tui,vix): render multi-pane workspace and fuzzy picker modal, support multi-file CLI, and update README`)
