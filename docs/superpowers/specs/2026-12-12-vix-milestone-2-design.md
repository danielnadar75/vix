# `vix` — Milestone 2 Design (Insert Mode, Saving, Undo/Redo & Core Vim Motions)

**Date:** 2026-12-12  
**Status:** Approved  
**Scope:** Milestone 2 — turning `vix` from a read-only viewer into a usable single-buffer Vim editor

---

## 1. Intent & Why

Milestone 1 established the decoupled 3-crate Rust workspace (`vix-core`, `vix-tui`, `vix`), Kitty Keyboard Protocol support, and read-only `hjkl` + `:e`/`:q` navigation. Milestone 2 makes `vix` genuinely usable for editing real files day to day while establishing the **invertible edit-transaction model** that future AI agents, Tree-sitter incremental parsing, and LSP integrations will share.

It also fixes the Milestone 1 papercut where `:e ~/file` did not expand `~` to `$HOME`.

---

## 2. Goals, Non-Goals, and Anti-Goals

### Milestone 2 Goals
1. **Path ergonomics & writable/new buffers:** Expand `~` / `~/...` consistently in CLI args, `:e`, and `:w`. Allow opening non-existent paths (`vix new.rs`, `:e new.rs`) as new empty writable buffers like Vim.
2. **Insert mode (with red border & colorful ` INSERT ` pill):** Enter via `i`, `a`, `I`, `A`, `o`, `O`; edit Unicode text cleanly with typing, `Enter`, `Backspace`, `Delete`, `Tab`, arrow keys, and `Esc` back to Normal mode.
3. **Transaction-based Undo/Redo (`u` / `Ctrl+r`) & exact dirty tracking:** Group an entire Insert-mode session into one undoable `Transaction`; make `x` and `dd` atomic transactions; compute `is_dirty()` from revision equality so undoing back to the saved state clears `[+]`.
4. **Saving & combined ex-commands:** `:w` / `:w <path>`, `:wq` / `:wq <path>` / `:x`, `:q` dirty-buffer protection (`E37`), `:q!`, `:e` dirty protection, and `:e!` / `:e! <path>`.
5. **Essential Normal-mode edits & motions:** `x`, `dd`, `0`, `$`, `w`, `b`, `e`, `gg`, `G`, `Ctrl+d`, `Ctrl+u`, driven by an extensible stateful `KeyMapper` that displays pending keys (`g`, `d`).
6. **Rendering fixes:** Fix M1's horizontal cursor display-column offset when `viewport.left_col > 0` across tabs/wide chars, and clamp Command-mode cursor width safely for long commands.

### Non-Goals (Deferred to Milestone 3+)
- Visual/Select mode (`v`, `V`, `Ctrl+v`) and yank/paste registers (`y`, `p`).
- Full composable `[count][operator][motion]` Vim grammar (`5j`, `dw`, `ciw`).
- Search (`/`, `?`, `n`, `N`), multi-pane splits, client-server Unix socket daemon, or Tree-sitter syntax highlighting.
- Auto-indent on `Enter` / `o` / `O` (plain unindented newline in M2).

### Anti-Goals
- Breaking the compile-time wall (`vix-core` MUST keep zero dependency on `ratatui` or `crossterm`).
- Mutating buffer text outside `AppState::dispatch(Command)`.
- Corrupting a file on disk if `:w` fails mid-write (use atomic temp-file + rename when possible).
- Making `:wq` quit when `:w` fails (e.g., unnamed buffer or write error).

---

## 3. Constraints

- Same workspace boundaries and quality bar as Milestone 1: pure headless `vix-core`, every mutation routed through `serde`-serializable `Command` variants, unit-testable without a TTY, `TestBackend` tests in `vix-tui`, zero `cargo clippy --workspace --all-targets -- -D warnings` warnings.
- **CLI behavior change from M1:** Since `vix` is now a writable editor, `vix <nonexistent_path>` opens a new empty writable buffer bound to `<nonexistent_path>` (like Vim) instead of exiting non-zero. Directories and invalid UTF-8 files still print an error to `stderr` and exit non-zero before touching the terminal.

---

## 4. Approaches Considered

