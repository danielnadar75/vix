# Vix `v0.6.1` (PR 2) — Sidebar `/` Live Filter & Explorer Clipboard Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver `/` live search/filtering across all four sidebars (`Explorer`, `Workspaces`, `Git`, `Inbox`) and `nvim-tree`-style file/directory Copy (`y`), Cut (`x`), Paste (`p`), and Relative Path Copy (`Y`) in `Explorer`.

**Architecture:** `vix-core` introduces a reusable `SidebarFilterState` (`active`, `editing`, `prompt`, smart-case matching) integrated into `ExplorerState` (bounded recursive pruned-tree search preserving `expanded`), `WorkspacesSidebarState`, `GitState` (`WorkingTree` files + `Commits` log), and `AgentsPanelState`, plus `ExplorerClipboard` (`y`/`x`/`p`/`Y`) with non-destructive collision naming, self/descendant move guards, and open-buffer path rewriting. `vix-tui` renders the `/ <query>` filter bar on the 1-row breather slot (`SidebarLayout::filter_row` at `exp_rect.y + 1`) so `sl.body` height and `sync_viewport` coordinates never shift, sets `SteadyBar` cursor while editing the filter, and renders `[copy]` / `[cut]` badges in `Explorer`.

**Tech Stack:** Rust 2024, `ratatui 0.30`, `crossterm 0.29` (zero new crate dependencies).

**Spec:** `docs/superpowers/specs/2026-12-29-vix-v061-round6-polish-design.md` (§5.6)

## Global Constraints

- `crates/vix-core` MUST have ZERO TUI dependencies (`ratatui`/`crossterm` forbidden) and ZERO `println!`, `eprintln!`, or `dbg!` in non-test code.
- `--no-default-features` MUST compile and pass tests across all 3 crates with zero `tree-sitter` dependencies (`cargo tree -p vix --no-default-features --locked` must contain zero `tree-sitter` lines).
- Never add `#![allow(clippy::...)]` to silence lints; zero `unsafe` blocks.
- Never mutate real `~/.vixrc`, real `~/.local/state/vix/workspaces.json`, or host git config in tests — always use isolated temporary directories.
- Never mention third-party competitor product names anywhere in code, comments, docs, or commit messages.
- `crates/vix-tui` MUST never panic on narrow/tiny terminals (`0x0`, `1x1`, `4x2`) or multi-byte/wide Unicode, and `render.rs` layout areas MUST stay 100% synchronized with `terminal.rs::sync_viewport`.

## Review Focus

1. **Sidebar `/` filter lifecycle (`[EDIT]` -> `Enter` `[NAV]` -> `Esc` clear -> `Esc` leave):** Pressing `/` enters `[EDIT]`; typing filters items live while `Up`/`Down`/`Ctrl+p`/`Ctrl+n` move selection; `Enter` exits `[EDIT]` into `[NAV]` keeping the filter active for `j`/`k`/`Enter`/`v`/`s` (or deactivates completely if query is empty); first `Esc` clears an active filter while keeping focus inside the sidebar, and only a subsequent `Esc` (when no filter is active) leaves/closes the sidebar (pinned Task 1).
2. **Explorer recursive filter non-destructiveness:** Active `/` filtering in `Explorer` must surface matching files inside collapsed subdirectories as a pruned tree without mutating `ExplorerState::expanded`, skipping `.git` and hidden entries when `!show_hidden`, capping walk at `10_000` entries / depth `16`, and restoring exact `expanded` tree state when cleared (pinned Task 1).
3. **Explorer `y`/`x`/`p` safety invariants:** `p` MUST reject copying or moving a directory into itself or any of its descendants (`dest_dir == src || dest_dir.starts_with(&src)`), MUST never overwrite existing files on copy (`foo copy.rs`, `foo copy 2.rs`) or cut (error without data loss), MUST skip symlinks during recursive directory copy so symlink loops cannot hang, and MUST rewrite open buffer paths (both single files and child buffers inside moved directories) on cut+paste (pinned Task 2).
4. **Sidebar layout & cursor parity:** Adding `SidebarLayout::filter_row` at `exp_rect.y + 1` (`height >= 3`) MUST NOT change `tabs_row`, `body`, or `footer_row` coordinates in `compute_sidebar_layout` or `terminal.rs::sync_viewport`, and `cursor_style_for_state` MUST switch to `SteadyBar` when `state.is_sidebar_filter_editing()` is true (pinned Task 3).

