# `vix` Milestone 6.1 Implementation Plan (`v0.1.1`)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver Vim-native soft wrap (`wrap`, `:set wrap`, `gj`/`gk`), built-in color themes (Catppuccin Mocha/Latte, Tokyo Night, Gruvbox + `:colo`), YAML & TOML Tree-sitter highlighting, Visual-mode clipboard paste, live `:source`/`:reload` config reload, and hardened `install.sh` + release workflow.

**Architecture:** All config, command, wrap-layout, syntax, and Visual-paste state live cleanly in TUI-agnostic `vix-core` (with a dedicated `crates/vix-core/src/wrap.rs` engine returning `VisualRow`s and screen cursor coordinates per pane). `vix-tui` resolves `Theme::by_name(&state.theme_name)` dynamically and renders `VisualRow`s with blank continuation gutters.

**Tech Stack:** Rust 2024, `ropey`, `serde`, `toml`, `unicode-segmentation`, `unicode-width`, `tree-sitter 0.25`, `tree-sitter-yaml 0.7`, `tree-sitter-toml-ng 0.7`, `ratatui 0.30`, `crossterm 0.29`.

**Spec:** `docs/superpowers/specs/2026-12-14-vix-milestone-6.1-design.md`

## Global Constraints
- `vix-core` has zero TUI dependencies and `#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]`.
- All commands are `serde::Serialize + Deserialize` on `Command`.
- Both default (`syntax`) AND per-crate `--no-default-features` builds MUST compile and pass `cargo clippy --all-targets --offline -- -D warnings` and `cargo test --offline`.
- `Config::default()` has `wrap: true`, `theme: "default".to_string()`.
- Canonical built-in theme names (in order): `["default", "catppuccin-mocha", "catppuccin-latte", "tokyo-night", "gruvbox"]` (`VALID_THEMES` constant in `vix-core::config`).
- Soft wrap never splits a grapheme cluster and never loops when `glyph_width > viewport_width`.

## Review Focus
- Wrapping a line containing wide CJK/emoji characters or tabs at an odd narrow width (e.g., width 3 or 5) without dropping characters, overflowing column bounds, or panicking.
- Scrolling vertically through a single buffer line that wraps onto more screen rows than `viewport.height` (`top_row_offset` clamping).
- Visual-Line (`V`) and Visual-Block (`Ctrl+v`) `PasteText` on read-only buffers (`E21`), ragged lines, and single-undo revert restoring the exact original text.
- `:source` / `:reload` with invalid TOML or unknown theme name: must report an `Error` status message without corrupting live `AppState`.
- TOML/YAML Tree-sitter highlighting under both default features and `--no-default-features`, verifying YAML keys get `Property` (not `String`) and TOML keys/tables/strings/numbers/booleans/comments map cleanly.

---

### Task 1: Config (`wrap`, `theme`), Ex/Core Commands (`:set wrap`, `:colo`, `:source`/`:reload`, `gj`/`gk`), and Visual-Mode `PasteText`

