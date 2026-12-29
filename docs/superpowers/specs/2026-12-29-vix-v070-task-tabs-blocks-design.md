# `vix` v0.7.0 — Outer Multiplexer Task Tabs, Split Blocks & Pure Editor Mode

**Date:** 2026-12-29
**Status:** Approved
**Target Release:** `v0.7.0` (delivered across 3 focused PRs)

---

## 1. Problem Statement & Product Goal

In `v0.6.1`, the top horizontal bar (`Row 0`) listed every open `Document` (`BufferSummary`: files, agents, terminals) while `SplitNode` splits lived inside a single workspace-wide layout. Opening or splitting files added entries to the top bar and mixed multiplexer layout management with the open-buffer pool.

`v0.7.0` establishes a strict, zero-nesting three-level hierarchy so `vix` acts as both a daily-driver terminal/agent multiplexer and a fast modal code editor in a single binary:

```text
Workspace (<Space>w)  ──►  Task Tab (Row 0 bar)  ──►  Split Block (Pane leaf, 1 active view)
```

1. **Workspace (`WorkspaceHub`):** Owns a repository or Git worktree, a shared background `Document` pool (`other_docs` holding open files plus live `Agent` and `Terminal` PTY sessions so background processes never die when unfocused), and `tabs: Vec<WorkspaceTab>`.
2. **Task Tab (`WorkspaceTab`):** Represented in the top horizontal bar (`Row 0`). Each Task Tab owns an isolated `SplitNode` binary split tree, `active_pane: PaneId`, `zoomed_pane: Option<PaneId>`, `preview_pane: Option<PaneId>`, and an optional user-assigned `custom_title: Option<String>`.
3. **Split Block (`Pane`):** A leaf inside a Task Tab's `SplitNode` displaying **one active view** (`File`, `Agent`, `Terminal`, or `Preview`) with **zero nested sub-tab bars** inside splits. Splitting (`<Space>v`, `<Space>s`, `:vsp`, `:sp`, `:vterm`, `:sterm`, Explorer `v`/`s`, Picker `Ctrl+v`/`Ctrl+x`, terminal file-link preview) mutates only the active Task Tab's `SplitNode` and never adds a top-bar Task Tab. Opening or switching files (`:e`, `<Space>ff`, `<Space>fb` / `<Space>b`, `gd`, `]b`/`[b`, `Ctrl+^`/`Ctrl+6`) swaps the `DocId` inside only the focused Split Block.

---

## 2. Architecture & Invariants

### 2.1 Crate Boundaries (`AGENTS.md`)
- **`crates/vix-core`:** Owns `TabId`, `WorkspaceTab`, `TabSummary`, `Pane.alternate_doc`, `SplitNode` ratio resizing/equalization/divider hit-updating, `AppState` multi-tab state transitions, Block Zoom geometry (`effective_pane_rects`, `effective_dividers`), `Command` + `ExCommand` + `KeyMapper` bindings, and per-workspace layout JSON persistence. Zero TUI dependencies (`ratatui`/`crossterm`), zero `println!`/`eprintln!`/`dbg!` in non-test code, and `--no-default-features` compiles with zero `tree-sitter` dependencies.
- **`crates/vix-tui`:** Stateless renderer for the Task Tab top bar, `▎` active Block header accent, `⤢` Block Zoom badge, mouse click on top Task Tabs, and mouse drag-to-resize on split dividers. `layout.rs`, `render.rs`, `terminal.rs::sync_viewport`, and `lib.rs::route_mouse_event` remain 100% synchronized via `state.effective_pane_rects(...)` and `state.effective_dividers(...)`, never panicking on tiny terminals (`0x0`, `width == 0`, `height <= 2`) or wide/ZWJ Unicode.
- **`crates/vix`:** CLI entry mode detection (`vix` / `vix <dir>` Workbench mode vs `vix <single_file>` Pure Editor mode) and layout load/save wiring.

### 2.2 Core Types (`vix-core`)
- `TabId(pub usize)` (`Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize`) in `layout_tree.rs`.
- `Pane` in `workspace.rs` adds `pub alternate_doc: Option<DocId>` (default `None`), mirrored on `AppState` as `pub active_pane_alternate_doc: Option<DocId>` for the currently focused `Pane`.
- `WorkspaceTab` in `workspace.rs`:
  ```rust
  #[derive(Debug, Clone)]
  pub struct WorkspaceTab {
      pub id: TabId,
      pub custom_title: Option<String>,
      pub layout: SplitNode,
      pub active_pane: PaneId,
      pub zoomed_pane: Option<PaneId>,
      pub preview_pane: Option<PaneId>,
  }
  ```
