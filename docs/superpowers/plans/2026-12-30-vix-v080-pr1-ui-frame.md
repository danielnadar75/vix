# `vix` v0.8.0 PR 1 — Unified `vix-core` Geometry, Viewport-Scoped `UiFrame` & Stateless `vix-tui` Renderer Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Unify layout geometry and mouse hit-testing inside `vix-core`, introduce the `serde`-serializable viewport-scoped `UiFrame` + per-pane `UiFrameDelta` protocol, and refactor `vix-tui` into a pure stateless `&UiFrame` renderer with 100% visual parity across all existing tests.

**Architecture:** Pure rectangle layout math (`ui_layout.rs`) and viewport-sliced semantic UI snapshots (`ui_frame.rs`) live in `vix-core` with zero TUI dependencies. `DaemonFrameEncoder` and `ClientFrameCache` compress unchanged split panes to ~16-byte `PaneSlotDelta::Unchanged` tokens over JSON, while `vix-tui::render_ui_frame` renders `&UiFrame` identically whether produced in-process or deserialized over a socket.

**Tech Stack:** Rust 2024 edition (`vix-core`, `vix-tui`, `vix`), `serde` + `serde_json`, `unicode-width`, `ratatui` (`vix-tui` only).

**Spec:** `docs/superpowers/specs/2026-12-30-vix-v080-vixd-local-daemon-design.md`

## Global Constraints

- `crates/vix-core` MUST have ZERO TUI dependencies (`ratatui` or `crossterm` must never appear in `crates/vix-core/Cargo.toml`) and ZERO `println!`, `eprintln!`, or `dbg!` in non-test code.
- Never add `#![allow(clippy::...)]` or `#[allow(clippy::...)]` to silence lints; zero `unsafe`.
- Keep `--no-default-features` compiling and passing with zero `tree-sitter` dependencies (`cargo tree -p vix --no-default-features --locked` must never contain `tree-sitter`).
- `crates/vix-tui` MUST never panic on tiny/zero-sized terminals (`0x0`, `width == 0`, `height <= 2`) or multi-byte/wide Unicode (CJK, ZWJ emoji, combining diacritics).
- Never mention third-party competitor or file-tree plugin names anywhere in code, comments, commit messages, or docs.
- Never mutate `~/.vixrc` or `~/.local/state/vix` in tests — always use isolated temporary directories; use portable `cargo` commands.

## Review Focus

1. **Viewport-only payload bound on huge buffers/scrollbacks:** Building `UiFrame` (and serializing `UiFrameDelta` to JSON) on a 10,000-line file buffer or 5,000-line terminal scrollback in an `80x24` viewport must slice strictly to the visible viewport rows (~20–25 lines, `< 32 KiB` JSON) rather than serializing the full `Rope` or full scrollback history. (Pinned in Task 2.)
2. **Stale `PaneSlotDelta::Unchanged` across cursor/selection/diagnostic/zoom/resize changes:** An editor or terminal pane's `rev` / cache key in `DaemonFrameEncoder` must change whenever *any* visible aspect of that pane changes (buffer edits, cursor movement, visual selection, search query/match, LSP diagnostics, soft-wrap/relative-number toggle, preview highlight line, zoom state, active focus, or `LayoutRect`), while genuinely untouched sibling panes emit `PaneSlotDelta::Unchanged`. (Pinned in Task 2.)
3. **Corrupt / out-of-sync `ClientFrameCache` recovery:** If `ClientFrameCache::apply_delta` receives `PaneSlotDelta::Unchanged { pane_id, rev }` for a `pane_id` not present in its cached frame (or with a mismatched `rev`), it must return `Err(...)` cleanly rather than panicking or silently rendering stale pane content. (Pinned in Task 2.)
4. **Wide CJK / ZWJ emoji truncation & Row 0 pill hit-box parity in `vix-core`:** Moving `compute_tabline_hit_layout` and mouse routing into `vix-core::ui_layout` must preserve exact wide-character clipped pill bounds (e.g., 4-col `"界"` rendering `"  …"` in `[0, 3)`) and clear `key_mapper` pending operators on Row 0 tab clicks. (Pinned in Task 1.)
5. **Cell-for-cell & hardware-cursor parity over JSON wire round-trip:** Rendering `AppState` / `WorkspaceHub` directly via `render_hub` vs. encoding `UiFrameDelta` -> `serde_json` bytes -> `ClientFrameCache::apply_delta` -> `render_ui_frame` must produce identical `ratatui::buffer::Buffer` cells and identical cursor coordinates across splits, sidebars, terminal Copy Mode comment strips, hover popups, and modals, including `0x0` / `4x2` tiny terminals. (Pinned in Task 3.)

