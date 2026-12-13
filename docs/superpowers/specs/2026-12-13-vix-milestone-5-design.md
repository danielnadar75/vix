# `vix` Milestone 5 Design Spec — Native Multi-Buffer, Split Panes, `<leader>`, and Opt-In Fuzzy Picker

**Date:** 2026-12-13
**Philosophy:** Everything in Milestone 5 — multi-buffer, binary split panes, `<leader>`, and the zero-dep fuzzy file/buffer picker — is built in pure Rust with zero new external crates and zero startup/single-pane overhead. Heavy external dependencies (Tree-sitter C grammars in M6, IDE panels / daemon in M7–M8) will be opt-in Cargo features/crates layered cleanly on top.
**Constraints:** Zero new external crates; `vix-core` retains zero TUI (`ratatui`/`crossterm`) deps and `#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]`; all actions flow through `serde`-serializable `Command`s.

---

## 1. Zero-Bloat Core Design

- Zero new dependencies in any `Cargo.toml` (only the existing 7 lightweight workspace crates).
- Launching `vix` or `vix file.rs` behaves identically to M4.2 — single clean pane, zero tab-bar clutter, zero background threads, zero overhead until you invoke splits, multiple buffers, or `<leader>ff`/`<leader>fb`.
- Cargo feature flags are reserved for heavy optional dependencies starting in Milestone 6 (Tree-sitter grammars).

---

## 2. Layout Tree (`crates/vix-core/src/layout_tree.rs`)

Pure, terminal-agnostic binary split-pane layout tree:
- `#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)] pub struct DocId(pub usize);`
- `#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)] pub struct PaneId(pub usize);`
- `#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)] pub enum SplitAxis { Horizontal, Vertical }`
  - **Vim convention:** `Horizontal` (`:sp`) stacks panes top/bottom; `Vertical` (`:vsp`) places panes side-by-side left/right.
- `#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)] pub struct LayoutRect { pub x: u16, pub y: u16, pub width: u16, pub height: u16 }`
- `#[derive(Debug, Clone, PartialEq)] pub enum SplitNode`:
  - `Leaf(PaneId)`
  - `Split { axis: SplitAxis, ratio: f32, first: Box<SplitNode>, second: Box<SplitNode> }`
- Operations:
  - `split(&mut self, target: PaneId, axis: SplitAxis, new_pane: PaneId) -> bool`: replaces `Leaf(target)` with `Split { axis, ratio: 0.5, first: Box::new(Leaf(target)), second: Box::new(Leaf(new_pane)) }` (new pane opens right / below).
  - `close(&mut self, target: PaneId) -> Option<PaneId>`: removes `Leaf(target)`, collapses parent into surviving sibling, and returns the first leaf of the surviving sibling as next focus. Returns `None` if `target` is the sole leaf.
  - `only(&mut self, keep: PaneId)`: collapses entire tree to `SplitNode::Leaf(keep)`.
  - `pane_ids(&self) -> Vec<PaneId>`: deterministic left-to-right / top-to-bottom traversal order (used for `Ctrl+w w`).
  - `compute_rects(&self, area: LayoutRect) -> Vec<(PaneId, LayoutRect)>`: splits `area` with exact integer math (`first_len = ((total as f32) * ratio).round() as u16` clamped cleanly so `first_len + second_len == total`, zero gaps/overlaps, zero underflow on tiny areas).
  - `neighbor(&self, area: LayoutRect, from: PaneId, dir: Direction) -> Option<PaneId>`: deterministic geometric neighbor lookup. Given `from`'s rect `r`, considers every other pane rect `c` strictly in `dir` (`Left`: `c.right() <= r.x`, `Right`: `c.x >= r.right()`, `Up`: `c.bottom() <= r.y`, `Down`: `c.y >= r.bottom()`) whose perpendicular span overlaps `r` (or falls back to nearest center distance if zero overlap); picks minimum edge gap, breaking ties by maximum perpendicular overlap, then minimum center distance.

---

## 3. Shared `Document` & Per-Pane `Pane` Model (`crates/vix-core/src/workspace.rs`)