**Files:**
- Modify: `crates/vix-core/src/config.rs`
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/lib.rs`

**Interfaces:**
- Produces:
  - `config::VALID_THEMES: &[&str] = &["default", "catppuccin-mocha", "catppuccin-latte", "tokyo-night", "gruvbox"]`
  - `config::is_valid_theme(name: &str) -> bool`
  - `Config { ..., pub wrap: bool, pub theme: String }` (defaults: `wrap: true`, `theme: "default".to_string()`)
  - `ConfigError::InvalidTheme(String)`
  - `ExCommand::SetWrap(Option<bool>)`, `ExCommand::SetTheme(Option<String>)`, `ExCommand::ReloadConfig(Option<PathBuf>)`
  - `Command::SetWrap(Option<bool>)`, `Command::SetTheme(Option<String>)`, `Command::ReloadConfig(Option<PathBuf>)`, `Command::MoveVisualLine { down: bool, count: usize }`
  - `KeyMapper`: `gj` -> `Command::MoveVisualLine { down: true, count }`, `gk` -> `Command::MoveVisualLine { down: false, count }` in Normal & Visual modes
  - `AppState { ..., pub wrap: bool, pub theme_name: String }`
  - `AppState::apply_config(&mut self, config: &Config)`
  - `Command::PasteText` in `Mode::Visual | Mode::VisualLine | Mode::VisualBlock` (atomic single-undo replacement of selection)

- [ ] **Step 1: Extend `Config` in `crates/vix-core/src/config.rs`**
  - Add `pub const VALID_THEMES: &[&str] = &["default", "catppuccin-mocha", "catppuccin-latte", "tokyo-night", "gruvbox"];` and `pub fn is_valid_theme(name: &str) -> bool` (case-insensitive trimmed check).
  - Add `pub wrap: bool` (default `true`) and `pub theme: String` (default `"default".to_string()`) to `Config` and `RawConfig`.
  - Add `ConfigError::InvalidTheme(String)` with `Display` listing valid themes. In `parse_toml`, normalize `theme` to lowercase trimmed; reject unknown theme names with `ConfigError::InvalidTheme`.
  - Add unit tests for `wrap` default/false/true, valid & case-insensitive `theme`, and invalid `theme` error.

- [ ] **Step 2: Extend `Command`, `ExCommand`, `parse_ex_command`, and `KeyMapper` in `crates/vix-core/src/command.rs`**
  - Add `Command::SetWrap(Option<bool>)`, `Command::SetTheme(Option<String>)`, `Command::ReloadConfig(Option<PathBuf>)`, `Command::MoveVisualLine { down: bool, count: usize }`.
  - Add `ExCommand::SetWrap(Option<bool>)`, `ExCommand::SetTheme(Option<String>)`, `ExCommand::ReloadConfig(Option<PathBuf>)`.
  - Parse in `parse_ex_command`:
    - `:set wrap` -> `SetWrap(Some(true))`, `:set nowrap` -> `SetWrap(Some(false))`, `:set wrap!` -> `SetWrap(None)`
    - `:colorscheme` / `:colo` (no arg -> `SetTheme(None)`, with arg -> `SetTheme(Some(arg.to_lowercase()))`)
    - `:source` / `:so` / `:reload` (no arg -> `ReloadConfig(None)`, with arg -> `ReloadConfig(Some(expand_tilde(Path::new(arg))))`)
  - In `KeyMapper`: under pending `'g'` prefix (Normal + Visual/VisualLine/VisualBlock), map `'j'` -> `Command::MoveVisualLine { down: true, count }` and `'k'` -> `Command::MoveVisualLine { down: false, count }`.
  - Add unit tests for `parse_ex_command`, `KeyMapper` (`gj`, `3gj`, `gk`, `2gk` in Normal & Visual), and `Command` serde round-trips.

- [ ] **Step 3: Wire `wrap`, `theme_name`, `apply_config`, Ex commands, and Visual-mode `PasteText` in `crates/vix-core/src/app.rs` & re-exports in `lib.rs`**
  - Initialize `wrap: config.wrap` and `theme_name: config.theme.clone()` in `AppState::new` and `AppState::new_with_buffers`.
  - Add `pub fn apply_config(&mut self, config: &Config)`: updates `self.key_mapper = KeyMapper::new(config.leader)`, `self.relative_number = config.relative_number`, `self.wrap = config.wrap`, `self.theme_name = config.theme.clone()`, and (under `#[cfg(feature = "syntax")]`) `self.syntax_enabled = config.syntax`. When `self.wrap` becomes `true`, reset `self.viewport.left_col = 0` and call `self.ensure_cursor_visible()`.
  - Handle `Command::SetWrap(opt)`: toggle/set `self.wrap`, reset `left_col = 0` when enabling, call `ensure_cursor_visible()`, set Info message `"Wrap: on"` / `"Wrap: off"`.
  - Handle `Command::SetTheme(opt)`: if `None`, show Info message `"Theme: <current> (available: default, catppuccin-mocha, catppuccin-latte, tokyo-night, gruvbox)"`. If `Some(name)`, validate with `is_valid_theme(&name)`: set `self.theme_name` + Info `"Theme: <name>"`, or Error `"E185: Cannot find color scheme '<name>' (available: ...)"`.
  - Handle `Command::ReloadConfig(path_opt)`: load via `Config::load_from_path(&p)` (error if missing when explicit path given) or `Config::load_default()` when `None`; on `Ok(cfg)` call `self.apply_config(&cfg)` and show Info `"Config reloaded"`; on `Err(e)` show Error without modifying existing state.
  - Handle `Command::MoveVisualLine { down, count }` temporarily as logical `Move` fallback (Task 3 will replace it with wrap-aware visual-row navigation).
  - Handle `Command::PasteText` in `Mode::Visual | Mode::VisualLine | Mode::VisualBlock`:
    - Check `if self.reject_if_read_only() { return DispatchOutcome::Continue; }` first.
    - For `Mode::Visual` and `Mode::VisualLine`: compute the active visual `SelectionRange` (using existing helper logic), begin an undo group, delete `[start_char..end_char]` (saving deleted text to unnamed register? Keep simple: atomic `Delete` + `Insert` of `normalized` — for `VisualLine`, if `normalized` doesn't end with `\n` and the replaced range included a trailing newline, ensure clean line preservation so remaining lines don't get glued together!), commit undo group, set `self.mode = Mode::Normal`, `self.visual_anchor = None`, position cursor cleanly, `ensure_cursor_visible()`.
    - For `Mode::VisualBlock`: delete the rectangular block selection and insert `normalized` at `(min_line, min_col)` in one atomic undo group, return to `Mode::Normal`, clear `visual_anchor`.
  - Keep existing horizontal-scroll test `ensure_cursor_visible_when_glyph_wider_than_viewport` passing (it exercises `left_col`, so explicitly set `app.wrap = false;` in that test if needed; Task 3 will make `ensure_cursor_visible` respect `self.wrap`).
  - Add comprehensive unit tests for `SetWrap`, `SetTheme` (valid/invalid/query), `ReloadConfig` (valid file + invalid TOML preserving state), and Visual / VisualLine / VisualBlock `PasteText` (including single undo and `E21` read-only guard).
  - Run `PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline` and per-crate `--no-default-features` clippy/test. Commit.