---

### Task 1: Unified `vix-core` Layout Geometry, Icons, `sync_viewport_area` & Mouse Routing (`ui_layout.rs`)

**Files:**
- Create: `crates/vix-core/src/ui_layout.rs`
- Modify: `crates/vix-core/src/lib.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/workspace_hub.rs`
- Modify: `crates/vix-tui/src/icons.rs`
- Modify: `crates/vix-tui/src/layout.rs`
- Modify: `crates/vix-tui/src/terminal.rs`
- Modify: `crates/vix-tui/src/lib.rs`
- Modify: `crates/vix-tui/src/render.rs`

**Interfaces:**
- Consumes: `LayoutRect`, `SplitAxis`, `SplitDragHandle`, `SidebarKind`, `AppState`, `WorkspaceHub`, `MouseEvent`, `MouseKind`, `MouseButton`.
- Produces (in `vix_core::ui_layout`, re-exported from `vix_core`):
  - `WorkspaceAreasRect { pub tabline: Option<LayoutRect>, pub explorer: Option<LayoutRect>, pub workspace: LayoutRect, pub status: LayoutRect, pub command: LayoutRect }`
  - `SidebarLayoutRect { pub full: LayoutRect, pub tabs_row: Option<LayoutRect>, pub filter_row: Option<LayoutRect>, pub body: LayoutRect, pub footer_row: Option<LayoutRect>, pub divider: Option<LayoutRect> }`
  - `PaneInnerLayoutRect { pub pane: LayoutRect, pub header: Option<LayoutRect>, pub content: LayoutRect, pub gutter: LayoutRect, pub text: LayoutRect, pub gutter_digits: usize }`
  - `PaneLayoutRect { pub pane: LayoutRect, pub gutter: LayoutRect, pub text: LayoutRect, pub status: LayoutRect, pub command: LayoutRect, pub gutter_digits: usize }`
  - `SIDEBAR_TAB_LEADING`, `SIDEBAR_TAB_SEP`, `SIDEBAR_TABS`
  - `compute_workspace_areas_full_rect(area: LayoutRect, explorer_visible: bool, tabline_visible: bool) -> WorkspaceAreasRect`
  - `compute_sidebar_layout_rect(exp_rect: LayoutRect, transparent_bg: bool) -> SidebarLayoutRect`
  - `compute_pane_layout_with_header_rect(pane_rect: LayoutRect, line_count: usize, show_header: bool) -> PaneInnerLayoutRect`
  - `sidebar_tab_at_col_rect(tabs_row: LayoutRect, col: u16) -> Option<SidebarKind>`
  - `should_show_pane_header(state: &AppState, effective_pane_count: usize) -> bool`
  - `IconColorRole` enum (`NormalAccent`, `GutterFg`, `SyntaxNumber`, `SyntaxOperator`, `SyntaxFunction`, `SyntaxType`, `InsertAccent`, `CommandAccent`, `SyntaxKeyword`, `SyntaxString`, `SyntaxConstant`, `SyntaxPunctuation`) + `resolve_entry_icon(is_dir: bool, expanded: bool, name: &str, icon_style: &str) -> (&'static str, IconColorRole)`
  - `TablineHitLayout { pub prefix_end_col: u16, pub pills: Vec<(u16, u16, usize)> }` + `compute_tabline_hit_layout_rect(state: &AppState, tab_rect: LayoutRect) -> TablineHitLayout`
  - `MouseDragState` (moved to `vix_core::ui_layout` and re-exported by `vix_tui`)
  - `AppState::sync_viewport_area(&mut self, terminal_area: LayoutRect)` and `WorkspaceHub::sync_viewport_area(&mut self, terminal_area: LayoutRect)`
  - `AppState::route_mouse_event(&mut self, m: MouseEvent, terminal_area: LayoutRect, drag: &mut MouseDragState) -> bool` and `WorkspaceHub::route_mouse_event(&mut self, m: MouseEvent, terminal_area: LayoutRect, drag: &mut MouseDragState) -> bool`

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/ui_layout.rs`**

Add unit tests in `crates/vix-core/src/ui_layout.rs` verifying:
1. `workspace_sidebar_and_pane_rect_math_handles_normal_transparent_and_tiny_sizes` (`0x0`, `1x1`, `16x24`, `80x3`, `100x24` opaque & transparent, `u16::MAX` y-saturation).
2. `sync_viewport_area_and_mouse_routing_work_purely_in_vix_core`:
   - `AppState::sync_viewport_area(LayoutRect { x: 0, y: 0, width: 100, height: 24 })` updates `viewport.width`/`height`, terminal PTY sizes, and hover `max_scroll` identically to `vix-tui::sync_viewport`.
   - Clicking Row 0 Task Tab pills clears pending `d` operator before switching tabs (`d` -> click tab 2 -> `w` moves cursor without deleting); 4-column CJK `"界"` tab clips `TablineHitLayout` pill bounds to `vec![(0, 3, 1)]`; vertical divider & horizontal header mouse drag resize splits cleanly.

- [ ] **Step 2: Run targeted test to verify RED failure**

Run: `cargo test -p vix-core ui_layout --locked`
Expected: FAIL (`ui_layout` module not found).

- [ ] **Step 3: Implement `crates/vix-core/src/ui_layout.rs` and delegate `vix-tui` wrappers**

- Implement all pure `LayoutRect` layout functions, `resolve_entry_icon`, `compute_tabline_hit_layout_rect` (sharing display-cluster truncation math in `vix-core` so wide CJK/ZWJ clipping matches `render.rs` 100%), `AppState::sync_viewport_area`, and `AppState::route_mouse_event` / `WorkspaceHub::route_mouse_event`.
- Update `crates/vix-tui/src/icons.rs`, `crates/vix-tui/src/layout.rs`, `crates/vix-tui/src/terminal.rs::sync_viewport`, `crates/vix-tui/src/lib.rs::route_mouse_event_with_drag`, and `crates/vix-tui/src/render.rs::compute_tabline_hit_layout` to delegate to `vix_core::ui_layout` without breaking any existing public `vix-tui` signature.

- [ ] **Step 4: Run `vix-core` and `vix-tui` tests + clippy to verify GREEN**

Run: `cargo test -p vix-core --locked && cargo test -p vix-tui --locked && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: PASS with 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core crates/vix-tui
git commit -m "refactor(vix-core,vix-tui): unify LayoutRect geometry, viewport sync, and mouse routing in vix-core"
```

---

### Task 2: Viewport-Scoped Semantic `UiFrame`, `UiFrameDelta` & `ClientFrameCache` (`crates/vix-core/src/ui_frame.rs`)

**Files:**
- Create: `crates/vix-core/src/ui_frame.rs`
- Modify: `crates/vix-core/src/lib.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/workspace_hub.rs`

**Interfaces:**
- Consumes: Task 1 `vix_core::ui_layout::*`, `VisualRow`, `StyledSegment`, `TermSnapshot`, `TerminalCommentAnchor`, `TabSummary`, `AgentInboxEntry`, `WorkspaceSidebarEntry`, `GlobalAttentionToast`, `HoverPopupState`.
- Produces (in `vix_core::ui_frame`, re-exported from `vix_core`, all deriving `Debug, Clone, PartialEq, Serialize, Deserialize`):
  - `CursorShape { SteadyBlock, SteadyBar }` and `ScreenCursor { pub x: u16, pub y: u16, pub shape: CursorShape }`
  - `UiFrame` (complete viewport-scoped snapshot of Chrome, Tabline, Sidebar, WorkspaceBody (`GitDiff` | `Panes`), StatusBar, CommandBar, Overlays/Modals, and `cursor_shape: CursorShape`)
  - `PaneFrame { pub pane_id: PaneId, pub rect: LayoutRect, pub is_active: bool, pub is_zoomed: bool, pub is_preview: bool, pub rev: u64, pub content: PaneContentFrame }`
  - `PaneSlotDelta { Full(Box<PaneFrame>), Unchanged { pane_id: PaneId, rev: u64 } }`
  - `UiFrameDelta` (same top-level fields as `UiFrame`, except `Panes` carries `Vec<PaneSlotDelta>`)
  - `DaemonFrameEncoder::new() -> Self`, `DaemonFrameEncoder::reset(&mut self)`, `DaemonFrameEncoder::encode_delta(&mut self, frame: UiFrame) -> UiFrameDelta`
  - `ClientFrameCache::new() -> Self`, `ClientFrameCache::current(&self) -> Option<&UiFrame>`, `ClientFrameCache::apply_delta(&mut self, delta: UiFrameDelta) -> Result<&UiFrame, String>`
  - `AppState::build_ui_frame(&self, terminal_area: LayoutRect) -> UiFrame`
  - `WorkspaceHub::build_ui_frame(&self, terminal_area: LayoutRect) -> UiFrame`

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/ui_frame.rs`**

