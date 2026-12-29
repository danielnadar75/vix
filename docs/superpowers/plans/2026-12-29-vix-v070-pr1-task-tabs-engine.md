# `vix` v0.7.0 PR 1 — Task Tabs, Split Blocks, Zoom & Alternate Buffer Engine Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the `vix-core` Task Tabs (`WorkspaceTab`, `TabSummary`), Split Block resizing/equalization, Block Zoom (`effective_pane_rects`), per-Block alternate buffer (`Ctrl+^`/`Ctrl+6`, `:b#`), and `:tab*` / window / bracket commands without breaking any existing `vix-tui` or `vix` behavior.

**Architecture:** `AppState` gains `tabs: Vec<WorkspaceTab>` + `active_tab: usize` + `zoomed_pane: Option<PaneId>` + `active_pane_alternate_doc: Option<DocId>` while keeping all inactive `Pane`s across tabs in `other_panes` and all background `Document`s in `other_docs`. `SplitNode` gains directional pane resizing, span-proportional equalization, and coordinate-driven divider ratio updates. Top-bar `<Space>1..9`, `<Space>h`/`<Space>l`, and `gt`/`gT` remain on `Buffer` commands in PR 1 so `vix-tui` tests stay 100% consistent until PR 2 switches `render_tabline` to `TabSummary` in lockstep.

**Tech Stack:** Rust 2024 edition (`vix-core`), `serde` (`Serialize`/`Deserialize`), `ropey`.

**Spec:** `docs/superpowers/specs/2026-12-29-vix-v070-task-tabs-blocks-design.md`

## Global Constraints

- `crates/vix-core` MUST have ZERO TUI dependencies (never add `ratatui` or `crossterm`).
- `crates/vix-core` MUST have ZERO `println!`, `eprintln!`, or `dbg!` in non-test code.
- Never add `#![allow(clippy::...)]` or `#[allow(clippy::...)]` to silence lints; fix code cleanly. Zero `unsafe`.
- Keep `--no-default-features` compiling and passing with zero `tree-sitter` dependencies (`cargo tree -p vix --no-default-features` must never contain `tree-sitter`).
- Never mention third-party competitor or plugin names in code, comments, commit messages, or docs.
- All tests must use isolated temporary directories (never touch `~/.vixrc` or `~/.local/state/vix`).
- In PR 1, keep `<leader>1..9`, `<leader>h`, `<leader>l`, `gt`, and `gT` mapped to their existing `*Buffer*` commands so `crates/vix-tui` tests pass unchanged; bind the new Task Tab & Block actions on `<leader>c`, `<leader>T`, `<leader>z`, `<leader>b`, `]t`/`[t`, `]b`/`[b`, `Ctrl+w z/T/>/</+/-/=`, `Ctrl+^`/`Ctrl+6`, and `:tab*` / `:b#` Ex commands.

## Review Focus

1. **Multi-tab `CloseOtherPanes` (`Ctrl+w o` / `:only`) isolation:** Running `CloseOtherPanes` in Tab 2 when Tab 1 has 2 splits MUST only remove Tab 2's inactive panes from `other_panes` — never deleting Tab 1's panes or panicking when switching back to Tab 1. (Pinned in Task 2.)
2. **Multi-tab `pane_count()` vs `total_pane_count()`:** Opening a 2nd Task Tab when Tab 2 has 1 Block must report `app.pane_count() == 1` (not `2`), and `ClosePane` (`:q` / `<Space>q`) on that single Block must close Tab 2 and focus Tab 1 instead of quitting `vix` or leaving a dangling pane. (Pinned in Task 2.)
3. **Deleted buffer in per-Block `alternate_doc` (`Ctrl+^`):** Switching `a.rs -> b.rs`, running `:bd` on `b.rs` (or `a.rs`), and pressing `Ctrl+^` must never panic on `other_docs.remove` — it must clear stale `alternate_doc` references across all panes and report `"E23: No alternate file"`. (Pinned in Task 2.)
4. **Right/bottom child `ResizePane` direction:** Pressing `Ctrl+w >` (`grow: true`, `Vertical`) when focused on the **right** child of a vertical split must decrease the parent split's `ratio` so the focused right Block grows wider (not narrower), clamped cleanly to `[0.1, 0.9]`. (Pinned in Task 1 & Task 2.)
5. **Cross-tab `focus_pane` & Zoom interaction:** Focusing a `PaneId` belonging to an inactive `WorkspaceTab` (e.g. via Global Inbox `jump_to_session` or `]a`) must switch `active_tab` to that `WorkspaceTab`, unzoom if a *different* pane in that tab was zoomed, and preserve the previous tab's `SplitNode` and `zoomed_pane` snapshot. (Pinned in Task 2.)

