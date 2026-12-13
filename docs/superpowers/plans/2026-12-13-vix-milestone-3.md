# `vix` Milestone 3 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Complete core single-buffer Vim editing in `vix` with Visual (`v`) & Visual-Line (`V`) modes (blue theme), unnamed register yank/paste (`y`/`yy`/`d`/`c`/`p`/`P`), incremental literal search (`/`/`?`/`n`/`N`/`:noh`), composable `[count][operator][motion]` Vim grammar, and display-column highlight-span rendering.

**Architecture:** Extend `vix-core` with `Registers` (`register.rs`), `SearchState` (`search.rs`), `StyledSegment`/`HighlightKind` (`highlight.rs`), a finite-state `[count][operator][motion]` `KeyMapper`, and a unified `SelectionRange` execution path shared by Normal operator+motion and Visual modes. Update `vix-tui` to render styled spans with blue Visual selection and amber search highlights without leaking any TUI types into `vix-core`.

**Tech Stack:** Rust `1.100.1` (edition `2024`), existing offline-cached workspace crates (`ropey`, `serde`, `serde_json` dev, `toml`, `unicode-segmentation`, `unicode-width`, `ratatui` `0.30`, `crossterm` `0.29`) — zero new external crates.

**Spec:** `docs/superpowers/specs/2026-12-13-vix-milestone-3-design.md`

## Global Constraints

- `crates/vix-core` MUST have zero dependency on `ratatui` or `crossterm`; zero new external crates added to the workspace.
- Every editor state mutation MUST go through `serde`-serializable `vix_core::Command` variants in `AppState::dispatch`.
- Normal operator+motion (`dw`, `cw`, `yw`, `dd`, `yy`, `cc`) and Visual mode (`d`, `c`, `y`) MUST share one unified `SelectionRange` execution path — no duplicated delete/change/yank logic.
- Numeric counts MUST saturate cleanly at `MAX_COUNT = 100_000` (never overflow or hang).
- Linewise register content stores logical lines WITHOUT a trailing `\n` (e.g., `"foo"`, `"foo\nbar"`).
- Exact Vim strings: `E32: No file name`, `E35: No previous search pattern`, `E37: No write since last change (add ! to override)`, `E471: Argument required: :{cmd} <path>`, `E486: Pattern not found: {pattern}`, `E492: Not a vix command: {cmd}`, `"Search hit BOTTOM, continuing at TOP"`, `"Search hit TOP, continuing at BOTTOM"`.
- All `vix-core` behavior MUST be unit-tested headlessly; all `vix-tui` highlighting, blue Visual borders, and Search prompts MUST be verified via `ratatui::backend::TestBackend`.
- `cargo fmt --all -- --check`, `cargo test --workspace --offline`, and `cargo clippy --workspace --all-targets --offline -- -D warnings` MUST pass cleanly.

## Review Focus

- **Editing/undoing with active search highlights:** Deleting lines or editing text after `/` search must refresh `search.matches` immediately so `render_styled_line` and `n`/`N` never use stale out-of-bounds indices (pinned in Task 4).
- **`0` inside a count (`10j`, `20G`) vs standalone `0` (`LineStart`):** `'0'` after `'1'` must produce count `10`, while standalone `'0'` must emit `Motion::LineStart` (pinned in Task 2).
- **Single-undo `c` (Change) atomicity:** `cc`, `cw`, `c$`, and Visual `c` followed by typing + `Esc` + single `u` must revert BOTH the typed text and the initial deletion in one undo step (pinned in Task 3).
- **Linewise paste (`p`/`P`) at line 0 and last line without trailing newline:** Pasting `"b"` below `"a\nb"` yields `"a\nb\nb"` (3 lines) and above line 0 yields `"b\na\nb"` (3 lines) cleanly (pinned in Task 3).
- **Backward Visual selection across wide Unicode graphemes (`"a界👍b"`):** Selecting from `'👍'` backward to `'界'` includes both endpoints (`"界👍"`) for yank/delete and highlights cleanly in `vix-tui` (pinned in Tasks 3, 4 & 5).