Add unit tests covering:
1. `ui_frame_is_strictly_viewport_scoped_on_10k_line_buffer_and_scrollback`:
   - Create a 10,000-line Rust buffer and a 3,000-line headless terminal scrollback in a vertical split, sync viewport to `100x24`, build `UiFrame`, and serialize to JSON -> assert editor `visual_rows.len() <= 24`, terminal `snapshot.cells.len() <= 24`, and total serialized JSON size `< 32_768` bytes!
2. `daemon_encoder_and_client_cache_emit_unchanged_for_idle_splits_and_update_on_any_pane_change`:
   - Split Tab 1 into Left (Agent terminal) + Right (Editor file).
   - Frame 1: both slots are `PaneSlotDelta::Full`, `ClientFrameCache::apply_delta` reconstructs `frame1` identically.
   - Frame 2 (move cursor `j` in Right editor pane while Left agent is untouched): Left slot is `PaneSlotDelta::Unchanged` (`serde_json::to_string` of Left slot `< 64` bytes!), Right slot is `PaneSlotDelta::Full`, and `ClientFrameCache::apply_delta` equals `hub.build_ui_frame(...)`!
   - Frame 3 (toggle Visual mode, search highlight, diagnostic update, `relative_number`, or `ToggleZoomPane`): `rev` increments so changed pane emits `Full` and `ClientFrameCache` matches `build_ui_frame` at every step.
