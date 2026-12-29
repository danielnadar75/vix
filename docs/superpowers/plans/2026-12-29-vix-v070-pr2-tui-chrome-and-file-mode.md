# `vix` v0.7.0 PR 2 — Task Tab TUI Chrome, Block Zoom/Resize Mouse & Pure Editor Mode Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Switch `vix-tui` Row 0 and top-bar jump keys (`<leader>1..9`, `<leader>h`/`l`, `gt`/`gT`) to Task Tabs (`TabSummary`), synchronize Block Zoom + `▎`/`⤢` split headers across `layout.rs`/`terminal.rs`/`render.rs`/`lib.rs`, add mouse tab clicking & split divider dragging, and enable zero-chrome `vix <single_file>` Pure Editor mode.

**Architecture:** `render_tabline` and a shared `compute_tabline_layout` helper render `AppState::visible_tab_summaries()` and power exact column hit-testing for Row 0 mouse clicks. `layout.rs`, `terminal.rs::sync_viewport`, `render.rs`, and `lib.rs` share `effective_pane_rects`, `effective_dividers`, and `should_show_pane_header` so zoomed and multi-split viewports never drift by a single cell. `Config.tabline_explicit` distinguishes default config from explicit user `tabline` settings so `vix <single_file>` starts with `tabline = false` until a second Task Tab is created.

**Tech Stack:** Rust 2024 edition (`vix-core`, `vix-tui`, `vix`), `ratatui 0.30`, `crossterm 0.29`, `unicode-width`.

**Spec:** `docs/superpowers/specs/2026-12-29-vix-v070-task-tabs-blocks-design.md`

## Global Constraints

- `crates/vix-core` MUST have ZERO TUI dependencies (`ratatui`/`crossterm`) and ZERO `println!`/`eprintln!`/`dbg!` in non-test code.
- `crates/vix-tui` MUST NEVER panic on tiny terminals (`0x0`, `width == 0`, `height <= 2`) or multi-byte/wide Unicode (CJK, ZWJ emoji, combining diacritics).
- Keep `layout.rs`, `render.rs`, `terminal.rs::sync_viewport`, and `lib.rs` mouse hit-testing 100% synchronized (`effective_pane_rects`, `effective_dividers`, and `should_show_pane_header`).
- Never add `#![allow(clippy::...)]` or `#[allow(clippy::...)]` to silence lints; zero `unsafe`.
- Keep `--no-default-features` compiling and passing with zero `tree-sitter` dependencies.
- Never mention third-party competitor or plugin names in code, comments, commit messages, or docs.
- All tests must use isolated temporary directories.

## Review Focus

1. **Viewport & mouse desynchronization when a split Block is zoomed (`is_active_pane_zoomed()`):** When a 2-pane Task Tab is zoomed, `effective_pane_rects` returns 1 full-workspace rect while `should_show_pane_header` MUST be `true` in `sync_viewport`, `render` (pane + cursor + hover), AND `route_mouse_event` so the 1-row `⤢ zoomed · spc z` header never shifts PTY/editor mouse coordinates off by 1 row. (Pinned in Task 2 & Task 3.)
2. **Overflow-scrolled tabline mouse hit-testing (`start_tab > 0`):** When many Task Tabs cause `render_tabline` to skip leading tabs and prepend `"… "`, clicking a visible pill on Row 0 must select that pill's actual 1-based `summary.index` — never off-by-`start_tab` or off-by-prefix-width. (Pinned in Task 2 & Task 3.)
3. **Mouse divider drag leaking into live PTYs:** Dragging a vertical `▏` divider or horizontal split header bar adjacent to a mouse-reporting live `TerminalSession` (`?1000h`/`?1006h`) must NEVER forward mouse drag/release packets into the child PTY. (Pinned in Task 3.)
4. **Explicit `set tabline` in `~/.vixrc` vs `vix <single_file>` default:** `vix note.txt` with default `Config` hides the tabline (`tabline == false`, `single_file_launch == true`), whereas `vix note.txt` when the user explicitly wrote `tabline = true` or `set tabline` in config preserves `tabline == true`; and pressing `<Space>c` / `:tabnew` in `vix note.txt` automatically reveals `tabline == true`. (Pinned in Task 1.)
5. **Tiny terminal geometry (`0x0`, `1x1`, `8x3`) with zoomed/multi-split tabs and divider drag:** Rendering, `sync_viewport`, tab clicks, and divider drags at `0x0` and `4x2` must never underflow or panic. (Pinned in Task 2 & Task 3.)

