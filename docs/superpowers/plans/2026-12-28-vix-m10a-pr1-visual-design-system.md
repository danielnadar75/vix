# Vix Milestone 10a (PR 1) — OpenCode + Zed Visual Design System Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Transform `vix`'s TUI from 4-sided wireframe boxes on `Color::Reset` into a calm, borderless, layered OpenCode + Zed surface system across 6 built-in themes (including a new `opencode` palette and *Vix Obsidian* default) with pipe-free gutters, 1-cell split hairlines, dimmed-backdrop borderless modals, and 100% synchronized viewport/mouse geometry.

**Architecture:** `vix-core` gains the `"opencode"` theme identifier, `tabline = true` default, `transparent_bg: bool` runtime/config setting, and 1-column vertical split divider geometry on `SplitNode`. `vix-tui` extends `Theme` with 12 semantic surface/text/border tokens, centralizes all borderless sidebar and pane rectangle math in `crates/vix-tui/src/layout.rs` (`compute_sidebar_layout`, `compute_pane_layout_with_header`) consumed identically by `render.rs`, `terminal.rs::sync_viewport`, and `lib.rs::route_mouse_event`, and upgrades every docked surface, statusbar, toast, welcome screen, and modal to OpenCode + Zed visual restraint.

**Tech Stack:** Rust 2024, `ratatui 0.30`, `crossterm 0.29`, `unicode-width 0.2`, `toml 1.2` (zero new external crate dependencies).

**Spec:** `docs/superpowers/specs/2026-12-28-vix-milestone-10a-workspaces-ui-design.md` (§1–§5, §7 PR 1)

## Global Constraints

- `crates/vix-core` MUST have ZERO TUI dependencies (`ratatui`/`crossterm` forbidden) and ZERO `println!`, `eprintln!`, or `dbg!` in non-test code.
- `--no-default-features` MUST compile and pass tests across all 3 crates with zero `tree-sitter` dependencies (`cargo tree -p vix --no-default-features --locked` must contain zero `tree-sitter` lines).
- Never add `#![allow(clippy::...)]` to silence lints; zero `unsafe` blocks.
- Never mutate real `~/.vixrc` or host git config in tests — always use isolated temporary directories/paths.
- Never mention third-party competitor product names anywhere in code, comments, docs, or commit messages.
- `crates/vix-tui` MUST never panic on narrow/tiny terminals (`0x0`, `width == 0`, `height <= 2`, `1x1`, `4x2`) or multi-byte/wide Unicode (CJK, ZWJ emoji, combining diacritics).
- `layout.rs` (`compute_workspace_areas_full`, `compute_sidebar_layout`, `compute_pane_layout_with_header`) is the **sole** geometry authority — hardcoded `.saturating_sub(2)` border offsets in `terminal.rs` or `lib.rs` are forbidden.
- PR 1 keeps the sidebar switcher at 3 live tabs (`files`, `git`, `inbox`) so zero dead tabs exist before `SidebarKind::Workspaces` lands in PR 3.

## Review Focus