### 3.1 Swap-In-Place Active Slot Invariant
To guarantee **zero duplicate `Document` copies** (two splits viewing the same file stay live in sync and share undo history!) while preserving 100% of existing `AppState` hot-path editing code and all 146 existing tests:
- `AppState` retains its live active fields (`buffer`, `history`, `marks`, `has_ever_edited`, `cursor`, `viewport`, `jump_list`, `visual_anchor`, `last_visual`, `last_visual_lines`) as the live slot for `(active_doc, active_pane)`.
- `AppState` additionally stores:
  - `pub active_pane: PaneId`
  - `pub active_doc: DocId`
  - `pub layout: SplitNode`
  - `pub workspace_area: LayoutRect` (updated by `sync_viewports` on resize/draw; defaults to `LayoutRect { x: 0, y: 0, width: 80, height: 22 }`)
  - `other_docs: BTreeMap<DocId, Document>` (every non-active document; invariant: NEVER contains `active_doc`)
  - `other_panes: BTreeMap<PaneId, Pane>` (every non-active pane; invariant: NEVER contains `active_pane`)
  - `next_doc_id: usize`, `next_pane_id: usize`
- Because every `DocId` lives in **exactly one** place (`self.buffer`/`self.history`/`self.marks` when `id == active_doc`, or `other_docs[&id]` otherwise), two panes viewing the same `DocId` ALWAYS read from the exact same `Buffer` and share the exact same `History`!
- Clean public read-only inspection API on `AppState` (used by `vix-tui` & tests):
  - `pub fn doc_count(&self) -> usize`
  - `pub fn pane_count(&self) -> usize`
  - `pub fn buffer_summaries(&self) -> Vec<BufferSummary>` (sorted by `DocId`)
  - `pub fn buffer_for_doc(&self, id: DocId) -> Option<&Buffer>`
  - `pub fn pane_view(&self, id: PaneId) -> Option<PaneView<'_>>` (returns `id`, `doc_id`, `buffer: &Buffer`, `cursor: &Cursor`, `viewport: &Viewport`, `is_dirty: bool`, `is_active: bool`, `show_welcome: bool`)
  - `pub fn set_pane_viewport_size(&mut self, id: PaneId, width: u16, height: u16)` (updates active or inactive pane's viewport dimensions cleanly!)
  - `pub fn set_workspace_area(&mut self, area: LayoutRect)` (stores `workspace_area` for geometric neighbor lookup)
  - `pub fn render_pane_styled_line(&self, pane_id: PaneId, line_idx: usize, left_col: usize, width: usize) -> Vec<StyledSegment>` (for active pane delegates to `render_styled_line`; for inactive panes renders the pane's document text without visual selection highlight; if inactive pane views the same `active_doc`, safely highlights active search matches too!)
  - `pub fn from_buffers(buffers: Vec<Buffer>, config: &Config) -> Self` (supports CLI `vix a.rs b.rs`, opening all files into the buffer list with the first buffer active; falls back to `Buffer::empty()` if `buffers` is empty).

### 3.2 Pane Switching & Buffer Switching Rules
- **Splitting a pane (`SplitPane { axis, path }`):**
  - If `path: None` (`:sp` / `:vsp` / `<leader>s` / `<leader>v` / `Ctrl+w s/v`): allocates `new_pane_id`, clones the active pane's `cursor` and `viewport` into a new `Pane` bound to `self.active_doc`, inserts `new_pane_id` into `self.layout.split(self.active_pane, axis, new_pane_id)`, parks the old active pane into `other_panes`, and immediately focuses `new_pane_id` (exact Vim behavior — both panes share `self.active_doc`!).
  - If `path: Some(p)` (`:sp file` / `:vsp file`): resolves/opens `p` FIRST (reusing existing `DocId` if already open, or `Buffer::open_or_new(&p)`). If opening fails, reports error and does NOT split the layout. On success, allocates `new_pane_id`, inserts into `self.layout`, parks old active pane & doc as needed, and focuses `new_pane_id` viewing that `Document` (restoring `doc.last_cursor` clamped safely).
- **Closing the active pane (`ClosePane` / `:q` when `pane_count > 1`):**
  - Calls `self.layout.close(self.active_pane)` returning `Some(next_pane_id)`.
  - Discards the closed active pane's live fields (NEVER parks the closed `active_pane` into `other_panes`!).
  - Pops `next_pane` from `other_panes` into the live active pane slot and sets `self.active_pane = next_pane_id`.
  - If `next_pane.doc_id != self.active_doc`: saves `last_cursor`, parks `active_doc` into `other_docs`, pops `next_pane.doc_id` from `other_docs` into active doc fields, and refreshes search highlights. If `next_pane.doc_id == self.active_doc`, skips touching `other_docs` completely!
  - Clamps cursor safely and ensures cursor visible.
- **Switching focus to another pane (`focus_pane(target: PaneId)`):**
  - If `target == self.active_pane`: no-op.
  - Cancel transient modes (`Insert` commits its undo group first via `ExitInsertMode`, `Visual`/`VisualLine`/`VisualBlock` saves `last_visual` & exits to `Normal`, `Command`/`Search` cancels cleanly).
  - Park active pane's fields into `other_panes`; pop `target` from `other_panes` into active pane fields.
  - **Same-buffer invariant:** If `target_pane.doc_id == self.active_doc`, strictly bypass parking/popping `other_docs` so both panes keep sharing the active live buffer slot seamlessly! Only if `target_pane.doc_id != self.active_doc`: park active doc's fields into `other_docs`, pop `target_pane.doc_id` from `other_docs` into active doc fields, and refresh active search matches (`search.recompute_confirmed(&self.buffer)`).
  - Clamp cursor safely to current buffer bounds (in case another split deleted lines while sharing this `Document`!) and call `ensure_cursor_visible()`.
- **Switching active pane to another buffer (`switch_to_doc(target_doc: DocId)`):**
  - If `target_doc == self.active_doc`: no-op.
  - Save current `(self.cursor.line, self.cursor.col)` into active doc's `last_cursor` before parking into `other_docs`; pop `target_doc` into active doc fields; update `self.active_doc = target_doc`.
  - Restore cursor from `target_doc.last_cursor` (clamped safely to current buffer bounds), reset `visual_anchor = None`, `last_visual = None`, `last_visual_lines = None`, `jump_list = JumpList::default()`, `ensure_cursor_visible()`, and refresh search highlights!
- **Opening a file (`:e <path>`, `:sp <path>`, `:vsp <path>`):**
  - Expand `~` via `expand_tilde`; normalize path (canonicalize if file exists, else resolve relative to `current_dir` if possible) to check if a `Document` with that exact path is ALREADY open.
  - If already open: switch to that existing `DocId` (no duplicate buffer!).
  - If not yet open: open via `Buffer::open_or_new(&path)` into a new `Document` (keeping all existing buffers open in `other_docs` — true Vim `hidden` multi-buffer behavior! Wait: `:e` on an untouched empty unnamed `[No Name]` buffer replaces that empty scratch buffer instead of leaving a dead empty `[No Name]` buffer behind — matching real Vim!).
  - `:e!` on the current file still reloads from disk as before (`ReloadFile { force: true }`).

---

## 4. Commands, Ex Commands & Keybindings (`command.rs`, `key.rs`)

### 4.1 New `Command` Variants (all `serde`-serializable)
- `SplitPane { axis: SplitAxis, path: Option<PathBuf> }`
- `FocusPane(Direction)`
- `FocusNextPane`
- `ClosePane { force: bool }`
- `CloseOtherPanes`
- `NextBuffer`
- `PrevBuffer`
- `SwitchBuffer(usize)` (1-based `DocId`)
- `DeleteBuffer { force: bool }`
- `ListBuffers`
- `QuitAll { force: bool }`
- `WriteAll`
- `WriteQuitAll`
- Picker commands:
  - `OpenPicker(PickerKind)` (`PickerKind::{Files, Buffers}`)
  - `ClosePicker`
  - `PickerPushChar(char)`
  - `PickerBackspace`
  - `PickerMoveUp`
  - `PickerMoveDown`
  - `PickerSelect { split: Option<SplitAxis> }`

### 4.2 New `ExCommand` Variants (`parse_ex_command`)
- `:sp [path]` / `:split [path]` -> `ExCommand::Split { axis: SplitAxis::Horizontal, path }`
- `:vsp [path]` / `:vsplit [path]` -> `ExCommand::Split { axis: SplitAxis::Vertical, path }`
- `:only` -> `ExCommand::Only`
- `:bn` / `:bnext` -> `ExCommand::NextBuffer`
- `:bp` / `:bprev` / `:bprevious` -> `ExCommand::PrevBuffer`
- `:b <n>` / `:buffer <n>` -> `ExCommand::SwitchBuffer(usize)`
- `:bd` / `:bdelete` / `:bd!` / `:bdelete!` -> `ExCommand::DeleteBuffer { force }`
- `:ls` / `:buffers` -> `ExCommand::ListBuffers`
- `:qa` / `:qall` / `:qa!` / `:qall!` -> `ExCommand::QuitAll { force }`
- `:wa` / `:wall` -> `ExCommand::WriteAll`
- `:wqa` / `:wqall` / `:xa` -> `ExCommand::WriteQuitAll`
- Also add `:sp `, `:split `, `:vsp `, `:vsplit ` to `complete_ex_path` in `prompt.rs` so `Tab` file path autocomplete works on splits too!

### 4.3 Keybindings (`crates/vix-core/src/key.rs`)
- `KeyMapper::new(leader: char)` (with `Default` using `' '`) initialized from `config.leader` in `AppState::new` / `from_buffers`!
- In `Mode::Normal` (and when no pending operator/count):
  - `Ctrl+h` / `Ctrl+j` / `Ctrl+k` / `Ctrl+l` -> `Command::FocusPane(Left | Down | Up | Right)`
  - `Ctrl+w` -> enters `PendingState::Window` (displays `^W`):
    - `h` / `j` / `k` / `l` -> `FocusPane(Left | Down | Up | Right)`
    - `w` / `Ctrl+w` -> `FocusNextPane`
    - `v` -> `SplitPane { axis: Vertical, path: None }`
    - `s` -> `SplitPane { axis: Horizontal, path: None }`
    - `q` / `c` -> `ClosePane { force: false }`
    - `o` -> `CloseOtherPanes`
  - `<leader>` (matches `KeyCode::Char(self.leader)` with `!ctrl && !alt && !super_key` when idle in `Mode::Normal`, displays `<SPC>` for `' '` or the literal char):
    - `<leader>v` -> `SplitPane { axis: Vertical, path: None }`
    - `<leader>s` -> `SplitPane { axis: Horizontal, path: None }`
    - `<leader>q` -> `ClosePane { force: false }`
    - `<leader>f` -> `PendingState::LeaderFind` (displays `<SPC>f`):
      - `f` -> `OpenPicker(PickerKind::Files)`
      - `b` -> `OpenPicker(PickerKind::Buffers)`
- In `Mode::Picker`:
  - `Esc` -> `ClosePicker`
  - `Enter` -> `PickerSelect { split: None }`
  - `Ctrl+v` -> `PickerSelect { split: Some(SplitAxis::Vertical) }`
  - `Ctrl+s` / `Ctrl+x` -> `PickerSelect { split: Some(SplitAxis::Horizontal) }`
  - `Up` / `Ctrl+p` -> `PickerMoveUp`
  - `Down` / `Ctrl+n` -> `PickerMoveDown`
  - `Backspace` -> `PickerBackspace`
  - `Char(c)` (no ctrl/alt/super) -> `PickerPushChar(c)`

### 4.4 Close / Quit Semantics (True Vim)
- `Command::Quit { force }` (`:q` / `:q!`):
  - If `self.pane_count() > 1`: closes ONLY the active pane cleanly (buffer stays alive in `other_docs` if still open elsewhere or hidden!).
  - If `self.pane_count() == 1`: if `!force && self.any_doc_dirty()`, reports `"E37: No write since last change (add ! to override)"` and returns `Continue`; otherwise returns `Quit`.
- `Command::SaveAndQuit { path }` (`:wq` / `:x`):
  - Saves active buffer first; on save error stays open.
  - If `self.pane_count() > 1`: closes active pane.
  - If `self.pane_count() == 1`: if any *other* buffer is dirty, reports `"E37: No write since last change in another buffer (use :wa or :qa!)"`; otherwise returns `Quit`.
- `Command::DeleteBuffer { force }` (`:bd` / `:bd!`):
  - If `!force && self.is_dirty()`: reports `"E89: No write since last change for buffer (add ! to override)"`.
  - Otherwise removes `active_doc`, selects a fallback remaining `DocId` (or creates a fresh empty `Document` if it was the last buffer), rebinds every inactive pane in `other_panes` whose `doc_id == deleted_doc` to `fallback_doc` AND resets those panes' `cursor = Cursor::default()`, `viewport.top_line = 0`, `viewport.left_col = 0`, `jump_list = JumpList::default()`, `visual_anchor = None`, `last_visual = None`, `last_visual_lines = None`, switches active pane to `fallback_doc`, and refreshes cursor/search cleanly.

---

## 5. Built-In Zero-Dep Fuzzy File & Buffer Picker (`crates/vix-core/src/picker.rs`)

- Pure Rust, zero external crates.
- `fuzzy_match(query: &str, candidate: &str) -> Option<(i32, Vec<usize>)>`:
  - Case-insensitive subsequence match over characters.
  - Empty query matches every candidate with score `0` and empty match indices.
  - Non-empty query awards bonuses for: consecutive matches (+8), start of string (+12), immediately after `/`, `_`, `-`, `.` (+10), camelCase transition (+6), slight penalty for longer strings so exact/tighter matches rank first!
- `collect_project_files(root: &Path, max_files: usize) -> Vec<PathBuf>`:
  - Iterative BFS/DFS skipping `.git`, `target`, `node_modules`, `.superpowers`, and symlinks; caps at `max_files` (`10_000`); returns sorted relative paths.
- `PickerState`:
  - `kind: PickerKind`, `query: String`, `all_items: Vec<PickerItem>`, `filtered: Vec<FilteredItem>` (`item_idx`, `score`, `matched_indices`), `selected: usize`.
  - Opening `<leader>ff` collects files from `std::env::current_dir()` (fallback `.`).
  - Opening `<leader>fb` builds items from `AppState::buffer_summaries()`.
  - Selecting an item opens it in the active pane (`split: None`) or in a new split (`split: Some(axis)`), closing the picker cleanly.

---

## 6. Multi-Pane & Modal Rendering (`crates/vix-tui`)

- **`layout.rs`:**
  - Keep `compute_layout` for backwards compatibility with existing single-pane tests AND add:
    - `compute_workspace_areas(area: Rect) -> WorkspaceAreas { workspace: Rect, status: Rect, command: Rect }`
    - `compute_pane_layout(pane_rect: Rect, line_count: usize) -> PaneInnerLayout { pane: Rect, gutter: Rect, text: Rect, gutter_digits: usize }`
- **`terminal.rs`:**
  - `sync_viewport(state: &mut AppState, terminal_area: Rect)` computes `WorkspaceAreas`, sets `state.set_workspace_area(...)`, iterates `state.layout.compute_rects(workspace_rect)`, and updates EVERY pane's viewport dimensions via `state.set_pane_viewport_size(pane_id, inner.text.width, inner.text.height)`.
- **`render.rs`:**
  - Loops over every `(pane_id, rect)` from `state.layout.compute_rects(...)`:
    - Active pane: `theme.border_style(state.mode)` rounded border; when `pane_count > 1`, displays title `" {name}{dirty} "` in the top border; places terminal cursor in active pane (when not in Command/Search/Picker mode).
    - Inactive panes: `Style::default().fg(theme.gutter_fg)` rounded border + muted title `" {name}{dirty} "`; renders live text via `state.render_pane_styled_line(...)`, gutter (honoring `relative_number` on active pane or absolute on inactive panes — standard Vim shows absolute or relative per pane; showing absolute on inactive panes and hybrid relative on active pane is super clean!).
  - Status bar: shows `[buf {pos}/{total}]` right after filename/dirty badge ONLY when `state.doc_count() > 1` (single-buffer UI stays 100% identical to M4.2!).
  - When `state.mode == Mode::Picker`, renders a centered floating modal (`Clear` + accent rounded border + `> {query}` + filtered list with selected row highlight + matched character accents + `{filtered}/{total}` counter), placing bar cursor at end of `> {query}`, tiny-terminal safe!
- **`crates/vix/src/main.rs`:**
  - Accept multiple file paths (`vix file1.rs file2.rs ...`), opening all via `Buffer::open_or_new` into `AppState::from_buffers(buffers, &config)`.
- **`README.md`:**
  - Update with M5 features (multi-buffer, split panes, `<leader>`, and built-in fuzzy picker!).