3. `client_frame_cache_rejects_unknown_or_mismatched_unchanged_pane_cleanly`:
   - Passing a `UiFrameDelta` containing `PaneSlotDelta::Unchanged { pane_id: PaneId(99), rev: 1 }` to a fresh `ClientFrameCache` (or with mismatched `rev`) returns `Err(...)` without panicking.

- [ ] **Step 2: Run targeted test to verify RED failure**

Run: `cargo test -p vix-core ui_frame --locked`
Expected: FAIL (`ui_frame` module not found).

- [ ] **Step 3: Implement `crates/vix-core/src/ui_frame.rs` (`UiFrame`, `UiFrameDelta`, `DaemonFrameEncoder`, `ClientFrameCache`, and `build_ui_frame`)**

- Ensure every collection in `UiFrame` is viewport-bounded:
  - Editor panes: only `render_pane_visual_rows` for `(inner.text.width, inner.text.height)`, visible `line_severities`, visible `bracket_targets`, and `welcome` (`<= 5` recent workspaces).
  - Terminal panes: `session.snapshot()` (`cols x rows`) + `session.visible_comments_for_snapshot()`.
  - Continuous Git Diff: only visible diff rows starting from computed `start` covering `viewport_h` screen rows (with pre-resolved file/hunk/line/comment data so `vix-tui` never needs full `git.diff_files` or `git.diff_rows`!).
  - Sidebars (`Files`, `Git`, `Agents`, `Workspaces`): only visible slice `[scroll..end]` for `inner_rect.height`!
  - Modals (`Picker`, `GlobalSearch`, `LspPicker`): only visible list rows + visible preview lines for `area`!