### Approach 1: Invertible `Transaction` Undo Log + Extensible `KeyMapper` State Machine — **Selected**
Every text mutation is an explicit, invertible `EditOp` (`Insert` / `Delete` at rope char offset) grouped into a `Transaction` with before/after `Cursor` and revision IDs. Insert-mode bursts collapse into a single transaction on `Esc`; `x` and `dd` commit atomic transactions. `KeyMapper` holds explicit pending-key state (`PendingKey`) ready to grow into counts/operators in M3.
- **Pros:** Authentic Vim undo grouping, exact `is_dirty()` across undo/redo, minimal memory overhead, and directly reusable edit deltas for future AI batch edits, Tree-sitter incremental parsing, and LSP.
- **Cons:** Requires careful rope char-index arithmetic during edit/undo inversion.

### Approach 2: Copy-on-Write `Rope` Snapshot History + Minimal Pending-Key Check
Use `ropey::Rope::clone()` (`O(1)` structural sharing) to store `(Rope, Cursor, revision)` snapshots on undo/redo stacks, and a minimal `Option<char>` check for `gg`/`dd`.
- **Pros:** Simpler undo implementation with zero offset-inversion math.
- **Cons:** Discards concrete edit deltas, requiring a rewrite when adding Tree-sitter incremental parsing, LSP `didChange`, or AI edit streams.

### Approach 3: Full Composable Vim Grammar (`[count][operator][motion]`) + `Transaction` Log Now
Build full `[count][operator][motion]` parsing (`5j`, `dw`, `d$`, `3dd`) inside M2 alongside Insert mode and saving.
- **Pros:** Immediate full Vim composability.
- **Cons:** Doubles M2 complexity and edge-case surface (inclusive/exclusive motions, registers, count multiplication) before core editing and saving are proven out.

**Why Approach 1 was picked:** Delivers production-grade Rust edit/history primitives that serve both immediate Vim ergonomics and future AI/Tree-sitter parity without over-scoping M2.

---

## 5. Detailed Design

### 5.1 Path Resolution (`expand_tilde`) & File I/O (`crates/vix-core/src/buffer.rs`)
1. **`expand_tilde(path: &Path) -> PathBuf`:**
   - If `path == Path::new("~")`, return `$HOME` (if set, else `"~"`).
   - If `path` starts with `"~/"`, join `$HOME` with the stripped remainder (if `$HOME` is set, else return `path` unchanged).
   - Leaves `~otheruser/...` and normal paths untouched.
   - Applied consistently in `vix <path>` CLI startup, `:e`/`:e!`, and `:w`/`:wq`.
2. **Writable & New Buffers:**
   - Add `LineEnding { Lf, Crlf }` (detected from the first line ending on load; defaults to `Lf` for empty/new buffers). Internal `ropey::Rope` normalizes loaded `\r\n` to `\n` so every `EditOp` operates cleanly on `\n` line boundaries!
   - `Buffer::is_read_only(&self) -> bool` returns `false` by default (field `read_only: bool`, defaulting to `false`, preserving the API for future read-only buffers).
   - `Buffer::open_or_new(path: &Path) -> Result<(Self, bool), BufferError>` (returns `(buffer, is_new)`):
     - Expands `~` first.
     - If `path.is_dir()` → `Err(BufferError::IsDirectory)`.
     - If file exists → reads UTF-8, normalizes `\r\n` to `\n` while recording `LineEnding`, returns `Ok((buf, false))`.
     - If `io::ErrorKind::NotFound` → creates empty writable `Buffer` with `path = Some(expanded_path)`, `LineEnding::Lf`, returns `Ok((buf, true))`.
     - Other IO errors or invalid UTF-8 → return `Err(BufferError::Io / InvalidUtf8)`.