1. **Tiny terminal dimensions (`0x0`, `1x1`, `19x3`, `20x2`) with `tabline = true`, `transparent_bg = true`, splits, and modals open:** `compute_sidebar_layout`, `compute_pane_layout_with_header`, `SplitNode::compute_dividers`, `dim_backdrop`, and borderless modals must clamp cleanly without underflow or slice/rect out-of-bounds panics (pinned in Tasks 1, 3, 4, 5).
2. **Mouse hit-testing & PTY resize drift after removing 4-sided `Block` borders:** In a single unsplit terminal pane (`show_header = false`), `(col=0, row=content_y)` maps to 1-based `(1, 1)` and PTY size equals `(workspace.width, workspace.height)`; in a 2-way vertical split (`show_header = true`), row `content_y` is the 1-row split header (clicking it focuses that pane without forwarding a click into the PTY!) and row `content_y + 1` maps to PTY row `1` (pinned in Task 3).
3. **Light theme (`catppuccin-latte`) legibility on dark host terminals:** Unstyled spans previously inherited `Color::Reset` (white text on white/light background or dark terminal bleed). Filling `areas.workspace` with `(theme.bg_base, theme.fg_primary)` and testing WCAG AA contrast (`>= 4.5:1`) across all 6 themes prevents invisible text (pinned in Tasks 2, 4).
4. **Transparent background mode (`transparent_bg = true`):** `bg_crust`, `bg_mantle`, and `bg_base` become `Color::Reset`, `dim_backdrop` must NOT paint opaque `Color::Reset` over cells in a way that erases `Modifier::DIM`, and `compute_sidebar_layout` reserves 1 column on the right of `exp_rect` for a `▏` `border_subtle` separator so the sidebar doesn't bleed into code (pinned in Tasks 2, 3, 4, 5).
5. **Multi-byte / wide CJK & ZWJ truncation inside borderless modals and quiet split headers:** Truncating paths, queries, or two-tone footer hints on narrow panes (`width = 12..25`) must never slice mid-UTF-8 codepoint or exceed `Rect::width` (pinned in Tasks 4, 5).

---

### Task 1: `Config` (`opencode` Theme, `tabline = true`, `transparent_bg`) & `SplitNode` Vertical Split Dividers (`vix-core`)

**Files:**
- Modify: `crates/vix-core/src/config.rs`
- Modify: `crates/vix-core/src/layout_tree.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/prompt.rs`

**Interfaces:**
- Consumes: Existing `Config`, `AppState`, `SplitNode`, `LayoutRect`, `SplitAxis`
- Produces:
  - `pub const VALID_THEMES: &[&str]` containing `"default"`, `"opencode"`, `"catppuccin-mocha"`, `"catppuccin-latte"`, `"tokyo-night"`, `"gruvbox"`
  - `Config.tabline: bool` defaulting to `true`
  - `Config.transparent_bg: bool` defaulting to `false` (parsed from TOML `transparent_bg = true|false`)
  - `AppState.transparent_bg: bool` synced from `Config` at startup/`:reload`, toggleable via `:set transparent_bg`, `:set notransparent_bg`, `:set transparent_bg!` (completed in `prompt.rs`)
  - `SplitNode::compute_dividers(&self, area: LayoutRect) -> Vec<(SplitAxis, LayoutRect)>`: for `SplitAxis::Vertical` when `area.width >= 3`, `collect_rects` reserves 1 column (`avail = area.width - 1`, `first_w = ((avail as f32 * ratio).round() as u16).clamp(1, avail - 1)`, `divider = LayoutRect { x: area.x + first_w, y: area.y, width: 1, height: area.height }`, `second.x = area.x + first_w + 1`, `second.width = avail - first_w`); when `area.width < 3`, no divider column is reserved so tiny panes never panic; `SplitAxis::Horizontal` reserves `0` divider rows.

- [ ] **Step 1: Write failing tests in `config.rs`, `layout_tree.rs`, and `app.rs`**

Add unit tests:
1. `config::tests::opencode_theme_and_transparent_bg_and_default_tabline`: asserts `Config::default().tabline == true`, `Config::default().transparent_bg == false`, `is_valid_theme("opencode")`, `Config::parse("theme = \"opencode\"\ntransparent_bg = true\ntabline = false\n")` succeeds with expected fields, and non-boolean `transparent_bg = "yes"` returns `Err(ConfigError::Parse(_))`.
2. `layout_tree::tests::vertical_split_reserves_one_col_divider_and_clamps_tiny_widths`: splits `PaneId(1)` vertically with `PaneId(2)` in `LayoutRect { x: 0, y: 1, width: 81, height: 20 }` → `first` is `width: 40 (x=0)`, `second` is `width: 40 (x=41)`, `compute_dividers` returns `vec![(SplitAxis::Vertical, LayoutRect { x: 40, y: 1, width: 1, height: 20 })]`; also tests `width = 0, 1, 2` (0 dividers, total widths == `area.width`) and nested vertical+horizontal splits (`Horizontal` emits 0 dividers).
3. `app::tests::set_transparent_bg_ex_commands_and_reload`: tests `:set transparent_bg`, `:set notransparent_bg`, `:set transparent_bg!` on `AppState`.