---

## File Map

| Path | Responsibility |
|------|----------------|
| `crates/vix-core/src/register.rs` | `RegisterContent`, `Registers` (unnamed register for charwise & linewise yank/delete/paste) |
| `crates/vix-core/src/search.rs` | `SearchDirection`, `SearchMatch`, `SearchJump`, `SearchState` (literal grapheme-aligned matching & wrap navigation) |
| `crates/vix-core/src/highlight.rs` | `HighlightKind`, `StyledSegment` (terminal-agnostic display-column highlight span types) |
| `crates/vix-core/src/command.rs` | `Operator`, `VisualKind`, `OperatorTarget`, extended `serde` `Command`, `ExCommand::NoHighlight` (`:noh`) |
| `crates/vix-core/src/key.rs` | `Mode::{Visual, VisualLine, Search}`, finite-state `[count][operator][motion]` `KeyMapper` with `MAX_COUNT = 100_000` |
| `crates/vix-core/src/app.rs` | `SelectionRange`, unified `Delete`/`Change`/`Yank`, Visual/VisualLine, `p`/`P`, counts, Search lifecycle, `render_styled_line` |
| `crates/vix-core/src/lib.rs` | Export `register`, `search`, `highlight` and all new public types |
| `crates/vix-tui/src/theme.rs` | `Mode::{Visual, VisualLine, Search}` border/pill styles + `highlight_style(HighlightKind)` |
| `crates/vix-tui/src/terminal.rs` | `SteadyBlock` for `Normal | Visual | VisualLine`; `SteadyBar` for `Insert | Command | Search` |
| `crates/vix-tui/src/render.rs` | Styled `Span` rendering via `render_styled_line`, blue Visual pill/border, `/`/`?` Search prompt, `TestBackend` tests |

---

### Task 1: `Registers` & Incremental Literal `SearchState` (`crates/vix-core/src/{register,search}.rs`)

**Files:**
- Create: `crates/vix-core/src/register.rs`
- Create: `crates/vix-core/src/search.rs`
- Modify: `crates/vix-core/src/lib.rs` (export `register`, `search` and re-export `RegisterContent`, `Registers`, `SearchDirection`, `SearchMatch`, `SearchJump`, `SearchState`)

**Interfaces:**
- Consumes: `Buffer` (`line_count`, `line_str`), `Cursor`
- Produces:
  - `pub struct RegisterContent { pub text: String, pub linewise: bool }` (`Debug, Clone, PartialEq, Eq`)
  - `pub struct Registers` (`Default, Debug, Clone`) with `new()`, `set_unnamed(&mut self, text: impl Into<String>, linewise: bool)`, `unnamed(&self) -> Option<&RegisterContent>`
  - `pub enum SearchDirection { Forward, Backward }` (`Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq`)
  - `pub struct SearchMatch { pub line: usize, pub start_col: usize, pub end_col: usize }` (`Debug, Copy, Clone, PartialEq, Eq`)
  - `pub struct SearchJump { pub match_idx: usize, pub line: usize, pub col: usize, pub wrapped: bool }` (`Debug, Copy, Clone, PartialEq, Eq`)
  - `pub struct SearchState` (`Default, Debug, Clone`) with fields:
    - `pub query: String`
    - `pub input: String`
    - `pub direction: SearchDirection`
    - `pub active_direction: SearchDirection`
    - `pub matches: Vec<SearchMatch>`
    - `pub current_match: Option<usize>`
    - `pub highlighted: bool`
    - `pub pre_search_cursor: Cursor`
  - Methods on `SearchState`:
    - `pub fn find_all(buffer: &Buffer, pattern: &str) -> Vec<SearchMatch>`
    - `pub fn update_matches(&mut self, buffer: &Buffer, pattern: &str)`
    - `pub fn recompute_confirmed(&mut self, buffer: &Buffer)` (recomputes `matches` from `self.query` when `highlighted` is true, clamping/clearing `current_match`)
    - `pub fn find_from(&self, line: usize, col: usize, dir: SearchDirection, inclusive: bool) -> Option<SearchJump>` (finds nearest match in `dir` from `(line, col)` — inclusive for live preview, strictly past for `n`/`N` — wrapping around with `wrapped: true`)

