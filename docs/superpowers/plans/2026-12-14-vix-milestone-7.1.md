# `vix` Milestone 7.1 Implementation Plan (`v0.2.0`)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the docked File Explorer sidebar (`<leader>e`, `:Ex`, `vix <dir>`, `Ctrl+h`/`Ctrl+l` hopping, `a`/`r`/`d` file CRUD with floating `vix-tui` popup modals) and zero-dependency `vix --update [version]` self-updater, then release `v0.2.0`.

**Architecture:** `vix-core` owns `ExplorerState`, `ExplorerEntry`, `ExplorerPrompt`, `Mode::Explorer`, and `serde`-serializable explorer `Command`s with zero TUI imports. `vix-tui` carves a fixed-width docked left rect outside `SplitNode` (kept in sync between `sync_viewport` and `render`) and renders the tree sidebar plus centered `Clear`-backed floating CRUD popups. `crates/vix/src/update.rs` implements `vix --update` using system `curl`/`tar`/`sha256sum`/`shasum` with zero new Cargo crates.

**Tech Stack:** Rust 2024, `ropey`, `serde`, `toml`, `unicode-segmentation`, `unicode-width`, `ratatui 0.30`, `crossterm 0.29`, optional `tree-sitter 0.25`.

**Spec:** `docs/superpowers/specs/2026-12-14-vix-milestone-7.1-design.md`

## Global Constraints
- `vix-core` has zero TUI dependencies and `#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]`.
- Zero new Cargo dependencies added across the workspace.
- Every new `Command` variant is `serde::Serialize + Deserialize` and round-trips cleanly.
- Both default (`syntax`) AND per-crate `--no-default-features` builds MUST compile and pass `cargo clippy --all-targets --offline --locked -- -D warnings` and `cargo test --offline --locked`.
- Sidebar width is `30` cols (clamped to `area.width / 2` on narrow terminals, hidden when `area.width < 20`). Both `sync_viewport` and `render` MUST use `compute_workspace_areas_with_explorer(area, state.explorer.visible)`.
- Never leave stray `.py` helper scripts or modify `.dan/`/`tmp.txt` inside task commits.

## Review Focus
- Path traversal & invalid filename inputs in `ExplorerState::confirm_create` and `confirm_rename` (`""`, `"."`, `".."`, `"../escape"`, `"/abs/path"`, duplicate existing paths) must fail safely with `Err(String)` without modifying disk.
- `Rename` of a currently open file must update the open `Document`'s `Buffer` path (both active buffer and `other_docs`) so subsequent `:w` writes to the renamed path.
- `Ctrl+h` / `Ctrl+l` focus hopping across multiple vertical/horizontal splits + docked explorer: `Ctrl+h` from a right split moves to the left editor split first, and only enters `Mode::Explorer` from the leftmost editor pane when `explorer.visible` is true.
- Narrow terminal (`width < 20` or `height < 6`) rendering with explorer visible AND floating popup open must never panic or underflow `Rect` arithmetic.
- `vix --update` checksum verification must match the exact tarball filename (fixed-string, not regex substring) and stage the replacement binary in the same directory as `current_exe()` for atomic rename across mount boundaries.

---

### Task 1: `ExplorerState` Tree Engine & File CRUD (`crates/vix-core/src/explorer.rs`)

**Files:**
- Create: `crates/vix-core/src/explorer.rs`
- Modify: `crates/vix-core/src/lib.rs`

