# `vix` Milestone 2 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Upgrade `vix` from a read-only viewer into a usable single-buffer Vim editor with `~` path expansion, Insert mode (red theme), atomic `:w`/`:wq`/`:q!`/`:e!` saving & dirty protection, invertible `Transaction` undo/redo (`u`/`Ctrl+r`), and essential Normal-mode edits/motions (`x`, `dd`, `0`, `$`, `w`/`b`/`e`, `gg`/`G`, `Ctrl+d`/`Ctrl+u`).

**Architecture:** Extend `vix-core` with low-level rope edit primitives, an invertible `EditOp`/`Transaction` `History` engine, and a stateful pending-key `KeyMapper`, routing every mutation through `serde`-serializable `Command` variants in `AppState::dispatch`. Update `vix-tui` to render `Mode::Insert` (red border + ` INSERT ` pill + bar cursor), `[+]` dirty badge, pending keys, and fix M1's horizontal cursor display-column offset; update `vix` CLI to open non-existent paths as new writable buffers.

**Tech Stack:** Rust `1.100.1` (edition `2024`), `ropey`, `serde`, `serde_json` (dev), `toml`, `unicode-segmentation`, `unicode-width`, `ratatui` `0.30`, `crossterm` `0.29` (all cached locally in `~/.cargo/registry` — pass `--offline`).

**Spec:** `docs/superpowers/specs/2026-12-12-vix-milestone-2-design.md`

## Global Constraints

- `crates/vix-core` MUST have zero dependency on `ratatui` or `crossterm`.
- Every editor state mutation MUST go through `vix_core::Command` and `AppState::dispatch(&mut self, Command) -> DispatchOutcome`.
- `Command` and `EditOp` MUST derive `serde::Serialize` and `serde::Deserialize`.
- `TAB_WIDTH = 4`; `InsertTab` inserts `"    "` (4 spaces).
- `expand_tilde` MUST expand `"~"` and `"~/..."` using `$HOME` across CLI startup, `:e`/`:e!`, and `:w`/`:wq`, leaving `~otheruser` untouched.
- Exact Vim error strings: `E32: No file name`, `E37: No write since last change (add ! to override)`, `E471: Argument required: :{cmd} <path>`, `E492: Not a vix command: {cmd}`.
- `:wq` / `:x` MUST NOT quit if saving fails.
- All `vix-core` behavior MUST be unit-testable headlessly without a TTY; `vix-tui` rendering MUST be tested via `ratatui::backend::TestBackend`.
- `cargo clippy --workspace --all-targets --offline -- -D warnings` MUST pass with zero warnings.

## Review Focus

- **`dd` on last line and 1-line buffer:** Deleting the last line of `"a\nb"` must also remove the preceding `\n` (leaving 1 line `"a"`, not a phantom empty line), and `dd` on `"only"` must leave 1 empty line `""` and undo cleanly back to `"only"` (pinned in Task 4).
- **`Backspace` line-join across multi-byte Unicode + Undo (`u`):** Joining line 1 onto a line containing `界`/`👍` via `Backspace` at col 0, pressing `Esc`, and pressing `u` must restore both lines and the exact pre-Insert cursor without char-index corruption (pinned in Task 4).
- **`:wq` on unnamed or unwritable buffer:** Must keep the editor open with `E32: No file name` (or IO error) so unsaved work is never dropped (pinned in Task 4).
- **Revision-exact dirty tracking across save + undo:** `:w` → edit → `u` clears `is_dirty()` so `:q` succeeds without `E37`; `:w` → edit → `:w` → `u` marks `is_dirty() == true` again (pinned in Tasks 2 & 4).
- **Horizontal cursor alignment across tabs/wide chars and Insert EOL:** When `viewport.left_col > 0` on a tabbed/wide-char line, `render.rs` must compute `cx = display_col - viewport.left_col` directly and render the Insert cursor past the last grapheme without panicking (pinned in Task 5).

---

## File Map