- [ ] **Step 2: Run focused tests to verify RED**

Run: `export PATH="/home/user/.cargo/bin:$PATH" && cargo test -p vix-core opencode_theme_and_transparent_bg --locked && cargo test -p vix-core vertical_split_reserves_one_col_divider --locked && cargo test -p vix-core set_transparent_bg_ex_commands --locked`
Expected: FAIL (missing `transparent_bg` field / `compute_dividers` method).

- [ ] **Step 3: Implement `Config`, `AppState`, `prompt.rs`, and `SplitNode` updates**

- Update `VALID_THEMES`, `Config`, `RawConfig`, `ConfigError::InvalidTheme` display string, and `upsert_config_string_key` / config tests in `crates/vix-core/src/config.rs`.
- Add `pub transparent_bg: bool` to `AppState`, wire `:set transparent_bg` / `notransparent_bg` / `transparent_bg!` (and `transbg` / `notransbg` / `transbg!` aliases if `:set` uses short aliases, matching `tabline` handling), wire `:reload` config application, and add `"transparent_bg"`, `"notransparent_bg"`, `"transparent_bg!"` to `:set` completions in `crates/vix-core/src/prompt.rs`.
- Implement 1-column vertical gap in `SplitNode::collect_rects` + `SplitNode::compute_dividers` in `crates/vix-core/src/layout_tree.rs`. Update any existing `vix-core` tests whose hardcoded math assumed `tabline == false` by default or 0-gap vertical `SplitNode` (`40 + 40 = 80` vs `40 + 1 + 39 = 80`).

- [ ] **Step 4: Run `vix-core` test suite (default and `--no-default-features`) to verify GREEN**