---

### Task 2: Tree-sitter YAML & TOML Syntax Support

**Files:**
- Modify: `crates/vix-core/src/syntax.rs`

**Interfaces:**
- Consumes: `tree-sitter-yaml` and `tree-sitter-toml-ng` optional deps under `feature = "syntax"` (already added to `Cargo.toml`).
- Produces:
  - `LanguageId::Yaml` (`.yml`, `.yaml`)
  - `LanguageId::Toml` (`.toml`)
  - Lazy `OnceLock` compiled grammars & queries for both languages.

- [ ] **Step 1: Add `Yaml` and `Toml` variants to `LanguageId` in `crates/vix-core/src/syntax.rs`**
  - Map `"yml" | "yaml" => Some(Self::Yaml)` and `"toml" => Some(Self::Toml)` in `LanguageId::from_path`.
  - Add `compiled_yaml()` and `compiled_toml()` using `OnceLock` + `tree_sitter_yaml::LANGUAGE` / `tree_sitter_yaml::HIGHLIGHTS_QUERY` and `tree_sitter_toml_ng::LANGUAGE` / `tree_sitter_toml_ng::HIGHLIGHTS_QUERY`.
  - Verify TOML query capture precedence: in `tree-sitter-toml-ng`'s `HIGHLIGHTS_QUERY`, `(pair (bare_key)) @property` captures the entire `pair` node (which can cover the value if emitted after leaf captures, or `(bare_key) @type` can overwrite keys). Test actual `line_syntax_cols` output on real TOML (`[package]\nname = "vix"\ncount = 42\nenabled = true # note`). If the upstream query mis-highlights TOML key/value pairs under `QueryCursor::captures`, provide a clean curated TOML query constant (just like `syntax.rs` does for Markdown if needed) so `[table]` -> `Type`/`Heading`, `key` -> `Property`, `"vix"` -> `String`, `42` -> `Number`, `true` -> `Constant`, `=` -> `Operator`, `# note` -> `Comment`.
  - Similarly verify YAML `line_syntax_cols` on real YAML (`name: "vix"\nport: 8080\nenabled: true\n# comment\nitems:\n  - hello`): keys -> `Property`, strings -> `String`, numbers -> `Number`, booleans -> `Constant`, comments -> `Comment`.

- [ ] **Step 2: Write unit tests and verify both feature modes**
  - Add `test_language_id_yaml_and_toml`, `test_syntax_yaml`, and `test_syntax_toml` (plus Unicode key/value test).
  - Run `PATH="/home/user/.cargo/bin:$PATH" cargo test -p vix-core --offline`, `cargo test -p vix-core --no-default-features --offline`, and clippy on both with `-D warnings`. Commit.

---

### Task 3: Soft Wrap Engine in `vix-core` (`wrap.rs`, Visual-Row Viewport & `gj`/`gk`)

**Files:**
- Create: `crates/vix-core/src/wrap.rs`
- Modify: `crates/vix-core/src/lib.rs`
- Modify: `crates/vix-core/src/app.rs`