| Path | Responsibility |
|------|----------------|
| `crates/vix-core/src/buffer.rs` | `expand_tilde`, `LineEnding`, `SaveInfo`, `BufferError::NoFileName`, `open_or_new`, atomic `save`, char-offset & rope edit helpers, writable default |
| `crates/vix-core/src/history.rs` | `EditOp`, `Transaction`, `History` (undo/redo stacks, Insert-mode grouping, revision-exact `is_dirty`) |
| `crates/vix-core/src/command.rs` | Extended `serde` `Command`, `InsertPosition`, `Motion`, `ExCommand`, `parse_ex_command` (`:w`, `:wq`, `:x`, `:q!`, `:e!`) |
| `crates/vix-core/src/key.rs` | `Mode::Insert`, `KeyCode::Delete`, stateful `KeyMapper` (`pending_keys`, `gg`/`dd`, Insert mode, `Ctrl+r`/`Ctrl+d`/`Ctrl+u`) |
| `crates/vix-core/src/app.rs` | `AppState` with `History`, Insert mode, `x`/`dd`, `u`/`Ctrl+r`, `0`/`$`/`w`/`b`/`e`/`gg`/`G`/`Ctrl+d`/`Ctrl+u`, dirty-protected `:q`/`:e`/`:w`/`:wq`/`:e!` |
| `crates/vix-core/src/lib.rs` | Export `history` module and all new public types |
| `crates/vix-tui/Cargo.toml` | Add `unicode-width.workspace = true` for Command-mode cursor display width |
| `crates/vix-tui/src/input.rs` | Map `crossterm::event::KeyCode::Delete` -> `vix_core::KeyCode::Delete` |
| `crates/vix-tui/src/theme.rs` | Wire `Mode::Insert` to `insert_accent` (red border + red pill) |
| `crates/vix-tui/src/terminal.rs` | `SteadyBar` cursor in `Mode::Insert` and `Mode::Command`, `SteadyBlock` in `Mode::Normal` |
| `crates/vix-tui/src/render.rs` | ` INSERT ` pill, `[+]` dirty badge, pending keys, fix horizontal cursor display-col math & Command cursor width clamp, `TestBackend` tests |
| `crates/vix/src/main.rs` | Use `Buffer::open_or_new` on CLI arg (with `[New]` info message for new files) |
| `crates/vix/tests/cli.rs` | Update CLI tests for writable new-file startup while keeping dir/UTF-8 error assertions |

---

### Task 1: Path Tilde Expansion, Writable/New Buffers, Line Endings & Atomic Save (`vix-core/src/buffer.rs`)

**Files:**
- Modify: `crates/vix-core/src/buffer.rs`
- Modify: `crates/vix-core/src/lib.rs` (re-export `LineEnding`, `SaveInfo`, `expand_tilde`)

**Interfaces:**
- Consumes: existing `Buffer`, `BufferError`, `TAB_WIDTH`
- Produces:
  - `pub fn expand_tilde(path: &Path) -> PathBuf`
  - `pub fn expand_tilde_with_home(path: &Path, home: Option<&std::ffi::OsStr>) -> PathBuf`
  - `pub enum LineEnding { Lf, Crlf }` (`Debug, Copy, Clone, PartialEq, Eq`)
  - `pub struct SaveInfo { pub path: PathBuf, pub lines: usize, pub bytes: usize }` (`Debug, Clone, PartialEq, Eq`)
  - `BufferError::NoFileName` (`Display` -> `"E32: No file name"`)
  - `Buffer` additions/updates:
    - `read_only: bool` (defaults to `false`; `is_read_only(&self) -> bool` returns `self.read_only`)
    - `line_ending(&self) -> LineEnding`
    - `pub fn open_or_new(path: &Path) -> Result<(Self, bool), BufferError>` (expands `~`; normalizes `\r\n` -> `\n` in rope while preserving `LineEnding::Crlf`; `NotFound` -> `Ok((empty_buf_with_expanded_path, true))`)
    - `pub fn save(&mut self, path_override: Option<&Path>) -> Result<SaveInfo, BufferError>` (atomic sibling temp-file + rename with direct-write fallback; expands `~` on override; updates `self.path`)
    - `pub fn char_idx_at(&self, line_idx: usize, grapheme_idx: usize) -> usize` (supports `grapheme_idx == line_grapheme_count` for Insert EOL)
    - `pub fn grapheme_char_range(&self, line_idx: usize, grapheme_idx: usize) -> Option<(usize, usize)>`
    - `pub fn line_char_range_with_newline(&self, line_idx: usize) -> (usize, usize)`
    - `pub fn line_first_non_blank_col(&self, line_idx: usize) -> usize`
    - `pub fn len_chars(&self) -> usize`
    - `pub fn ends_with_newline(&self) -> bool`
    - `pub fn slice_chars(&self, start_char: usize, end_char: usize) -> String`
    - `pub fn insert_chars(&mut self, char_idx: usize, text: &str)`
    - `pub fn remove_chars(&mut self, start_char: usize, end_char: usize)`

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/buffer.rs`**

Update `empty_buffer_has_one_empty_line_and_no_name` to assert `!buf.is_read_only()` and add tests:
```rust
#[test]
fn expand_tilde_expands_home_and_leaves_other_paths_alone() {
    let home = std::ffi::OsStr::new("/home/alice");
    assert_eq!(expand_tilde_with_home(Path::new("~"), Some(home)), PathBuf::from("/home/alice"));
    assert_eq!(expand_tilde_with_home(Path::new("~/notes/a.md"), Some(home)), PathBuf::from("/home/alice/notes/a.md"));
    assert_eq!(expand_tilde_with_home(Path::new("~bob/a.md"), Some(home)), PathBuf::from("~bob/a.md"));
    assert_eq!(expand_tilde_with_home(Path::new("~/a.md"), None), PathBuf::from("~/a.md"));
    assert_eq!(expand_tilde_with_home(Path::new("rel/file.rs"), Some(home)), PathBuf::from("rel/file.rs"));
}