Run: `export PATH="/home/user/.cargo/bin:$PATH" && cargo test -p vix-core --locked && cargo test -p vix-core --no-default-features --locked`
Expected: ALL PASS with zero warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core/src/config.rs crates/vix-core/src/layout_tree.rs crates/vix-core/src/app.rs crates/vix-core/src/prompt.rs
git commit -m "feat(vix-core): add opencode theme, transparent_bg config, and 1-col split dividers"
```

---

### Task 2: `Theme` 12 Surface/Hierarchy Tokens, `opencode` & *Vix Obsidian* Palettes, and `with_transparency` (`vix-tui`)

**Files:**
- Modify: `crates/vix-tui/src/theme.rs`

**Interfaces:**
- Consumes: `vix_core::VALID_THEMES`, `Mode`, `SyntaxKind`, `HighlightKind`
- Produces:
  - 12 new `pub` fields on `Theme`: `bg_crust`, `bg_mantle`, `bg_base`, `bg_surface0`, `bg_surface1`, `bg_elevated`, `cursorline_bg`, `fg_primary`, `fg_secondary`, `fg_muted`, `border_subtle`, `border_focus`
  - `Theme::opencode() -> Self` and updated `Theme::default()` (*Vix Obsidian*), `catppuccin_mocha()`, `tokyo_night()`, `gruvbox()`, `catppuccin_latte()` matching Spec §5.1 RGB table verbatim
  - `Theme::by_name("opencode") -> Some(Theme::opencode())`
  - `Theme::with_transparency(self, transparent_bg: bool) -> Self`: when `true`, sets `bg_crust = Color::Reset`, `bg_mantle = Color::Reset`, `bg_base = Color::Reset`, leaving `bg_surface0`, `bg_surface1`, `bg_elevated`, `cursorline_bg`, and `selection_bg` intact
  - `Theme::mode_label_style(&self, mode: Mode) -> Style`: returns `Style::default().fg(self.mode_accent(mode)).bg(self.bg_mantle).add_modifier(Modifier::BOLD)` for the quiet typographic statusbar

- [ ] **Step 1: Write failing palette, transparency, and WCAG contrast tests in `crates/vix-tui/src/theme.rs`**

Add unit tests in `theme::tests`:
- `every_valid_theme_resolves_in_by_name`: iterates `vix_core::config::VALID_THEMES` and asserts `Theme::by_name(name).is_some()`.
- `wcag_contrast_all_six_themes_primary_and_secondary_text`: computes WCAG 2.1 relative luminance contrast ratio for `fg_primary` and `fg_secondary` against `bg_base`, `bg_mantle`, and `bg_elevated` across all 6 themes, asserting `>= 4.5` on every pair (catches light/dark regressions including `catppuccin-latte`).
- `with_transparency_resets_base_layers_only`: verifies `Theme::opencode().with_transparency(true)` sets `bg_crust`, `bg_mantle`, `bg_base` to `Color::Reset` while `bg_surface0`, `bg_elevated`, `cursorline_bg` remain `Color::Rgb(...)`.

- [ ] **Step 2: Run focused tests to verify RED**

Run: `export PATH="/home/user/.cargo/bin:$PATH" && cargo test -p vix-tui theme::tests --locked`
Expected: FAIL (missing fields / `"opencode"` returns `None`).

- [ ] **Step 3: Implement `Theme` tokens, `opencode` + *Vix Obsidian* + 4 existing palettes, `with_transparency`, and `mode_label_style`**

Use the exact RGB values from Spec §5.1 for all 12 tokens across all 6 themes. Tune `opencode` syntax tokens harmonizing with OpenCode Dark (`syntax_keyword: Rgb(157, 124, 216)`, `syntax_function: Rgb(250, 178, 131)`, `syntax_string: Rgb(127, 216, 143)`, `syntax_type: Rgb(229, 192, 123)`, `syntax_constant`/`number: Rgb(250, 178, 131)`, `syntax_operator`/`cyan: Rgb(86, 182, 194)`, `syntax_comment: Rgb(108, 108, 118)`, `gutter_fg = fg_muted`). Ensure every `fg_*` / `syntax_*` in `catppuccin_latte` has `>= 4.5` contrast on `#eff1f5` / `#ffffff`.

- [ ] **Step 4: Run `vix-tui` theme tests to verify GREEN**