**Interfaces:**
- Consumes: `crate::prompt::PromptState`
- Produces (exported from `vix_core`):
  - `pub struct ExplorerEntry { pub path: PathBuf, pub name: String, pub is_dir: bool, pub depth: usize, pub expanded: bool }`
  - `pub enum ExplorerPromptKind { Create { parent_dir: PathBuf }, Rename { target: PathBuf, is_dir: bool }, Delete { target: PathBuf, name: String, is_dir: bool } }`
  - `pub struct ExplorerPrompt { pub kind: ExplorerPromptKind, pub prompt: PromptState }`
  - `pub struct ExplorerState` with:
    - `pub root: PathBuf`, `pub visible: bool`, `pub show_hidden: bool`, `pub entries: Vec<ExplorerEntry>`, `pub selected: usize`, `pub scroll_top: usize`, `pub viewport_height: usize`, `pub prompt: Option<ExplorerPrompt>`
    - `pub fn new(root: PathBuf) -> Self`
    - `pub fn set_root(&mut self, root: PathBuf)`
    - `pub fn refresh(&mut self)`
    - `pub fn set_viewport_height(&mut self, height: usize)`
    - `pub fn ensure_selected_visible(&mut self)`
    - `pub fn move_down(&mut self, count: usize)`, `pub fn move_up(&mut self, count: usize)`, `pub fn jump_top(&mut self)`, `pub fn jump_bottom(&mut self)`, `pub fn half_page(&mut self, down: bool)`
    - `pub fn selected_entry(&self) -> Option<&ExplorerEntry>`
    - `pub fn toggle_expand_selected(&mut self) -> bool` (returns `true` if selected was a directory and toggled, `false` if file or empty)
    - `pub fn collapse_or_parent(&mut self)` (if selected is expanded dir -> collapse; else jump selection to parent dir entry if any)
    - `pub fn toggle_hidden(&mut self)`
    - `pub fn select_path(&mut self, path: &Path)`
    - `pub fn target_parent_dir(&self) -> PathBuf`
    - `pub fn open_create_prompt(&mut self)`
    - `pub fn open_rename_prompt(&mut self) -> bool`
    - `pub fn open_delete_prompt(&mut self) -> bool`
    - `pub fn cancel_prompt(&mut self)`
    - `pub fn confirm_create(&mut self) -> Result<PathBuf, String>`
    - `pub fn confirm_rename(&mut self) -> Result<(PathBuf, PathBuf), String>`
    - `pub fn confirm_delete(&mut self) -> Result<PathBuf, String>`

- [ ] **Step 1: Implement `crates/vix-core/src/explorer.rs` and export from `crates/vix-core/src/lib.rs`**
  - Flatten visible tree recursively from `root` respecting `expanded: HashSet<PathBuf>` and `show_hidden: bool`.
  - Sort each directory's children with directories before files, then by `(name.to_lowercase(), name)`.
  - Preserve `selected` path across `refresh()` (falling back to clamped index if deleted).
  - Validate `confirm_create` and `confirm_rename`:
    - Trim whitespace; reject empty, `"."`, `".."`, leading `/` or `\`, NUL bytes, or any `Component::ParentDir` (`..`) or `Component::RootDir` / `Component::Prefix`.
    - For `Create`: trailing `/` creates directory (`create_dir_all`); otherwise creates parent dirs if needed and creates empty file (`OpenOptions::new().write(true).create_new(true)` so existing files are never silently clobbered!). Expands intermediate dirs, refreshes, selects new entry, clears prompt.
    - For `Rename`: reject names containing `/` or `\` (single-level rename within parent dir), reject collision if destination already exists (`dest != target && dest.exists()`), call `fs::rename`, update `expanded` entries if renaming a directory, refresh, select renamed entry, clear prompt, return `(old_path, new_path)`.
    - For `Delete`: call `fs::remove_dir_all` for dir or `fs::remove_file` for file, remove from `expanded`, refresh, clear prompt, return deleted path.
- [ ] **Step 2: Write thorough unit tests in `crates/vix-core/src/explorer.rs`**
  - Test sorting (dirs before files, case-insensitive alpha), hidden dotfile toggle (`.hidden`, `.git`), expand/collapse & collapse-or-parent jump, movement + scroll clamping (`move_down`/`move_up`/`jump_top`/`jump_bottom`/`half_page`), create file + nested file + trailing-`/` dir + collision error, rename file + rename dir + collision error, delete file + recursive dir, path traversal rejections (`../x`, `/etc/x`, `..`, `.`, `""`).
  - Run `PATH="/home/user/.cargo/bin:$PATH" cargo fmt --all`, `cargo test -p vix-core --offline`, `cargo test -p vix-core --no-default-features --offline`, and clippy (`-D warnings`) on both. Commit.

---

### Task 2: Explorer `Mode`, `Command`s, `KeyMapper` & `AppState` Integration

**Files:**
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/buffer.rs` (add `pub fn set_path(&mut self, path: Option<PathBuf>)` if not already present)