#[test]
fn open_or_new_creates_new_buffer_for_missing_file_and_detects_crlf() {
    // Missing path -> Ok((buf, true)), buf.line_count() == 1, buf.line_ending() == LineEnding::Lf, buf.path() == Some(&missing)
    // Existing CRLF file "hi\r\nbye\r\n" -> Ok((buf, false)), buf.line_ending() == LineEnding::Crlf, buf.line_str(0) == "hi"
    // Directory -> Err(BufferError::IsDirectory(_)); Invalid UTF-8 -> Err(BufferError::InvalidUtf8(_))
}

#[test]
fn save_writes_atomically_preserves_crlf_and_errors_without_filename() {
    // Unnamed buffer save(None) -> Err(BufferError::NoFileName) with Display == "E32: No file name"
    // Empty buffer save(Some(&p)) -> writes 0 bytes
    // LF buffer "hello\nworld" save -> disk bytes == b"hello\nworld\n", SaveInfo { lines: 2, bytes: 12, .. }
    // CRLF buffer loaded from "a\r\nb\r\n" -> save -> disk bytes == b"a\r\nb\r\n"
    // Save with path_override updates buf.path()
}

#[test]
fn char_offset_and_rope_mutation_helpers_handle_unicode_and_eol() {
    // Buffer "a界👍\n  hi":
    // char_idx_at(0, 0) == 0, (0, 1) == 1, (0, 2) == 2, (0, 3) == 3 (EOL), (1, 0) == 4
    // grapheme_char_range(0, 1) == Some((1, 2)), grapheme_char_range(0, 3) == None
    // line_first_non_blank_col(1) == 2
    // insert_chars(2, "X") -> line_str(0) == "a界X👍"
    // remove_chars(2, 3) -> line_str(0) == "a界👍"
}
```
Add stubs so tests compile and fail.

- [ ] **Step 2: Run tests to verify RED**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test -p vix-core buffer::tests --offline`
Expected: FAIL with `not yet implemented`.

- [ ] **Step 3: Implement Task 1 additions in `crates/vix-core/src/buffer.rs` and re-export in `lib.rs`**

Detect `LineEnding::Crlf` on load if text contains `"\r\n"`, then normalize `text.replace("\r\n", "\n")` before building `Rope::from_str`. In `save`, format lines with `"\n"` or `"\r\n"` (0 bytes if `rope.len_bytes() == 0`; ensure single trailing line ending otherwise), write to a unique sibling temp file (`.vix-tmp-<pid>-<atomic_counter>`) and `std::fs::rename`, falling back to `std::fs::write` if temp create/rename fails (removing temp file on error). In `line_char_range_with_newline(line_idx)`, return the exact char range of line `line_idx` including its trailing `\n` (or for the last line when `line_count > 1` and there is no trailing `\n` after it, include the preceding `\n`? Keep `line_char_range_with_newline` purely `[line_start, next_line_start)` and handle the last-line preceding-`\n` explicitly in `AppState::DeleteLine` so the helper has one simple, unambiguous contract!).

- [ ] **Step 4: Run tests and clippy**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline && PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings`
Expected: All workspace tests PASS, 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core/src/buffer.rs crates/vix-core/src/lib.rs
git commit -m "feat(vix-core): add tilde expansion, writable/new buffers, CRLF-preserving atomic save, and rope edit helpers"
```

---

### Task 2: Invertible `EditOp`, `Transaction` & `History` (`vix-core/src/history.rs`)

**Files:**
- Create: `crates/vix-core/src/history.rs`
- Modify: `crates/vix-core/src/buffer.rs` (add `pub fn apply_edit(&mut self, op: &crate::history::EditOp)`)
- Modify: `crates/vix-core/src/lib.rs` (export `pub mod history;` and re-export `EditOp`, `Transaction`, `History`)