---

### Task 1: Sidebar `/` Live Search/Filter Engine Across `Explorer`, `Workspaces`, `Git`, and `Inbox` (`vix-core`)

**Files:**
- Modify: `crates/vix-core/src/prompt.rs`
- Modify: `crates/vix-core/src/explorer.rs`
- Modify: `crates/vix-core/src/workspaces_sidebar.rs`
- Modify: `crates/vix-core/src/git.rs`
- Modify: `crates/vix-core/src/agents_panel.rs`
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/lib.rs`

**Interfaces:**
- Produces:
  - `pub struct SidebarFilterState { pub active: bool, pub editing: bool, pub prompt: PromptState }` in `crates/vix-core/src/prompt.rs` (re-exported from `vix_core`) with helpers: `start_editing(&mut self)`, `confirm_nav(&mut self)`, `clear(&mut self)`, `query(&self) -> &str`, `has_query(&self) -> bool`, and smart-case substring matcher `matches(&self, candidate: &str) -> bool` (case-sensitive if `query` has any uppercase char, else ASCII/Unicode lowercase substring).
  - `pub filter: SidebarFilterState` on `ExplorerState`, `WorkspacesSidebarState`, `GitState`, and `AgentsPanelState`:
    - `ExplorerState`: when `self.filter.has_query()`, `refresh()` walks `self.root` recursively (skipping `.git` always when `!self.show_hidden`, respecting `show_hidden`, bounded to `MAX_FILTER_ENTRIES = 10_000` and `MAX_FILTER_DEPTH = 16`), builds a pruned tree containing matching files/dirs and their ancestor directories (`expanded: true` on ancestors in `self.entries` WITHOUT mutating `self.expanded`), and selects the first directly matching entry if `previous_path` is not among direct matches.
    - `WorkspacesSidebarState`: caches last rebuild snapshot inputs so `apply_filter(&mut self)` works both standalone and via `WorkspaceHub`, filtering `WorkspaceRow` by `name`, `branch_hint`, `group_repo`, or `root_dir.to_string_lossy()`, and omitting empty `SectionHeader`s.
    - `GitState`: keeps unfiltered `all_sidebar_items: Vec<GitSidebarItem>` and `all_commits: Vec<GitCommitEntry>` populated during `refresh()` / `load_commits()`, with `apply_filter(&mut self)` filtering `sidebar_items` (matching `file.path`, keeping section headers with updated matching counts when `>= 1` file matches) and `commits` (matching `short_sha`, `sha`, `subject`, `author`).
    - `AgentsPanelState`: caches `all_summaries: Vec<SessionEntry>` in `rebuild()` and filters `entries` in `apply_filter(&mut self)` by `title`, `workspace_name`, `status.label()`, and `status_msg`.
  - `Command` variants: `SidebarFilterStart`, `SidebarFilterChar(char)`, `SidebarFilterBackspace`, `SidebarFilterDelete`, `SidebarFilterMoveLeft`, `SidebarFilterMoveRight`, `SidebarFilterHome`, `SidebarFilterEnd`, `SidebarFilterConfirm`, `SidebarFilterCancel`.
  - `KeyMapper`: `/` (`!modifiers.has_non_shift()`) in `Mode::Explorer | Mode::WorkspacesSidebar | Mode::GitSidebar | Mode::AgentsSidebar` -> `Command::SidebarFilterStart`.
  - `AppState`: `pub fn active_sidebar_filter(&self) -> Option<&SidebarFilterState>` (based on `self.sidebar` / `self.mode`) and `pub fn is_sidebar_filter_editing(&self) -> bool`; `handle_key` intercepts keys when `is_sidebar_filter_editing()` (`Enter` -> `SidebarFilterConfirm`, `Esc` -> `SidebarFilterCancel`, `Up` / `Ctrl+p` -> move up in active sidebar, `Down` / `Ctrl+n` -> move down in active sidebar, `Backspace`/`Delete`/`Left`/`Right`/`Home`/`End`/`Char` -> filter prompt edits), and when `mode` is one of the 4 sidebar modes with `active_sidebar_filter().is_some_and(|f| f.active)` and `key.code == KeyCode::Esc`, dispatches `Command::SidebarFilterCancel` instead of leaving/closing the sidebar!

- [ ] **Step 1: Write failing unit tests across `explorer.rs`, `workspaces_sidebar.rs`, `git.rs`, `agents_panel.rs`, and `app.rs`**

Add tests verifying:
- `explorer_slash_filter_finds_nested_collapsed_files_and_restores_tree_on_esc`: Create `nested/deep/target_widget.rs` and `other.rs` in temp dir (with `nested` collapsed); press `/` in `Mode::Explorer`, type `widget` -> `target_widget.rs` appears in pruned tree and is selected without mutating `explorer.expanded`; press `Enter` -> locks `[NAV]` (`editing == false, active == true`); press `Esc` -> clears filter (`active == false`), stays in `Mode::Explorer`, and restores collapsed `[nested, other.rs]` tree; press `Esc` again -> returns to `Mode::Normal`.
- `sidebar_slash_filter_works_across_workspaces_git_and_inbox`: Verify `/` + typing + `Enter` + `Esc` filters and restores rows in `Mode::WorkspacesSidebar`, `Mode::GitSidebar` (`WorkingTree` & `Commits`), and `Mode::AgentsSidebar`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core explorer_slash_filter --locked`
Expected: FAIL.