---

### Task 1: Lockstep Top-Bar Keybindings, Legacy `Ctrl+^` Input & `vix <single_file>` Pure Editor Mode (`key.rs`, `config.rs`, `input.rs`, `main.rs`)

**Files:**
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/config.rs`
- Modify: `crates/vix-core/src/app.rs` (only if any existing unit test dispatches `<leader>1..9`/`gt`/`<leader>h/l` expecting buffer switch)
- Modify: `crates/vix-tui/src/input.rs`
- Modify: `crates/vix/src/main.rs`

**Interfaces:**
- Consumes: `Command::{SelectTabByIndex, NextTab, PrevTab, AlternateBuffer}`, `AppState::single_file_launch`.
- Produces:
  - `KeyMapper` in `crates/vix-core/src/key.rs`:
    - `<leader>1..9` -> `Command::SelectTabByIndex(1..=9)`
    - `<leader>h` -> `Command::PrevTab`, `<leader>l` -> `Command::NextTab`
    - `gt` -> `Command::NextTab`, `{count}gt` -> `Command::SelectTabByIndex(count)`, `gT` -> `Command::PrevTab`
  - `Config.tabline_explicit: bool` in `crates/vix-core/src/config.rs` (`false` in `Config::default()`, `true` when `tabline` is explicitly present in TOML or vimrc-style `set tabline` / `set notabline` / `set tabline!`).
  - `map_crossterm_event_with_kitty` in `crates/vix-tui/src/input.rs`: maps `crossterm::event::KeyCode::Char('\x1e')` to `KeyCode::Char('^')` with `modifiers.ctrl = true`.
  - `build_startup_hub_in` in `crates/vix/src/main.rs`: when `file_args.len() == 1` and the resolved path is not a directory, sets `state.single_file_launch = true`, `state.sidebar = vix_core::SidebarKind::None`, `state.explorer.visible = false`, and if `!config.tabline_explicit` sets `state.tabline = false`.

- [ ] **Step 1: Write failing unit tests in `key.rs`, `config.rs`, `input.rs`, and `crates/vix/src/main.rs`**

1. Update/add keybinding assertions in `crates/vix-core/src/key.rs` (`<leader>1..9` -> `SelectTabByIndex`, `<leader>h`/`l` -> `PrevTab`/`NextTab`, `gt`/`{count}gt`/`gT` -> `NextTab`/`SelectTabByIndex`/`PrevTab`).
2. Add `config_tracks_explicit_tabline_in_toml_and_set_directives` in `crates/vix-core/src/config.rs` verifying `Config::default().tabline_explicit == false`, `tabline = true` / `tabline = false` in TOML sets `tabline_explicit == true`, and `set tabline` / `set notabline` sets `tabline_explicit == true`.
3. Add `legacy_ctrl_caret_0x1e_maps_to_ctrl_caret` in `crates/vix-tui/src/input.rs` verifying `CTKeyCode::Char('\x1e')` maps to `KeyEvent::new(KeyCode::Char('^'), Modifiers::CTRL)`.
4. Add `single_file_launch_hides_tabline_by_default_and_reveals_on_tabnew_while_dir_and_multi_file_keep_workbench_tabline` in `crates/vix/src/main.rs` verifying:
   - `build_startup_hub_in(&["a.rs"], ...)` with `Config::default()` -> `hub.active().single_file_launch == true`, `hub.active().tabline == false`, `hub.active().sidebar == SidebarKind::None`; dispatching `Command::TabNew { path: None }` flips `hub.active().tabline == true`.
   - `build_startup_hub_in(&["a.rs"], ...)` with `Config { tabline: true, tabline_explicit: true, .. }` -> `hub.active().tabline == true`.
   - `build_startup_hub_in(&[], ...)`, `build_startup_hub_in(&["."], ...)`, and `build_startup_hub_in(&["a.rs", "b.rs"], ...)` -> `single_file_launch == false`, `tabline == true`.

- [ ] **Step 2: Run targeted tests to verify RED failure**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core --lib config_tracks_explicit_tabline --locked`
Expected: FAIL (`tabline_explicit` field missing).