Run: `export PATH="/home/user/.cargo/bin:$PATH" && cargo test -p vix-tui theme::tests --locked`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-tui/src/theme.rs
git commit -m "feat(vix-tui): add 12 surface elevation tokens, opencode theme, and transparency mode"
```

---

### Task 3: Canonical Borderless Layout (`SidebarLayout`, `PaneInnerLayout`) & 3-Way Viewport/Mouse Parity (`layout.rs`, `terminal.rs`, `lib.rs`)

**Files:**
- Modify: `crates/vix-tui/src/layout.rs`
- Modify: `crates/vix-tui/src/terminal.rs`
- Modify: `crates/vix-tui/src/lib.rs`
- Modify: `crates/vix-core/src/app.rs` (only if adding a small helper like `handle_sidebar_tab_click` or using existing `Command::ToggleExplorer` / `ToggleGit` / `ToggleAgentsPanel`)

**Interfaces:**
- Consumes: `SplitNode::compute_rects` (with 1-col vertical gap from Task 1), `AppState.transparent_bg`, `Theme::with_transparency`
- Produces:
  - `compute_workspace_areas_full`: sidebar width updated from `30` to `28.min(area.width / 2)` when `explorer_visible && area.width >= 20` (matching Spec §5.2.A).
  - `pub struct SidebarLayout { pub full: Rect, pub tabs_row: Option<Rect>, pub body: Rect, pub footer_row: Option<Rect>, pub divider: Option<Rect> }`
  - `pub fn compute_sidebar_layout(exp_rect: Rect, transparent_bg: bool) -> SidebarLayout`
  - `pub struct PaneInnerLayout { pub pane: Rect, pub header: Option<Rect>, pub content: Rect, pub gutter: Rect, pub text: Rect, pub gutter_digits: usize }`
  - `pub fn compute_pane_layout_with_header(pane_rect: Rect, line_count: usize, show_header: bool) -> PaneInnerLayout` and `pub fn compute_pane_layout(pane_rect: Rect, line_count: usize) -> PaneInnerLayout` (`show_header = false`)
  - Pipe-free gutter width: `gutter_width = (gutter_digits as u16 + 3).min(content.width)` (`1` sign char + `gutter_digits` + `2` spaces `"  "`).
  - Synchronized `terminal.rs::sync_viewport` and `lib.rs::route_mouse_event` + `lib.rs::run` (`theme.with_transparency(state.transparent_bg)`).

- [ ] **Step 1: Write failing layout, `sync_viewport`, and `route_mouse_event` tests**

Add tests in `layout.rs`, `terminal.rs`, and `lib.rs`:
1. `layout::tests::compute_pane_layout_borderless_single_vs_split_header_and_tiny`:
   - Single pane `Rect::new(0, 1, 80, 21)`, `line_count = 50`, `show_header = false`: `header == None`, `content == (0, 1, 80, 21)`, `gutter == (0, 1, 5, 21)` (`2 + 3 = 5`), `text == (5, 1, 75, 21)`.
   - Split pane `Rect::new(0, 1, 40, 21)`, `line_count = 50`, `show_header = true`: `header == Some((0, 1, 40, 1))`, `content == (0, 2, 40, 20)`, `gutter == (0, 2, 5, 20)`, `text == (5, 2, 35, 20)`.
   - Tiny `1x1`, `0x0`, `4x1` with `show_header = true`: `header == None` when `height < 2`, never panics.
2. `layout::tests::compute_sidebar_layout_opaque_vs_transparent_and_tiny`:
   - Opaque `(0, 1, 28, 21)`: `divider == None`, `tabs_row == Some((0, 1, 28, 1))`, `body == (0, 3, 28, 17)`, `footer_row == Some((0, 21, 28, 1))`.
   - Transparent `(0, 1, 28, 21)`: `divider == Some((27, 1, 1, 21))`, `body.width == 27`.
   - Tiny heights `0, 1, 2, 3` clamp cleanly without starving `body`.
3. `terminal::tests::sync_viewport_borderless_single_and_split_terminal_sizes`:
   - Single terminal pane in `80x24` (`tabline = true` -> workspace `80x21`): PTY receives exact `(80, 21)`.
   - Vertical split (`:vsp`) in `80x24` (`tabline = true`): `40` + `1` divider + `39`, `show_header = true` -> PTYs receive `(40, 20)` and `(39, 20)`.
4. `lib::tests::route_mouse_event_split_header_focuses_pane_and_content_maps_1based`:
   - Clicking `header` row of inactive split focuses that pane without forwarding click into `inner.content`.
   - Clicking `(inner.content.x, inner.content.y)` maps to 1-based `(1, 1)`.
   - Clicking `tabs_row` segments on sidebar switches between Files, Git, and Inbox.

- [ ] **Step 2: Run focused tests to verify RED**

Run: `export PATH="/home/user/.cargo/bin:$PATH" && cargo test -p vix-tui borderless_single_and_split --locked && cargo test -p vix-tui compute_sidebar_layout --locked && cargo test -p vix-tui route_mouse_event_split_header --locked`
Expected: FAIL.

- [ ] **Step 3: Implement `layout.rs`, `terminal.rs`, and `lib.rs` updates**

- Implement `SidebarLayout`, `compute_sidebar_layout`, updated `PaneInnerLayout`, `compute_pane_layout_with_header`, and `28`-col sidebar width in `crates/vix-tui/src/layout.rs` (re-exporting `SidebarLayout`, `compute_sidebar_layout`, `compute_pane_layout_with_header` from `crates/vix-tui/src/lib.rs`).
- Update `terminal.rs::sync_viewport` to use `compute_sidebar_layout(r, state.transparent_bg).body.height`, `show_header = pane_rects.len() > 1`, `inner.content.width` / `inner.content.height` for `pane_inner_sizes`, `areas.workspace.width` and `areas.workspace.height.saturating_sub(u16::from(areas.workspace.height >= 2))` for `state.git.set_viewport_sizes`, and `compute_pane_layout_with_header` for hover popup space calculation.
- Update `lib.rs::route_mouse_event` to use `compute_sidebar_layout` (handling clicks on the `"  files   git   inbox"` tabs row cleanly) and `compute_pane_layout_with_header` (clicking `inner.header` focuses `pane_id`; clicking `inner.content` routes 1-based coordinates to `handle_pane_mouse`), and apply `.with_transparency(state.transparent_bg)` when resolving `Theme` in `lib.rs`.
- Update existing `layout.rs` and `terminal.rs` unit tests for the new `tabline = true` default, `28`-col sidebar, and borderless `gutter_width = digits + 3` geometry.

- [ ] **Step 4: Run `layout` and `terminal` tests to verify GREEN**

Run: `export PATH="/home/user/.cargo/bin:$PATH" && cargo test -p vix-tui layout::tests --locked && cargo test -p vix-tui terminal::tests --locked`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-tui/src/layout.rs crates/vix-tui/src/terminal.rs crates/vix-tui/src/lib.rs
git commit -m "feat(vix-tui): unify borderless pane and sidebar geometry across layout, viewport, and mouse"
```