---

### Task 1: Split Tree Resizing, Equalization, Divider Drag & Tab/Pane Types (`layout_tree.rs`, `workspace.rs`, `lib.rs`)

**Files:**
- Modify: `crates/vix-core/src/layout_tree.rs`
- Modify: `crates/vix-core/src/workspace.rs`
- Modify: `crates/vix-core/src/lib.rs`

**Interfaces:**
- Consumes: `DocId`, `PaneId`, `SplitAxis`, `LayoutRect`, `SplitNode`, `BufferKind`, `AgentState`.
- Produces:
  - `layout_tree::TabId(pub usize)` (`Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize`), re-exported from `vix_core`.
  - `SplitNode::resize_pane(&mut self, target: PaneId, axis: SplitAxis, delta: f32) -> bool`
  - `SplitNode::equalize(&mut self)`
  - `SplitNode::set_divider_at(&mut self, area: LayoutRect, divider_index: usize, col: u16, row: u16) -> bool`
  - `Pane { ..., pub alternate_doc: Option<DocId> }` (initialized to `None` in `Pane::new`)
  - `workspace::WorkspaceTab { pub id: TabId, pub custom_title: Option<String>, pub layout: SplitNode, pub active_pane: PaneId, pub zoomed_pane: Option<PaneId>, pub preview_pane: Option<PaneId> }`
  - `workspace::TabSummary { pub id: TabId, pub index: usize, pub display_name: String, pub is_custom_title: bool, pub is_active: bool, pub pane_count: usize, pub is_zoomed: bool, pub is_dirty: bool, pub is_preview: bool, pub primary_kind: BufferKind, pub agent_status: Option<AgentState>, pub needs_attention: bool, pub exited: Option<i32> }`
  - Re-export `TabId`, `WorkspaceTab`, `TabSummary` from `crates/vix-core/src/lib.rs`.

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/layout_tree.rs` and `crates/vix-core/src/workspace.rs`**

Add unit tests covering:
1. `resize_pane_grows_and_shrinks_both_first_and_second_children_and_clamps`:
   - `SplitNode` with `Vertical` split (`PaneId(1)` left, `PaneId(2)` right, `ratio = 0.5`).
   - `tree.resize_pane(PaneId(1), SplitAxis::Vertical, 0.1)` -> `true`, left rect widens (`ratio` ~ `0.6`).
   - `tree.resize_pane(PaneId(2), SplitAxis::Vertical, 0.2)` -> `true`, right rect widens (`ratio` ~ `0.4`, because `PaneId(2)` is in `second`!).
   - Repeated `+0.5` clamps `ratio` to `0.9`; repeated `-0.5` clamps `ratio` to `0.1`.
   - Calling `resize_pane(PaneId(2), SplitAxis::Horizontal, 0.1)` when no `Horizontal` ancestor exists returns `false`.
   - Nested tree: `Vertical(Leaf(1), Horizontal(Leaf(2), Vertical(Leaf(3), Leaf(4))))` — `resize_pane(PaneId(4), SplitAxis::Vertical, 0.1)` adjusts the inner `Vertical(Leaf(3), Leaf(4))` split (`0.5 -> 0.4`), leaving outer root `Vertical` at `0.5`; `resize_pane(PaneId(2), SplitAxis::Vertical, 0.1)` walks past `Horizontal` and adjusts outer root `Vertical` (`0.5 -> 0.4`).
2. `equalize_balances_two_way_three_way_and_grid_trees`:
   - Skewed 3-column `Vertical(0.8, Leaf(1), Vertical(0.8, Leaf(2), Leaf(3)))` -> after `tree.equalize()`, `compute_rects(LayoutRect { x: 0, y: 0, width: 32, height: 10 })` gives all 3 panes widths within 1 cell of each other (`10, 10, 10` with two 1-col dividers = `32`).
3. `set_divider_at_updates_targeted_split_ratio_and_handles_tiny_areas`:
   - 2-column `Vertical` split on `width: 101, height: 20`: `set_divider_at(area, 0, 70, 5)` -> `true`, first pane width becomes ~`70`; out-of-range `divider_index: 5` -> `false`; tiny `width: 2, height: 1` never panics.
4. `workspace_tab_and_pane_alternate_doc_defaults` in `workspace.rs`:
   - `Pane::new(PaneId(1), DocId(1)).alternate_doc == None`, `TabId(1)` serde round-trip, `WorkspaceTab` construction.

- [ ] **Step 2: Run targeted tests to verify RED failure**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core --lib layout_tree --locked`
Expected: FAIL to compile (`TabId`, `resize_pane`, `equalize`, `set_divider_at` not defined).