- [ ] **Step 1: Write failing unit tests in `register.rs` and `search.rs`**

Add stubs and tests:
```rust
// register.rs:
#[test]
fn unnamed_register_stores_and_overwrites_charwise_and_linewise_content() { ... }

// search.rs:
#[test]
fn find_all_computes_grapheme_columns_across_unicode_and_multiple_matches() {
    // Buffer "a界foo界foo\nfoo": matches for "foo" are
    // (0, 2..5), (0, 6..9), (1, 0..3). Empty pattern returns vec![].
}

#[test]
fn find_from_handles_forward_backward_inclusive_exclusive_and_wrap() {
    // Matches at (0, 2..5), (0, 6..9), (1, 0..3):
    // Forward inclusive from (0, 2) -> idx 0, wrapped: false
    // Forward exclusive from (0, 2) -> idx 1 (0, 6), wrapped: false
    // Forward exclusive from (1, 0) -> idx 0 (0, 2), wrapped: true!
    // Backward exclusive from (0, 2) -> idx 2 (1, 0), wrapped: true!
    // Backward inclusive from (0, 6) -> idx 1 (0, 6), wrapped: false
}
```

- [ ] **Step 2: Run tests to verify RED**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test -p vix-core --offline`
Expected: FAIL with `not yet implemented`.

- [ ] **Step 3: Implement `register.rs`, `search.rs`, and re-exports in `lib.rs`**

In `SearchState::find_all`: for each line `0..buffer.line_count()`, scan non-overlapping byte matches via `line_str.match_indices(pattern)` and convert each match's byte range `(b_start, b_end)` to grapheme column indices `(start_col, end_col)` using `unicode_segmentation::UnicodeSegmentation::grapheme_indices(line, true)` so multi-byte and combining characters map cleanly. Note: `SearchDirection` derives `Serialize, Deserialize` (`Default` -> `Forward`).

- [ ] **Step 4: Run tests, clippy, and fmt check**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline && PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings`
Expected: All tests PASS, 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core/src/register.rs crates/vix-core/src/search.rs crates/vix-core/src/lib.rs
git commit -m "feat(vix-core): add unnamed Registers and grapheme-aligned literal SearchState"
```

---

### Task 2: Extended `Mode`, Composable `Command` Bus, `:noh` & Finite-State `KeyMapper` (`vix-core`)

**Files:**
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/lib.rs` (re-export `Operator`, `VisualKind`, `OperatorTarget`, `MAX_COUNT`)
- Modify: `crates/vix-core/src/app.rs` & `crates/vix-tui/src/{theme,render,terminal}.rs` (minimal signature & exhaustive-match compatibility updates so existing M1/M2 workspace tests stay green before Tasks 3–5!)

**Interfaces:**
- Consumes: `SearchDirection` (Task 1)
- Produces:
  - `pub const MAX_COUNT: usize = 100_000;`
  - `pub enum Mode { Normal, Insert, Visual, VisualLine, Command, Search }`
  - `pub enum Operator { Delete, Change, Yank }` (`Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq`)
  - `pub enum VisualKind { Char, Line }` (`Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq`)
  - `pub enum OperatorTarget { Motion(Motion), Direction(Direction), Line, VisualSelection }` (`Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq`)
  - `Command` updates (all `Serialize, Deserialize`):
    - `Move { dir: Direction, count: usize }`
    - `Motion { motion: Motion, count: Option<usize> }`
    - `ApplyOperator { op: Operator, target: OperatorTarget, count: usize }`
    - `DeleteCharUnderCursor { count: usize }`
    - `Paste { before: bool, count: usize }`
    - `EnterVisual(VisualKind)`
    - `ExitVisual`
    - `EnterSearch(SearchDirection)`
    - `CancelSearch`
    - `SearchPushChar(char)`
    - `SearchBackspace`
    - `SubmitSearch`
    - `SearchNext { reverse: bool }`
    - `ClearSearchHighlight`
    - *(Removes `DeleteLine`, unified into `ApplyOperator { op: Operator::Delete, target: OperatorTarget::Line, count }`)*
  - `ExCommand::NoHighlight` (`"noh" | "nohlsearch"`, no args)
  - `KeyMapper`:
    - `pub fn map(&mut self, mode: Mode, event: KeyEvent) -> Option<Command>`
    - `pub fn pending_keys(&self) -> Option<&str>` (returns e.g. `Some("3d")`, `Some("12g")`, `Some("d2")`)
    - `pub fn clear_pending(&mut self)`