**Interfaces:**
- Consumes: `Buffer::insert_chars`, `Buffer::remove_chars`, `Cursor`
- Produces:
  - `pub enum EditOp { Insert { char_idx: usize, text: String }, Delete { char_idx: usize, text: String } }` (`Serialize, Deserialize, Debug, Clone, PartialEq, Eq`) with `pub fn invert(&self) -> Self`
  - `Buffer::apply_edit(&mut self, op: &EditOp)`
  - `pub struct Transaction { pub ops: Vec<EditOp>, pub before_cursor: Cursor, pub after_cursor: Cursor, pub revision_before: u64, pub revision_after: u64 }`
  - `pub struct History` (`Default`, `Debug`) with:
    - `pub fn new() -> Self`
    - `pub fn is_dirty(&self) -> bool`
    - `pub fn mark_saved(&mut self)`
    - `pub fn begin_group(&mut self, before_cursor: Cursor)`
    - `pub fn record_op(&mut self, op: EditOp, before_cursor: Cursor, after_cursor: Cursor)`
    - `pub fn commit_group(&mut self, final_cursor: Cursor)`
    - `pub fn undo(&mut self, buffer: &mut Buffer) -> Option<Cursor>`
    - `pub fn redo(&mut self, buffer: &mut Buffer) -> Option<Cursor>`

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/history.rs`**

Create stub `history.rs` + `Buffer::apply_edit` and write tests:
```rust
#[test]
fn single_edit_undo_redo_and_serde_round_trip() {
    // Apply EditOp::Insert { char_idx: 0, text: "hi" } -> buffer "hi", is_dirty() == true
    // undo -> buffer "", cursor restored to (0, 0), is_dirty() == false
    // redo -> buffer "hi", cursor restored to after_cursor, is_dirty() == true
    // serde_json round-trip for both Insert and Delete variants
}

#[test]
fn insert_group_collapses_multiple_ops_into_single_undo_and_drops_empty_groups() {
    // begin_group(0,0) -> commit_group(0,0) -> undo returns None, is_dirty() == false
    // begin_group(0,0) -> insert 'a', insert 'b', delete 'b', insert 'c' -> commit_group(0,1)
    // buffer == "ac"; single undo restores "" and cursor (0,0); single redo restores "ac" and cursor (0,1)
}

#[test]
fn new_edit_clears_redo_and_dirty_tracks_saved_revision_exactly() {
    // Edit 1 -> mark_saved() -> is_dirty() == false
    // Edit 2 -> is_dirty() == true -> undo -> is_dirty() == false (back at saved_revision!)
    // undo again (before saved_revision!) -> is_dirty() == true!
    // redo -> is_dirty() == false; Edit 3 -> redo returns None (redo cleared)
}
```

- [ ] **Step 2: Run tests to verify RED**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test -p vix-core history::tests --offline`
Expected: FAIL with `not yet implemented`.

- [ ] **Step 3: Implement `EditOp`, `Transaction`, `History`, and `Buffer::apply_edit`**

Note on `record_op` when `active_group` is `None`: capture `before_cursor`! To make single-op transactions record the exact `before_cursor`, either give `History` a dedicated `pub fn record_single(&mut self, op: EditOp, before_cursor: Cursor, after_cursor: Cursor)` OR pass `before_cursor` to `record_op(&mut self, op: EditOp, before_cursor: Cursor, after_cursor: Cursor)` (ignoring `before_cursor` when inside an active group since `begin_group` already captured it). **Use `record_op(&mut self, op: EditOp, before_cursor: Cursor, after_cursor: Cursor)`** so both grouped and standalone calls share one clean method with exact cursor restoration!

- [ ] **Step 4: Run tests and clippy**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline && PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings`
Expected: All tests PASS, 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core/src/history.rs crates/vix-core/src/buffer.rs crates/vix-core/src/lib.rs
git commit -m "feat(vix-core): add invertible EditOp, Transaction, and History undo/redo engine"
```

---

### Task 3: Extended `Mode`, `KeyCode`, Stateful `KeyMapper`, `Command` Bus & Ex-Commands (`vix-core`)