- `TabSummary` in `workspace.rs`:
  ```rust
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub struct TabSummary {
      pub id: TabId,
      pub index: usize, // 1-based position in `tabs` (1..=tabs.len())
      pub display_name: String,
      pub is_custom_title: bool,
      pub is_active: bool,
      pub pane_count: usize,
      pub is_zoomed: bool,
      pub is_dirty: bool,
      pub is_preview: bool,
      pub primary_kind: BufferKind,
      pub agent_status: Option<AgentState>,
      pub needs_attention: bool,
      pub exited: Option<i32>,
  }
  ```
  - `display_name`: `custom_title` when `Some` and non-empty; otherwise the Tab's `active_pane` document short label (`session.meta.display_title()` for `Agent`/`Terminal`, `workspace_relative_buffer_name` for `File`).
  - `is_dirty`: `true` if **any** `Pane` in the Tab displays a dirty `Document`.
  - `needs_attention`: `true` if **any** `Pane` in the Tab displays a `TerminalSession` with `meta.needs_attention == true`.
  - `primary_kind`, `agent_status`, `exited`, `is_preview`: derived from the Tab's `active_pane`.
  - `visible_tab_summaries(&self) -> Vec<TabSummary>`: filters `tab_summaries()` by `self.tabline_filter` matching **any** pane's `BufferKind` inside that Tab (`TabSummary.index` retains its 1-based index within the returned visible list for `<Space>1..9` / `{count}gt` consistency, with `tab_id` identifying the exact `WorkspaceTab`).

### 2.3 Multi-Tab `other_panes` & Lifecycle Invariants
- `AppState::other_panes` stores all `Pane`s across the workspace except `self.active_pane` (both inactive panes in the active Task Tab and all panes belonging to inactive `WorkspaceTab`s).
- `AppState::pane_count(&self) -> usize` returns `self.layout.pane_ids().len()` (panes in the **active Task Tab**). `AppState::total_pane_count(&self) -> usize` returns `1 + self.other_panes.len()`.
- `AppState::sync_active_tab_snapshot(&mut self)` writes `(self.layout.clone(), self.active_pane, self.zoomed_pane, self.preview_pane)` into `self.tabs[self.active_tab]`.
- `focus_pane(&mut self, target: PaneId)`:
  - If `target == self.active_pane`: no-op.
  - If `self.layout.contains(target)`: if `self.zoomed_pane.is_some_and(|z| z != target)`, clears `self.zoomed_pane = None`; swaps `active_pane` (including `active_pane_alternate_doc`) within the active Task Tab.
  - If another `WorkspaceTab` `t_idx` has `tabs[t_idx].layout.contains(target)`: switches `active_tab` to `t_idx`, unzooms `t_idx` if `zoomed_pane != Some(target)`, and focuses `target`. This makes Global Inbox `Enter` and `]a`/`[a` (`jump_urgent_agent`) seamlessly jump across Task Tabs to the exact split Block hosting an agent.
- `ClosePane { force }` (`<Space>q`, `Ctrl+w q`, `:q`):
  - `pane_count() > 1`: unzooms (`self.zoomed_pane = None`), closes `self.active_pane` in `self.layout`, and focuses the survivor pane in the same Tab.
  - `pane_count() == 1 && tabs.len() > 1`: closes the active Task Tab (`close_active_tab`) and focuses the neighbor Task Tab (`next_idx = removed_idx.min(self.tabs.len() - 1)`) without quitting `vix` or discarding background `other_docs`.
  - `pane_count() == 1 && tabs.len() == 1`: enforces `!force && self.any_doc_dirty()` -> `E37`, otherwise returns `DispatchOutcome::Quit`.