- [ ] **Step 3: Implement `TabId`, `SplitNode` methods, `Pane.alternate_doc`, `WorkspaceTab`, and `TabSummary`**

In `crates/vix-core/src/layout_tree.rs`:
- Define `TabId(pub usize)`.
- Implement `SplitNode::resize_pane(&mut self, target: PaneId, axis: SplitAxis, delta: f32) -> bool`: recurse into child containing `target` first; if child returns `true`, return `true`; else if `self` is `Split { axis: self_axis, ratio, first, second }` with `*self_axis == axis`, if `first.contains(target)` adjust `*ratio = (*ratio + delta).clamp(0.1, 0.9)` and return `true`, else if `second.contains(target)` adjust `*ratio = (*ratio - delta).clamp(0.1, 0.9)` and return `true`.
- Implement `SplitNode::axis_span(&self, axis: SplitAxis) -> usize` (`Split` with matching `axis` returns `first.axis_span(axis) + second.axis_span(axis)`, else `1`) and `SplitNode::equalize(&mut self)` setting each `Split`'s `ratio = (first_span as f32 / (first_span + second_span) as f32).clamp(0.1, 0.9)` and recursing into `first` and `second`.
- Implement `SplitNode::set_divider_at(&mut self, area: LayoutRect, divider_index: usize, col: u16, row: u16) -> bool` walking splits in the exact pre-order of `collect_dividers` (only counting splits where `split_geometry` yields `Some(_)` for `Vertical`, or also supporting `Horizontal` splits when `area.height >= 2`? Wait: `collect_dividers` only pushes `Some(div)` for `Vertical` when `area.width >= 3`; keep `set_divider_at` 100% aligned with `compute_dividers(area)` indexing AND also add `SplitNode::set_split_ratio_at_seam(&mut self, area: LayoutRect, col: u16, row: u16) -> Option<(SplitAxis, Vec<usize>)>` or path-based drag handle if helpful — keeping `set_divider_at(area, divider_index, col, row)` exact against `compute_dividers(area)`).
- Update `Pane` in `crates/vix-core/src/workspace.rs` (and any struct-literal initializers in `crates/vix-core`) with `pub alternate_doc: Option<DocId>`, add `WorkspaceTab` and `TabSummary`, and re-export `TabId`, `WorkspaceTab`, `TabSummary` in `crates/vix-core/src/lib.rs`.

- [ ] **Step 4: Run tests to verify GREEN**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core --lib layout_tree --locked && CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core --lib workspace --locked`
Expected: PASS with zero warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core/src/layout_tree.rs crates/vix-core/src/workspace.rs crates/vix-core/src/lib.rs
git commit -m "feat(vix-core): add TabId, WorkspaceTab, TabSummary, and SplitNode resize/equalize"
```

---

### Task 2: `AppState` Multi-Tab Engine, Block Zoom & Per-Block Alternate Buffer (`command.rs`, `app.rs`, `workspace_hub.rs`)