**Interfaces:**
- Consumes: Task 1's `ExplorerState`, `ExplorerPrompt`, `ExplorerPromptKind`.
- Produces:
  - `Mode::Explorer`
  - `ExCommand::Explorer` (`:Ex`, `:Explorer`)
  - `Command` variants (`Serialize + Deserialize`): `ToggleExplorer`, `CloseExplorer`, `FocusExplorer`, `ExplorerMove { down: bool, count: usize }`, `ExplorerJumpTop`, `ExplorerJumpBottom`, `ExplorerHalfPage { down: bool }`, `ExplorerOpen { split: Option<SplitAxis> }`, `ExplorerCollapseOrParent`, `ExplorerToggleHidden`, `ExplorerRefresh`, `ExplorerStartCreate`, `ExplorerStartRename`, `ExplorerStartDelete`, `ExplorerPromptChar(char)`, `ExplorerPromptBackspace`, `ExplorerPromptDelete`, `ExplorerPromptMoveLeft`, `ExplorerPromptMoveRight`, `ExplorerPromptHome`, `ExplorerPromptEnd`, `ExplorerPromptConfirm`, `ExplorerPromptCancel`
  - `AppState { ..., pub explorer: ExplorerState }`
  - `AppState::open_explorer_at(&mut self, dir: PathBuf)` (used by `vix <dir>` in Task 4)

- [ ] **Step 1: Add `Mode::Explorer`, `ExCommand::Explorer`, explorer `Command`s, and `KeyMapper` bindings**
  - Add `Mode::Explorer` in `key.rs`.
  - Add `ExCommand::Explorer` (`"Ex" | "ex" | "Explorer" | "explorer"`) and all explorer `Command` variants in `command.rs`.
  - In `KeyMapper`:
    - In Normal mode under `PendingState::Leader`: `'e'` -> `Command::ToggleExplorer`.
    - In `Mode::Explorer`:
      - Support counts + `gg` (`PrefixG` -> `'g'` -> `ExplorerJumpTop`) and `<leader>e` (`Leader` -> `'e'` -> `CloseExplorer`).
      - `'j'` / `Down` -> `ExplorerMove { down: true, count }`
      - `'k'` / `Up` -> `ExplorerMove { down: false, count }`
      - `'G'` -> `ExplorerJumpBottom`
      - `Ctrl+d` -> `ExplorerHalfPage { down: true }`, `Ctrl+u` -> `ExplorerHalfPage { down: false }`
      - `Enter` / `'l'` / `Right` -> `ExplorerOpen { split: None }`
      - `'h'` / `Left` -> `ExplorerCollapseOrParent`
      - `'v'` -> `ExplorerOpen { split: Some(SplitAxis::Vertical) }`
      - `'s'` -> `ExplorerOpen { split: Some(SplitAxis::Horizontal) }`
      - `'.'` -> `ExplorerToggleHidden`
      - `'R'` -> `ExplorerRefresh`
      - `'a'` -> `ExplorerStartCreate`, `'r'` -> `ExplorerStartRename`, `'d'` -> `ExplorerStartDelete`
      - `'q'` -> `CloseExplorer`
      - `Ctrl+l` / `Esc` -> `FocusExplorer`? No, add `Command::FocusEditor` (or return to `Mode::Normal` cleanly via `Command::FocusEditor` so `Ctrl+l`/`Esc` in `Mode::Explorer` transitions back to `Mode::Normal` leaving `explorer.visible = true`!).
      - Ensure `KeyMapper` clears pending state cleanly on mode switches.
  - Note: Add `Command::FocusEditor` to `Command` so `Ctrl+l` / `Esc` in `Mode::Explorer` goes through the `serde` `Command` bus too!