**Interfaces:**
- Consumes: `Buffer`, `StyledSegment`, `HighlightKind`, `SyntaxKind`, `AppState.wrap`, `Command::MoveVisualLine`.
- Produces:
  - `pub struct VisualRow { pub line_idx: usize, pub is_first_row: bool, pub segments: Vec<StyledSegment> }` (exported from `vix_core`)
  - `Viewport { ..., pub top_row_offset: usize }` (sub-row offset within `top_line` when `wrap == true`, always `0` when `wrap == false`)
  - `wrap::wrap_line_grapheme_ranges(buffer: &Buffer, line_idx: usize, width: usize) -> Vec<WrapRowSpan>` where `WrapRowSpan { pub start_col: usize, pub end_col: usize, pub display_width: usize }` (always returns at least 1 span, even for empty lines; never splits a grapheme; handles `glyph_w > width` by placing that single grapheme on its own row without looping).
  - `wrap::cursor_visual_pos(buffer: &Buffer, line_idx: usize, col: usize, width: usize) -> (usize /* sub_row */, usize /* screen_col */)`
  - `wrap::col_for_visual_pos(buffer: &Buffer, line_idx: usize, sub_row: usize, target_screen_col: usize, width: usize) -> usize`
  - `AppState::render_pane_visual_rows(&self, pane_id: PaneId, width: usize, height: usize) -> Vec<VisualRow>` (handles BOTH `self.wrap == true` and `self.wrap == false` cleanly!)
  - `AppState::pane_cursor_screen_pos(&self, pane_id: PaneId, width: usize, height: usize) -> Option<(u16, u16)>`

- [ ] **Step 1: Implement `crates/vix-core/src/wrap.rs` with unit tests**
  - Implement `WrapRowSpan`, `VisualRow`, `wrap_line_grapheme_ranges`, `cursor_visual_pos`, and `col_for_visual_pos` using `unicode_segmentation::UnicodeSegmentation` and `Buffer::grapheme_width_at` / `TAB_WIDTH` display width math (matching `Buffer::display_col_for_grapheme` tab expansion rules!).
  - Handle edge cases cleanly:
    - `width == 0`: treat as `1` (or return empty safely) — never divide by zero or infinite loop.
    - Empty line: returns 1 span `(0..0, display_width: 0)`.
    - Insert-mode cursor at EOL (`col == line_grapheme_count`): if the last wrapped row is completely full (`display_width == width`), EOL cursor sits at `(last_sub_row + 1, 0)` (or clamped safely); verify `cursor_visual_pos` stays within `0..width`.
    - Wide CJK/emoji char (width 2) at the last single column (`used + 2 > width` when `used > 0`): wrap that wide char onto the next row! If `used == 0` and `glyph_w > width` (e.g. width 1 terminal + CJK char or tab), consume that single grapheme on the current row so progress is guaranteed.
  - Write unit tests covering ASCII wrapping, exact boundary wrapping, empty line, tabs, wide CJK/emoji at odd widths (3 and 5), `glyph_w > width`, and `cursor_visual_pos` <-> `col_for_visual_pos` round-trips.