- [ ] **Step 1: Write failing unit tests in `command.rs` and `key.rs`**

Update existing M1/M2 tests for the new `Move { dir, count }` / `Motion { motion, count }` / `ApplyOperator` signatures and add tests:
```rust
// command.rs:
// - parse_ex_command("noh") == Ok(ExCommand::NoHighlight), "nohlsearch" == Ok(ExCommand::NoHighlight), "noh extra" -> Err(E492)
// - command_serde_round_trip covering EVERY Command, Operator, VisualKind, OperatorTarget, SearchDirection variant!

// key.rs:
#[test]
fn counts_zero_disambiguation_and_saturation() {
    // '0' alone -> Motion { motion: LineStart, count: None }
    // '1' -> None (pending "1"), '0' -> None (pending "10"), 'G' -> Motion { motion: FileEnd, count: Some(10) }
    // '5' + 'j' -> Move { dir: Down, count: 5 }
    // '2' + 'd' + '3' + 'w' -> ApplyOperator { op: Delete, target: Motion(WordForward), count: 6 }
    // '9' x 10 + 'j' -> Move { dir: Down, count: MAX_COUNT } (no overflow!)
}

#[test]
fn operator_pending_and_doubled_operators() {
    // dd, 3dd, yy, 2yy, cc, 2cc -> ApplyOperator { op, target: Line, count }
    // dw, de, d$, d0, dj, dk, dgg, dG, cw, yw -> ApplyOperator { op, target, count }
    // 'd' + 'z' (invalid) -> None, pending_keys() == None
    // '3' + 'd' + Esc -> None, pending_keys() == None
}

#[test]
fn visual_and_search_mode_key_mappings() {
    // Normal: v -> EnterVisual(Char), V -> EnterVisual(Line), p/2p/P -> Paste, / -> EnterSearch(Forward), ? -> EnterSearch(Backward), n/N -> SearchNext
    // Visual: 3j -> Move { Down, 3 }, d/x -> ApplyOperator(Delete, VisualSelection, 1), y -> Yank, c -> Change, v -> ExitVisual, V -> EnterVisual(Line), Esc -> ExitVisual
    // VisualLine: V -> ExitVisual, v -> EnterVisual(Char)
    // Search: Char('a') -> SearchPushChar('a'), Backspace -> SearchBackspace, Esc -> CancelSearch, Enter -> SubmitSearch
}
```