**Files:**
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/lib.rs` (re-export `InsertPosition`, `Motion`)
- Modify: `crates/vix-core/src/app.rs` (minimal signature compatibility updates for `OpenFile { path, force }` / `Quit { force }` / new variants so workspace compiles & existing M1 tests pass before Task 4 implements full M2 dispatch)
- Modify: `crates/vix-tui/src/theme.rs`, `crates/vix-tui/src/render.rs`, `crates/vix-tui/src/terminal.rs` (minimal exhaustive `Mode::Insert` match arms so workspace compiles cleanly before Task 5 builds full Insert UI)

**Interfaces:**
- Consumes: existing `command.rs`, `key.rs`
- Produces:
  - `pub enum Mode { Normal, Insert, Command }`
  - `pub enum KeyCode { Char(char), Enter, Esc, Backspace, Delete, Tab, Left, Right, Up, Down, F(u8) }`
  - `pub enum InsertPosition { BeforeCursor, AfterCursor, LineStartNonBlank, LineEnd, OpenBelow, OpenAbove }` (`Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq`)
  - `pub enum Motion { LineStart, LineEnd, WordForward, WordBackward, WordEnd, FileStart, FileEnd, HalfPageDown, HalfPageUp }` (`Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq`)
  - `Command` (all `Serialize, Deserialize`):
    - `Move(Direction)`
    - `Motion(Motion)`
    - `EnterInsertMode(InsertPosition)`
    - `ExitInsertMode`
    - `InsertChar(char)`
    - `InsertNewline`
    - `InsertTab`
    - `Backspace`
    - `DeleteCharForward`
    - `DeleteCharUnderCursor`
    - `DeleteLine`
    - `Undo`
    - `Redo`
    - `OpenFile { path: PathBuf, force: bool }`
    - `ReloadFile { force: bool }`
    - `SaveFile { path: Option<PathBuf> }`
    - `SaveAndQuit { path: Option<PathBuf> }`
    - `EnterCommandMode`
    - `CancelCommandMode`
    - `CommandPushChar(char)`
    - `CommandBackspace`
    - `SubmitCommandLine`
    - `ExecuteExCommand(String)`
    - `SetViewportSize { width: u16, height: u16 }`
    - `Quit { force: bool }`
  - `pub enum ExCommand { Quit { force: bool }, Write(Option<PathBuf>), WriteQuit(Option<PathBuf>), Edit { path: PathBuf, force: bool }, Reload { force: bool }, Empty }`
  - `KeyMapper`:
    - `pub fn map(&mut self, mode: Mode, event: KeyEvent) -> Option<Command>`
    - `pub fn pending_keys(&self) -> Option<&str>`
    - `pub fn clear_pending(&mut self)`

- [ ] **Step 1: Write failing unit tests in `command.rs` and `key.rs`**

Update existing M1 tests for `Quit { force: false }` / `Edit { path, force: false }` and `&mut mapper`, and add tests:
```rust
// In command.rs:
#[test]
fn parse_ex_command_supports_write_wq_x_force_quit_and_force_edit() {
    assert_eq!(parse_ex_command("q"), Ok(ExCommand::Quit { force: false }));
    assert_eq!(parse_ex_command("q!"), Ok(ExCommand::Quit { force: true }));
    assert_eq!(parse_ex_command("quit!"), Ok(ExCommand::Quit { force: true }));
    assert_eq!(parse_ex_command("w"), Ok(ExCommand::Write(None)));
    assert_eq!(parse_ex_command("write ~/my file.rs"), Ok(ExCommand::Write(Some(PathBuf::from("~/my file.rs")))));
    assert_eq!(parse_ex_command("wq"), Ok(ExCommand::WriteQuit(None)));
    assert_eq!(parse_ex_command("wq out.txt"), Ok(ExCommand::WriteQuit(Some(PathBuf::from("out.txt")))));
    assert_eq!(parse_ex_command("x"), Ok(ExCommand::WriteQuit(None)));
    assert_eq!(parse_ex_command("xit"), Ok(ExCommand::WriteQuit(None)));
    assert_eq!(parse_ex_command("e!"), Ok(ExCommand::Reload { force: true }));
    assert_eq!(parse_ex_command("e! ~/notes.md"), Ok(ExCommand::Edit { path: PathBuf::from("~/notes.md"), force: true }));
    assert_eq!(parse_ex_command("q! extra").unwrap_err().to_string(), "E492: Not a vix command: q! extra");
}

// Update command_serde_round_trip to include EVERY new Command variant!

// In key.rs:
#[test]
fn normal_mode_maps_insert_entries_edits_motions_and_pending_gg_dd() {
    // i/a/I/A/o/O -> EnterInsertMode(...)
    // x -> DeleteCharUnderCursor, u -> Undo, Ctrl+r -> Redo
    // 0/$ / w/b/e / G / Ctrl+d / Ctrl+u -> Motion(...)
    // 'g' -> None, pending_keys() == Some("g"); second 'g' -> Some(Motion(FileStart)), pending_keys() == None
    // 'd' -> None, pending_keys() == Some("d"); second 'd' -> Some(DeleteLine), pending_keys() == None
    // 'g' then 'x' -> None, pending_keys() == None (invalid follow-up clears pending!)
    // 'd' then Esc -> None, pending_keys() == None
}

#[test]
fn insert_mode_maps_chars_edit_keys_arrows_and_esc() {
    // Char('a') -> InsertChar('a'), Char('A')+SHIFT -> InsertChar('A'), Char('a')+CTRL -> None
    // Enter -> InsertNewline, Tab -> InsertTab, Backspace -> Backspace, Delete -> DeleteCharForward
    // Left/Right/Up/Down -> Move(...), Esc -> ExitInsertMode
}
```

- [ ] **Step 2: Run tests to verify RED**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test -p vix-core --offline`
Expected: FAIL (missing variants / failing assertions).

- [ ] **Step 3: Implement `command.rs`, `key.rs`, re-exports, and minimal exhaustive-match compatibility in `app.rs` / `vix-tui`**

