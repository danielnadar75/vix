# `vix` Milestone 7.2a Implementation Plan (`v0.2.2`)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver `vix`'s Git Paired Workbench (`<leader>g`, `:Git`) — unified left dock (`Files` | `Git`), full-width Continuous Multi-File Diff with Vim/vix-native navigation + `]h`/`[h` & `]f`/`[f` jumps, single-hunk & file staging/unstaging/discarding, floating Commit & Discard popups, and `Enter` jump-to-source — as **`v0.2.2`**.

**Architecture:** `crates/vix-core/src/git.rs` runs `git` CLI commands and parses porcelain status + unified diffs into structured `GitState` (`GitSidebarRow`, `GitDiffFile`, `GitHunk`, `DiffDisplayRow` with exact file/hunk/line/staged metadata ready for M7.2b AI review bubbles). `AppState` holds `git: GitState` and `sidebar: SidebarKind`, exposing `Mode::GitSidebar` and `Mode::GitDiff` over the `serde` `Command` bus. `vix-tui` renders the unified left dock, full-width continuous diff with dual old/new gutters, and centered `Clear`-backed Commit/Discard popups while leaving `SplitNode` splits untouched underneath.

**Tech Stack:** Rust 2024, stdlib `std::process::Command` (`git`), `serde`, `unicode-width`, `ratatui 0.30`, `crossterm 0.29`, optional `tree-sitter 0.25`.

**Spec:** `docs/superpowers/specs/2026-12-14-vix-milestone-7.2a-design.md`

## Global Constraints
- `vix-core` has zero TUI dependencies and `#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]`.
- Zero new Cargo dependencies added across the workspace.
- Every new `Command` variant is `serde::Serialize + Deserialize` and round-trip tested.
- Non-git directories fail gracefully with a clean message (never panicking).
- Both default (`syntax`) AND per-crate `--no-default-features` builds MUST compile and pass `cargo clippy --all-targets --offline --locked -- -D warnings` and `cargo test --offline --locked`.
- Never leave stray `.py` or `.diff` helper files in commits.

## Review Focus
- Unified diff parser (`parse_unified_diff`): handles added files (`/dev/null` -> `b/...`), deleted files (`a/...` -> `/dev/null`), renamed files, binary files, `\ No newline at end of file` markers, multi-hunk files, and single-line hunks (`@@ -5 +5 @@` without `,count`) without panicking or corrupting `old_line`/`new_line` counters.
- Single-hunk staging/unstaging/discarding (`build_hunk_patch`): constructs a valid unified diff patch with file header + hunk header + body (preserving exact ` ` / `+` / `-` lines and trailing newline) that succeeds against real `git apply --cached` / `git apply --cached --reverse` / `git apply --reverse` in temp git repo integration tests!
- Unstaging on a brand-new repository with zero commits (`HEAD` does not exist yet): `git restore --staged` / `git rm --cached` fallback works cleanly without crashing.
- Sidebar switching (`<leader>e` <-> `<leader>g`): only ONE left sidebar is visible at a time (`SidebarKind`), closing Git (`q`) restores the user's untouched `SplitNode` panes cleanly, and narrow terminals (`width < 20`, `height < 6`) never panic when rendering Git sidebar, diff view, or Commit/Discard popups.
- `Mode::GitDiff` Vim motions (`j`/`k` with counts, `gg`/`G`, `Ctrl+d`/`Ctrl+u`, `Ctrl+f`/`Ctrl+b`, `H`/`M`/`L`, `zz`/`zt`/`zb`, `h`/`l`/`0`/`$`, `]h`/`[h`, `]c`/`[c`, `]f`/`[f`) match `vix`'s editor muscle memory seamlessly.

---

### Task 1: Git Engine, Unified Diff Parser, Patch Builder & `GitState` (`crates/vix-core/src/git.rs`)

**Files:**
- Create: `crates/vix-core/src/git.rs`
- Modify: `crates/vix-core/src/lib.rs`