- Compute a deterministic 64-bit FNV-1a / SipHash `rev` for each `PaneFrame` over all fields inside `PaneFrame` (or hash its serialized/structural content!) so **it is mathematically impossible for a changed `PaneFrame` to keep a stale `rev`!** *(Hashing the `PaneFrame` content or comparing `&PaneFrame` in `DaemonFrameEncoder`'s per-client `last_panes: HashMap<PaneId, (u64, PaneFrame)>` guarantees 0% false-unchanged bugs even if a new field is added later!)*

- [ ] **Step 4: Run `vix-core` tests (with and without default features) + clippy to verify GREEN**

Run: `cargo test -p vix-core --locked && cargo test -p vix-core --no-default-features --locked && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: PASS with 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core
git commit -m "feat(vix-core): add viewport-scoped UiFrame, UiFrameDelta encoder, and ClientFrameCache"
```

---

### Task 3: Stateless `vix-tui::render_ui_frame` Refactor & JSON Wire Parity Suite

**Files:**
- Modify: `crates/vix-tui/src/render.rs`
- Modify: `crates/vix-tui/src/terminal.rs`
- Modify: `crates/vix-tui/src/lib.rs`
- Modify: `crates/vix-core/src/ui_frame.rs` (only if minor sub-frame field adjustments are needed during renderer wiring)

**Interfaces:**
- Consumes: Task 1 `vix_core::ui_layout::*` and Task 2 `vix_core::ui_frame::{UiFrame, UiFrameDelta, DaemonFrameEncoder, ClientFrameCache, CursorShape}`.
- Produces:
  - `pub fn render_ui_frame(frame: &mut Frame<'_>, ui: &vix_core::UiFrame, theme: &Theme)` in `crates/vix-tui/src/render.rs` (re-exported from `vix_tui`).
  - `pub fn cursor_style_for_ui_frame(ui: &vix_core::UiFrame) -> crossterm::cursor::SetCursorStyle` in `crates/vix-tui/src/terminal.rs`.
  - Existing `pub fn render(frame: &mut Frame<'_>, state: &AppState, theme: &Theme)` and `pub fn render_hub(frame: &mut Frame<'_>, hub: &WorkspaceHub, theme: &Theme)` preserved as thin 3-line wrappers calling `build_ui_frame` -> `render_ui_frame`.

- [ ] **Step 1: Write failing unit tests in `crates/vix-tui/src/render.rs`**

Add unit tests verifying:
1. `render_ui_frame_json_delta_wire_round_trip_matches_in_process_render_cell_for_cell`:
   - Exercise a multi-state sequence through `DaemonFrameEncoder` -> `serde_json::to_vec` -> `serde_json::from_slice` -> `ClientFrameCache::apply_delta` -> `render_ui_frame` and assert **exact cell-by-cell (`symbol()`, `fg`, `bg`, `modifier`) and cursor position equality** against `render_hub`:
     - Step A: Empty startup Welcome dashboard with recent workspaces.
     - Step B: Vertical split of dirty Rust file (with CJK `"界"`, ZWJ `"👨‍👩‍👧‍👦"`, visual selection, search match, matching brackets `{}`, and diagnostic gutter) + Agent terminal in Vi Copy Mode with inline comment strip & zoomed toggle.
     - Step C: Docked Sidebar (`Workspaces`, `Files` with `[cut]` badge + active `/` filter bar, `Git` Continuous Diff with inline review comment, `Agents` Global Inbox) + Global Attention Toast.
     - Step D: Active modals (`Picker`, `GlobalSearch`, `HoverPopup`, and `NewWorktree` floating prompt) + tiny terminal sizes (`0x0`, `4x2`, `12x5`).

- [ ] **Step 2: Run targeted test to verify RED failure**

Run: `cargo test -p vix-tui render_ui_frame_json_delta_wire_round_trip --locked`
Expected: FAIL (`render_ui_frame` not defined).

- [ ] **Step 3: Refactor `crates/vix-tui/src/render.rs`, `terminal.rs`, and `lib.rs` to render `&UiFrame` statelessly**

- Convert all internal `render_*` functions in `crates/vix-tui/src/render.rs` to read solely from `&UiFrame` (and its sub-frames) with zero `&AppState` / `&WorkspaceHub` reads inside `render_ui_frame`.
- Keep `pub fn render` and `pub fn render_hub` building `UiFrame` for `frame.area()` and delegating to `render_ui_frame`, and update `run_with_log` / `run_hub_with_log` in `crates/vix-tui/src/lib.rs` to use `build_ui_frame` + `cursor_style_for_ui_frame` + `render_ui_frame`.

- [ ] **Step 4: Run all 7 workspace verification gates to verify GREEN**

Run:
```bash
cargo fmt --all -- --check && \
cargo clippy --workspace --all-targets --locked -- -D warnings && \
cargo test --workspace --locked && \
cargo test -p vix-core --no-default-features --locked && \
cargo test -p vix-tui --no-default-features --locked && \
cargo test -p vix --no-default-features --locked && \
! cargo tree -p vix --no-default-features --locked | grep -q tree-sitter
```
Expected: ALL 7 commands exit 0 with zero warnings and 100% of existing + new tests passing.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-tui crates/vix-core
git commit -m "refactor(vix-tui): switch TUI renderer to stateless viewport-scoped UiFrame"
```