- [ ] **Step 2: Run tests to verify RED**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test -p vix-core --offline`
Expected: FAIL.

- [ ] **Step 3: Implement `command.rs`, `key.rs`, `lib.rs`, and minimal exhaustive-match compatibility in `app.rs` & `vix-tui`**

Keep `pending_display: String` refreshed whenever `pre_count`, `pending_op`, `post_count`, or `pending_prefix` changes so `pending_keys(&self) -> Option<&str>` returns `None` when empty and `Some(&self.pending_display)` otherwise. Note: in `KeyMapper::map`, clear pending state whenever `mode` is `Insert`, `Command`, or `Search`!

- [ ] **Step 4: Run full workspace tests and clippy**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline && PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings`
Expected: All workspace tests PASS, 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core crates/vix-tui
git commit -m "feat(vix-core): add composable [count][operator][motion] KeyMapper, Visual/Search modes, and :noh"
```

---

### Task 3: Unified `SelectionRange`, Operators (`d`/`c`/`y`), Visual Mode, Paste & Counts in `AppState` (`crates/vix-core/src/app.rs`)

**Files:**
- Modify: `crates/vix-core/src/app.rs`

**Interfaces:**
- Consumes: `Registers`, `SearchState` (Task 1), `Mode`, `Operator`, `VisualKind`, `OperatorTarget`, `Command`, `KeyMapper` (Task 2), `Buffer`, `History`
- Produces:
  - `AppState.registers: Registers`, `AppState.visual_anchor: Option<(usize, usize)>`, `AppState.search: SearchState`
  - `pub struct SelectionRange { pub start_char: usize, pub end_char: usize, pub linewise: bool, pub start_line: usize, pub end_line: usize }`
  - `AppState::visual_selection_line_range(&self, line_idx: usize) -> Option<(usize, usize)>` (returns half-open grapheme range `[start_col, end_col)` selected on `line_idx` when in `Visual` or `VisualLine` — consumed by Task 4's `render_styled_line`!)
  - Complete `AppState::dispatch` for `Move { dir, count }`, `Motion { motion, count }`, `EnterVisual`, `ExitVisual`, `ApplyOperator`, `DeleteCharUnderCursor { count }`, and `Paste { before, count }`.

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/app.rs`**

```rust
#[test]
fn counts_apply_to_hjkl_motions_line_jumps_x_and_operators() {
    // 10-line buffer: 3j -> line 3, 2k -> line 1, 5G -> line 4 (0-based), 2gg -> line 1, G -> line 9, gg -> line 0
    // "abcdef": 3x at col 1 -> "aef", unnamed register == ("bcd", false), undo -> "abcdef"
    // "l1\nl2\nl3\nl4": 2dd on line 1 -> "l1\nl4" (2 lines), unnamed register == ("l2\nl3", true)
}

#[test]
fn operators_d_c_y_with_motions_including_cw_and_single_undo_change() {
    // "foo bar baz":
    // dw at (0, 0) -> "bar baz", register == ("foo ", false)
    // undo -> "foo bar baz"; cw at (0, 0) + type "qux" + Esc -> "qux bar baz" (space preserved!),
    //   single Undo restores "foo bar baz" (NOT requiring 2 undos!)
    // cc on line 1 of "a\nhello\nc" + type "world" + Esc -> "a\nworld\nc", single Undo -> "a\nhello\nc"
    // yw at (0, 0) -> register == ("foo ", false), buffer unchanged
    // d$ at (0, 4) -> "foo "; de at (0, 0) -> " bar baz"
    // dj on line 0 of "a\nb\nc" -> deletes lines 0..=1 -> "c" (1 line)
}

#[test]
fn visual_and_visual_line_forward_and_backward_unicode_selection() {
    // "a界👍b": move to '👍' (col 2), EnterVisual(Char), Move Left (col 1 = '界'),
    // ApplyOperator(Delete, VisualSelection, 1) -> "ab", register == ("界👍", false), mode == Normal!
    // Undo -> "a界👍b"; backward Visual Yank -> register == ("界👍", false), cursor at (0, 1)
    // "l1\nl2\nl3": VisualLine from line 2 up to line 1 -> Delete -> "l1" (1 line, no phantom blank!), register == ("l2\nl3", true)
    // Visual Change ('c') + type "X" + Esc -> single Undo restores original!
}

#[test]
fn paste_charwise_and_linewise_with_counts_and_eof_edge_cases() {
    // Charwise: "ad", register ("bc", false), p at col 0 -> "abcd", cursor at col 2 ('c')
    //   P at col 0 of "cd" -> "bccd"; 2p -> pastes twice as 1 undoable Transaction!
    // Linewise without trailing newline: "a\nb", yy on line 1 -> register ("b", true)
    //   p on line 1 -> "a\nb\nb" (3 lines, cursor at (2, 0))
    //   P on line 0 -> "b\na\nb\nb" (4 lines, cursor at (0, 0))
    //   Single undo reverts each paste!
}
```