---

### Task 4: Borderless Chrome, Pipe-Free Gutter, Cursorline, Split Hairlines & Quiet Sidebars (`render.rs` Part A)

**Files:**
- Modify: `crates/vix-tui/src/render.rs`

**Interfaces:**
- Consumes: `Theme` 12 surface tokens (Task 2), `compute_sidebar_layout`, `compute_pane_layout_with_header`, `SplitNode::compute_dividers` (Tasks 1, 3)
- Produces:
  - Canvas surface fills (`bg_crust` on `tabline` & `command`, `bg_mantle` on `status` & docked sidebar, `bg_base` + `fg_primary` on `workspace`)
  - 1-cell vertical split hairlines (`▏` in `theme.border_subtle` on `theme.bg_base`)
  - Conditional 1-row quiet split headers (`show_header = multi_pane`) and 1-row borderless Git diff top header (`areas.workspace` full width, no 4-sided `Block`)
  - Pipe-free editor gutter (`"{diag}{num:>w$}  "`, `"•"` diagnostic dot in `nerd` mode / `"E"`/`"W"`/`"I"`/`"H"` in `ascii` mode), `cursorline_bg` across `gutter` + `text` on active pane cursor row in `Mode::Normal | Mode::Insert`, and bold `fg_primary` active line number
  - Quiet Top Bar (`render_tabline`): left workspace context (`"  {root_name} {branch}"`), active tab flush on `bg_base`, inactive tabs on `bg_crust` in `fg_muted` separated by spaces (**zero `|` pipes**)
  - Borderless docked Left Sidebar (`Files`, `Git`, `Agents/Inbox`) on `bg_mantle` with top switcher `"  files   git   inbox"`, `▎` + `bg_surface0` selected row, restrained 1-line Inbox rows (expanding a 2nd `▎` subtitle row only when focused or `needs_attention`), optional `▏` right divider when `state.transparent_bg`, and two-tone footer hints
  - Quiet typographic `areas.status` (`theme.mode_label_style(state.mode)` on `bg_mantle`), two-tone contextual OpenCode hints in `areas.command` when idle, and minimal typographic startup screen (`vix  vi express · v...`)

- [ ] **Step 1: Write failing `TestBackend` render tests in `crates/vix-tui/src/render.rs`**

Add unit tests in `render::tests`:
1. `single_pane_renders_borderless_pipe_free_gutter_and_cursorline`: renders a 3-line buffer in `80x24` (`Theme::opencode()`), asserting:
   - Row `0` is top bar on `bg_crust` with active tab on `bg_base` and zero `│` / `|` characters.
   - Row `1` (`y = 1`, `multi_pane == false`) immediately renders line `1` (no wasted per-pane header row, no `╭` / `╮` border), gutter has `"  1  "` without `│`, and cursor line cells carry `theme.cursorline_bg`.