- [ ] **Step 3: Implement `SidebarFilterState` and wire `/` live filtering across all 4 sidebars**

Ensure switching sidebar tabs (`H`/`L` or `<leader>e`/`w`/`g`/`a`) exits `editing` cleanly if another sidebar was mid-edit, and ensure `GitSidebar` selection change on filter refreshes the previewed file/commit diff cleanly.

- [ ] **Step 4: Run `vix-core` clippy & tests**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo clippy -p vix-core --all-targets --locked -- -D warnings && CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core --locked`
Expected: PASS.

- [ ] **Step 5: Commit**

Commit as: `feat(vix-core): add / live search filter across Explorer, Workspaces, Git, and Inbox sidebars`

---

### Task 2: Explorer File/Directory Copy (`y`), Cut (`x`), Paste (`p`), & Relative Path Copy (`Y`) (`vix-core`)

**Files:**
- Modify: `crates/vix-core/src/explorer.rs`
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/lib.rs`

**Interfaces:**
- Consumes: `ExplorerState`, `AppState` open buffers & registers (`set_register` / `sync_system_clipboard`)
- Produces:
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct ExplorerClipboard { pub path: PathBuf, pub is_dir: bool, pub cut: bool }` and `pub enum ExplorerPasteOutcome { Copied { src: PathBuf, dest: PathBuf }, Moved { src: PathBuf, dest: PathBuf, is_dir: bool }, NoopSamePath(PathBuf) }` in `crates/vix-core/src/explorer.rs` (re-exported from `vix_core`).
  - `pub clipboard: Option<ExplorerClipboard>` on `ExplorerState` with `yank_selected(&mut self) -> Option<PathBuf>`, `cut_selected(&mut self) -> Option<PathBuf>`, `selected_relative_path(&self) -> Option<String>` (workspace-relative `/` path), and `paste(&mut self) -> Result<ExplorerPasteOutcome, String>`:
    - Destination directory is `selected.path` if `selected.is_dir`, else `selected.path.parent().unwrap_or(&self.root)` (or `self.root` when `entries` is empty).
    - Rejects missing source path (clearing stale `clipboard`).
    - When `clip.is_dir`, canonicalizes `src` and `dest_dir` (falling back to lexical check) and rejects `dest_canon == src_canon || dest_canon.starts_with(&src_canon)` with `"Cannot copy/move directory into itself"`.
    - Copy (`cut == false`): computes non-colliding destination via `next_copy_path(dest_dir, file_name, is_dir)` (`foo.rs` -> `foo copy.rs` -> `foo copy 2.rs`; dotfiles `.env` -> `.env copy`; dirs `sub` -> `sub copy`); copies regular files via `fs::copy` and directories via bounded recursive helper that skips symlinks (`symlink_metadata().file_type().is_symlink()`), expands `dest_dir`, refreshes, and selects `dest_path` (keeping `clipboard` intact so repeated `p` works!).
    - Cut (`cut == true`): if `dest_path == clip.path`, clears `clipboard` and returns `Ok(NoopSamePath(dest_path))`; if `dest_path.exists()`, returns `Err("Destination already exists")` without clearing `clipboard` or overwriting; moves via `fs::rename` (with recursive copy + remove fallback on `io::ErrorKind::CrossesDevices`), clears `clipboard`, updates `self.expanded` prefixes if a directory moved, refreshes, and selects `dest_path`.
  - `Command` variants: `ExplorerCopy`, `ExplorerCut`, `ExplorerPaste`, `ExplorerCopyRelativePath` mapped to `y`, `x`, `p`, `Y` in `Mode::Explorer` (`crates/vix-core/src/key.rs`).
  - `AppState::rewrite_moved_buffer_paths(&mut self, old_path: &Path, new_path: &Path, is_dir: bool)` updating both `self.buffer` and `self.other_docs` (handling exact file match AND prefix-rewriting open files inside moved/renamed directories — used by both `Command::ExplorerPaste` on `Moved` and `ExplorerPromptKind::Rename`!).
  - `Command::ExplorerCopyRelativePath`: writes relative path into unnamed register `'"'` (and `sync_system_clipboard` when `clipboard` option is enabled) and shows `Copied path: <rel>`.

- [ ] **Step 1: Write failing unit tests in `explorer.rs` and `app.rs`**

Add tests verifying:
- `explorer_copy_paste_file_and_dir_with_collision_naming_and_self_guard`: Copy `alpha.rs` and paste twice in same dir -> creates `alpha copy.rs` and `alpha copy 2.rs` without overwriting `alpha.rs`; copy `pkg/` into `dest/` -> copies nested files while skipping symlinks; copy `pkg/` into `pkg/` or `pkg/sub/` -> rejected with error!
- `explorer_cut_paste_moves_dir_rewrites_open_buffers_and_rejects_conflict`: Open `pkg/mod.rs` in editor buffer, cut `pkg/` (`x`) and paste (`p`) into `archive/` -> `pkg/mod.rs` moves to `archive/pkg/mod.rs`, open buffer's `path()` updates to `archive/pkg/mod.rs`, and `clipboard` clears; also verify `Y` copies `"archive/pkg/mod.rs"` into unnamed register!

- [ ] **Step 2: Run tests to verify they fail**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core explorer_copy_paste --locked`
Expected: FAIL.