**Files:**
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/workspace_hub.rs`

**Interfaces:**
- Consumes: `TabId`, `WorkspaceTab`, `TabSummary`, `Pane.alternate_doc`, `SplitNode::resize_pane`, `SplitNode::equalize`.
- Produces:
  - New `Command` variants in `crates/vix-core/src/command.rs`:
    - `TabNew { path: Option<PathBuf> }`
    - `TabTerm { command: Option<String>, as_agent: bool }`
    - `TabClose { force: bool }`
    - `TabOnly { force: bool }`
    - `TabRename(String)`
    - `NextTab`
    - `PrevTab`
    - `SelectTabByIndex(usize)`
    - `BreakPaneToTab`
    - `ToggleZoomPane`
    - `ResizePane { axis: SplitAxis, grow: bool, steps: u16 }`
    - `EqualizePanes`
    - `AlternateBuffer`
  - `AppState` fields & public methods:
    - `pub tabs: Vec<WorkspaceTab>`, `pub active_tab: usize`, `pub next_tab_id: usize`, `pub zoomed_pane: Option<PaneId>`, `pub active_pane_alternate_doc: Option<DocId>`, `pub single_file_launch: bool`
    - `pub fn tab_count(&self) -> usize`
    - `pub fn active_tab_index(&self) -> usize` (1-based)
    - `pub fn pane_count(&self) -> usize` (`self.layout.pane_ids().len()`)
    - `pub fn total_pane_count(&self) -> usize` (`1 + self.other_panes.len()`)
    - `pub fn is_active_pane_zoomed(&self) -> bool`
    - `pub fn effective_pane_rects(&self, area: LayoutRect) -> Vec<(PaneId, LayoutRect)>`
    - `pub fn effective_dividers(&self, area: LayoutRect) -> Vec<(SplitAxis, LayoutRect)>`
    - `pub fn tab_summaries(&self) -> Vec<TabSummary>`
    - `pub fn visible_tab_summaries(&self) -> Vec<TabSummary>`
    - `pub fn attach_terminal_session_in_new_tab(&mut self, session: TerminalSession) -> (TabId, DocId)`

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/app.rs` and `crates/vix-core/src/workspace_hub.rs`**

Add comprehensive unit tests covering:
1. `task_tabs_create_switch_cycle_select_and_rename`:
   - Fresh `AppState` starts with `tab_count() == 1`, `active_tab_index() == 1`.
   - `Command::TabNew { path: Some(b_path) }` creates Tab 2 (`tab_count() == 2`, `active_tab_index() == 2`), sets `tabline = true` even if previously `false`, leaves Tab 1's layout untouched.
   - Splitting inside Tab 2 (`Command::SplitPane`) keeps `tab_count() == 2` while Tab 2 `pane_count() == 2` and `tab_summaries()[1].pane_count == 2`.
   - `PrevTab` / `NextTab` wrap cleanly; `SelectTabByIndex(1)` switches to Tab 1 (`pane_count() == 1`); out-of-range `SelectTabByIndex(9)` sets error `"Tab index 9 out of range (1..=2)"`.
   - `Command::TabRename("review".into())` sets `is_custom_title == true` and `display_name == "review"`; `Command::TabRename("".into())` clears custom title back to auto-title.
2. `close_pane_closes_split_then_closes_tab_then_quits_on_last_tab_with_dirty_guard`:
   - Tab 1 (`a.rs`), Tab 2 (`b.rs` + vertical split `c.rs`).
   - First `ClosePane { force: false }` in Tab 2 closes split (`tab_count() == 2`, `pane_count() == 1`).
   - Second `ClosePane { force: false }` in Tab 2 closes Tab 2 (`tab_count() == 1`, `active_tab_index() == 1`, returns `DispatchOutcome::Continue`, `b.rs` remains in `other_docs`).
   - If `b.rs` in `other_docs` is dirty, `ClosePane { force: false }` on last remaining Tab 1 blocks with `E37`; `ClosePane { force: true }` returns `DispatchOutcome::Quit`.
   - `Command::TabClose { force: false }` when `tab_count() == 1` sets Error `"E784: Cannot close last tab page"` and returns `Continue`.