2. `vertical_split_renders_hairline_divider_and_split_headers`: splits pane vertically (`:vsp`), renders in `80x24`, asserts column `div_x` contains `"▏"` in `theme.border_subtle`, row `1` renders 1-row split headers, and row `2` starts code/terminal content.
3. `sidebar_renders_borderless_surface_in_opaque_and_hairline_in_transparent`: opens Explorer (`<leader>e`), asserts zero `│`/`╭` box borders in opaque mode (`exp_rect` right column uses `bg_mantle`), and when `state.transparent_bg = true` asserts `exp_rect.right() - 1` renders `"▏"`.
4. `tiny_terminal_sizes_never_panic_across_modes`: renders `0x0`, `1x1`, `4x2`, `19x3`, `20x4` across `Normal`, `Explorer`, `GitSidebar`, `GitDiff`, `AgentsSidebar`, `Terminal`, and vertical splits without panicking.

- [ ] **Step 2: Run focused tests to verify RED**

Run: `export PATH="/home/user/.cargo/bin:$PATH" && cargo test -p vix-tui single_pane_renders_borderless --locked && cargo test -p vix-tui vertical_split_renders_hairline --locked && cargo test -p vix-tui sidebar_renders_borderless_surface --locked && cargo test -p vix-tui tiny_terminal_sizes_never_panic --locked`
Expected: FAIL.

- [ ] **Step 3: Implement borderless chrome, pipe-free gutter, split hairlines, sidebars, status/footer bars, and welcome screen in `crates/vix-tui/src/render.rs`**

Update `pub fn render`, `render_tabline`, `render_agents_sidebar`, Explorer/Git sidebar blocks, Git diff header/body, Editor/Terminal pane rendering, statusbar, command/hint footer, and welcome screen in `crates/vix-tui/src/render.rs` per Spec §5.2.A–E. Ensure `HighlightKind::Selection` and `SearchCurrent` take precedence over `cursorline_bg`, never slice strings by byte index without grapheme/char width helpers (`truncate_to_width`, `truncate_spans_to_width`), and update any existing `render.rs` unit test assertions affected by removing pane/sidebar `Block` borders, gutter `│` pipes, or solid mode pills so the full `vix-tui` suite stays green on this commit.

- [ ] **Step 4: Run `vix-tui` test suite to verify GREEN**