**Interfaces:**
- Consumes: `crate::prompt::PromptState`
- Produces (exported from `vix_core`):
  - `pub enum GitSection { Staged, Unstaged, Untracked }`
  - `pub struct GitFileEntry { pub path: String, pub status_char: char, pub section: GitSection }`
  - `pub enum GitSidebarItem { Header { title: String, count: usize, section: GitSection }, File(GitFileEntry) }`
  - `pub enum DiffLineKind { Context, Added, Removed, Meta }`
  - `pub struct GitDiffLine { pub kind: DiffLineKind, pub old_line: Option<usize>, pub new_line: Option<usize>, pub text: String }`
  - `pub struct GitHunk { pub header: String, pub old_start: usize, pub old_count: usize, pub new_start: usize, pub new_count: usize, pub lines: Vec<GitDiffLine> }`
  - `pub struct GitDiffFile { pub path: String, pub old_path: Option<String>, pub section: GitSection, pub raw_header_lines: Vec<String>, pub additions: usize, pub deletions: usize, pub hunks: Vec<GitHunk>, pub is_binary: bool }`
  - `pub enum DiffDisplayRowKind { FileHeader { file_idx: usize }, HunkHeader { file_idx: usize, hunk_idx: usize }, Line { file_idx: usize, hunk_idx: usize, line_idx: usize }, Blank }`
  - `pub struct DiffDisplayRow { pub kind: DiffDisplayRowKind, pub path: String, pub section: GitSection, pub old_line: Option<usize>, pub new_line: Option<usize> }`
  - `pub enum GitDiscardTarget { File { path: String, section: GitSection }, Hunk { path: String, hunk_header: String, patch: String } }`
  - `pub enum GitPromptKind { Commit, Discard(GitDiscardTarget) }`
  - `pub struct GitPrompt { pub kind: GitPromptKind, pub prompt: PromptState }`
  - `pub struct GitState` with:
    - `pub repo_root: Option<PathBuf>`, `pub branch: String`, `pub active: bool`
    - `pub sidebar_items: Vec<GitSidebarItem>`, `pub sidebar_selected: usize`, `pub sidebar_scroll: usize`, `pub sidebar_height: usize`
    - `pub diff_files: Vec<GitDiffFile>`, `pub diff_rows: Vec<DiffDisplayRow>`, `pub diff_cursor: usize`, `pub diff_scroll: usize`, `pub diff_scroll_x: usize`, `pub diff_height: usize`, `pub diff_width: usize`
    - `pub total_additions: usize`, `pub total_deletions: usize`, `pub prompt: Option<GitPrompt>`
    - Pure parsing & patch functions: `parse_porcelain_status(out: &str) -> Vec<GitFileEntry>`, `parse_unified_diff(out: &str, section: GitSection) -> Vec<GitDiffFile>`, `build_hunk_patch(file: &GitDiffFile, hunk: &GitHunk) -> String`
    - Operations: `open_from(&mut self, dir: &Path) -> Result<(), String>`, `refresh(&mut self) -> Result<(), String>`, `stage_file(&mut self, path: &str) -> Result<String, String>`, `unstage_file(&mut self, path: &str) -> Result<String, String>`, `stage_all(&mut self) -> Result<String, String>`, `unstage_all(&mut self) -> Result<String, String>`, `stage_current_hunk(&mut self) -> Result<String, String>`, `unstage_current_hunk(&mut self) -> Result<String, String>`, `prepare_discard_sidebar(&mut self) -> bool`, `prepare_discard_hunk(&mut self) -> bool`, `confirm_discard(&mut self) -> Result<String, String>`, `open_commit_prompt(&mut self)`, `confirm_commit(&mut self) -> Result<String, String>`, `cancel_prompt(&mut self)`
    - Navigation: `sidebar_move(down: bool, count: usize)`, `sidebar_jump_top()`, `sidebar_jump_bottom()`, `sidebar_half_page(down: bool)`, `selected_sidebar_file() -> Option<&GitFileEntry>`, `sync_diff_to_selected_file()`, `diff_move(down: bool, count: usize)`, `diff_jump_top()`, `diff_jump_bottom()`, `diff_half_page(down: bool)`, `diff_page(down: bool)`, `diff_screen_pos(pos: ViewportAlign)` (or H/M/L), `diff_align_viewport(align: ViewportAlign)`, `diff_scroll_horizontal(delta: isize)`, `diff_scroll_x_start()`, `diff_scroll_x_end()`, `diff_jump_hunk(next: bool)`, `diff_jump_file(next: bool)`, `current_diff_location() -> Option<(PathBuf, usize)>`, `current_diff_line_text() -> Option<String>`