3. **Atomic Save (`Buffer::save(&mut self, path_override: Option<&Path>) -> Result<SaveInfo, BufferError>`):**
   - Determines target path: `path_override.map(expand_tilde)` else `self.path.clone()`. If `None`, returns `Err(BufferError::NoFileName)` (formatted `"E32: No file name"`).
   - Serializes rope contents using `self.line_ending` (`\n` or `\r\n`): non-empty buffer ensures a single trailing line ending; completely empty buffer (`rope.len_bytes() == 0`) writes `0` bytes.
   - *(Our call)* Writes atomically by creating a unique sibling temp file (e.g., `.vix-tmp-<pid>-<counter>` in the target's parent directory), writing + flushing, and calling `std::fs::rename` over target; if temp-file creation or rename fails (e.g., cross-device or directory permissions on existing writable file), falls back to direct `std::fs::write` (cleaning up any temp file).
   - Updates `self.path = Some(target)` on success and returns `SaveInfo { path, lines: self.line_count(), bytes }`.

### 5.2 Low-Level Rope Mutation & `History` (`crates/vix-core/src/history.rs`)
1. **Char-Offset Helpers on `Buffer`:**
   - `char_idx_at(&self, line_idx: usize, grapheme_idx: usize) -> usize`: converts `(line, grapheme_col)` (valid for `grapheme_idx <= line_grapheme_count`, supporting Insert-mode EOL) into a 0-based `ropey` char index.
   - `grapheme_char_range(&self, line_idx: usize, grapheme_idx: usize) -> Option<(usize, usize)>`: returns `(start_char, end_char)` of a single extended grapheme cluster on `line_idx`.
   - `apply_edit(&mut self, op: &EditOp)`: executes `rope.insert(char_idx, text)` or `rope.remove(char_idx..char_idx + text.chars().count())`.
2. **`EditOp` & `Transaction`:**
   - `EditOp`: `Insert { char_idx: usize, text: String }` | `Delete { char_idx: usize, text: String }` (`Serialize, Deserialize, Debug, Clone, PartialEq, Eq`).
   - `EditOp::invert(&self) -> Self`: flips `Insert` ↔ `Delete` at the same `char_idx` and `text`.
   - `Transaction`: `{ ops: Vec<EditOp>, before_cursor: Cursor, after_cursor: Cursor, revision_before: u64, revision_after: u64 }`.
3. **`History`:**
   - Tracks `undo_stack: Vec<Transaction>`, `redo_stack: Vec<Transaction>`, `active_group: Option<PendingGroup>`, `current_revision: u64`, `saved_revision: u64`, `next_revision: u64`.
   - `is_dirty(&self) -> bool`: `self.current_revision != self.saved_revision`.
   - `mark_saved(&mut self)`: `self.saved_revision = self.current_revision`.
   - `begin_group(&mut self, cursor: Cursor)`: starts an Insert-mode transaction group (storing `before_cursor`, `revision_before = current_revision`).
   - `record_op(&mut self, op: EditOp, after_cursor: Cursor)`:
     - Clears `redo_stack`, allocates `rev = next_revision; next_revision += 1; current_revision = rev`.
     - If `active_group` is active, appends `op` and updates `after_cursor` / `revision_after = rev`.
     - Otherwise pushes a single-op `Transaction` onto `undo_stack` immediately.
   - `commit_group(&mut self, final_cursor: Cursor)`: if `active_group` has non-empty `ops`, finalizes `after_cursor = final_cursor` and pushes onto `undo_stack`; if empty, drops it without polluting history.
   - `undo(&mut self, buffer: &mut Buffer) -> Option<Cursor>`: if `undo_stack` non-empty, pops `tx`, applies `op.invert()` in reverse order to `buffer`, sets `current_revision = tx.revision_before`, pushes `tx` to `redo_stack`, returns `Some(tx.before_cursor)`.
   - `redo(&mut self, buffer: &mut Buffer) -> Option<Cursor>`: pops `tx` from `redo_stack`, applies `tx.ops` in forward order, sets `current_revision = tx.revision_after`, pushes `tx` to `undo_stack`, returns `Some(tx.after_cursor)`.

### 5.3 Modes, `KeyMapper` & Canonical `Command` Bus
1. **`Mode`:** `Normal`, `Insert`, `Command`.
2. **`KeyCode`:** Add `Delete` (and map `crossterm::event::KeyCode::Delete` in `vix-tui/src/input.rs`).
3. **New `Command` Variants (all `serde::{Serialize, Deserialize}`):**
   - `EnterInsertMode(InsertPosition)` where `InsertPosition`: `BeforeCursor` (`i`), `AfterCursor` (`a`), `LineStartNonBlank` (`I`), `LineEnd` (`A`), `OpenBelow` (`o`), `OpenAbove` (`O`).
   - `ExitInsertMode`
   - `InsertChar(char)`
   - `InsertNewline`
   - `InsertTab` *(our call: inserts 4 spaces `"    "`, matching `TAB_WIDTH`)*
   - `Backspace`
   - `DeleteCharForward`
   - `DeleteCharUnderCursor` (`x`)
   - `DeleteLine` (`dd`)
   - `Undo` (`u`)
   - `Redo` (`Ctrl+r`)
   - `Motion(Motion)` where `Motion`: `LineStart` (`0`), `LineEnd` (`$`), `WordForward` (`w`), `WordBackward` (`b`), `WordEnd` (`e`), `FileStart` (`gg`), `FileEnd` (`G`), `HalfPageDown` (`Ctrl+d`), `HalfPageUp` (`Ctrl+u`).
   - `OpenFile { path: PathBuf, force: bool }` (replaces M1 `OpenFile { path }`; `force: false` checks `is_dirty()`).
   - `ReloadFile { force: bool }` (for `:e!`).
   - `SaveFile { path: Option<PathBuf> }` (for `:w` / `:w <path>`).
   - `SaveAndQuit { path: Option<PathBuf> }` (for `:wq` / `:wq <path>` / `:x`).
   - `Quit { force: bool }` (replaces M1 `Quit`; `force: false` checks `is_dirty()`).
4. **Word Motion Rules (`w`, `b`, `e`) *(our call)*:**
   - Classify each grapheme into 3 classes: `Whitespace` (all chars whitespace), `Word` (alphanumeric or `_`), `Punctuation` (everything else).
   - `w`: advances past current non-whitespace class (if on one) and any following whitespace to the start of the next word/punctuation token, crossing line boundaries (stopping on empty lines or clamping at EOF's last char).
   - `b`: moves backward to the start of the current word/punctuation token (if not already at its start) or the start of the previous token across line boundaries (clamping at `(0, 0)`).
   - `e`: moves forward to the last grapheme of the current word/punctuation token (if not already at its end) or the last grapheme of the next token across line boundaries.
5. **Stateful `KeyMapper`:**
   - `KeyMapper::map(&mut self, mode: Mode, event: KeyEvent) -> Option<Command>` + `KeyMapper::pending_keys(&self) -> Option<&str>` + `KeyMapper::clear_pending(&mut self)`.
   - **Normal mode:**
     - If pending `'g'`: `'g'` → `Motion(FileStart)`, any other key clears pending and returns `None`.
     - If pending `'d'`: `'d'` → `DeleteLine`, any other key clears pending and returns `None`.
     - If no pending key:
       - `h`/`j`/`k`/`l` → `Move(...)`
       - `i`/`a`/`I`/`A`/`o`/`O` → `EnterInsertMode(...)`
       - `x` → `DeleteCharUnderCursor`, `u` → `Undo`, `Ctrl+r` → `Redo`
       - `0` → `Motion(LineStart)`, `$` → `Motion(LineEnd)`, `w` → `Motion(WordForward)`, `b` → `Motion(WordBackward)`, `e` → `Motion(WordEnd)`, `G` → `Motion(FileEnd)`, `Ctrl+d` → `Motion(HalfPageDown)`, `Ctrl+u` → `Motion(HalfPageUp)`
       - `g` → sets pending `'g'`, returns `None`; `d` → sets pending `'d'`, returns `None`
       - `:` → `EnterCommandMode`
       - `Esc` → clears pending, returns `None`
   - **Insert mode:**
     - `Esc` → `ExitInsertMode`
     - `Enter` → `InsertNewline`, `Tab` → `InsertTab`, `Backspace` → `Backspace`, `Delete` → `DeleteCharForward`
     - `Left`/`Right`/`Up`/`Down` → `Move(...)` (with Insert-mode `0..=len` cursor clamping!)
     - Printable `Char(c)` (no Ctrl/Alt/Super) → `InsertChar(c)`
   - **Command mode:** unchanged (`Char`, `Backspace`, `Esc`, `Enter`), and entering Command mode clears any pending Normal key.
6. **Ex-Command Parser (`parse_ex_command`):**
   - `q` / `quit` → `ExCommand::Quit { force: false }`
   - `q!` / `quit!` → `ExCommand::Quit { force: true }`
   - `w` / `write` (optional `<path>`) → `ExCommand::Write(Option<PathBuf>)`
   - `wq` / `x` / `xit` (optional `<path>`) → `ExCommand::WriteQuit(Option<PathBuf>)`
   - `e <path>` / `edit <path>` → `ExCommand::Edit { path, force: false }`
   - `e! <path>` / `edit! <path>` → `ExCommand::Edit { path, force: true }`
   - `e!` / `edit!` (no path) → `ExCommand::Reload { force: true }`
   - Extra arguments on `q`/`q!` → `ExParseError::UnknownCommand`.
   - Missing `<path>` on `e`/`edit` → `ExParseError::MissingArgument`.
   - Unknown commands → `E492: Not a vix command: <cmd>`.

### 5.4 Cursor Semantics Across Modes & `AppState::dispatch`
- **Normal mode cursor invariant:** `0 <= col <= line_grapheme_count.saturating_sub(1)` (0 on empty line).
- **Insert mode cursor invariant:** `0 <= col <= line_grapheme_count` (can sit past EOL).
- **Entering Insert mode:** sets `self.mode = Mode::Insert`, begins an undo group (`history.begin_group(cursor_before)`), applies position adjustment (or inserts newline for `o`/`O` via `record_op`), calls `ensure_cursor_visible()`.
- **Exiting Insert mode (`Esc`):** commits the undo group (using `after_cursor` before moving left or after — *(our call)* store Normal-mode post-exit cursor as `after_cursor` so `Redo` leaves cursor in a valid Normal-mode column!), switches `mode = Mode::Normal`, steps `col = col.saturating_sub(1)` and clamps to Normal max col, updates `desired_display_col`, calls `ensure_cursor_visible()`.
- **Dirty protection (`E37`):**
  - `Quit { force: false }` when `is_dirty()` → `MessageKind::Error`, `"E37: No write since last change (add ! to override)"`, returns `Continue`.
  - `OpenFile { force: false, .. }` when `is_dirty()` → same `E37` error, preserves current buffer.
  - `ReloadFile { force: true }`: if `buffer.path()` is `None`, shows `"E32: No file name"`; else reloads from disk and resets `History`, `Cursor`, `Viewport`.
  - `SaveAndQuit { path }`: calls save logic; if `Ok`, returns `DispatchOutcome::Quit`; if `Err`, sets error message and returns `DispatchOutcome::Continue`.

### 5.5 TUI Visuals & Bug Fixes (`crates/vix-tui`)
```text
╭───────────────────────────────────────────────────────────╮  <- Red border in Insert mode!
│  1 │ fn main() {                                          │
│  2 │     println!("hello, vix!");▏                        │
│  3 │ }                                                    │
│  ~ │                                                      │
╰───────────────────────────────────────────────────────────╯
 INSERT  src/main.rs [+]                              2:30
```
- **`Theme`:** Wire `Mode::Insert` → `self.insert_accent` (red border + bold red ` INSERT ` pill).
- **Status bar:**
  - Mode pill: ` NORMAL ` (cyan), ` INSERT ` (red), ` COMMAND ` (amber).
  - Buffer flags: show `[+]` when `state.is_dirty()`, `[RO]` only when `state.buffer.is_read_only()`.
  - Right side: show pending key sequence (e.g., `g` or `d`) if `state.key_mapper.pending_keys()` is `Some(s)`, followed by 1-based `line:col`.
- **Cursor shape (`TerminalGuard::draw_sync`):** `SteadyBlock` in `Normal`, `SteadyBar` in `Insert` and `Command`.
- **Cursor position fixes (`render.rs`):**
  - Normal AND Insert mode: compute `display_col = state.buffer.display_col_for_grapheme(cursor.line, cursor.col)`; check `display_col >= viewport.left_col` and `cx = (display_col - viewport.left_col) as u16` (fixing M1's bug where `viewport.left_col` was mistakenly passed to `display_col_for_grapheme`!).
  - Command mode: compute cursor x using `UnicodeWidthStr::width(state.command_input.as_str())` + 1 (for `:`), clamped to `layout.command.width.saturating_sub(1)`.

---

## 6. What's Left to the Builder

- Exact RGB shade tuning for `INSERT` pill contrast (white vs black foreground on red background).
- Internal helper decomposition inside `buffer.rs`, `history.rs`, `app.rs`, and `key.rs`.
- Exact error wording for IO failures during `:w` (as long as `E32: No file name`, `E37: No write since last change (add ! to override)`, `E471`, and `E492` match verbatim).
- Whether `vix-tui` adds `unicode-width` directly or uses a small helper for command-line display width.