- `CloseOtherPanes` (`Ctrl+w o`, `:only`): removes from `self.other_panes` **only** panes belonging to `self.layout.pane_ids()` (excluding `self.active_pane`), clears `self.zoomed_pane = None`, and collapses `self.layout` to `SplitNode::Leaf(self.active_pane)` — never touching panes owned by other `WorkspaceTab`s.
- `TabClose { force }` (`:tabc[!]`, `:tabclose[!]`): if `tabs.len() <= 1`, reports Error `"E784: Cannot close last tab page"`; otherwise closes all panes in the active Task Tab and activates `removed_idx.min(self.tabs.len() - 1)`.
- `TabOnly { force }` (`:tabo[!]`, `:tabonly[!]`): removes all panes belonging to inactive `WorkspaceTab`s from `self.other_panes` and retains only the active `WorkspaceTab` at index `0`.
- `BreakPaneToTab` (`Ctrl+w T`): if `pane_count() <= 1`, reports Info `"Already the only pane in tab"`; otherwise removes `self.active_pane` from the current Tab's `SplitNode` (leaving the survivor pane active in the source Tab, clearing source `zoomed_pane` and source `preview_pane` if equal to `moving_pane`), appends a new `WorkspaceTab` containing `SplitNode::Leaf(moving_pane)`, switches `active_tab` to it, and ensures `self.tabline = true`.
- `TabNew { path }` (`<Space>c`, `:tabnew [path]`, `:tabe [path]`, `:tabedit [path]`) & `TabTerm { command, as_agent }` (`<Space>T`, `:tabterm [cmd]`, `:tabagent [cmd]`): append a new `WorkspaceTab` at the end of `self.tabs` (preserving existing `1..9` tab indices), switch `active_tab` to it, and set `self.tabline = true` when `self.tabs.len() > 1`.

### 2.4 Block Zoom & Split Resizing
- **Block Zoom (`ToggleZoomPane` — `<Space>z`, `Ctrl+w z`):**
  - When `zoomed_pane == Some(self.active_pane)`: unzooms (`self.zoomed_pane = None`).
  - When `pane_count() > 1`: sets `self.zoomed_pane = Some(self.active_pane)`.
  - When `pane_count() == 1`: `self.zoomed_pane = None` (no-op).
  - `effective_pane_rects(&self, area: LayoutRect)` returns `vec![(z_id, area)]` and `effective_dividers(&self, area)` returns `vec![]` when `self.zoomed_pane == Some(z_id)` and `self.layout.contains(z_id)` and `self.pane_count() > 1`; otherwise delegates to `self.layout.compute_rects(area)` / `compute_dividers(area)`.
  - Splitting (`SplitPane`, `OpenTerminal { split: Some(_) }`, `open_file_in_right_preview`) or directional/cyclic pane focus (`FocusPane`, `FocusNextPane`) inside a zoomed Tab automatically unzooms (`self.zoomed_pane = None`) before acting. Switching Task Tabs preserves each Tab's `zoomed_pane` state.
- **Split Resizing (`ResizePane`, `EqualizePanes`, Mouse Divider Drag):**
  - `SplitNode::resize_pane(&mut self, target: PaneId, axis: SplitAxis, delta: f32) -> bool`: locates the deepest `SplitNode::Split` ancestor matching `axis` that contains `target`. Adds `+delta` to `ratio` when `target` is in `first`, or `-delta` when `target` is in `second`, clamped to `[0.1, 0.9]`. Thus `Ctrl+w >` (`grow: true`, `Vertical`) always widens the focused Block and `Ctrl+w <` always narrows it regardless of side (`0.05` per step).
  - `SplitNode::equalize(&mut self)`: balances every `Split` node's `ratio` proportionally to same-axis leaf span (`first_span / (first_span + second_span)`, clamped `[0.1, 0.9]`), giving 2-way splits `0.5` and 3-way same-axis splits equal `1/3` widths/heights.
  - `SplitNode::set_divider_at(&mut self, area: LayoutRect, divider_index: usize, col: u16, row: u16) -> bool`: updates the `ratio` of the `divider_index`-th split node (matching `compute_dividers(area)` pre-order traversal) from pointer `(col, row)`, clamped to `[0.1, 0.9]`. Note: `Horizontal` splits also expose a 1-row virtual grab seam or existing split header boundary in `vix-tui` where applicable, while `Vertical` 1-cell dividers match `compute_dividers(area)`.

### 2.5 Per-Block Alternate Buffer (`Ctrl+^` / `Ctrl+6` / `:b#`)
- Whenever `switch_to_doc(&mut self, target_doc)` transitions `self.active_doc` from `prev_doc` to `target_doc` (`prev_doc != target_doc`), `self.active_pane_alternate_doc = Some(prev_doc)`.
- `Command::AlternateBuffer`: if `self.active_pane_alternate_doc` is `Some(alt)` and `alt` still exists (`alt == self.active_doc || self.other_docs.contains_key(&alt)`), calls `self.switch_to_doc(alt)`; otherwise sets Error `"E23: No alternate file"`.
- Deleting or killing a document (`DeleteBuffer`, `KillTerminal`) clears any matching `active_pane_alternate_doc` or `pane.alternate_doc`.