- [ ] **Step 3: Implement `key.rs`, `config.rs`, `input.rs`, and `main.rs` changes (and update any `vix-core` tests that sent `<leader>1..9` / `gt` / `<leader>h/l` for buffer switching)**

Check `crates/vix-core` tests (note `crates/vix-tui/src/render.rs:12089` will be updated in Task 2, so in Task 1 verify `cargo test -p vix-core --locked` and `cargo test -p vix --locked` and `cargo test -p vix-tui --lib input --locked`).

- [ ] **Step 4: Verify GREEN on `vix-core`, `vix`, and `vix-tui::input`**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core --locked && CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix --locked && CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-tui --lib input --locked`
Expected: PASS with zero warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core crates/vix-tui/src/input.rs crates/vix/src/main.rs
git commit -m "feat(vix-core,vix): bind <leader>1-9/h/l and gt/gT to Task Tabs and add single-file Pure Editor mode"
```

---

### Task 2: Task Tab Top Bar (`render_tabline`), Synchronized Zoom Layout & `▎` / `⤢` Block Header Chrome (`layout.rs`, `terminal.rs`, `render.rs`)

**Files:**
- Modify: `crates/vix-tui/src/layout.rs`
- Modify: `crates/vix-tui/src/terminal.rs`
- Modify: `crates/vix-tui/src/render.rs`
- Modify: `crates/vix-tui/src/lib.rs` (export `should_show_pane_header` and update `route_mouse_event` to use `effective_pane_rects` + `should_show_pane_header`)

**Interfaces:**
- Consumes: `AppState::{visible_tab_summaries, tab_summaries, effective_pane_rects, effective_dividers, is_active_pane_zoomed}`.
- Produces:
  - `layout::should_show_pane_header(state: &vix_core::AppState, effective_pane_count: usize) -> bool` (`effective_pane_count > 1 || state.is_active_pane_zoomed()`).
  - `render::TablineHitLayout { pub prefix_end_col: u16, pub pills: Vec<(u16, u16, usize)> }` and `pub(crate) fn compute_tabline_hit_layout(state: &vix_core::AppState, theme: &crate::Theme, tab_rect: ratatui::layout::Rect) -> TablineHitLayout` (shared with `render_tabline` so rendered spans and hit-test columns are 100% identical).
  - `render_tabline` rendering `TabSummary` pills (`+N` split count suffix when `pane_count > 1`, `⤢` / `[Z]` zoom suffix when `is_zoomed`, dirty `•` / `*` across all tab kinds when `is_dirty`, custom title preservation when `is_custom_title`, `<Space>1..9` jump markers).
  - Synchronized `effective_pane_rects` + `effective_dividers` + `should_show_pane_header` across `terminal.rs::sync_viewport`, `render.rs::render` (panes, dividers, hover), and `lib.rs::route_mouse_event`, plus `"⤢ zoomed · spc z"` (or `"[zoom] spc z"` in ascii) on zoomed split headers.

- [ ] **Step 1: Write failing `TestBackend` tests in `crates/vix-tui/src/render.rs` and `crates/vix-tui/src/terminal.rs`**