- [ ] **Step 3: Implement Explorer clipboard (`y`, `x`, `p`, `Y`) and open-buffer path rewriting**

Ensure `set_root` clears `self.clipboard` when switching explorer roots.

- [ ] **Step 4: Run `vix-core` clippy & tests**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo clippy -p vix-core --all-targets --locked -- -D warnings && CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core --locked`
Expected: PASS.

- [ ] **Step 5: Commit**

Commit as: `feat(explorer): add y/x/p file & directory clipboard and Y relative path yank`

---

### Task 3: Sidebar `/ <query>` Filter Bar, Explorer `[copy]`/`[cut]` Badges, Cursor Sync & Docs (`vix-tui` + Docs)

**Files:**
- Modify: `crates/vix-tui/src/layout.rs`
- Modify: `crates/vix-tui/src/terminal.rs`
- Modify: `crates/vix-tui/src/render.rs`
- Modify: `crates/vix-core/src/help.rs`
- Modify: `README.md`
- Modify: `man/vix.1`

**Interfaces:**
- Consumes: `AppState::active_sidebar_filter()`, `AppState::is_sidebar_filter_editing()`, `ExplorerState::clipboard`
- Produces:
  - `pub filter_row: Option<Rect>` on `SidebarLayout` (`crates/vix-tui/src/layout.rs`: `Some(Rect::new(exp_rect.x, exp_rect.y.saturating_add(1), usable_w, 1))` when `exp_rect.height >= 3`, else `None`), preserving `tabs_row`, `body`, and `footer_row` coordinates 100% unchanged!
  - `cursor_style_for_state` (`crates/vix-tui/src/terminal.rs`): returns `SetCursorStyle::SteadyBar` when `state.is_sidebar_filter_editing()` is `true`.
  - Sidebar filter bar rendering in `crates/vix-tui/src/render.rs`: when `state.active_sidebar_filter()` is `Some(f)` and `f.active`, renders `"  / "` (in `command_accent` when `f.editing`, `fg_muted` when locked `[NAV]`) + `f.query()` on `sl.filter_row` (falling back to `sl.footer_row` if `filter_row.is_none()`), and calls `frame.set_cursor_position(...)` on the prompt cursor when `state.is_sidebar_filter_editing()`!
  - Explorer `[copy]` / `[cut]` badge rendering in `crates/vix-tui/src/render.rs`: when `state.explorer.clipboard` matches `entry.path`, appends `" [copy]"` (in `theme.command_accent`) or `" [cut]"` (in `theme.warning`) with clean width truncation so narrow sidebars never overflow or panic.
  - Updated `:help` (`explorer`, `workspaces`, `git`, `agents`), `README.md`, and `man/vix.1`.

- [ ] **Step 1: Write failing render & cursor tests in `render.rs` and `terminal.rs`**

Add tests verifying:
- `sidebar_filter_renders_slash_bar_and_steady_bar_cursor_without_shifting_body`: Open Explorer (`<leader>e`), press `/`, type `main` -> `filter_row` (`y == tabs_row.y + 1`) renders `/ main`, `cursor_style_for_state` is `SteadyBar`, `sl.body` height matches `sync_viewport`, and `Enter` switches cursor back to `SteadyBlock` while keeping `/ main` visible!
- `explorer_renders_copy_and_cut_badges_and_survives_tiny_terminals`: Press `y` then `x` in `Mode::Explorer` -> renders `[copy]` then `[cut]` on the marked entry, and never panics at `0x0`, `4x2`, or `20x4`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-tui sidebar_filter_renders --locked`
Expected: FAIL.

- [ ] **Step 3: Implement `SidebarLayout::filter_row`, `/ <query>` rendering, `[copy]`/`[cut]` badges, and docs**

Update `help.rs` (`explorer`, `workspaces`, `git`, `agents`), `README.md`, and `man/vix.1` with `/` sidebar filtering and Explorer `y`/`x`/`p`/`Y`.

- [ ] **Step 4: Run full 7-gate verification suite**

```bash
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo fmt --all -- --check
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo clippy --workspace --all-targets --locked -- -D warnings
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test --workspace --locked
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core --no-default-features --locked
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-tui --no-default-features --locked
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix --no-default-features --locked
TREE_OUT="$(CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo tree -p vix --no-default-features --locked)" && ! printf '%s\n' "$TREE_OUT" | grep -q tree-sitter
```
Expected: All 7 checks exit `0`.

- [ ] **Step 5: Commit**

Commit as: `feat(vix-tui,docs): render sidebar / filter bar, Explorer copy/cut badges, and update docs`