Run: `export PATH="/home/user/.cargo/bin:$PATH" && cargo test -p vix-tui --locked`
Expected: ALL PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-tui/src/render.rs
git commit -m "feat(vix-tui): implement OpenCode+Zed borderless chrome, pipe-free gutter, and split hairlines"
```

---

### Task 5: Dimmed-Backdrop Borderless Modals, Attention Banner, Existing Test Updates & Docs (`render.rs` Part B + Docs)

**Files:**
- Modify: `crates/vix-tui/src/render.rs`
- Modify: `vixrc.example`
- Modify: `crates/vix-core/src/help.rs`

**Interfaces:**
- Consumes: `Theme` (`bg_elevated`, `bg_surface0`, `bg_crust`, `fg_primary`, `fg_secondary`, `fg_muted`, `normal_accent`), `render.rs` from Task 4
- Produces:
  - `dim_backdrop(buf: &mut Buffer, area: Rect, theme: &Theme)` applied behind floating modals (`Mode::Picker`, `Mode::GlobalSearch`, `Mode::LspPicker`, `git.prompt`, `explorer.prompt`, `agents_prompt`, `term_comment_popup`)
  - Borderless `bg_elevated` floating modal layout (zero `╭───╮` `Borders::ALL` wireframes on modals!) with internal horizontal/vertical breathing room, bold title left + muted `"esc"` right, `bg_surface0` query bar, full-row selection highlight, and two-tone footer hints
  - Borderless 2-row `bg_surface0` attention toast with `▎` warm left accent bar inset cleanly inside top-right of `areas.workspace`
  - Clean `bg_elevated` hover popup (`render_hover_popup`, strictly clamped within `pane_rect`)
  - Updated `render.rs` test suite + `vixrc.example` & `:help` documentation for `opencode` theme, `transparent_bg`, and default `tabline = true`

- [ ] **Step 1: Write failing modal backdrop, borderless picker/toast, and help tests**

Add tests:
1. `render::tests::picker_modal_dims_backdrop_and_renders_borderless_elevated_surface`: opens `PickerKind::Files` on an `80x24` screen, renders with `Theme::opencode()`, asserts cells outside `modal_rect` carry `Modifier::DIM`, cells inside `modal_rect` carry `theme.bg_elevated` (or `bg_surface0` on input / accent on selected row) with zero `╭`/`╮`/`╰`/`╯` wireframe corners, and narrow `14x6` + wide CJK/emoji queries never panic or overflow `modal_rect`.
2. `render::tests::attention_toast_renders_borderless_with_left_accent_inside_workspace`: sets `state.attention_toast`, renders, asserts `▎` left bar and `bg_surface0` fill without box borders.
3. `help::tests::help_documents_opencode_theme_and_transparent_bg`: asserts `HELP_TEXT` mentions `opencode` and `transparent_bg`, and `find_help_topic_line("transparent_bg").is_some()`.

- [ ] **Step 2: Run focused tests to verify RED**

Run: `export PATH="/home/user/.cargo/bin:$PATH" && cargo test -p vix-tui picker_modal_dims_backdrop --locked && cargo test -p vix-tui attention_toast_renders_borderless --locked && cargo test -p vix-core help_documents_opencode_theme --locked`
Expected: FAIL.

- [ ] **Step 3: Implement `dim_backdrop`, borderless modals/toast, existing `render.rs` test migrations, and docs**

- Implement `dim_backdrop` (setting `Modifier::DIM` on every cell in `area`, plus `cell.set_bg(theme.bg_crust)` only when `theme.bg_crust != Color::Reset` so `transparent_bg = true` preserves terminal transparency while still dimming foreground glyphs!).
- Convert `Mode::Picker`, `render_global_search`, `render_lsp_picker`, `git.prompt`, `explorer.prompt`, `render_agents_prompt`, `render_term_comment_popup`, and `render_attention_toast` to borderless elevated surfaces (`Clear` + `bg_elevated`/`bg_surface0` fill + internal padding). Update `render_hover_popup` to use `bg_elevated` / `fg_primary` while strictly staying inside `pane_rect` (`hover_popup_never_overwrites_neighboring_panes` must stay green!).
- Update pre-existing `render.rs` unit tests whose assertions checked v0.5.0 rounded box characters (`╭`, `│` after line numbers, `tabline == false` default, or `[NORMAL]` solid pill) to assert the new M10a OpenCode+Zed visual contract cleanly.
- Update `vixrc.example` and `crates/vix-core/src/help.rs` (`HELP_TOPICS` / `find_help_topic_line` / `HELP_TEXT`) for `"opencode"`, `transparent_bg`, and `tabline = true`.

- [ ] **Step 4: Run full 6-command workspace verification + zero-`tree-sitter` check**

Run:
```bash
set -euo pipefail
export PATH="/home/user/.cargo/bin:$PATH"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo test -p vix-core --no-default-features --locked
cargo test -p vix-tui --no-default-features --locked
cargo test -p vix --no-default-features --locked
TREE_OUT="$(cargo tree -p vix --no-default-features --locked)"
if printf '%s\n' "$TREE_OUT" | grep -q "tree-sitter"; then
  echo "ERROR: tree-sitter found in --no-default-features!" >&2
  exit 1
fi
```
Expected: ALL PASS with zero warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-tui/src/render.rs crates/vix-core/src/help.rs vixrc.example
git commit -m "feat(vix-tui): add dimmed-backdrop borderless modals, toast banner, and theme docs"
```