- [ ] **Step 2: Wire `ExplorerState` & prompt key routing in `crates/vix-core/src/app.rs`**
  - Initialize `explorer: ExplorerState::new(std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))` in `AppState::new` and `AppState::from_buffers`.
  - Add `pub fn open_explorer_at(&mut self, dir: PathBuf)`: sets explorer root, marks `visible = true`, refreshes, sets `mode = Mode::Explorer`.
  - In `AppState::handle_key`: when `self.mode == Mode::Explorer` and `self.explorer.prompt.is_some()`:
    - If prompt is `Delete`: `Char('y' | 'Y')` -> `dispatch(Command::ExplorerPromptConfirm)`, any other key (`Esc`, `Char('n' | 'N')`, etc.) -> `dispatch(Command::ExplorerPromptCancel)`.
    - If prompt is `Create` or `Rename`: `Enter` -> `ExplorerPromptConfirm`, `Esc` -> `ExplorerPromptCancel`, `Backspace` -> `ExplorerPromptBackspace`, `Delete` -> `ExplorerPromptDelete`, `Left` -> `ExplorerPromptMoveLeft`, `Right` -> `ExplorerPromptMoveRight`, `Home` -> `ExplorerPromptHome`, `End` -> `ExplorerPromptEnd`, plain/shift `Char(c)` -> `ExplorerPromptChar(c)`.
  - In `Command::FocusPane(dir)`: when `dir == Direction::Left` and `self.layout.neighbor(self.workspace_area, self.active_pane, Direction::Left)` is `None` and `self.explorer.visible` is `true`, switch `self.mode = Mode::Explorer`!
  - In `Command::ToggleExplorer`:
    - If `!self.explorer.visible`: `visible = true`, `refresh()`, `mode = Mode::Explorer`.
    - Else if `self.mode != Mode::Explorer`: `refresh()`, `mode = Mode::Explorer`.
    - Else: `visible = false`, `prompt = None`, `mode = Mode::Normal`.
  - In `Command::CloseExplorer`: `visible = false`, `prompt = None`, `if mode == Mode::Explorer { mode = Mode::Normal; }`.
  - In `Command::FocusEditor`: `prompt = None`, `if mode == Mode::Explorer { mode = Mode::Normal; }`.
  - In `Command::ExplorerOpen { split }`:
    - If selected entry is a dir: `self.explorer.toggle_expand_selected()`.
    - If selected entry is a file:
      - `None`: open via `Command::OpenFile { path, force: false }` (or reuse existing buffer switching logic cleanly!) and if opened without dirty-buffer error, set `self.mode = Mode::Normal`.
      - `Some(axis)`: dispatch `Command::SplitPane { axis, path: Some(path) }` and set `self.mode = Mode::Normal`.
  - In `Command::ExplorerPromptConfirm`:
    - `Create`: call `confirm_create()`, show Info `"Created <name>"` or Error.
    - `Rename`: call `confirm_rename()`; on `Ok((old_path, new_path))`, update `self.buffer` and any `other_docs` whose path matches `old_path` (comparing both raw and canonicalized paths) via `buffer.set_path(Some(new_path.clone()))` (and reset `syntax` if extension changed!), show Info `"Renamed to <name>"`.
    - `Delete`: call `confirm_delete()`, show Info `"Deleted <name>"` or Error.
  - In `Command::PasteText`: when `self.mode == Mode::Explorer` and prompt is `Create` or `Rename`, push non-newline chars into `prompt.prompt`.
  - On successful `:w` (`WriteFile` / `WriteQuit`), if `self.explorer.visible`, call `self.explorer.refresh()`.
  - Add unit tests in `crates/vix-core/src/app.rs` & `command.rs` & `key.rs` for all bindings, serde round-trips, `Ctrl+h`/`Ctrl+l` multi-pane hopping, `ToggleExplorer` 3-state cycle, `ExplorerOpen` (dir expand, file open, vsp/sp), `a`/`r`/`d` popups + open-buffer rename sync + `:w` auto-refresh.
  - Update exhaustive `match mode` arms in `crates/vix-tui` (`theme.rs`, `terminal.rs`, `render.rs`) minimally if needed so workspace compiles cleanly after Task 2 (Task 3 implements full TUI layout, sidebar, and popup rendering).
  - Verify `cargo fmt --all`, `cargo test --workspace --offline`, per-crate `--no-default-features` test & clippy (`-D warnings`). Commit.

