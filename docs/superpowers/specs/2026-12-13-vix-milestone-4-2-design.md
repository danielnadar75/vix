# `vix` Milestone 4.2 Design Spec — Pure-Vim Parity Part 2

**Date:** 2026-12-13
**Scope:** Visual-Block mode (`Ctrl+v`) + `o`/`gv`, Command & Search prompt editing / history / `:e`/`:w` file path autocomplete, hybrid relative line numbers (`~/.vixrc` + `:set rnu`), `Vi eXpress` welcome screen, and root `README.md`.
**Constraints:** Zero new external crates; `vix-core` retains zero TUI (`ratatui`/`crossterm`) dependencies and enforces `#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]`; all actions flow through `serde`-serializable `Command`s for human–AI parity.

---

## 1. Visual-Block Mode (`Ctrl+v`), `o` (Swap End), and `gv` (Reselect)

### 1.1 Types & Mode
- Add `Mode::VisualBlock` (`crates/vix-core/src/key.rs`).
- Add `VisualKind::Block` (`crates/vix-core/src/command.rs`).
- Add `Command::SwapVisualAnchor`, `Command::ReselectVisual`, and `Command::VisualBlockInsert { append: bool }` (`crates/vix-core/src/command.rs`).
- Key bindings (`crates/vix-core/src/key.rs`):
  - `Ctrl+v` (`KeyCode::Char('v')` + `ctrl: true`) in Normal, Visual, VisualLine, VisualBlock -> `Command::EnterVisual(VisualKind::Block)` (toggles back to Normal if already in `Mode::VisualBlock`).
  - `o` in `Visual`, `VisualLine`, `VisualBlock` -> `Command::SwapVisualAnchor`.
  - `gv` in `Normal` -> `Command::ReselectVisual` (wired inside `PendingState::G`).
  - `I` and `A` in `Mode::VisualBlock` -> `Command::VisualBlockInsert { append: false }` / `Command::VisualBlockInsert { append: true }`.
  - `d`, `x`, `y`, `c`, `~`, `r<ch>`, `>`, `<`, `:`, `Esc` all work in `Mode::VisualBlock`.

### 1.2 Rectangular Selection & Rendering
- Given `anchor = (al, ac)` and `cursor = (cl, cc)`:
  - `min_line = al.min(cl)`, `max_line = al.max(cl)`
  - `min_col = ac.min(cc)`, `max_col = ac.max(cc)` (grapheme column indices, inclusive).
- `AppState::render_styled_line`: when `mode == Mode::VisualBlock` and `line_idx` is within `min_line..=max_line`, any grapheme whose column index is in `min_col..=max_col` receives `HighlightKind::Selection` (empty lines / lines shorter than `min_col` simply have no highlighted cells).
- `vix-tui`:
  - `Theme::border_style` & `Theme::mode_pill_style`: `Mode::VisualBlock` uses `visual_accent` (blue).
  - `render.rs`: status pill `" V-BLOCK "`, steady block cursor (`TerminalGuard`).