Note on `KeyMapper::map` for shifted keys in Normal mode: `I`, `A`, `O`, `G`, `$`, `:` arrive with `modifiers.shift == true` (or `false` on some terminals), so match `KeyCode::Char('I')` / `KeyCode::Char('A')` / `KeyCode::Char('O')` / `KeyCode::Char('G')` / `KeyCode::Char('$')` / `KeyCode::Char(':')` whenever `!event.modifiers.has_non_shift()`; match lowercase `h/j/k/l/i/a/o/x/u/w/b/e/g/d/0` with `!event.modifiers.has_non_shift() && !event.modifiers.shift`. Match `Ctrl+r`, `Ctrl+d`, `Ctrl+u` with `event.modifiers.ctrl && !event.modifiers.alt && !event.modifiers.super_key`. Store `pending: Option<PendingKey>` (`G`, `D`) returning `Some("g")` / `Some("d")` from `pending_keys()`.

- [ ] **Step 4: Run full workspace tests and clippy**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline && PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings`
Expected: All workspace tests PASS, 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core crates/vix-tui
git commit -m "feat(vix-core): extend Mode, KeyMapper pending sequences, Command bus, and ex-command parser"
```

---

### Task 4: `AppState` Insert Mode, Editing, Undo/Redo, Motions & Dirty-Protected Ex-Commands (`vix-core/src/app.rs`)

**Files:**
- Modify: `crates/vix-core/src/app.rs`

**Interfaces:**
- Consumes: `Buffer` (all Task 1 methods), `History`, `EditOp` (Task 2), `Command`, `InsertPosition`, `Motion`, `ExCommand`, `KeyMapper` (Task 3)
- Produces:
  - `AppState.history: History`
  - `pub fn is_dirty(&self) -> bool`
  - Complete `AppState::dispatch(&mut self, Command) -> DispatchOutcome` implementing all M2 commands, modes, motions, undo/redo, and ex-commands.

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/app.rs`**

Add comprehensive TDD tests covering every M2 behavior and all core Review Focus items:
```rust
#[test]
fn insert_mode_entries_typing_enter_tab_backspace_delete_and_single_undo() {
    // Test i, a, I, A, o, O cursor placement and Insert-mode bounds (col == line_len)
    // Type "hello", Tab ("    "), Enter, "world", Esc -> single Undo reverts entire Insert session!
    // Redo restores it; Esc moves cursor back 1 cell into Normal bounds
}

#[test]
fn backspace_line_join_across_unicode_and_undo_restores_exact_state() {
    // Buffer "a界👍\nxy": enter Insert at (1, 0), Backspace joins -> "a界👍xy" with cursor at (0, 3)
    // Esc -> Undo -> restores "a界👍\nxy" and cursor (1, 0)!
}

#[test]
fn x_and_dd_handle_middle_last_line_and_single_line_buffers_with_undo() {
    // "abc": x at col 1 -> "ac", undo -> "abc"
    // "a\nb\nc": dd on line 1 -> "a\nc" (2 lines); dd on last line ("c") -> "a" (1 line, no phantom blank line!)
    // dd on 1-line buffer "a" -> "" (1 empty line), undo -> "a"
}

#[test]
fn motions_line_word_file_and_half_page() {
    // "  foo_bar, baz!\n\nend":
    // 0 -> col 0, $ -> last col
    // w steps: "foo_bar" -> "," -> "baz" -> "!" -> empty line (1,0) -> "end" (2,0)
    // b steps backward cleanly across lines to (0,0)
    // e steps to end of "foo_bar", ",", "baz", "!", "end"
    // G -> last line, gg -> line 0
    // Ctrl+d / Ctrl+u on 20-line buffer with viewport height 6 moves by 3 lines and clamps at bounds
}

#[test]
fn dirty_protection_save_wq_force_quit_and_force_reload() {
    // Edit buffer -> is_dirty() == true
    // :q -> Continue + error "E37: No write since last change (add ! to override)"
    // :e other -> Continue + E37 error (buffer preserved!)
    // :wq on unnamed buffer -> Continue + error "E32: No file name" (does NOT quit!)
    // :w <temp_path> -> saves file, is_dirty() == false, Info message contains "written"
    // Edit again -> u (undo back to saved!) -> is_dirty() == false -> :q returns Quit!
    // Edit -> :wq <temp_path> -> writes new content and returns Quit!
    // Edit -> :e! reloads disk content, clears dirty; Edit -> :q! returns Quit!
    // :e <nonexistent_path> -> opens empty writable buffer bound to path with "[New]" info message!
}
```

- [ ] **Step 2: Run tests to verify RED**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test -p vix-core app::tests --offline`
Expected: FAIL on the new tests.

- [ ] **Step 3: Implement full M2 `AppState::dispatch` in `crates/vix-core/src/app.rs`**