- [ ] **Step 2: Run tests to verify RED**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test -p vix-core app::tests --offline`
Expected: FAIL on the new tests.

- [ ] **Step 3: Implement `SelectionRange`, unified operators, Visual/VisualLine, `p`/`P`, and counts in `crates/vix-core/src/app.rs`**

Key invariants:
- `visual_selection_line_range(&self, line_idx)` returns `None` outside `Visual`/`VisualLine`, `Some((0, line_len))` for `VisualLine` on lines in `min_line..=max_line`, and inclusive `[lo_col, hi_col + 1)` clamped to `line_len` for `Visual`!
- Keep `DeleteLine` logic completely unified inside `apply_operator` -> `delete_line_range(start_line, end_line)`:
  - Extract logical line text without trailing `\n` (`(start_line..=end_line).map(|i| buffer.line_str(i)).collect::<Vec<_>>().join("\n")`) into `registers.set_unnamed(yanked, true)` BEFORE mutating!
  - Compute exact deletion char range cleanly:
    - Deleting all lines (`start_line == 0 && end_line + 1 == line_count`): delete `[0, buffer.len_chars())`.
    - Deleting lines with lines remaining after `end_line`: delete `[start_char(start_line), start_char(end_line + 1))`.
    - Deleting trailing lines through the last line (`end_line + 1 == line_count && start_line > 0`): if `buffer.ends_with_newline()`, delete `[start_char(start_line), buffer.len_chars())`; else delete `[start_char(start_line) - 1, buffer.len_chars())`.
  - For linewise `Change` (`cc`, `c2j`, `V`+`c`): replace `[start_char(start_line), end_char_excluding_trailing_newline(end_line))` with `""` inside `history.begin_group(before_cursor)` so surrounding lines keep their exact newlines and cursor sits at `(start_line, 0)` in `Mode::Insert`!

- [ ] **Step 4: Run full workspace tests and clippy**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline && PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings`
Expected: All tests PASS, 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core/src/app.rs
git commit -m "feat(vix-core): unify SelectionRange operators, Visual/VisualLine mode, paste, and counts"
```

---

### Task 4: Search Lifecycle & `StyledSegment` Highlighting in `vix-core` (`crates/vix-core/src/{highlight,app}.rs`)

**Files:**
- Create: `crates/vix-core/src/highlight.rs`
- Modify: `crates/vix-core/src/lib.rs` (export `highlight` and re-export `HighlightKind`, `StyledSegment`)
- Modify: `crates/vix-core/src/app.rs` (implement Search commands, edit-triggered match refresh, `:noh`, and `render_styled_line`)

**Interfaces:**
- Consumes: `SearchState`, `SearchDirection`, `SearchMatch` (Task 1), `AppState::visual_selection_line_range` (Task 3), `Buffer`
- Produces:
  - `pub enum HighlightKind { Selection, SearchMatch, SearchCurrent }` (`Debug, Copy, Clone, PartialEq, Eq`)
  - `pub struct StyledSegment { pub text: String, pub highlight: Option<HighlightKind> }` (`Debug, Clone, PartialEq, Eq`)
  - `AppState::render_styled_line(&self, line_idx: usize, left_col: usize, width: usize) -> Vec<StyledSegment>`
  - Full `AppState::dispatch` for `EnterSearch`, `SearchPushChar`, `SearchBackspace`, `CancelSearch`, `SubmitSearch`, `SearchNext`, `ClearSearchHighlight`, plus automatic `search.recompute_confirmed(&self.buffer)` after any edit/undo/redo and search reset on `:e`/`:e!`.

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/app.rs` (and `highlight.rs`)**

