# `vix` Milestone 7.2b Implementation Plan (`v0.2.3`)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver AI-era inline diff review comment bubbles in `Mode::GitDiff` persisted to `<git-dir>/vix-review.json`, plus the `vix review` CLI for human–agent code review, released as **`v0.2.3`**.

**Architecture:** `crates/vix-core/src/review.rs` implements `ReviewStore` / `ReviewComment` / atomic `<git-dir>/vix-review.json` persistence with zero TUI deps. `GitState` loads `ReviewStore` on open/refresh, interleaves `DiffDisplayRowKind::Comment { comment_id }` rows directly beneath anchored diff lines, and exposes comment CRUD + `]m`/`[m` jumps over the `serde` `Command` bus. `vix-tui` renders tinted inline comment strips, file-level open-comment badges, and Add/Edit/Delete popups. `crates/vix/src/review_cli.rs` exposes the `vix review` subcommand for AI agents and humans.

**Tech Stack:** Rust 2024, `serde`, `serde_json` (already locked in `Cargo.lock`), stdlib `git` CLI, `ratatui 0.30`, `crossterm 0.29`.

**Spec:** `docs/superpowers/specs/2026-12-14-vix-milestone-7.2b-design.md`

## Global Constraints
- `vix-core` has zero TUI dependencies and `#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]`.
- Zero new crates added to `Cargo.lock` (keep `--offline --locked` green!).
- Every new `Command` variant is `serde::Serialize + Deserialize` and round-trip tested.
- Both default (`syntax`) AND per-crate `--no-default-features` builds MUST pass `cargo clippy --all-targets --offline --locked -- -D warnings` and `cargo test --offline --locked`.
- NEVER call `run_workflow`, NEVER create stray `.py`/temp scripts, NEVER add `#![allow(clippy::...)]`.

## Review Focus
- Atomic JSON persistence (`ReviewStore::save`) in `<git-dir>/vix-review.json` works in normal repos AND git worktrees (`git rev-parse --git-dir`), ignores missing files cleanly (empty store), and reports corrupt JSON cleanly without panicking.
- Comments whose exact anchored line no longer appears in the updated diff (e.g. after the agent edited lines) still appear under the file's `FileHeader` (never silently orphaned or lost!).
- `x` in `Mode::GitDiff`: when cursor is on a `Comment` row, triggers Delete Comment confirmation popup (NOT hunk discard!); when on a diff line/hunk, triggers Discard Hunk confirmation popup as before!
- `vix review list --json` emits valid JSON array cleanly on stdout with exit 0 (even when 0 comments -> `[]`), and `vix review add file.rs:42 "msg"` validates positive line numbers and rejects empty messages cleanly.
- Narrow terminal safety (`16x8`, `8x4`) when rendering inline comment strips and Add/Edit/Delete comment popups.

---

### Task 1: `ReviewStore` Persistence & `GitState` Inline Comment Rows (`crates/vix-core/src/{review.rs,git.rs,lib.rs}`)

**Files:**
- Create: `crates/vix-core/src/review.rs`
- Modify: `crates/vix-core/src/git.rs`
- Modify: `crates/vix-core/src/lib.rs`