Key invariants to keep spotless:
- **Cursor bounds helper:** `max_col_for_mode(&self, line_idx)` returns `line_grapheme_count` in `Mode::Insert` and `line_grapheme_count.saturating_sub(1)` in `Mode::Normal`.
- **`EnterInsertMode(pos)`:** `self.key_mapper.clear_pending()`, capture `before = self.cursor.clone()`, `self.history.begin_group(before)`, set `self.mode = Mode::Insert`, then:
  - `BeforeCursor` (`i`): col unchanged
  - `AfterCursor` (`a`): `col = (col + 1).min(line_len)`
  - `LineStartNonBlank` (`I`): `col = buffer.line_first_non_blank_col(line)`
  - `LineEnd` (`A`): `col = line_len`
  - `OpenBelow` (`o`): insert `"\n"` at `char_idx_at(line, line_len)`, move to `(line + 1, 0)`, record op in active group
  - `OpenAbove` (`O`): insert `"\n"` at `char_idx_at(line, 0)`, move to `(line, 0)`, record op in active group
- **`ExitInsertMode`:** set `self.mode = Mode::Normal`, `col = col.saturating_sub(1)` clamped to Normal max col, update `desired_display_col`, call `self.history.commit_group(self.cursor.clone())`.
- **`DeleteLine` (`dd`):**
  - If `line_count == 1`: delete `[0, line_len_chars)` (no-op if already empty).
  - Else if `line + 1 < line_count`: delete `line_char_range_with_newline(line)` (removes line + its `\n`).
  - Else (deleting the last line of a multi-line buffer): delete from the `\n` at the end of `line - 1` through the end of `line` (plus any trailing `\n` at EOF if present, or wait — if the rope ends with `\n`, deleting `[line_start, rope_len)` leaves `line - 1`'s `\n` intact, which keeps `line_count == old - 1` cleanly! If the rope does NOT end with `\n`, delete `[line_start - 1, rope_len)` so `line - 1`'s `\n` is removed and no phantom blank line remains! Verify both `"a\nb\n"` and `"a\nb"` in the unit test!).
- **`Undo` / `Redo`:** apply via `self.history.undo(&mut self.buffer)` / `redo`, restore returned cursor (clamped to Normal bounds), update `desired_display_col` + `ensure_cursor_visible()`; if `None`, set `MessageKind::Info` `"Already at oldest change"` / `"Already at newest change"`.
- **Word motions (`w`/`b`/`e`):** classify graphemes (`Whitespace`, `Word` = alphanumeric or `_`, `Punctuation`); iterate cleanly across line boundaries without panicking on empty lines or EOF.
- **Ex-commands:**
  - `OpenFile { path, force }`: check `!force && self.is_dirty()` -> `E37`; else call `Buffer::open_or_new(&path)` (which expands `~`), replace `buffer`, reset `history = History::new()`, `cursor`, `viewport` scroll; if `is_new`, set info message `format!("\"{}\" [New]", self.buffer.display_name())`.
  - `ReloadFile { force }`: if `!force && self.is_dirty()` -> `E37`; if `self.buffer.path()` is `None` -> `E32: No file name`; else reload that path via `Buffer::open_or_new` and reset `history`/`cursor`/`viewport`.
  - `SaveFile { path }`: call `self.buffer.save(path.as_deref())`; on `Ok(info)` call `self.history.mark_saved()` and set Info message `format!("\"{}\" {}L, {}B written", info.path.display(), info.lines, info.bytes)`; on `Err(e)` set Error message.
  - `SaveAndQuit { path }`: run same save logic; return `DispatchOutcome::Quit` ONLY on `Ok(_)`.

- [ ] **Step 4: Run tests and clippy**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline && PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings`
Expected: All workspace tests PASS, 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core/src/app.rs
git commit -m "feat(vix-core): implement Insert mode, editing, undo/redo, motions, and dirty-protected ex-commands"
```

---

### Task 5: `vix-tui` Insert Theme/Chrome, Pending Keys, Cursor Fixes & `vix` CLI New-File Startup

**Files:**
- Modify: `crates/vix-tui/Cargo.toml` (add `unicode-width.workspace = true`)
- Modify: `crates/vix-tui/src/input.rs`
- Modify: `crates/vix-tui/src/theme.rs`
- Modify: `crates/vix-tui/src/terminal.rs`
- Modify: `crates/vix-tui/src/render.rs`
- Modify: `crates/vix/src/main.rs`
- Modify: `crates/vix/tests/cli.rs`

**Interfaces:**
- Consumes: `vix_core::{AppState, Buffer::open_or_new, KeyCode::Delete, Mode::Insert, KeyMapper::pending_keys}`
- Produces:
  - Complete Insert-mode TUI rendering (red border, bold ` INSERT ` pill, `[+]` dirty badge, pending keys indicator, `SteadyBar` cursor, accurate horizontal display-col cursor math, Unicode-safe clamped Command-mode cursor)
  - `vix <nonexistent_path>` CLI opening a writable new buffer (`~` expanded)