3. `close_other_panes_and_tab_only_preserve_other_tabs_panes_without_leak`:
   - Tab 1 has 2 splits (`P1`, `P2`). Tab 2 has 2 splits (`P3`, `P4`).
   - Running `Command::CloseOtherPanes` in Tab 2 leaves Tab 2 with 1 pane (`pane_count() == 1`) AND switching back to Tab 1 still has both `P1` and `P2` (`pane_count() == 2`, `total_pane_count() == 3`) without panic!
   - Running `Command::TabOnly { force: false }` in Tab 1 drops Tab 2's pane from `other_panes` (`tab_count() == 1`, `total_pane_count() == 2`).
4. `break_pane_to_tab_moves_active_split_into_new_tab`:
   - Single-pane `BreakPaneToTab` sets Info `"Already the only pane in tab"` (`tab_count() == 1`).
   - 2-pane split in Tab 1 (`P1`, `P2` focused at line 4): `BreakPaneToTab` leaves `P1` in Tab 1 (`pane_count == 1`), moves `P2` into new Tab 2 (`tab_count() == 2`, `active_tab_index() == 2`, `cursor.line == 4`).
5. `toggle_zoom_pane_and_auto_unzoom_on_focus_or_split_while_preserving_across_tabs`:
   - 2-pane Tab 1: `ToggleZoomPane` -> `is_active_pane_zoomed() == true`, `effective_pane_rects(area)` returns 1 full-area rect, `effective_dividers(area)` is empty, `tab_summaries()[0].is_zoomed == true`.
   - Switching to Tab 2 and back to Tab 1 preserves `is_active_pane_zoomed() == true` on Tab 1!
   - `FocusNextPane` (or `FocusPane`) while zoomed unzooms Tab 1 and focuses the sibling pane.
   - Zooming again and dispatching `SplitPane` unzooms and creates a visible 3-pane layout.
   - Right-pane `Command::ResizePane { axis: SplitAxis::Vertical, grow: true, steps: 2 }` widens the focused right pane; `Command::EqualizePanes` restores equal widths.
6. `per_block_alternate_buffer_toggles_independently_and_clears_on_delete_buffer`:
   - Pane 1 switches `a.rs -> b.rs`; splitting Pane 2 switches `b.rs -> c.rs`.
   - `Command::AlternateBuffer` in Pane 2 toggles `c.rs <-> b.rs` without changing Pane 1's `alternate_doc` (`a.rs`).
   - Focusing Pane 1 and running `Command::AlternateBuffer` switches Pane 1 `b.rs -> a.rs`.
   - Running `Command::DeleteBuffer { force: true }` on `b.rs` clears `b.rs` from every pane's `alternate_doc`; subsequent `AlternateBuffer` in Pane 1 reports `"E23: No alternate file"` without panic.
7. `cross_tab_agent_session_jump_switches_to_owning_tab_and_focuses_pane` (in `app.rs` & `workspace_hub.rs`):
   - Attach headless `Agent` session in Tab 1 (`attach_terminal_session_in_new_tab` or Tab 1 split), switch to Tab 3 editing a file, mark agent `needs_attention = true` (`AgentState::Blocked`).
   - Dispatch `JumpUrgentAgent { next: true }` (and `WorkspaceHub::jump_to_session`): switches `active_tab` back to the agent's Tab and focuses the exact agent `PaneId` while keeping Tab 3's layout intact!