1. Update `test_render_tabline_opt_in_multi_buffer_and_truncation` and `render_tabline_shows_leader_jump_badges_only_while_leader_pending` to open multiple Task Tabs via `Command::TabNew` and assert `<Space>` + `'2'` jumps to Tab 2 (`beta.rs`).
2. Add `render_tabline_displays_task_tabs_split_counts_zoom_custom_titles_and_dirty_agent_splits`:
   - Tab 1: Agent `"claude"` + vertical split editing dirty `"lib.rs"` -> Row 0 pill shows `"claude"`, dirty `"•"`, and `"+1"` (and splits NEVER add a second top-bar tab!).
   - Tab 2: `:tabnew src/main.rs` + `:tabr review-pass` -> Row 0 pill shows `"review-pass"` verbatim.
   - Toggle zoom (`Command::ToggleZoomPane`) in Tab 1 -> Row 0 pill shows `"⤢"` (and `"[Z]"` in ascii), workspace shows ONLY 1 pane at full width (`no '▏' divider`), AND row 1 split header shows `"▎ "` + `"⤢ zoomed · spc z"`!
   - `sync_viewport` while zoomed resizes the zoomed pane's viewport to full workspace width and `height - 1` (accounting for the 1-row zoomed header), and never panics at `0x0` or `6x3`.

- [ ] **Step 2: Run targeted `vix-tui` tests to verify RED failure**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-tui render_tabline --locked`
Expected: FAIL.

- [ ] **Step 3: Implement `should_show_pane_header`, `compute_tabline_hit_layout`, `render_tabline`, and zoomed split header/viewport sync**

Ensure `render_tabline` and `compute_tabline_hit_layout` share a single internal builder (`build_tabline_render_plan`) so column offsets (`prefix_end_col`, `… ` overflow indicator when `start_tab > 0`, inter-pill 1-col spaces, and `(start_col, end_col, summary.index)` pill bounds clamped to `tab_rect`) cannot diverge.

- [ ] **Step 4: Run `vix-tui` test suite to verify GREEN**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-tui --locked`
Expected: PASS across all `vix-tui` tests with zero warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-tui/src/layout.rs crates/vix-tui/src/terminal.rs crates/vix-tui/src/render.rs crates/vix-tui/src/lib.rs
git commit -m "feat(vix-tui): render Task Tab pills, split/zoom badges, and synchronized Block Zoom layout"
```

---

### Task 3: Mouse Click on Top Task Tabs & Mouse Drag-to-Resize Split Dividers (`layout_tree.rs`, `lib.rs`)

**Files:**
- Modify: `crates/vix-core/src/layout_tree.rs`
- Modify: `crates/vix-core/src/lib.rs`
- Modify: `crates/vix-tui/src/lib.rs`

**Interfaces:**
- Consumes: `TablineHitLayout`, `compute_tabline_hit_layout`, `SplitNode`, `effective_pane_rects`.
- Produces:
  - `layout_tree::SplitDragHandle { pub path: Vec<bool>, pub axis: SplitAxis }` (re-exported from `vix_core`).
  - `SplitNode::hit_test_vertical_divider(&self, area: LayoutRect, col: u16, row: u16) -> Option<SplitDragHandle>` (matches 1-col `Vertical` divider at `(col, row)`).
  - `SplitNode::hit_test_horizontal_seam(&self, area: LayoutRect, col: u16, row: u16) -> Option<SplitDragHandle>` (matches `row == second_area.y` inside `area` for `Horizontal` splits when `area.height >= 2`).
  - `SplitNode::drag_split(&mut self, area: LayoutRect, handle: &SplitDragHandle, col: u16, row: u16) -> bool` (walks `handle.path` computing child `LayoutRect`s via `split_geometry` and updates the target `Split` node's `ratio` from `col` or `row`, clamped to `[0.1, 0.9]`).
  - `MouseDragState` in `crates/vix-tui/src/lib.rs` tracking active vertical divider drag and pending/active horizontal header drag, wired into the TUI event loop (`handle_hub_tui_input` / `run`) and tested via `route_mouse_event_with_drag`:
    - Left-click on `areas.tabline`: pill hit -> `Command::SelectTabByIndex(idx)` (plus mode focus sync); `[ws]` prefix hit (`col < prefix_end_col` when `prefix_end_col > tab_rect.x`) -> `handle_sidebar_tab_click(state, SidebarKind::Workspaces)`.
    - Left-down on Vertical `▏` divider -> begins active drag immediately (never forwarding to PTY); `Drag(Left)` calls `state.layout.drag_split(...)` + `sync_viewport(state, terminal_area)`; `Up(Left)` ends drag.
    - Left-down on a Horizontal split's bottom-pane 1-row header -> focuses that pane as before AND arms pending horizontal drag; if followed by `Drag(Left)` to a different `row`, resizes the Horizontal split via `drag_split` + `sync_viewport` without forwarding to any PTY; `Up(Left)` clears drag state.

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/layout_tree.rs` and `crates/vix-tui/src/lib.rs`**