- [ ] **Step 1: Implement `crates/vix-core/src/git.rs` and export from `crates/vix-core/src/lib.rs`**
  - Detect repo root via `git -C <dir> rev-parse --show-toplevel`, branch via `git -C <root> rev-parse --abbrev-ref HEAD` (falling back cleanly on unborn `HEAD` to `symbolic-ref --short HEAD` or `"HEAD"`).
  - Run `git status --porcelain=v1 -uall`, `git diff --cached --no-color`, `git diff --no-color`.
  - For untracked files, synthesize a `GitDiffFile` (`section: GitSection::Untracked`, previewing up to first 500 UTF-8 lines as `DiffLineKind::Added`, or marking `is_binary: true` if non-UTF-8!).
  - `parse_unified_diff`: handle `diff --git`, `new file mode`, `deleted file mode`, `rename from`/`rename to`, `---`/`+++`, `Binary files ... differ`, `@@ -a[,b] +c[,d] @@ ...`, `+`, `-`, ` `, `\ No newline at end of file` accurately!
  - `build_hunk_patch`: emit `raw_header_lines` + hunk `header` + hunk lines (`+`/`-`/` ` prefixed) terminated by `\n`, ensuring `git apply --cached --unidiff-zero -` / `--reverse` works cleanly even when staging one hunk out of a multi-hunk file!
  - `unstage_file`: try `git restore --staged -- <path>`, falling back to `git rm --cached -q -- <path>` if unborn HEAD has no commits yet.
  - `sidebar_selected` skips `GitSidebarItem::Header` rows cleanly so the user's cursor always lands on actual files!
  - `refresh()` preserves approximate `sidebar_selected` file path and `diff_cursor` row/scroll safely clamped.

- [ ] **Step 2: Write comprehensive unit & real temp-git-repo integration tests in `crates/vix-core/src/git.rs`**
  - Pure parser tests: `parse_porcelain_status` (staged+unstaged `MM`, `M `, ` M`, `A `, `D `, `??`, renamed `R `), `parse_unified_diff` (multi-hunk, added, deleted, single-line `@@ -5 +5 @@`, binary, `\ No newline`).
  - Real temp git repo tests (create temp dir, `git init`, `git config user.name/user.email`, `git config commit.gpgsign false`):
    - Modify 2 files (one with 2 separate hunks!) + add 1 untracked file.
    - Verify `open_from` detects branch, lists Staged/Changes/Untracked, builds continuous `diff_rows` with exact `old_line`/`new_line`.
    - Test single-hunk `stage_current_hunk()` stages ONLY hunk 1 while leaving hunk 2 unstaged!
    - Test `unstage_current_hunk()` reverses hunk 1 cleanly!
    - Test `stage_file`, `unstage_file`, `stage_all`, `unstage_all`, `confirm_discard` (both hunk and file), and `confirm_commit` creates a real git commit and clears status!
    - Test `open_from` on a non-git temp dir returns `Err(...)` cleanly without panicking.
  - Run `cargo fmt --all`, `cargo test -p vix-core --offline --locked`, `cargo test -p vix-core --no-default-features --offline --locked`, and clippy (`-D warnings`) on both. Commit.

---

### Task 2: Unified Left Dock (`SidebarKind`), `Mode::GitSidebar` & `Mode::GitDiff`, `Command`s & Vim Motions (`vix-core`)