---

### Task 3: Docked Sidebar & Floating CRUD Popup Rendering in `vix-tui`

**Files:**
- Modify: `crates/vix-tui/src/layout.rs`
- Modify: `crates/vix-tui/src/terminal.rs`
- Modify: `crates/vix-tui/src/theme.rs`
- Modify: `crates/vix-tui/src/render.rs`

**Interfaces:**
- Consumes: Task 1 & 2's `Mode::Explorer`, `AppState.explorer`, `ExplorerEntry`, `ExplorerPrompt`, `ExplorerPromptKind`.
- Produces:
  - `WorkspaceAreas { pub explorer: Option<Rect>, pub workspace: Rect, pub status: Rect, pub command: Rect }`
  - `pub fn compute_workspace_areas_with_explorer(area: Rect, explorer_visible: bool) -> WorkspaceAreas` (sidebar width `30.min(area.width / 2)` when `explorer_visible && area.width >= 20`, else `None`)
  - Docked sidebar rendering + centered `Clear`-backed floating popup modals (`Create`, `Rename`, `Delete`) + cursor positioning in `render.rs`

- [ ] **Step 1: Update `layout.rs`, `terminal.rs`, and `theme.rs`**
  - In `layout.rs`: add `pub explorer: Option<Rect>` to `WorkspaceAreas`, implement `compute_workspace_areas_with_explorer(area, explorer_visible)`, keep `compute_workspace_areas(area)` calling `compute_workspace_areas_with_explorer(area, false)`. Add layout unit tests (normal width 100 -> 30 + 70, narrow width 40 -> 20 + 20, tiny width 16 -> `None` + 16).
  - In `terminal.rs`: update `sync_viewport` to use `compute_workspace_areas_with_explorer(terminal_area, state.explorer.visible)` and call `state.explorer.set_viewport_height(r.height.saturating_sub(2) as usize)` when `areas.explorer` is `Some(r)`. In `draw_sync`, set cursor style for `Mode::Explorer` (`SteadyBlock`).
  - In `theme.rs`: give `Mode::Explorer` distinct, readable styling in `border_style` and `mode_pill_style` (e.g., `self.syntax_property` teal/cyan with readable `pill_fg`, verifying contrast on all 5 themes including `catppuccin-latte`).