1. `split_drag_handle_vertical_and_horizontal_hit_and_drag_clamp` in `layout_tree.rs`:
   - Nested vertical + horizontal tree: `hit_test_vertical_divider` and `hit_test_horizontal_seam` return exact `SplitDragHandle` paths, `drag_split` updates only the targeted split ratio clamped `[0.1, 0.9]`, and `0x0` / `2x1` areas never panic.
2. `mouse_clicks_top_task_tabs_including_overflow_and_ws_prefix` in `crates/vix-tui/src/lib.rs`:
   - 3 Task Tabs (including a live `TerminalSession` in Tab 2): clicking Tab 2 pill switches `active_tab_index() == 2` and enters `Mode::Terminal`; clicking `[ws]` prefix toggles Workspaces sidebar; with 10 Task Tabs on narrow 50-col terminal (`start_tab > 0`), clicking a visible right-side tab pill selects the exact visible tab index!
3. `mouse_drags_vertical_divider_and_horizontal_header_without_pty_leak` in `crates/vix-tui/src/lib.rs`:
   - 2 mouse-enabled (`?1000h?1006h`) live `TerminalSession` splits side-by-side: `Down(Left)` on `▏` divider col `40`, `Drag(Left)` to col `55`, `Up(Left)` widens left pane to ~`55` cols, updates `sync_viewport` PTY cols, and leaves `drain_captured_pty_writes()` completely empty on both PTYs!
   - Horizontal top/bottom split: simple `Down(Left)` + `Up(Left)` on bottom pane's header focuses bottom pane with unchanged `0.5` ratio; `Down(Left)` + `Drag(Left)` upward by 4 rows resizes bottom pane taller!

- [ ] **Step 2: Run targeted tests to verify RED failure**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core --lib split_drag_handle --locked`
Expected: FAIL (`SplitDragHandle` not defined).

- [ ] **Step 3: Implement `SplitDragHandle`, `drag_split`, tabline click routing, and `MouseDragState` divider dragging**

Ensure `handle_hub_tui_input` (and single-state `run` loop if any) holds `&mut MouseDragState` across events, clears `MouseDragState` on workspace switch or modal open, and calls `sync_viewport` whenever `drag_split` mutates `state.layout` (plus `state.sync_active_tab_snapshot()` or a public `state.drag_active_tab_split(...)` helper on `AppState` so `self.tabs[self.active_tab].layout` stays synced!).

- [ ] **Step 4: Run all 6 workspace verification gates to verify GREEN**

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
git add crates/vix-core/src/layout_tree.rs crates/vix-core/src/app.rs crates/vix-core/src/lib.rs crates/vix-tui/src/lib.rs
git commit -m "feat(vix-tui): add mouse click on Task Tabs and drag-to-resize on split dividers"
```