**Interfaces:**
- Produces (exported from `vix_core`):
  - `pub enum ReviewSide { New, Old }` (`#[serde(rename_all = "lowercase")]`)
  - `pub struct ReviewComment { pub id: u64, pub file: String, pub line: usize, pub side: ReviewSide, pub line_text: String, pub author: String, pub body: String, pub resolved: bool, pub created_at: u64 }`
  - `pub struct ReviewStore { pub version: u32, pub next_id: u64, pub comments: Vec<ReviewComment> }`
  - `pub fn resolve_review_store_path(dir: &Path) -> Result<PathBuf, String>` (uses `git -C <dir> rev-parse --git-dir`, resolves relative to `dir`, joins `"vix-review.json"`)
  - `ReviewStore::{load(path), save(path), add(...), edit_body(id, body), set_resolved(id, resolved), toggle_resolved(id), delete(id), clear(only_resolved), open_count_for_file(file), open_count_total(), get(id)}`
  - `DiffDisplayRowKind::Comment { comment_id: u64 }`
  - `GitPromptKind::AddComment { file: String, line: usize, side: ReviewSide, line_text: String }`, `GitPromptKind::EditComment { comment_id: u64 }`, `GitPromptKind::DeleteComment { comment_id: u64 }`
  - `GitState` additions:
    - `pub review_path: Option<PathBuf>`, `pub review: ReviewStore`
    - `pub fn open_comment_prompt(&mut self) -> Result<(), String>` (on a `Comment` row -> `EditComment` pre-filled; on a diff `Line` -> `AddComment` with exact `(file, new_line|old_line, side, line_text)`; on a `FileHeader` -> `AddComment` at line 1)
    - `pub fn confirm_comment_prompt(&mut self) -> Result<String, String>` (validates non-empty body, saves `ReviewStore`, rebuilds `diff_rows`, selects the comment row!)
    - `pub fn toggle_current_comment_resolved(&mut self) -> Result<String, String>`
    - `pub fn prepare_delete_current_comment(&mut self) -> bool`
    - `pub fn confirm_delete_comment(&mut self) -> Result<String, String>`
    - `pub fn diff_jump_comment(&mut self, next: bool)`
    - `pub fn comment_by_id(&self, id: u64) -> Option<&ReviewComment>`

- [ ] **Step 1: Implement `crates/vix-core/src/review.rs` and export from `lib.rs`**
  - Implement `ReviewSide`, `ReviewComment`, `ReviewStore`, and `resolve_review_store_path` (normalizing `file` to forward slashes).
  - Atomic save: write pretty JSON (`serde_json::to_string_pretty`) to sibling `.vix-review.json.tmp.<pid>` and `fs::rename` into place.
  - Missing file on `load()` returns `Ok(ReviewStore::default())` (`version: 1, next_id: 1, comments: []`).
  - Write unit tests covering missing file load, atomic save & reload round-trip, add/edit/toggle/resolve/reopen/delete/clear(resolved vs all), `open_count_for_file`, corrupt JSON error, and `resolve_review_store_path` inside a real temp git repo & non-git dir.

- [ ] **Step 2: Integrate `ReviewStore` into `GitState` in `crates/vix-core/src/git.rs`**
  - On `open_from` and `refresh`: resolve `review_path` and reload `self.review = ReviewStore::load(&path).unwrap_or_default()`.
  - When building `diff_rows` for each `GitDiffFile`:
    - After pushing each `DiffDisplayRowKind::Line`, append any `ReviewComment` matching `(file.path, side, line)` as `DiffDisplayRowKind::Comment { comment_id }`!
    - Also track which comment IDs for `file.path` were placed; any remaining comments for `file.path` whose exact line wasn't in the hunks get placed right under that file's `FileHeader` (on its first occurrence) so no comment is ever lost!
  - Update `prepare_discard_hunk`: if cursor is currently on a `Comment` row, return `false` (Task 2 wires `x` on a `Comment` row to `prepare_delete_current_comment()` instead!).
  - Implement `open_comment_prompt`, `confirm_comment_prompt`, `toggle_current_comment_resolved`, `prepare_delete_current_comment`, `confirm_delete_comment`, `diff_jump_comment`, `comment_by_id`.
  - Write integration tests in `git.rs` using a real temp git repo: add comment on an added line & removed line, reload `GitState` from disk proving persistence in `.git/vix-review.json` (and confirming `git status --porcelain` stays completely clean of `vix-review.json`!), edit comment, toggle resolved, jump `diff_jump_comment(true/false)`, orphan-line fallback under `FileHeader`, and delete comment!
  - Run `cargo fmt --all`, dual `--locked` tests & clippy (`-D warnings`). Commit.

---

### Task 2: Commands, Keybindings & `AppState` Prompt Wiring + Inline Comment Rendering in `vix-tui`