**Files:**
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/lib.rs`
- Minimal exhaustive match arms in `crates/vix-tui/src/{theme.rs,terminal.rs,render.rs}` so workspace compiles green after Task 2.

**Interfaces:**
- Consumes: Task 1's `GitState`, `GitSection`, `GitSidebarItem`, `DiffDisplayRow`, `GitPrompt`, `GitPromptKind`.
- Produces:
  - `pub enum SidebarKind { None, Files, Git }` (exported from `vix_core`)
  - `Mode::GitSidebar`, `Mode::GitDiff`
  - `ExCommand::Git` (`:Git`, `:git`, `:G`)
  - `Command` variants (`Serialize + Deserialize`):
    - `ToggleGit`, `CloseGit`, `FocusGitSidebar`, `FocusGitDiff`
    - `GitMove { down: bool, count: usize }`, `GitJumpTop`, `GitJumpBottom`, `GitHalfPage { down: bool }`, `GitPage { down: bool }`
    - `GitScreenPos(ViewportAlign)` (for `H`/`M`/`L`), `GitAlignViewport(ViewportAlign)` (for `zz`/`zt`/`zb`)
    - `GitHorizontalScroll(isize)`, `GitLineStart`, `GitLineEnd`
    - `GitJumpHunk { next: bool }`, `GitJumpFile { next: bool }`
    - `GitStage`, `GitUnstage`, `GitStageAll`, `GitUnstageAll`, `GitStartDiscard`, `GitStartCommit`, `GitRefresh`, `GitOpenSelected`, `GitYankLine`
    - `GitPromptChar(char)`, `GitPromptBackspace`, `GitPromptDelete`, `GitPromptMoveLeft`, `GitPromptMoveRight`, `GitPromptHome`, `GitPromptEnd`, `GitPromptConfirm`, `GitPromptCancel`

- [ ] **Step 1: Add `Mode::GitSidebar`, `Mode::GitDiff`, `ExCommand::Git`, `Command` variants, and `KeyMapper` bindings**
  - In `key.rs`:
    - Add `PendingState::BracketOpen` (`[`) and `PendingState::BracketClose` (`]`) for `Mode::GitDiff` so `]h`/`]c` -> `GitJumpHunk { next: true }`, `[h`/`[c` -> `GitJumpHunk { next: false }`, `]f` -> `GitJumpFile { next: true }`, `[f` -> `GitJumpFile { next: false }`.
    - In Normal & Explorer modes: `<leader>g` -> `Command::ToggleGit`.
    - In `Mode::GitSidebar`:
      * `j`/`k`/`Down`/`Up` (with counts) -> `GitMove`, `gg` -> `GitJumpTop`, `G` -> `GitJumpBottom`, `Ctrl+d`/`Ctrl+u` -> `GitHalfPage`
      * `s` -> `GitStage`, `u` -> `GitUnstage`, `S` -> `GitStageAll`, `U` -> `GitUnstageAll`, `x` -> `GitStartDiscard`, `c` -> `GitStartCommit`, `R` -> `GitRefresh`
      * `Enter`/`o` -> `GitOpenSelected`, `Ctrl+l`/`l` -> `FocusGitDiff`, `q`/`<leader>g` -> `CloseGit`, `<leader>e` -> `ToggleExplorer`
    - In `Mode::GitDiff`:
      * Full Vim motions: `j`/`k`/`Down`/`Up` (with counts) -> `GitMove`, `gg` -> `GitJumpTop`, `G` -> `GitJumpBottom`, `Ctrl+d`/`Ctrl+u` -> `GitHalfPage`, `Ctrl+f`/`Ctrl+b` -> `GitPage`, `H`/`M`/`L` -> `GitScreenPos(Top/Center/Bottom)`, `zz`/`zt`/`zb` -> `GitAlignViewport(Center/Top/Bottom)`, `h`/`Left` -> `GitHorizontalScroll(-4)`, `l`/`Right` -> `GitHorizontalScroll(4)`, `0` -> `GitLineStart`, `$` -> `GitLineEnd`, `y` -> `GitYankLine`
      * Diff jumps: `]h`/`]c`, `[h`/`[c`, `]f`, `[f`
      * Git actions: `s`, `u`, `S`, `U`, `x`, `c`, `R`, `Enter` -> `GitOpenSelected`, `Ctrl+h` -> `FocusGitSidebar`, `q`/`<leader>g` -> `CloseGit`, `<leader>e` -> `ToggleExplorer`

- [ ] **Step 2: Wire `SidebarKind` & `GitState` into `AppState` (`crates/vix-core/src/app.rs`)**
  - Add `pub sidebar: SidebarKind` and `pub git: GitState` to `AppState`.
  - Keep `explorer.visible` cleanly synchronized with `sidebar == SidebarKind::Files` (opening Files sets `sidebar = SidebarKind::Files; explorer.visible = true; git.active = false`; opening Git sets `sidebar = SidebarKind::Git; explorer.visible = false; git.active = true`; closing Git sets `sidebar = SidebarKind::None; git.active = false; mode = Mode::Normal` leaving `SplitNode` panes untouched!).
  - In `AppState::handle_key`: when `matches!(self.mode, Mode::GitSidebar | Mode::GitDiff)` and `self.git.prompt.is_some()`:
    - `Commit`: full `PromptState` mid-line editing (`Char`, `Backspace`, `Delete`, `Left`, `Right`, `Home`, `End`, `Enter` -> `GitPromptConfirm`, `Esc` -> `GitPromptCancel`, plus `PasteText` support!).
    - `Discard`: `y`/`Y` -> `GitPromptConfirm`, any other key -> `GitPromptCancel`.
  - `GitOpenSelected`: closes Git diff overlay (`git.active = false; sidebar = SidebarKind::None`), opens the target file in the active editor pane (`OpenFile`), moves cursor to `(target_line.saturating_sub(1), 0)` (clamped to line count), calls `ensure_cursor_visible()`, and enters `Mode::Normal`!
  - `GitYankLine`: copies `git.current_diff_line_text()` into unnamed register + `pending_clipboard_write` (OSC 52) with Info `"Yanked diff line"`.
  - Write unit tests in `command.rs` (serde round-trip of ALL new `Git*` commands + `:Git`/`:G`), `key.rs` (all `GitSidebar` & `GitDiff` Vim motions and `]h`/`[h`/`]f`/`[f`), and `app.rs` (end-to-end paired workbench on a temp git repo: `<leader>g` open, sidebar-to-diff jump sync, `Ctrl+h`/`Ctrl+l` hop, `]h`/`[h` jump, `s` hunk stage, `c` commit popup, `Enter` jump to exact line in editor, `<leader>e` switch from Git to Files, `q` close preserving splits).
  - Run `cargo fmt --all`, dual `--locked` tests & clippy (`-D warnings`). Commit.

---

### Task 3: Render Unified Left Dock (`Files` | `Git`), Full-Width Continuous Diff, and Floating Commit/Discard Popups (`vix-tui`)

**Files:**
- Modify: `crates/vix-tui/src/layout.rs`
- Modify: `crates/vix-tui/src/terminal.rs`
- Modify: `crates/vix-tui/src/theme.rs`
- Modify: `crates/vix-tui/src/render.rs`

**Interfaces:**
- Consumes: Task 1 & 2's `SidebarKind`, `Mode::GitSidebar`, `Mode::GitDiff`, `AppState.git`, `GitSidebarItem`, `DiffDisplayRow`, `GitPrompt`, `icons::entry_icon`.
- Produces:
  - Unified left sidebar rendering for `SidebarKind::Files` and `SidebarKind::Git`
  - Full-width Continuous Diff renderer with dual old/new line-number gutter, colored file banners, `@@` hunk headers, subtle green/red `+`/`-` line highlights, active cursor row highlight, and horizontal scroll offset
  - Centered `Clear`-backed floating **Commit Message** popup (with live cursor!) and **Confirm Discard** popup (red border)

- [ ] **Step 1: Update `theme.rs`, `layout.rs`, and `terminal.rs`**
  - In `theme.rs`: add diff colors (`diff_add_fg`, `diff_add_bg`, `diff_del_fg`, `diff_del_bg`, `diff_hunk_fg`, `diff_header_bg`) across ALL 5 built-in themes (`default`, `catppuccin-mocha`, `catppuccin-latte`, `tokyo-night`, `gruvbox`) with crisp contrast on both dark and light (`catppuccin-latte`) palettes! Also style `Mode::GitSidebar` and `Mode::GitDiff` borders & pills cleanly.
  - In `terminal.rs`: in `sync_viewport`, compute workspace area using `state.sidebar != SidebarKind::None` (matching `render.rs`!), update `state.explorer.set_viewport_height(...)` when `SidebarKind::Files`, and update `state.git.set_viewport_sizes(sidebar_h, diff_w, diff_h)` when `SidebarKind::Git`!

- [ ] **Step 2: Render Git Sidebar, Continuous Multi-File Diff, Status Hints, and Floating Commit/Discard Popups in `crates/vix-tui/src/render.rs`**
  - **Left Dock (`SidebarKind::Git`):**
    - Rounded `Block` titled `format!(" Git ({}) ", state.git.branch)` (active border when `state.mode == Mode::GitSidebar`, else `gutter_fg`).
    - Section headers (`Staged (N)`, `Changes (N)`, `Untracked (N)`) in dim/bold accent; file rows with colored status badge (`M`/`A`/`D`/`?`/`R`) + `icons::entry_icon(...)` + Unicode-safe truncated filename; selected row highlighted with `theme.selection_bg` (+ `BOLD` when focused).
  - **Main Workspace (`state.git.active`):**
    - Renders Continuous Diff across `areas.workspace` (replacing editor panes only while Git workbench is active — editor splits stay untouched when closed!).
    - Rounded `Block` titled `format!(" Continuous Diff ({} files, +{} -{}) ", state.git.diff_files.len(), state.git.total_additions, state.git.total_deletions)` (active border when `state.mode == Mode::GitDiff`, else `gutter_fg`).
    - Empty state when working tree is clean: centered clean message `"Working tree clean — nothing to diff"`.
    - Each visible `DiffDisplayRow` (with subtle current-row marker/bg on `actual_idx == state.git.diff_cursor` so navigation feels just like a Vim buffer!):
      * `FileHeader`: full-width styled banner ` ━━ <path> (+A -D) [Staged|Unstaged|Untracked] ━━ `
      * `HunkHeader`: `@@ ... @@` in `theme.diff_hunk_fg`
      * `Line`: dual gutter (`{:>4} {:>4} │ `, old_line / new_line or blanks) + `+` / `-` / ` ` + horizontally scrolled text (`diff_scroll_x`) with `diff_add_fg`/`diff_add_bg` on Added and `diff_del_fg`/`diff_del_bg` on Removed!
      * `Blank`: clean visual separator row between files.
  - **Status Bar:** `" GIT "` / `" GIT DIFF "` pill + branch name + concise action hint `(]h/[h:hunk s:stage u:unstage x:discard c:commit Enter:edit q:close)`.
  - **Floating Popups (`state.git.prompt`):**
    - `Commit`: centered `Clear`-backed modal `" Git Commit "`, input line with live cursor (`frame.set_cursor_position`), hint `"Enter: commit  Esc: cancel"`.
    - `Discard`: centered `Clear`-backed modal `" Confirm Discard "` with `theme.error_fg` border, target description (file or hunk), hint `"y: discard  n/Esc: cancel"`.
  - Write `TestBackend` tests in `crates/vix-tui/src/render.rs`:
    - Git Paired Workbench rendering (sidebar branch/sections/status letters + continuous diff file banner, hunk header, dual line-number gutter, `+`/`-` green/red styles).
    - Floating Commit popup (with `Clear` + exact cursor placement) and Discard popup.
    - Narrow/tiny terminal safety (`16x8`, `8x4`) with Git workbench + popup open never panics.
  - Run `cargo fmt --all`, dual `--locked` tests & clippy (`-D warnings`). Commit.

---

### Task 4: Docs, `:help git`, `man/vix.1`, `README.md`, and Version Bump to `0.2.2`

**Files:**
- Modify: `crates/vix-core/src/help.rs`
- Modify: `crates/vix/src/main.rs` (`--help` menu)
- Modify: `README.md`
- Modify: `man/vix.1`
- Modify: `Cargo.toml`
- Modify: `Cargo.lock`

**Interfaces:**
- Consumes: All M7.2a commands, modes, and keybindings.

- [ ] **Step 1: Update `:help`, CLI `--help`, `README.md`, and `man/vix.1`**
  - In `crates/vix-core/src/help.rs`: add `*git*` topic documenting `<leader>g`, `:Git`/`:G`, Git Sidebar (`j`/`k`/`s`/`u`/`S`/`U`/`x`/`c`/`Enter`/`Ctrl+l`/`R`/`q`), Continuous Diff Vim motions + `]h`/`[h`/`]f`/`[f`/`s`/`u`/`x`/`c`/`y`/`Enter`/`Ctrl+h`/`q`; insert `"git"` into strictly alphabetical `HELP_TOPICS` and add alias `"diff"` -> `"git"`. Update `help.rs` unit tests.
  - In `crates/vix/src/main.rs`: mention `<leader>g` / `:Git` in `--help`.
  - In `README.md` & `man/vix.1`: document the Git Paired Workbench (Git Sidebar, Continuous Diff, hunk staging/discarding, Commit popup), remove Git diff panel from any "Not Yet Supported" list, keep trailing newline on `man/vix.1`.

- [ ] **Step 2: Bump workspace version to `0.2.2` and verify `--locked` dual builds**
  - Bump `version = "0.2.2"` in `Cargo.toml`, update `Cargo.lock` offline (`cargo check --workspace --offline`), verify `cargo check --workspace --offline --locked`.
  - Run `cargo fmt --all -- --check`, dual clippy (`-D warnings`), and dual test suites (`default` + per-crate `--no-default-features`). Commit.