- [ ] **Step 2: Run targeted tests to verify RED failure**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core task_tabs_create --locked`
Expected: FAIL to compile (`Command::TabNew`, `tab_count`, etc. not defined).

- [ ] **Step 3: Implement `Command` variants, `AppState` multi-tab engine, Zoom, Resize, and `AlternateBuffer`**

- Add the 13 `Command` variants in `crates/vix-core/src/command.rs` (plus serde round-trip coverage in `command.rs` tests).
- Initialize `tabs`, `active_tab`, `next_tab_id`, `zoomed_pane`, `active_pane_alternate_doc`, `single_file_launch` in `AppState::from_parts_with_dir` (`crates/vix-core/src/app.rs`).
- Update `pane_count()`, `focus_pane()`, `switch_to_doc()`, `ClosePane`, `CloseOtherPanes`, `DeleteBuffer`, `KillTerminal`, `OpenHelp`, `ShowPerf`, `SplitPane`, `attach_terminal_session`, `open_file_in_right_preview`, `FocusPane`, `FocusNextPane`, `jump_urgent_agent`, and `WorkspaceHub::jump_to_session` per Spec §2.2–§2.5, calling `self.sync_active_tab_snapshot()` before tab mutations and at top-level `dispatch` exit.

- [ ] **Step 4: Run tests to verify GREEN**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core --locked`
Expected: PASS across all unit and integration tests in `vix-core`.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core/src/command.rs crates/vix-core/src/app.rs crates/vix-core/src/workspace_hub.rs
git commit -m "feat(vix-core): implement multi-tab WorkspaceTab engine, block zoom, resize, and alternate buffer"
```

---

### Task 3: Ex Commands, Tab Completion & Keybindings (`command.rs`, `key.rs`, `app.rs`)

**Files:**
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/app.rs`

**Interfaces:**
- Consumes: Task 2 `Command` variants (`TabNew`, `TabTerm`, `TabClose`, `TabOnly`, `TabRename`, `NextTab`, `PrevTab`, `SelectTabByIndex`, `BreakPaneToTab`, `ToggleZoomPane`, `ResizePane`, `EqualizePanes`, `AlternateBuffer`).
- Produces:
  - `ExCommand` variants & `parse_ex_command` parsing in `crates/vix-core/src/command.rs`:
    - `:tabnew [path]`, `:tabe [path]`, `:tabedit [path]` -> `ExCommand::TabNew(Option<PathBuf>)` (expanding `~` via `crate::expand_tilde` when non-empty)
    - `:tabterm [cmd]` -> `ExCommand::TabTerm { command: Option<String>, as_agent: false }`
    - `:tabagent [cmd]` -> `ExCommand::TabTerm { command: Option<String>, as_agent: true }`
    - `:tabc`, `:tabclose`, `:tabc!`, `:tabclose!` -> `ExCommand::TabClose { force: bool }`
    - `:tabo`, `:tabonly`, `:tabo!`, `:tabonly!` -> `ExCommand::TabOnly { force: bool }`
    - `:tabn`, `:tabnext` -> `ExCommand::NextTab`
    - `:tabp`, `:tabprev`, `:tabprevious` -> `ExCommand::PrevTab`
    - `:tabr [name]`, `:tabrename [name]` -> `ExCommand::TabRename(String)` (`rest.to_string()`, empty string clears custom title)
    - `:b#` (and `:b #`) -> `ExCommand::AlternateBuffer`
  - Ex command tab-completion candidates in `command.rs` (`tabnew`, `tabedit`, `tabterm`, `tabagent`, `tabclose`, `tabonly`, `tabnext`, `tabprev`, `tabrename`, plus file-path completion on `:tabnew ` / `:tabe ` / `:tabedit `).
  - `AppState` Ex execution arms in `crates/vix-core/src/app.rs` forwarding each `ExCommand` to `self.dispatch(...)`.
  - `KeyMapper` bindings in `crates/vix-core/src/key.rs`:
    - `PendingState::Leader`: `'c'` -> `TabNew { path: None }`, `'T'` -> `TabTerm { command: None, as_agent: false }`, `'z'` -> `ToggleZoomPane`, `'b'` -> `OpenPicker(PickerKind::Buffers)` (keeping `'1'..='9'`, `'h'`, `'l'` unchanged for PR 2!).
    - `PendingState::BracketOpen` / `BracketClose`: `'[t'` -> `PrevTab`, `']t'` -> `NextTab`, `'[b'` -> `PrevBuffer`, `']b'` -> `NextBuffer`.
    - `PendingState::Window` (`Ctrl+w`): `'z'` -> `ToggleZoomPane`, `'T'` -> `BreakPaneToTab`, `'>'` -> `ResizePane { axis: Vertical, grow: true, steps }`, `'<'` -> `ResizePane { axis: Vertical, grow: false, steps }`, `'+'` -> `ResizePane { axis: Horizontal, grow: true, steps }`, `'-'` -> `ResizePane { axis: Horizontal, grow: false, steps }`, `'='` -> `EqualizePanes` (where `steps = count.clamp(1, u16::MAX as usize) as u16` using pre-count before `Ctrl+w`, e.g. `3<C-w>>` -> `steps: 3`!).
    - `Mode::Normal` `ctrl` block: `KeyCode::Char('6') | KeyCode::Char('^') | KeyCode::Char('\x1e')` -> `Command::AlternateBuffer`.

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/command.rs`, `crates/vix-core/src/key.rs`, and `crates/vix-core/src/app.rs`**

Add unit tests covering:
1. `parses_all_tab_and_alternate_buffer_ex_commands_and_completions` in `command.rs`:
   - `:tabnew`, `:tabnew src/lib.rs`, `:tabe ~/notes.md`, `:tabedit a.rs`
   - `:tabterm`, `:tabterm cargo test`, `:tabagent`, `:tabagent claude`
   - `:tabc`, `:tabc!`, `:tabclose`, `:tabclose!`, `:tabo`, `:tabo!`, `:tabonly`, `:tabonly!`
   - `:tabn`, `:tabnext`, `:tabp`, `:tabprev`, `:tabprevious`
   - `:tabr review`, `:tabrename my task`, `:tabr` (empty -> clears custom title)
   - `:b#`, `:b #` -> `ExCommand::AlternateBuffer`
   - Command completion includes `tabnew` for `"tabn"` and path completion works for `"tabnew "` / `"tabe "`.