- [ ] **Step 2: Integrate soft wrap into `Viewport`, `ensure_cursor_visible`, `gj`/`gk`, and `render_pane_visual_rows` in `crates/vix-core/src/app.rs`**
  - Add `pub top_row_offset: usize` (default `0`) to `Viewport`.
  - Update `ensure_cursor_visible(&mut self)`:
    - When `!self.wrap`: keep exact existing `top_line` + `left_col` horizontal-scroll logic, and set `self.viewport.top_row_offset = 0`.
    - When `self.wrap`: set `self.viewport.left_col = 0`. Using `width = self.viewport.width.max(1)` and `height = self.viewport.height.max(1)`:
      - Compute `(cur_sub_row, _)` via `cursor_visual_pos(&self.buffer, self.cursor.line, self.cursor.col, width)`.
      - If `(self.cursor.line, cur_sub_row) < (self.viewport.top_line, self.viewport.top_row_offset)`: set `top_line = self.cursor.line`, `top_row_offset = cur_sub_row`.
      - Otherwise count visual rows from `(top_line, top_row_offset)` down to `(self.cursor.line, cur_sub_row)`. If `rows_from_top >= height`, advance `(top_line, top_row_offset)` forward until `(self.cursor.line, cur_sub_row)` sits on the bottom visible row (`height - 1`).
      - Clamp `top_row_offset` to `< line_row_count(top_line)` so edits that shorten `top_line` never leave an invalid offset!
  - Implement `Command::MoveVisualLine { down, count }`:
    - When `!self.wrap`: behave identically to `Direction::Down` / `Direction::Up` by `count`.
    - When `self.wrap`: move by `count` visual sub-rows using `wrap_line_grapheme_ranges`, `cursor_visual_pos`, and `col_for_visual_pos`, preserving `desired_display_col` modulo wrapped screen column (and updating `cursor.line`, `cursor.col`, `ensure_cursor_visible()`, and Visual selection naturally since `MoveVisualLine` works in Normal and Visual modes!).
  - Implement `AppState::render_pane_visual_rows(&self, pane_id: PaneId, width: usize, height: usize) -> Vec<VisualRow>`:
    - When `!self.wrap`: produce up to `height` rows starting at `view.viewport.top_line`, each with `is_first_row: true` and `segments = self.render_pane_styled_line(pane_id, line_idx, view.viewport.left_col, width)`.
    - When `self.wrap`: walk buffer lines starting at `view.viewport.top_line`, skipping `view.viewport.top_row_offset` sub-rows on the first line, producing up to `height` `VisualRow`s. For each sub-row span `(start_col..end_col)`, build properly coalesced `StyledSegment`s preserving BOTH `syntax` and `highlight` (Visual selection, Visual-Block, SearchMatch, SearchCurrent)!
    - Note: Visual-Line empty-line selection highlight should appear on `is_first_row` just like `render_styled_line`.
  - Implement `AppState::pane_cursor_screen_pos(&self, pane_id: PaneId, width: usize, height: usize) -> Option<(u16, u16)>` returning `(screen_col, screen_row)` relative to pane text rect for BOTH wrap and nowrap modes.
  - Update existing `ensure_cursor_visible_when_glyph_wider_than_viewport` test to set `app.wrap = false;` (since it specifically tests horizontal scrolling), and add comprehensive unit tests for:
    - `wrap = true` rendering a 120-char line at width 40 into 3 `VisualRow`s (`is_first_row = true, false, false`) with syntax + Visual highlight preserved across the wrap boundary
    - Scrolling within a single line longer than `viewport.height` wrapped rows (`top_row_offset > 0` and clamping after deleting text)
    - `gj` / `gk` moving down/up within a wrapped line and crossing into adjacent lines
    - Multi-pane independent wrapping widths (wide pane vs narrow pane viewing the same buffer!)
  - Verify `cargo test --workspace --offline` + per-crate `--no-default-features` clippy/test. Commit.

---

### Task 4: Built-in Themes (`catppuccin-mocha`, `catppuccin-latte`, `tokyo-night`, `gruvbox`) & Soft-Wrap TUI Rendering (`vix-tui`)

**Files:**
- Modify: `crates/vix-tui/src/theme.rs`
- Modify: `crates/vix-tui/src/lib.rs`
- Modify: `crates/vix-tui/src/render.rs`

**Interfaces:**
- Consumes: `vix_core::VisualRow`, `AppState::render_pane_visual_rows`, `AppState::pane_cursor_screen_pos`, `AppState.theme_name`, `vix_core::config::VALID_THEMES`.
- Produces:
  - `Theme::by_name(name: &str) -> Option<Self>`
  - `Theme::catppuccin_mocha()`, `Theme::catppuccin_latte()`, `Theme::tokyo_night()`, `Theme::gruvbox()`
  - Dynamic theme resolution per frame in `vix_tui::run_with_log`
  - Soft-wrap visual row & continuation gutter rendering in `vix_tui::render::render`

- [ ] **Step 1: Add built-in themes to `crates/vix-tui/src/theme.rs`**
  - Add `pub fn by_name(name: &str) -> Option<Self>` supporting `"default"`, `"catppuccin-mocha"`, `"catppuccin-latte"`, `"tokyo-night"`, `"gruvbox"` (case-insensitive).
  - Use authentic palette RGB values for each theme (including mode accents, gutter, selection, search highlights, and all 13 `SyntaxKind` colors — note for `catppuccin-latte` light theme, ensure readable contrast on light backgrounds and pill/search foregrounds!).
  - Add unit tests verifying every name in `vix_core::config::VALID_THEMES` resolves via `Theme::by_name` and that unknown names return `None`.