### 1.3 Blockwise Registers & Operations
- Extend `RegisterContent` (`crates/vix-core/src/register.rs`) with `pub blockwise: bool` (defaulting to `false` on existing `write` calls, plus `write_blockwise(reg, text)` helper so existing callers stay clean and `"+` clipboard yank still emits OSC 52!). When appending to a named register (`"A`–`"Z`), if both existing and appended content are `blockwise`, join with `\n` and keep `blockwise = true`; if mixed with charwise/linewise, join with `\n` and set `linewise = true, blockwise = false`.
- **Ragged-line clamping invariant:** For EVERY per-line block operation (`y`, `d`, `x`, `c`, `~`, `r`), compute `line_len = buffer.line_grapheme_count(line)`. If `line_len <= min_col`, skip mutation on that line (for `y`, push `""` to preserve block row count). Otherwise clamp inclusive end column to `let col_end = max_col.min(line_len - 1);` and operate on `min_col..=col_end`.
- **Block `y`:** Extracts graphemes in `[min_col..=col_end]` (or `""` if `line_len <= min_col`) for every line `min_line..=max_line`, joins with `\n`, writes blockwise to active register, saves `last_visual`, exits to `Normal` at `(min_line, min_col)`.
- **Block `d` / `x`:** Yanks the rectangular block as above, deletes `[min_col..=col_end]` on every line `min_line..=max_line` where `line_len > min_col` in reverse line order (`(min_line..=max_line).rev()`) inside ONE `History` group (`begin_group`/`commit_group`), sets `buffer_changed = true`, exits to `Normal` at `(min_line, min_col)` clamped safely.
- **Blockwise `p` / `P` (Normal mode):** When active register has `blockwise == true`, splits `content.text` by `'\n'`. For each row `i` (`0..rows.len()`), targets `target_line = cursor.line + i` (appending new empty lines if `target_line >= buffer.line_count()`). For `p`, insertion column is `(cursor.col + 1).min(line_len)` on the first line (or `cursor.col + 1` padded with spaces if shorter on subsequent lines); for `P`, insertion column is `cursor.col` (padded with spaces if shorter). Applied bottom-to-top in ONE undoable `History` group. Pressing `p`/`P` while inside `Mode::VisualBlock` is a safe no-op in M4.2.
- **Dot-repeat (`.`) note:** Visual-Block edits (`I`/`A`/`c`/`d`/`~`/`r`) do not overwrite `last_edit` in M4.2 (matching existing Visual/VisualLine semantics where `.` replays Normal-mode edits and `>`/`<`).
- **Block `~` & `r<ch>`:**
  - `~`: toggles case on `[min_col..=max_col]` per line (bottom-to-top, right-to-left `.rev()` for Unicode length safety!) in ONE `History` group.
  - `r<ch>`: replaces each grapheme in `[min_col..=max_col]` (within each line's length) with `<ch>` across `min_line..=max_line` in ONE `History` group.
- **Block `I`, `A`, and `c` (Multi-Line Block Insert):**
  - Track `block_insert: Option<BlockInsertState>` on `AppState`:
    ```rust
    pub struct BlockInsertState {
        pub min_line: usize,
        pub max_line: usize,
        pub target_col: usize,
        pub append: bool,
        pub typed: String,
    }
    ```
  - `I`: opens `History` group, moves cursor to `(min_line, min_col.min(line_len))`, enters `Mode::Insert`, sets `block_insert = Some(BlockInsertState { min_line, max_line, target_col: min_col, append: false, typed: String::new() })`.
  - `A`: opens `History` group, moves cursor to `(min_line, (max_col + 1).min(line_len))`, enters `Mode::Insert`, sets `block_insert` with `target_col: max_col + 1, append: true`.
  - `c`: opens `History` group, deletes the rectangular block across ALL lines `min_line..=max_line` (yanking it blockwise), moves cursor to `(min_line, min_col.min(line_len))`, enters `Mode::Insert`, sets `block_insert` with `target_col: min_col, append: false`.
  - While `block_insert.is_some()` in `Mode::Insert`:
    - `InsertChar(ch)` pushes `ch` to `typed`.
    - `InsertTab` pushes `'\t'` to `typed`.
    - `InsertBackspace` pops the last char from `typed` (or cancels replication if cursor moved before start).
    - `InsertNewline` or cursor arrow movement cancels `block_insert` replication (`block_insert = None`) while staying cleanly inside the normal Insert session.
  - On `ExitInsertMode` (`Esc`): if `let Some(bi) = self.block_insert.take()` and `!bi.typed.is_empty()`:
    - Iterate `line in (bi.min_line + 1..=bi.max_line).rev()`:
      - For `I` / `c` (`!bi.append`): if `line_len >= bi.target_col` (or for `c` if line was part of block), insert `bi.typed` at `bi.target_col.min(line_len)` (for `I`, skip lines strictly shorter than `bi.target_col` unless `bi.target_col == 0`, matching Vim!).
      - For `A` (`bi.append`): pad short lines with spaces up to `bi.target_col` OR insert at `line_len`? Classic Vim `A` on ragged lines appends at each line's EOL when `line_len < bi.target_col` (actually Vim inserts at `min(target_col, line_len)` — inserting at `bi.target_col.min(line_len)` is clean, intuitive, and never inserts unwanted trailing spaces!).
    - Commit the single `History` group so ONE `u` undoes the entire block `I`/`A`/`c` across all lines!
- **`o` (`SwapVisualAnchor`) & `gv` (`ReselectVisual`):**
  - `o` swaps `self.visual_anchor` and `(self.cursor.line, self.cursor.col)` in `Visual`, `VisualLine`, and `VisualBlock`, updating `desired_col`.
  - Leaving any Visual mode saves `LastVisual { kind: VisualKind, anchor: (usize, usize), cursor: (usize, usize) }`.
  - `gv` in Normal restores `LastVisual`, clamping both `anchor` and `cursor` safely to current buffer line/col bounds. Cleared on `:e`/`:e!`.

---

## 2. Command (`:`) & Search (`/`, `?`) Prompt Editing, History & Path Autocomplete

### 2.1 `PromptState` (`crates/vix-core/src/prompt.rs`)
A dedicated, self-contained, TUI-independent prompt model:
- `input: String`
- `cursor: usize` — grapheme index (`0..=grapheme_count`)
- `history: Vec<String>` (capped at 100 entries; deduplicates consecutive identical submissions)
- `history_index: Option<usize>`
- `draft: String`
- Operations:
  - `open(&mut self, initial: impl Into<String>)` (sets `input`, places `cursor` at end, resets `history_index = None`)
  - `push_char(&mut self, c: char)` (inserts at grapheme `cursor`, advances `cursor`)
  - `backspace(&mut self) -> bool` (if `input.is_empty()` returns `false` so caller exits prompt; if `cursor > 0` deletes grapheme before `cursor` and decrements `cursor`, returns `true`; if `cursor == 0` and `!input.is_empty()` returns `true` no-op)
  - `delete(&mut self)` (deletes grapheme at `cursor` if `cursor < grapheme_count`)
  - `move_left(&mut self)`, `move_right(&mut self)`, `move_home(&mut self)`, `move_end(&mut self)`
  - `history_prev(&mut self)` (saves live `input` into `draft` on first `Up`, steps backward through `history`, places `cursor` at end)
  - `history_next(&mut self)` (steps forward through `history`, restores `draft` when stepping past newest entry)
  - `submit(&mut self) -> String` (pushes non-empty input to `history` if different from last entry, caps at 100, clears active input/draft/index, returns submitted string)
  - `cursor_display_width(&self) -> usize` (exact display width of graphemes `0..cursor` via `unicode_width`, so `vix-tui` places the terminal cursor accurately with CJK/emoji!)

### 2.2 File Path Autocomplete (`crates/vix-core/src/prompt.rs`)
- Pure helper `complete_ex_path(input: &str) -> Option<Vec<String>>`:
  - Matches Ex commands expecting a file path: `e`, `e!`, `edit`, `edit!`, `w`, `write`, `wq` followed by at least one space (preserving the exact command prefix, e.g. `"e "`, `"wq "`).
  - Extracts the path fragment after the command prefix.
  - Preserves `~/` display prefix if the fragment begins with `~/` (expands `~` via `buffer::expand_tilde` to query `std::fs::read_dir`, then reconstructs candidate strings with `~/` prefix!). If the fragment is bare `"~"`, scans the expanded home directory with empty `file_prefix` and formats candidates as `~/<entry>`.
  - Splits fragment at the last `'/'` into `(dir_display, file_prefix)`. When the fragment contains NO `'/'` (e.g. `:e foo` or `:e `), `dir_display` is `""` and the directory scanned is `Path::new(".")`, without prepending `./` to candidate names. Reads directory entries via `std::fs::read_dir`, skips dotfiles unless `file_prefix.starts_with('.')`, matches names starting with `file_prefix`, appends `'/'` to directories (`entry.file_type()` or `path.is_dir()`), and sorts candidates lexicographically.
  - Returns `Some(full_command_candidates)` (each formatted as `"{cmd_prefix}{completed_path}"`).
- `CompletionState { candidates: Vec<String>, index: usize }` on `AppState`:
  - `Tab` (`Command::PromptComplete { reverse: false }`) / `Shift+Tab` or `BackTab` (`Command::PromptComplete { reverse: true }`) in `Mode::Command`:
    - If `completion` is `None`, computes candidates from current `command_prompt.input()`; if non-empty, picks `0` (or `len - 1` for reverse), sets `command_prompt` input & moves cursor to end, and stores `CompletionState`.
    - If `completion` is `Some`, advances `(index + 1) % len` (or wraps backward for reverse) and updates `command_prompt`.
  - Any other prompt command (`push_char`, `backspace`, `delete`, movement, history, cancel, submit) clears `completion`.

### 2.3 Key & Command Wiring
- Add `KeyCode::{Home, End, BackTab}` (`vix-core/src/key.rs`) and map `crossterm::event::KeyCode::{Home, End, BackTab}` (`vix-tui/src/input.rs`).
- Map in both `Mode::Command` and `Mode::Search`:
  - `Left` -> `Command::PromptMoveLeft`
  - `Right` -> `Command::PromptMoveRight`
  - `Home` -> `Command::PromptMoveHome`
  - `End` -> `Command::PromptMoveEnd`
  - `Delete` -> `Command::PromptDelete`
  - `Up` -> `Command::PromptHistoryPrev`
  - `Down` -> `Command::PromptHistoryNext`
  - `Tab` (in Command mode) -> `Command::PromptComplete { reverse: false }` (or `reverse: true` if `modifiers.shift`)
  - `BackTab` (in Command mode) -> `Command::PromptComplete { reverse: true }`
- Live search preview updates whenever `Search` prompt input changes (typing, backspace, delete, history `Up`/`Down`)!
- `vix-tui/src/render.rs`: places Command/Search cursor using `1 + state.prompt_cursor_display_width()` clamped to command bar width!

---

## 3. Hybrid Relative Line Numbers (`~/.vixrc` + `:set rnu`)

- `Config` (`crates/vix-core/src/config.rs`):
  - Add `pub relative_number: bool` (default `false`).
  - `RawConfig` accepts optional `relative_number: Option<bool>` (e.g. `relative_number = true` in `~/.vixrc`).
- `ExCommand` & `Command` (`crates/vix-core/src/command.rs`):
  - Add `ExCommand::SetRelativeNumber(Option<bool>)` and `Command::SetRelativeNumber(Option<bool>)`.
  - Add `ExParseError::UnknownOption(String)` (`"E518: Unknown option: {opt}"`).
  - Parse `:set rnu` / `:set relativenumber` -> `Some(true)`; `:set nornu` / `:set norelativenumber` -> `Some(false)`; `:set rnu!` / `:set relativenumber!` -> `None` (toggle).
- `AppState`:
  - `pub relative_number: bool` initialized from `config.relative_number`.
  - `Command::SetRelativeNumber(val)` sets or toggles `self.relative_number`.
- `vix-tui/src/render.rs`:
  - If `state.relative_number`:
    - When `line_idx == state.cursor.line`: render absolute 1-based line number `line_idx + 1` in `theme.normal_accent` (or mode accent) + `BOLD`.
    - Otherwise: render `line_idx.abs_diff(state.cursor.line)` in `theme.gutter_fg`.
  - If `!state.relative_number`: render absolute `line_idx + 1` as before.

---

## 4. `Vi eXpress` Welcome Screen

- `AppState` (`crates/vix-core/src/app.rs`):
  - Track `has_ever_edited: bool` (initialized `false`; set to `true` on any buffer edit, Insert/Visual/Search/Command submission that alters state, or `EnterInsertMode` / `OpenFile`). Wait: entering Command mode (`:`) to type `:e file` or `:q` shouldn't permanently hide it if cancelled with `Esc`? If we check `self.mode == Mode::Normal` in `show_welcome()`, then pressing `:` temporarily hides it while typing, `Esc` brings it back, and entering Insert / editing / opening a file sets `has_ever_edited = true` so it stays dismissed!
  - `pub fn show_welcome(&self) -> bool`:
    `self.mode == Mode::Normal && !self.has_ever_edited && self.buffer.path().is_none() && self.buffer.line_count() == 1 && self.buffer.line_str(0).is_empty()`.
- `vix-tui/src/render.rs`:
  - When `state.show_welcome()` and `layout.text.width >= 28 && layout.text.height >= 7`, render a centered minimal welcome screen inside `layout.text`:
    - Title: `Vi eXpress` + version (`env!("CARGO_PKG_VERSION")`) in `theme.normal_accent` + `BOLD`
    - Subtitle: `A modern Vim-native editor built in Rust` in `theme.gutter_fg`
    - Key hints:
      - `i` — Enter insert mode
      - `:e <file>` — Open or create a file
      - `:set rnu` — Toggle relative line numbers
      - `:q` — Quit
  - On small terminals (`width < 28 || height < 7`), skip the overlay cleanly without panicking.

---

## 5. Comprehensive Root `README.md`

Write a clean, well-structured `/home/user/dev/vix/README.md` covering:
- What `vix` (`Vi eXpress`) is & architectural principles
- Installation / Building from source & running (`vix [file]`)
- Configuration (`~/.vixrc`: `leader`, `relative_number`)
- Complete supported operations reference tables (every mode, motion, text object, operator, quick edit, register, search & substitute, ex command, and prompt editing/autocomplete feature actually implemented on `main`)
- Clear **"Not Yet Supported / Upcoming Roadmap"** table (macros, regex search/replace, M5 splits/buffers, M6 Tree-sitter syntax, M7 IDE panels, M8 `vix-server` + `vix ctl` / MCP)

---

## 6. Verification Plan
- Unit tests in `vix-core`: `prompt.rs` (cursor editing, Unicode width, history + draft restore, `complete_ex_path` with temp dirs + `~/` + dotfiles + trailing `/`), `config.rs` (`relative_number`), `command.rs` (`:set rnu`/`nornu`/`rnu!`, serde round-trips for all new variants), `key.rs` (`Ctrl+v`, `o`, `gv`, `VisualBlock` `I`/`A`/`d`/`y`/`c`/`~`/`r`, prompt keys including `Home`/`End`/`BackTab`/`Shift+Tab`), `app.rs` (full Visual-Block suite including block `d`/`y`/`p`/`P`/`~`/`r`/`I`/`A`/`c` single undo, `o`, `gv`, prompt editing/history/autocomplete, `:set rnu`, `show_welcome`).
- Render & input tests in `vix-tui`: `V-BLOCK` border/pill/rectangular highlight, hybrid relative line numbers, prompt cursor position with mid-line editing & Unicode, `Vi eXpress` welcome screen shown on empty unnamed startup & hidden after edit/open/tiny terminal, `Home`/`End`/`BackTab` input mapping.
- Full workspace gates: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings`, `cargo test --workspace --offline`, `cargo build --release --offline`.