2. `maps_task_tab_window_zoom_resize_bracket_and_alternate_buffer_keys` in `key.rs`:
   - `<Space>c` -> `TabNew { path: None }`, `<Space>T` -> `TabTerm { command: None, as_agent: false }`, `<Space>z` -> `ToggleZoomPane`, `<Space>b` -> `OpenPicker(PickerKind::Buffers)`.
   - `]t` / `[t` -> `NextTab` / `PrevTab`; `]b` / `[b` -> `NextBuffer` / `PrevBuffer`.
   - `Ctrl+w z` -> `ToggleZoomPane`, `Ctrl+w T` -> `BreakPaneToTab`, `Ctrl+w =` -> `EqualizePanes`.
   - `Ctrl+w >`, `3 Ctrl+w >` (`steps: 3`), `Ctrl+w <`, `Ctrl+w +`, `Ctrl+w -`.
   - `Ctrl+6`, `Ctrl+^`, and `Ctrl+'\x1e'` in `Mode::Normal` -> `AlternateBuffer`.
3. `end_to_end_ex_commands_drive_task_tabs_and_alternate_buffer` in `app.rs`:
   - Execute `:tabnew b.rs`, `:tabr api-work`, `:tabp`, `:tabn`, `:b#`, `:tabc` via `ExecuteExCommand` and verify `AppState` state transitions end-to-end.

- [ ] **Step 2: Run targeted tests to verify RED failure**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core parses_all_tab_and_alternate_buffer --locked`
Expected: FAIL (`E492: Not a vix command: tabnew`).

- [ ] **Step 3: Implement Ex commands, completions, `KeyMapper` bindings, and `AppState` Ex wiring**

Implement all `ExCommand` variants, parser arms, completion entries, `KeyMapper` bindings (preserving `self.pre_count` across `Ctrl+w` so `{count}<C-w>>` passes `steps: count`), and `AppState` `ExCommand` dispatch arms.

- [ ] **Step 4: Run full workspace verification gates to verify GREEN**

Run:
```bash
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo fmt --all -- --check && \
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo clippy --workspace --all-targets --locked -- -D warnings && \
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test --workspace --locked && \
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core --no-default-features --locked && \
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-tui --no-default-features --locked && \
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix --no-default-features --locked
```
Expected: ALL 6 commands exit 0 with zero warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core/src/command.rs crates/vix-core/src/key.rs crates/vix-core/src/app.rs
git commit -m "feat(vix-core): wire :tab* Ex commands, window zoom/resize/break keys, and Ctrl+^"
```