- [ ] **Step 1: Write failing tests in `vix-tui` (`input.rs`, `render.rs`) and update `crates/vix/tests/cli.rs`**

```rust
// In crates/vix-tui/src/input.rs:
// Assert crossterm KeyCode::Delete maps to Some(TuiInput::Key(KeyEvent::plain(KeyCode::Delete)))

// In crates/vix-tui/src/render.rs:
#[test]
fn renders_insert_mode_red_border_pill_dirty_badge_and_eol_cursor() {
    // Buffer "hi", EnterInsertMode(LineEnd), InsertChar('!') -> "hi!", cursor at (0, 3) (past EOL!)
    // Assert status line contains " INSERT " and "[+]" and NOT "[RO]"
    // Assert top-left border cell fg == theme.insert_accent (red!)
    // Assert hardware cursor == Some((layout.text.x + 3, layout.text.y))
}

#[test]
fn renders_normal_cursor_aligned_when_scrolled_past_tabs_and_wide_chars() {
    // Buffer "\t界abcd", SetViewportSize { width: 6, height: 4 }
    // Move Right x4 (onto 'c': grapheme 4, display col 4 + 2 + 2 = 8)
    // viewport.left_col == 3; display_col (8) - left_col (3) == 5 ->
    // Assert hardware cursor == Some((layout.text.x + 5, layout.text.y))!
}

#[test]
fn renders_pending_key_indicator_and_clamps_long_unicode_command_cursor() {
    // In Normal mode press 'g' -> status line contains "g" on the right
    // In Command mode push 50 wide chars '界' into 20-col terminal -> render succeeds without panic
    // and cursor x <= layout.command.x + layout.command.width - 1
}

// In crates/vix/tests/cli.rs:
// Keep directory, invalid UTF-8, extra args, --help, --version tests!
// Verify missing file no longer fails at CLI validation (note: non-TTY exit only happens if terminal init fails,
// so keep CLI error tests focused on directory, invalid UTF-8, and invalid arg count; add a Buffer::open_or_new
// unit test in vix-core for non-existent path + tilde expansion).
```

- [ ] **Step 2: Run tests to verify RED**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test -p vix-tui --offline`
Expected: FAIL on the new `input.rs` and `render.rs` tests.

- [ ] **Step 3: Implement `vix-tui` updates and `crates/vix/src/main.rs` updates**

- `input.rs`: map `crossterm::event::KeyCode::Delete => KeyCode::Delete`.
- `theme.rs`: `Mode::Insert => Style::default().fg(self.insert_accent)` for border, `Style::default().bg(self.insert_accent).fg(Color::Black)` (or high-contrast bold) for pill.
- `terminal.rs`: `Mode::Normal => SetCursorStyle::SteadyBlock`, `Mode::Insert | Mode::Command => SetCursorStyle::SteadyBar`.
- `render.rs`:
  - Status bar: `Mode::Insert => " INSERT "`, show `" [+]"` when `state.is_dirty()`, `" [RO]"` only when `state.buffer.is_read_only()`, and include `state.key_mapper.pending_keys()` (e.g. `format!("{}  {}:{} ", pending, line, col)` when `Some(pending)`).
  - Cursor placement for `Mode::Normal | Mode::Insert`:
    ```rust
    let display_col = state.buffer.display_col_for_grapheme(cursor.line, cursor.col);
    if display_col >= viewport.left_col {
        let cx = (display_col - viewport.left_col) as u16;
        if cx < layout.text.width {
            frame.set_cursor_position((layout.text.x + cx, layout.text.y + (cursor.line - viewport.top_line) as u16));
        }
    }
    ```
  - Cursor placement for `Mode::Command`: use `UnicodeWidthStr::width(state.command_input.as_str())`, add 1 for `:`, clamp to `layout.command.width.saturating_sub(1)`.
- `crates/vix/src/main.rs`:
  - Call `Buffer::open_or_new(&path)` when a CLI `<path>` is given. If `Ok((buf, is_new))`, construct `AppState` and if `is_new` (and no `~/.vixrc` startup warning already set), set `state.set_message(MessageKind::Info, format!("\"{}\" [New]", state.buffer.display_name()))`. On `Err(e)` (directory, invalid UTF-8, permission error), print `vix: {e}` to `stderr` and exit `1`.

- [ ] **Step 4: Run full workspace verification**

Run:
```bash
PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline
PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings
PATH="/home/user/.cargo/bin:$PATH" cargo build --release --offline
```
Expected: All unit, `TestBackend`, and CLI integration tests PASS; 0 clippy warnings; release binary builds cleanly at `target/release/vix`.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-tui crates/vix Cargo.lock
git commit -m "feat(vix-tui,vix): wire Insert mode red theme, dirty/pending indicators, cursor fixes, and new-file CLI startup"
```