### 2.6 Two Entry Modes in One Binary (`crates/vix`)
- **Workbench Mode (`vix` or `vix <dir>` or `vix <f1> <f2>...`):** `tabline` follows `Config.tabline` (default `true`), workspace layout persistence active.
- **Pure Editor Mode (`vix <single_file>`):** When launched with a single non-directory file argument and the user's config did not explicitly force `set tabline` on, `AppState` marks `single_file_launch = true` and starts with `tabline = false` and `sidebar = SidebarKind::None` for instant zero-chrome file editing (`vix ~/.zshrc`, `git commit`). Creating a second Task Tab (`<Space>c`, `:tabnew`, `:tabterm`, `Ctrl+w T`) or running `:set tabline` turns `tabline = true`.

### 2.7 Per-Workspace Layout Persistence (`layouts/<ws_id>.json`)
- Stored under `<state_dir>/layouts/<ws_id>.json` (respecting `$VIX_STATE_DIR` / `$XDG_STATE_HOME` / `~/.local/state/vix`, isolated in tests).
- Schema (`version: 1`): `active_tab: usize`, `tabs: Vec<PersistedTab>` where each tab stores `custom_title`, recursive `PersistedSplitNode` (`Leaf(PersistedPane)` / `Split { axis, ratio, first, second }`), `active_pane_index`, and `zoomed: bool`. Each `PersistedPane` stores either `File { path, line, col }` or `Terminal { kind: "terminal" | "agent", cwd, title }` (restored lazily or as clean shell/placeholder if exited, never auto-running arbitrary destructive commands without user config).
- Skipped when launched in `single_file_launch` mode (`vix <single_file>`).

---

## 3. Delivery Plan Across 3 Focused PRs

1. **PR 1 (`feat/v070-task-tabs-engine` — `crates/vix-core`):**
   - `TabId`, `WorkspaceTab`, `TabSummary`, `Pane.alternate_doc`.
   - `SplitNode::resize_pane`, `SplitNode::equalize`, `SplitNode::set_divider_at`.
   - `AppState` multi-tab engine, Block Zoom (`effective_pane_rects`, `effective_dividers`), `ClosePane` tab-closing fallback, tab-scoped `CloseOtherPanes` / `OpenHelp` / `ShowPerf`, cross-tab `focus_pane` + `jump_to_session`, and per-Block `AlternateBuffer`.
   - Ex commands (`:tabnew`, `:tabe`, `:tabedit`, `:tabterm`, `:tabagent`, `:tabc[!]`, `:tabclose[!]`, `:tabo[!]`, `:tabonly[!]`, `:tabn`, `:tabnext`, `:tabp`, `:tabprev`, `:tabprevious`, `:tabr`, `:tabrename`, `:b#`) and Normal-mode bindings (`<leader>c`, `<leader>T`, `<leader>z`, `<leader>b`, `]t`/`[t`, `]b`/`[b`, `Ctrl+w z/T/>/</+/-/=`, `Ctrl+^`/`Ctrl+6`).
2. **PR 2 (`feat/v070-tui-chrome-and-file-mode` — `crates/vix-tui`, `crates/vix-core/src/key.rs`, `crates/vix`):**
   - Switch `render_tabline` to render `TabSummary` pills (`+N` split badge, `⤢` zoom badge, dirty `•`, urgent `!`, `<Space>1..9` jump badges) and switch `<leader>1..9`, `<leader>h`/`<leader>l`, `gt`/`gT` to `SelectTabByIndex` / `PrevTab` / `NextTab` in lockstep.
   - Synchronize `layout.rs`, `render.rs`, `terminal.rs::sync_viewport`, and `lib.rs::route_mouse_event` on `effective_pane_rects` / `effective_dividers`.
   - Add `▎` accent bar on the focused split Block header (`⤢ zoomed · spc z` badge when zoomed), mouse click on top Task Tabs, mouse drag-to-resize on split dividers, legacy `0x1E` (`Ctrl+^`) input normalization, and `vix <single_file>` Pure Editor mode.
3. **PR 3 (`feat/v070-layout-persistence` — `crates/vix-core`, `crates/vix`, docs):**
   - Per-workspace `layouts/<ws_id>.json` atomic save/restore across startup and `WorkspaceHub` switches.
   - Update `:help`, `README.md`, `man/vix.1`, `vixrc.example`, and `vix-mastery-guide.html` for `v0.7.0`.