- [ ] **Step 2: Render docked File Explorer sidebar and centered floating CRUD popups in `crates/vix-tui/src/render.rs`**
  - Call `compute_workspace_areas_with_explorer(area, state.explorer.visible)`.
  - When `let Some(exp_rect) = areas.explorer` (and `width >= 4 && height >= 3`):
    - Render rounded `Block` titled `" Files "` (active border `theme.border_style(Mode::Explorer)` when `state.mode == Mode::Explorer`, else `theme.gutter_fg`).
    - Render visible `state.explorer.entries` slice starting at `scroll_top`:
      - Indent `entry.depth * 2` spaces; prefix `"▾ "` (expanded dir), `"▸ "` (collapsed dir), `"  "` or `"● "` (file).
      - Truncate gracefully to inner width (Unicode-safe!).
      - Highlight selected row with `theme.selection_bg` (plus `Modifier::BOLD` when focused in `Mode::Explorer`); style directory names in `theme.normal_accent`.
  - Status bar: show `" EXPLORER "` pill when `state.mode == Mode::Explorer`, and show concise hint `(a:new r:rename d:del .:hidden v/s:split q:close)` in the command/hint area when no error/info message is active.
  - When `let Some(ref prompt) = state.explorer.prompt` and `area.width >= 10 && area.height >= 5`:
    - Render centered floating popup (`width = 50u16.min(area.width.saturating_sub(4))`, `height = 5`, `Clear` widget first so underlying editor/sidebar cells are wiped cleanly!).
    - `Create`: title `" New File / Dir "`, themed accent border, input line + cursor position `frame.set_cursor_position(...)` at grapheme display col, hint `"trailing / for dir  Enter: create  Esc: cancel"`.
    - `Rename`: title `" Rename "`, themed accent border, input line + cursor position, hint `"Enter: rename  Esc: cancel"`.
    - `Delete`: title `" Confirm Delete "`, `theme.error_fg` border, text `"Delete '<name>'?"` (plus `" (directory & contents)"` if `is_dir`), hint `"y: delete  n/Esc: cancel"`.
  - Write `TestBackend` tests in `render.rs`:
    - Docked sidebar rendering with folders (`▸`/`▾`), files, active vs inactive border, and editor pane coexisting cleanly (and split panes coexisting cleanly!).
    - Floating `Create`, `Rename` (verifying `Clear`, input text, and exact cursor position), and `Delete` confirmation popup rendering.
    - Tiny terminal (`width = 16`, `width = 8`) with explorer visible & popup open renders without panic.
  - Run `cargo fmt --all`, `cargo test --workspace --offline`, per-crate `--no-default-features` clippy & tests. Commit.

---

### Task 4: `vix <dir>` Startup & Zero-Dep `vix --update [version]` (`crates/vix`)

**Files:**
- Create: `crates/vix/src/update.rs`
- Modify: `crates/vix/src/main.rs`
- Modify: `crates/vix/tests/cli.rs`

**Interfaces:**
- Consumes: Task 2's `AppState::open_explorer_at(&mut self, dir: PathBuf)`.
- Produces:
  - `update::run_update(requested_version: Option<&str>) -> Result<String, String>`
  - CLI `--update` / `--update <version>` / `--update=<version>`
  - `vix <dir>` startup opening explorer rooted at `<dir>`

- [ ] **Step 1: Implement `crates/vix/src/update.rs` with offline unit tests**
  - Implement:
    - `pub fn current_target() -> Option<&'static str>` (compile-time `cfg!` for `aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`).
    - `pub fn normalize_tag(raw: &str) -> String`
    - `pub fn parse_redirect_tag(effective_url: &str) -> Option<String>`
    - `pub fn extract_checksum_line<'a>(sha256sums: &'a str, tarball: &str) -> Option<&'a str>` (matches exact filename column after whitespace, never regex/substring false match!)
    - `pub fn is_already_up_to_date(current_version: &str, target_tag: &str) -> bool`
    - `pub fn run_update(requested_version: Option<&str>) -> Result<String, String>`:
      - Resolves target & tag (redirect via `curl -fsSLI -o /dev/null -w '%{url_effective}' https://github.com/danielnadar75/vix/releases/latest` when `requested_version` is `None`).
      - Returns `Ok(format!("vix is already up to date ({target_tag})"))` if up to date.
      - Creates unique temp dir under `std::env::temp_dir()` (cleaned up via RAII drop guard!).
      - Downloads `vix-{target_tag}-{target}.tar.gz` and `SHA256SUMS.txt` via `curl -fsSL`.
      - Extracts exact checksum line via `extract_checksum_line`, verifies via `sha256sum -c -` or `shasum -a 256 -c -` (piping expected line on stdin with `current_dir(&tmp_dir)`). Fails cleanly if verification fails or neither checksum tool exists.
      - Extracts archive via `tar -xzf`.
      - Copies extracted `vix` to a sibling temp file next to `std::env::current_exe()` (setting executable mode `0o755` on Unix), then atomically `std::fs::rename(&staged, &exe_path)` (providing a clear permission hint if `PermissionDenied`).
      - If `$HOME/.local/share/man/man1` exists and `man/vix.1` was in the tarball, updates the man page too.
      - Returns `Ok(format!("Updated vix v{} -> {} ({})", env!("CARGO_PKG_VERSION"), target_tag, exe_path.display()))`.
  - Write unit tests for `current_target`, `normalize_tag`, `parse_redirect_tag`, `extract_checksum_line`, and `is_already_up_to_date`.