**Files:**
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-tui/src/theme.rs`
- Modify: `crates/vix-tui/src/render.rs`

**Interfaces:**
- Consumes: Task 1's `ReviewComment`, `ReviewStore`, `DiffDisplayRowKind::Comment`, `GitPromptKind::{AddComment, EditComment, DeleteComment}`, and `GitState` comment methods.
- Produces:
  - `Command` variants (`Serialize + Deserialize`): `GitStartComment`, `GitToggleCommentResolved`, `GitStartDeleteComment`, `GitJumpComment { next: bool }`
  - `KeyMapper` bindings in `Mode::GitDiff`: `'m'`/`'i'` -> `GitStartComment`, `'t'`/`' '` -> `GitToggleCommentResolved`, `'D'` -> `GitStartDeleteComment`, `]m` -> `GitJumpComment { next: true }`, `[m` -> `GitJumpComment { next: false }`
  - `GitStartDiscard` (`'x'`): when cursor is on `DiffDisplayRowKind::Comment`, invokes `prepare_delete_current_comment()` cleanly instead of hunk discard!
  - Inline comment strip rendering + sidebar open-comment badge + Add/Edit/Delete comment popups in `vix-tui/src/render.rs`

- [ ] **Step 1: Wire `Command`, `KeyMapper`, and `AppState` in `vix-core`**
  - Add `GitStartComment`, `GitToggleCommentResolved`, `GitStartDeleteComment`, `GitJumpComment { next: bool }` to `Command` and serde round-trip tests in `command.rs`.
  - Add keybindings in `key.rs` (`Mode::GitDiff`: `m`, `i`, `t`, ` `, `D`, `]m`, `[m`) and unit tests in `key.rs`.
  - In `app.rs`:
    - Handle the 4 new commands and smart `GitStartDiscard` (comment row -> delete comment confirm, diff row -> discard hunk confirm).
    - Update `AppState::handle_key` `git.prompt` interception:
      * `GitPromptKind::AddComment { .. } | GitPromptKind::EditComment { .. } | GitPromptKind::Commit` -> full `PromptState` text editing (`Enter`/`Esc`/`Backspace`/`Delete`/`Left`/`Right`/`Home`/`End`/`Char`) + `PasteText`!
      * `GitPromptKind::Discard(_) | GitPromptKind::DeleteComment { .. }` -> `y`/`Y` confirm, anything else cancel!
    - Update `Command::GitPromptConfirm` to dispatch `confirm_comment_prompt()` for `AddComment`/`EditComment` and `confirm_delete_comment()` for `DeleteComment`!
  - Add E2E tests in `app.rs` driving `m` (type comment via `handle_key` + `Enter`), `]m`/`[m`, `t` (toggle resolved), `m` on comment row (edit via `handle_key`), and `x`/`D` + `y` (delete via `handle_key`).

- [ ] **Step 2: Render inline comment bubbles, sidebar count badges, and comment popups in `vix-tui`**
  - In `crates/vix-tui/src/theme.rs`: add `comment_open_bg`, `comment_open_fg`, `comment_resolved_bg`, `comment_resolved_fg` across all 5 themes (`default`, `catppuccin-mocha`, `catppuccin-latte`, `tokyo-night`, `gruvbox`) with crisp readability on both dark and light (`catppuccin-latte`) palettes!
  - In `crates/vix-tui/src/render.rs`:
    - Render `DiffDisplayRowKind::Comment { comment_id }` rows right beneath their anchored diff line as a clean tinted strip (`       │  ▎ 💬 #1 [human] <body>` in nerd mode, `       │  | #1 [human] <body>` in ascii mode; resolved uses `✓` / `[resolved]` with `comment_resolved_*` colors; active cursor row highlighted cleanly!).
    - In the Git Sidebar file rows: append a subtle open-comment count badge (e.g. ` 💬2` or ` [2]` in ascii mode) when `state.git.review.open_count_for_file(&f.path) > 0`.
    - In the Continuous Diff block title: include `, N comments` when `state.git.review.open_count_total() > 0`.
    - Update status hint for `Mode::GitDiff` to include `m:comment ]m/[m:notes t:resolve`.
    - Render floating `Clear`-backed popups for `AddComment` (`" Add Review Comment (<file>:<line>) "`, live cursor), `EditComment` (`" Edit Review Comment #<id> "`, live cursor), and `DeleteComment` (`" Delete Comment #<id>? "`, red border, `"y: delete  n/Esc: cancel"`).
  - Add `TestBackend` tests in `render.rs` verifying inline open & resolved comment strips, sidebar badge, Add/Edit/Delete comment popups + exact cursor placement, and tiny terminal safety (`16x8`, `8x4`).
  - Run `cargo fmt --all`, dual `--locked` tests & clippy (`-D warnings`). Commit.

---

### Task 3: `vix review` CLI for AI Agents & Humans (`crates/vix/src/{review_cli.rs,main.rs}`, `crates/vix/tests/cli.rs`)

**Files:**
- Create: `crates/vix/src/review_cli.rs`
- Modify: `crates/vix/src/main.rs`
- Modify: `crates/vix/tests/cli.rs`

**Interfaces:**
- Consumes: Task 1's `vix_core::review::{ReviewStore, ReviewComment, ReviewSide, resolve_review_store_path}`.
- Produces:
  - `review_cli::run_review_cli(args: &[String], cwd: &Path) -> Result<String, (i32, String)>`
  - `vix review` subcommand intercepted cleanly in `main.rs` (when first CLI arg is `"review"`!)

- [ ] **Step 1: Implement `crates/vix/src/review_cli.rs` and wire into `main.rs`**
  - Subcommands:
    - `list` (default when `vix review` has no subcommand): flags `--json`, `--all`, `--file <path>` (or `--file=<path>`). Default shows open comments only; `--all` shows open + resolved; `--json` outputs clean JSON array (`serde_json::to_string_pretty(&filtered)` — `[]` when empty!).
    - `add <file>:<line> <message...> [--side new|old] [--author <name>]`: parses `<file>:<line>` (validating `line >= 1`), default side `New`, default author `"agent"` (or `"human"`? Wait: CLI is primarily driven by AI agents & scripts, so default `"agent"` when invoked from CLI, overridable via `--author <name>` — super clear distinction between TUI `"human"` and CLI `"agent"`!). Rejects empty message or invalid `<file>:<line>` with exit code 2.
    - `resolve <id>`: marks `#id` resolved, prints confirmation, exit 1 if not found.
    - `reopen <id>`: marks `#id` open, prints confirmation, exit 1 if not found.
    - `delete <id>`: deletes `#id`, prints confirmation, exit 1 if not found.
    - `clear [--resolved]`: deletes all comments (or only resolved comments when `--resolved`), prints count removed.
    - `path`: prints absolute path of `<git-dir>/vix-review.json`.
    - `-h` / `--help` / `help`: prints concise CLI help for humans & AI agents.
  - Note on `main.rs`: intercept `args[0] == "review"` BEFORE standard file/flag parsing (only if `"review"` is not an existing file? No, subcommand `vix review ...` is standard like `git`/`cargo`; if someone literally wants to edit a file named `review` they can run `vix ./review`). Update `print_help()` to document `vix review`!
  - Write unit tests in `review_cli.rs` AND end-to-end subprocess integration tests in `crates/vix/tests/cli.rs` running the real `vix` binary inside a temp git repo: `vix review add`, `vix review list --json` (parse JSON!), `vix review resolve`, `vix review list` (confirms resolved hidden by default, shown with `--all`), `vix review reopen`, `vix review delete`, `vix review clear --resolved`, `vix review path`, and `vix review --help`!
  - Run `cargo fmt --all`, dual `--locked` tests & clippy (`-D warnings`). Commit.

---

### Task 4: Docs, `:help`, `man/vix.1`, `README.md`, and Version Bump to `0.2.3`

**Files:**
- Modify: `crates/vix-core/src/help.rs`
- Modify: `README.md`
- Modify: `man/vix.1`
- Modify: `Cargo.toml`
- Modify: `Cargo.lock`

- [ ] **Step 1: Update `:help`, `README.md`, `man/vix.1`, and bump workspace version to `0.2.3`**
  - In `crates/vix-core/src/help.rs`: update `*git*` section with inline review comment keys (`m`/`i`, `]m`/`[m`, `t`/`Space`, `x`/`D`) and `vix review` CLI; add `"review"` alias -> `"git"` in `find_help_topic_line` and test it.
  - Update `README.md` and `man/vix.1` with Inline Diff Review Bubbles (`.git/vix-review.json`) and `vix review` CLI commands for AI agents (keep trailing newline on `man/vix.1`).
  - Bump `version = "0.2.3"` in `Cargo.toml`, update `Cargo.lock` offline (`cargo check --workspace --offline`), verify `cargo check --workspace --offline --locked`.
  - Run `cargo fmt --all -- --check`, dual `--locked` clippy (`-D warnings`), and dual `--locked` tests. Commit.