```rust
#[test]
fn live_search_preview_cancel_submit_wrap_and_noh() {
    // Buffer "alpha beta\ngamma alpha\nalpha":
    // EnterSearch(Forward) at (0, 0) -> push "gamma" -> cursor previews at (1, 0), matches.len() == 1
    // CancelSearch -> mode == Normal, cursor restored to (0, 0)
    // EnterSearch(Forward) -> push "alpha" -> SubmitSearch -> cursor at (0, 0) or (1, 6), matches.len() == 3, highlighted == true
    // SearchNext { reverse: false } ('n') steps through matches and wraps with Info "Search hit BOTTOM, continuing at TOP"
    // SearchNext { reverse: true } ('N') wraps backward with Info "Search hit TOP, continuing at BOTTOM"
    // ExecuteExCommand("noh") -> search.highlighted == false
    // Missing pattern "/zzz" -> Error "E486: Pattern not found: zzz", cursor restored
    // SearchNext with no prior search -> Error "E35: No previous search pattern"
}

#[test]
fn search_matches_refresh_safely_after_buffer_edits_and_undo() {
    // Search "foo" on "foo\nbar\nfoo" -> 2 matches
    // Delete line 0 via ApplyOperator(Delete, Line, 1) -> search.matches refreshed to 1 match at line 1 (no stale index!)
    // render_styled_line(0, 0, 20) and render_styled_line(1, 0, 20) succeed cleanly
    // Undo -> search.matches refreshed back to 2 matches!
}

#[test]
fn render_styled_line_handles_priority_tabs_wide_chars_and_empty_visual_line() {
    // Buffer "\t界foo\n\nbar":
    // Search "foo" -> SearchCurrent on "foo"
    // EnterVisual(Char) overlapping '界' and 'f' -> Selection beats SearchCurrent on 'f', SearchCurrent on "oo"
    // VisualLine on empty line 1 -> returns single StyledSegment { text: " ", highlight: Some(HighlightKind::Selection) }
    // Verify tab expands to 4 spaces with matching highlight and clipped wide chars emit spaces cleanly!
}
```

- [ ] **Step 2: Run tests to verify RED**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test -p vix-core --offline`
Expected: FAIL.

- [ ] **Step 3: Implement `highlight.rs` and Search + `render_styled_line` in `app.rs`**

In `AppState::render_styled_line`: walk graphemes of `self.buffer.line_str(line_idx)` with display column intervals `[start, end)` (reusing `Buffer::TAB_WIDTH` / `UnicodeWidthStr::width` or a `pub(crate) fn grapheme_display_width` on `Buffer` so there is ZERO duplication!). For each grapheme index `g_idx`, determine `highlight`:
1. If `visual_selection_line_range(line_idx)` contains `g_idx` → `Some(HighlightKind::Selection)`.
2. Else if `search.highlighted`, check `search.matches` on `line_idx`: if inside `current_match` → `Some(HighlightKind::SearchCurrent)`, else if inside any match → `Some(HighlightKind::SearchMatch)`.
3. Else `None`.
Special case for empty line (`line.is_empty()`): if `self.mode == Mode::VisualLine` and `line_idx` is inside the selected line range and `left_col == 0 && width > 0`, emit `vec![StyledSegment { text: " ".to_string(), highlight: Some(HighlightKind::Selection) }]`.
Coalesce adjacent emitted chunks with equal `highlight` into `Vec<StyledSegment>`.

- [ ] **Step 4: Run full workspace tests and clippy**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline && PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings`
Expected: All tests PASS, 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core/src/highlight.rs crates/vix-core/src/lib.rs crates/vix-core/src/app.rs crates/vix-core/src/buffer.rs
git commit -m "feat(vix-core): add incremental search lifecycle and HighlightSpan styled-line renderer"
```

---

### Task 5: `vix-tui` Blue Visual Theme, Styled Span Renderer & Search Prompt (`crates/vix-tui`)

**Files:**
- Modify: `crates/vix-tui/src/theme.rs`
- Modify: `crates/vix-tui/src/terminal.rs`
- Modify: `crates/vix-tui/src/render.rs`

**Interfaces:**
- Consumes: `vix_core::{AppState, HighlightKind, Mode, SearchDirection, StyledSegment}`
- Produces:
  - `Theme::highlight_style(&self, kind: HighlightKind) -> Style` + blue `Visual`/`VisualLine` and amber `Search` border & pill styles
  - `TerminalGuard` cursor shapes: `SteadyBlock` (`Normal | Visual | VisualLine`), `SteadyBar` (`Insert | Command | Search`)
  - `render()` drawing styled `Span`s from `state.render_styled_line(...)`, `/`/`?` Search prompt bar with Unicode-width clamped cursor, blue Visual border + `" VISUAL "` / `" V-LINE "` pill, and pending key display (`"3d"`, `"12g"`).

- [ ] **Step 1: Write failing `TestBackend` tests in `crates/vix-tui/src/render.rs`**

```rust
#[test]
fn renders_visual_and_visual_line_blue_border_pill_and_selection_highlight() {
    // Buffer "a界👍b\n\nc":
    // EnterVisual(Char) at (0, 2) -> Move Left to (0, 1):
    // Assert top-left border cell fg == theme.visual_accent (blue!)
    // Assert status line contains " VISUAL "
    // Assert cells for '界' and '👍' have bg == theme.selection_bg, while 'a' has default bg!
    // EnterVisual(Line) -> move down to empty line 1:
    // Assert status line contains " V-LINE "
    // Assert cell at (layout.text.x, layout.text.y + 1) has bg == theme.selection_bg!
}