- [ ] **Step 2: Wire `--update` and `vix <dir>` into `crates/vix/src/main.rs` and update `crates/vix/tests/cli.rs`**
  - Add `mod update;` to `main.rs`.
  - Parse `--update` (optional next non-flag arg as version) and `--update=<version>` -> invoke `update::run_update(...)`, print result on stdout (exit 0) or error on stderr (exit 1).
  - Extract `fn build_startup_state(file_args: &[String], config: &Config) -> Result<AppState, String>`:
    - If `file_args.len() == 1` and `Path::new(&file_args[0]).is_dir()`: create empty buffer `AppState`, call `state.open_explorer_at(canonical_or_path)`, return `Ok(state)`.
    - Otherwise keep exact existing file-loading behavior (returning `Err` on directories mixed with multiple files, missing dirs, or invalid UTF-8).
  - Update `print_help()` to document `--update [VER]`, `<leader>e`, `:Ex`, `vix <dir>`, and M6.1 options (`:set wrap`, `:colo`, `:reload`).
  - Add unit test for `build_startup_state(&[temp_dir], &Config::default())` asserting `state.explorer.visible == true`, `state.mode == Mode::Explorer`, and `state.explorer.root` matches.
  - Update `crates/vix/tests/cli.rs`: assert `--help` contains `--update` and `<leader>e`; test invalid UTF-8, unknown flag, `--log` missing value, and directory mixed with another arg exiting nonzero.
  - Run `cargo fmt --all`, `cargo test --workspace --offline`, per-crate `--no-default-features` clippy & tests. Commit.

---

### Task 5: Docs, `:help`, `man/vix.1`, `README.md`, and Version Bump to `0.2.0`

**Files:**
- Modify: `crates/vix-core/src/help.rs`
- Modify: `README.md`
- Modify: `man/vix.1`
- Modify: `Cargo.toml`
- Modify: `Cargo.lock`

**Interfaces:**
- Consumes: All M7.1 commands, keybindings, and CLI options.

- [ ] **Step 1: Update `:help`, `README.md`, and `man/vix.1`**
  - In `crates/vix-core/src/help.rs`: add `*explorer*` section documenting `<leader>e`, `:Ex` / `:Explorer`, `vix <dir>`, `Ctrl+h`/`Ctrl+l`, `j`/`k`/`gg`/`G`/`Ctrl+d`/`Ctrl+u`, `Enter`/`l`/`h`/`v`/`s`/`.`/`R`/`a`/`r`/`d`/`q`; add `"explorer"` to `HELP_TOPICS` (keep strictly alphabetical!) and aliases `"ex"`, `"filetree"`. Update `help.rs` unit tests.
  - In `README.md`: document File Explorer sidebar, floating `a`/`r`/`d` popups, `vix <dir>`, and `vix --update [version]` (and remove file explorer from any "Not Yet Supported" list if present).
  - In `man/vix.1`: document `--update [VERSION]`, `vix <dir>`, `<leader>e`, `:Ex`, and Explorer keys (preserve trailing newline).

- [ ] **Step 2: Bump workspace version to `0.2.0` and verify `--locked` dual builds**
  - Bump `version = "0.2.0"` in `Cargo.toml`, run `PATH="/home/user/.cargo/bin:$PATH" cargo check --workspace --offline` to update `Cargo.lock`, then verify `cargo check --workspace --offline --locked`.
  - Run `cargo fmt --all -- --check`, dual clippy (`-D warnings`), and dual test suites (`default` + per-crate `--no-default-features`). Commit.