- [ ] **Step 2: Resolve theme dynamically in `crates/vix-tui/src/lib.rs` and render `VisualRow`s in `crates/vix-tui/src/render.rs`**
  - In `crates/vix-tui/src/lib.rs`: inside the draw loop, compute `let theme = Theme::by_name(&state.theme_name).unwrap_or_default();` and pass `&theme` to `render(frame, &state, &theme)`.
  - In `crates/vix-tui/src/render.rs`:
    - Replace the `0..inner.text.height` logical-line loop with `state.render_pane_visual_rows(pane_id, inner.text.width as usize, inner.text.height as usize)`:
      - For each `row` at screen row `i`:
        - If `row.is_first_row`: render line number (relative or absolute, highlighting current line if `relative_number && view.is_active`) just as before.
        - If `!row.is_first_row`: render blank continuation gutter `format!(" {:>w$} │ ", "", w = inner.gutter_digits)` in `theme.gutter_fg`!
        - Render `row.segments` as `Span`s with `theme.segment_style(seg.syntax, seg.highlight)`.
      - For remaining screen rows `rows.len()..inner.text.height`: render EOF `" ~"` in `theme.gutter_fg`.
    - Replace cursor placement math with `state.pane_cursor_screen_pos(pane_id, inner.text.width as usize, inner.text.height as usize)` -> `frame.set_cursor_position((inner.text.x + cx, inner.text.y + cy))`.
  - Update the 2 existing horizontal-scroll `TestBackend` tests in `render.rs` (`renders_normal_cursor_aligned_when_scrolled_past_tabs_and_wide_chars` and `renders_wide_chars_clipped_at_left_and_right_viewport_edges_without_panic`) to explicitly set `state.wrap = false;` (so they keep testing `:set nowrap` horizontal scrolling), AND add new `TestBackend` tests:
    - Soft wrap rendering a long line across 2+ rows with blank continuation gutter on row 2 and cursor placed on row 2
    - Live `:colorscheme catppuccin-mocha` rendering authentic Catppuccin Mocha border/syntax colors
    - `:set nowrap` switching back to horizontal scrolling cleanly
  - Verify `cargo test --workspace --offline` + per-crate `--no-default-features` clippy/test. Commit.

---

### Task 5: Harden `install.sh` & `.github/workflows/release.yml`, Update Help, `vixrc.example`, `README.md`, and `man/vix.1`

**Files:**
- Modify: `install.sh`
- Modify: `.github/workflows/release.yml`
- Modify: `crates/vix-core/src/help.rs`
- Modify: `vixrc.example`
- Modify: `README.md`
- Modify: `man/vix.1`

**Interfaces:**
- Consumes: All new M6.1 options (`wrap`, `theme`), commands (`:set wrap|nowrap|wrap!`, `:colorscheme`/`:colo`, `:source`/`:so`/`:reload`, `gj`/`gk`), and languages (YAML, TOML).

- [ ] **Step 1: Harden `install.sh` and `.github/workflows/release.yml`**
  - In `install.sh`: resolve latest version via HTTP redirect:
    ```sh
    LATEST_URL=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/${REPO}/releases/latest" || true)
    TAG=$(printf '%s' "$LATEST_URL" | sed -n 's|.*/releases/tag/\([^/?#]*\).*|\1|p')
    ```
    If `TAG` is empty, print a helpful message noting that no published GitHub release was found yet (or pass `VIX_VERSION=v0.1.1`) and exit 1. Validate with `sh -n install.sh`.
  - In `.github/workflows/release.yml`: add `workflow_dispatch:` under `on:` alongside `push: tags: ["v*"]`.

- [ ] **Step 2: Update built-in `:help`, `vixrc.example`, `README.md`, and `man/vix.1`**
  - In `crates/vix-core/src/help.rs`: document `:set wrap` / `:set nowrap` / `:set wrap!`, `gj` / `gk`, `:colorscheme <name>` / `:colo`, `:source` / `:so` / `:reload`, Visual-mode paste, and YAML + TOML under `*syntax*` (8 built-in languages total!).
  - In `vixrc.example`: add commented defaults for `wrap = true` and `theme = "default"` (listing `catppuccin-mocha`, `catppuccin-latte`, `tokyo-night`, `gruvbox`).
  - In `README.md` and `man/vix.1`: document soft wrap, themes, `:source`/`:reload`, and YAML/TOML Tree-sitter support.
  - Run `sh -n install.sh`, `cargo fmt --all -- --check`, and full dual-build clippy + tests. Commit.