#[test]
fn renders_search_prompt_pill_match_highlights_and_cursor() {
    // Buffer "foo bar foo":
    // EnterSearch(Forward) -> push "foo":
    // Assert status line contains " SEARCH "
    // Assert bottom row starts with "/foo" and cursor == Some((4, layout.command.y))
    // Assert first "foo" cells have bg == theme.search_current_bg and second "foo" cells have bg == theme.search_match_bg!
}

#[test]
fn renders_pending_count_and_operator_in_status_bar() {
    // Normal mode keys '3' then 'd' via handle_key ->
    // Assert status line contains "3d"
}
```

- [ ] **Step 2: Run tests to verify RED**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test -p vix-tui --offline`
Expected: FAIL on the new `render.rs` tests.

- [ ] **Step 3: Implement `theme.rs`, `terminal.rs`, and `render.rs`**

- `theme.rs`: add `pub selection_bg: Color`, `pub search_match_bg: Color`, `pub search_current_bg: Color`, and `pub fn highlight_style(&self, kind: HighlightKind) -> Style`. Map `Mode::Visual | Mode::VisualLine` -> `self.visual_accent` (blue) and `Mode::Search` -> `self.command_accent` (amber).
- `terminal.rs`: `Mode::Normal | Mode::Visual | Mode::VisualLine => SetCursorStyle::SteadyBlock`, `Mode::Insert | Mode::Command | Mode::Search => SetCursorStyle::SteadyBar`.
- `render.rs`:
  - Replace plain `Paragraph::new(text)` with `let spans: Vec<Span> = state.render_styled_line(line_idx, viewport.left_col, layout.text.width as usize).into_iter().map(|seg| match seg.highlight { Some(k) => Span::styled(seg.text, theme.highlight_style(k)), None => Span::raw(seg.text) }).collect(); frame.render_widget(Paragraph::new(Line::from(spans)), text_rect);`.
  - Status bar pill strings: `" NORMAL "`, `" INSERT "`, `" VISUAL "`, `" V-LINE "`, `" COMMAND "`, `" SEARCH "`.
  - Bottom bar in `Mode::Search`: render `format!("{}{}", if state.search.active_direction == SearchDirection::Forward { '/' } else { '?' }, state.search.input)` and place cursor at `layout.command.x + (1 + UnicodeWidthStr::width(state.search.input.as_str())).min(layout.command.width.saturating_sub(1) as usize) as u16`.
  - Hardware cursor for `Mode::Normal | Mode::Insert | Mode::Visual | Mode::VisualLine`: use exact `display_col - viewport.left_col` positioning.

- [ ] **Step 4: Run full workspace verification**

Run:
```bash
PATH="/home/user/.cargo/bin:$PATH" cargo fmt --all -- --check
PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline
PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings
PATH="/home/user/.cargo/bin:$PATH" cargo build --release --offline
```
Expected: Formatting clean; all unit, `TestBackend`, and CLI integration tests PASS; 0 clippy warnings; release binary builds cleanly at `target/release/vix`.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-tui
git commit -m "feat(vix-tui): add blue Visual theme, styled highlight-span rendering, and Search prompt"
```
