# `vix` — Milestone 3 Design (Visual Mode, Yank/Paste, Search & Composable Vim Grammar)

**Date:** 2026-12-13  
**Status:** Approved  
**Scope:** Milestone 3 — completing core single-buffer Vim editing ergonomics

---

## 1. Intent & Why

Milestones 1 and 2 established the decoupled 3-crate Rust workspace, Kitty Keyboard Protocol support, Insert mode (red theme), atomic saving, invertible `Transaction` undo/redo, and basic motions. Milestone 3 completes daily-driver single-buffer Vim muscle memory — adding **Visual/Visual-Line mode (with the blue border & pill theme)**, **yank/paste registers**, **incremental `/` & `?` search**, and **composable `[count][operator][motion]` Vim grammar** — before scaling out to multi-pane workspaces and client-server AI control in later milestones.

---

## 2. Goals, Non-Goals, and Anti-Goals

### Milestone 3 Goals
1. **Visual (`v`) and Visual-Line (`V`) modes** with blue border + bold blue ` VISUAL ` / ` V-LINE ` status pill and live selection highlighting.
2. **Unnamed register & Yank/Paste:** `y` / `yy`, `d`, `c` (change into Insert mode as a single undoable transaction), `p` / `P` (charwise and linewise, supporting counts), with `x`, `dd`, and operator deletes populating the unnamed register.
3. **Composable Vim grammar:** numeric counts (`5j`, `3dd`, `2w`, `10G`, `5gg`, `3x`, `2p`, `2d3w`) and operator-pending motions (`dw`, `de`, `d$`, `d0`, `dj`, `dk`, `dgg`, `dG`, plus `c<motion>` and `y<motion>`, and `cc`/`yy`/`dd`).
4. **Incremental literal search:** `/` (forward) and `?` (backward) with live match highlighting, `n` / `N` navigation with wrap-around messages, `Esc` cursor restore, and `:noh` / `:nohlsearch` to clear highlights.
5. **Terminal-agnostic highlight spans:** `vix-core` emits display-column styled segments (`Selection`, `SearchMatch`, `SearchCurrent`) that `vix-tui` renders cleanly across tabs and wide Unicode characters — establishing the same span pipeline future Tree-sitter syntax highlighting will use.

### Non-Goals (Deferred to Milestone 4+)
- Visual-Block mode (`Ctrl+v`), named registers (`"a`-`"z`), system clipboard integration, and text objects (`ciw`, `di"`).
- Regex search (literal substring search in M3; zero new crate dependencies).
- Search-and-replace (`:%s/...`), macros (`q`/`@`), dot-repeat (`.`).
- Multi-pane splits, client-server daemon, or Tree-sitter syntax highlighting.

### Anti-Goals
- Duplicating delete/change/yank logic separately for Normal operator+motion vs. Visual mode (both MUST resolve to `SelectionRange` and share one execution path).
- Leaking `ratatui` or `crossterm` types into `vix-core`.
- Allowing stale search match offsets to panic after buffer edits or undo/redo.
- Allowing huge typed counts (e.g., `99999999999999999j`) to overflow `usize` or hang the editor.

---

## 3. Constraints

- Pure headless `vix-core` with zero `ratatui`/`crossterm` dependency; zero new external crates (stays 100% offline-buildable with the existing workspace dependency cache).
- Every state mutation flows through `serde`-serializable `Command` variants in `AppState::dispatch`.
- All `vix-core` behavior unit-tested headlessly; all `vix-tui` rendering (blue Visual border, selection cells, search highlights, pending count/operator display) verified via `ratatui::backend::TestBackend`.
- `cargo fmt --all -- --check`, `cargo test --workspace --offline`, and `cargo clippy --workspace --all-targets --offline -- -D warnings` MUST pass with zero warnings.

---

## 4. Approaches Considered

### Approach 1: Unified `Operator` + `SelectionRange` Engine & Highlight-Span Renderer — **Selected**
Upgrade `KeyMapper` into a finite-state parser (`count` + `pending_op` + `pending_prefix`) emitting composable `serde` `Command`s. Both Normal operator+motion (`dw`, `cw`, `yw`) and Visual selections (`v`/`V`) resolve to one canonical `SelectionRange { start_char, end_char, linewise }` before executing `Delete`/`Change`/`Yank`. `vix-core` emits display-column `StyledSegment`s for `vix-tui` to style.
- **Pros:** Authentic Vim grammar, zero duplicate operator logic, zero new crates, and a reusable highlight-span pipeline ready for Tree-sitter.
- **Cons:** Requires careful inclusive/exclusive motion range math and upgrading `render.rs` from plain text lines to styled `Span`s.

### Approach 2: Separate Normal/Visual Commands + `regex` Crate Search
Keep operator combos and Visual actions as separate `Command` variants and pull in `regex` for `/regex`.
- **Pros:** Immediate regex search.
- **Cons:** Combinatorial `Command` explosion, duplicated editing logic, external crate fetch, and transient regex-error churn during live typing.

### Approach 3: Selection-First (Helix/Kakoune) Engine
Replace `Cursor` with an always-active `Selection` even in Normal mode.
- **Pros:** Multi-cursor friendly.
- **Cons:** Contradicts authentic Vim `operator → motion` muscle memory (`dw`, `cw`).

**Why Approach 1 was picked:** Keeps the Vim engine DRY, authentic, offline-clean, and directly extensible to text objects and Tree-sitter syntax highlighting.

---

## 5. Detailed Design

### 5.1 Modes & Composable `Command` Bus (`crates/vix-core/src/{key,command}.rs`)
1. **`Mode`:** `Normal`, `Insert`, `Visual`, `VisualLine`, `Command`, `Search`.
2. **Core Enums (all `Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq`):**
   - `Operator`: `Delete`, `Change`, `Yank`.
   - `VisualKind`: `Char`, `Line`.
   - `SearchDirection`: `Forward`, `Backward`.
   - `OperatorTarget`: `Motion(Motion)`, `Direction(Direction)`, `Line`, `VisualSelection`.
   - `Motion` (existing + updated semantics): `LineStart` (`0`), `LineEnd` (`$`), `WordForward` (`w`), `WordBackward` (`b`), `WordEnd` (`e`), `FileStart` (`gg`), `FileEnd` (`G`), `HalfPageDown` (`Ctrl+d`), `HalfPageUp` (`Ctrl+u`).
3. **`Command` Updates (all `Serialize, Deserialize`):**
   - `Move { dir: Direction, count: usize }` *(replaces M1/M2 `Move(Direction)`; `count` defaults/clamps to `>= 1`)*
   - `Motion { motion: Motion, count: Option<usize> }` *(`count: None` vs `Some(n)` distinguishes `G` = last line vs `10G` = line 10, and `gg` = line 1 vs `5gg` = line 5!)*
   - `ApplyOperator { op: Operator, target: OperatorTarget, count: usize }`
   - `DeleteCharUnderCursor { count: usize }` (`x`, `3x`)
   - `Paste { before: bool, count: usize }` (`p`, `P`, `2p`)
   - `EnterVisual(VisualKind)` (`v`, `V`)
   - `ExitVisual` (`Esc` or toggling same Visual key)
   - `EnterSearch(SearchDirection)` (`/` or `?`)
   - `CancelSearch`
   - `SearchPushChar(char)`
   - `SearchBackspace`
   - `SubmitSearch`
   - `SearchNext { reverse: bool }` (`n`, `N`)
   - `ClearSearchHighlight` (`:noh` / `:nohlsearch`)
   - *(Note: `DeleteLine` from M2 is unified cleanly into `ApplyOperator { op: Operator::Delete, target: OperatorTarget::Line, count }` — no duplicate line-delete command!)*
4. **Ex-Command Addition (`parse_ex_command`):**
   - `noh` | `nohlsearch` (no extra args) → `ExCommand::NoHighlight` → dispatches `Command::ClearSearchHighlight`.
5. **Finite-State `KeyMapper` (`crates/vix-core/src/key.rs`):**
   - State fields: `pre_count: Option<usize>`, `pending_op: Option<Operator>`, `post_count: Option<usize>`, `pending_prefix: Option<char>` (e.g. `'g'`), plus cached `pending_display: String` so `pending_keys(&self) -> Option<&str>` returns e.g. `Some("3d")`, `Some("12g")`, `Some("d2")`, `None`.
   - **Count parsing (in `Normal`, `Visual`, `VisualLine`):**
     - `'1'..='9'` always accumulates into `post_count` (if `pending_op` is `Some`) or `pre_count` (if `pending_op` is `None`), capped at `MAX_COUNT = 100_000`.
     - `'0'` continues an active count if the current count slot is `Some(_)`; otherwise `'0'` is `Motion::LineStart`!
     - Effective count helper: if `pending_op` is `Some`, `pre_count.unwrap_or(1).saturating_mul(post_count.unwrap_or(1)).min(MAX_COUNT)`.
   - **Normal mode operator-pending (`pending_op == Some(op)`):**
     - Same operator key (`d`+`d`, `y`+`y`, `c`+`c`) → `ApplyOperator { op, target: Line, count }` (clears state).
     - `'g'` → sets `pending_prefix = Some('g')`; second `'g'` → `ApplyOperator { op, target: Motion(FileStart), count }`.
     - Motion/direction keys (`h`/`j`/`k`/`l`, `0`, `$`, `w`, `b`, `e`, `G`) → `ApplyOperator { op, target: ..., count }` (clears state).
     - `Esc` or any invalid follow-up key → clears pending state and returns `None`.
   - **Normal mode (no `pending_op`):**
     - `'d'` / `'c'` / `'y'` → sets `pending_op` (retaining `pre_count`), returns `None`.
     - `'g'` → sets `pending_prefix = Some('g')`; second `'g'` → `Motion { motion: FileStart, count: pre_count }`.
     - `'v'` → `EnterVisual(VisualKind::Char)`; `'V'` → `EnterVisual(VisualKind::Line)` (clears pending).
     - `'p'` → `Paste { before: false, count }`; `'P'` → `Paste { before: true, count }`.
     - `'/'` → `EnterSearch(SearchDirection::Forward)`; `'?'` → `EnterSearch(SearchDirection::Backward)`.
     - `'n'` → `SearchNext { reverse: false }`; `'N'` → `SearchNext { reverse: true }`.
     - `'x'` → `DeleteCharUnderCursor { count }`; `'h'`/`'j'`/`'k'`/`'l'` → `Move { dir, count }`; `'0'`/`'$'`/`'w'`/`'b'`/`'e'`/`'G'`/`Ctrl+d`/`Ctrl+u` → `Motion { motion, count }`.
     - `'i'`/`'a'`/`'I'`/`'A'`/`'o'`/`'O'`, `'u'`, `Ctrl+r`, `':'` unchanged (clearing pending state).
     - `Esc` → clears pending state, returns `None`.
   - **Visual / VisualLine modes:**
     - Movement & motions (`h`/`j`/`k`/`l`, `0`, `$`, `w`, `b`, `e`, `gg`, `G`, `Ctrl+d`, `Ctrl+u`, plus counts!) emit `Move` / `Motion` with count.
     - `'d'` or `'x'` → `ApplyOperator { op: Delete, target: VisualSelection, count: 1 }`.
     - `'y'` → `ApplyOperator { op: Yank, target: VisualSelection, count: 1 }`.
     - `'c'` → `ApplyOperator { op: Change, target: VisualSelection, count: 1 }`.
     - `'v'` → `ExitVisual` if in `Visual`, else `EnterVisual(VisualKind::Char)` if in `VisualLine`.
     - `'V'` → `ExitVisual` if in `VisualLine`, else `EnterVisual(VisualKind::Line)` if in `Visual`.
     - `Esc` → `ExitVisual`.
   - **Search mode:**
     - Printable `Char(c)` (no Ctrl/Alt/Super) → `SearchPushChar(c)`.
     - `Backspace` → `SearchBackspace`.
     - `Esc` → `CancelSearch`.
     - `Enter` → `SubmitSearch`.

### 5.2 Registers, Unified `SelectionRange` & Operator Execution (`crates/vix-core/src/{register,app}.rs`)
1. **`Registers` (`crates/vix-core/src/register.rs`):**
   - `RegisterContent { pub text: String, pub linewise: bool }`.
   - `Registers { unnamed: Option<RegisterContent> }` with `set_unnamed(text, linewise)` and `unnamed() -> Option<&RegisterContent>`.
   - **Linewise convention:** `text` stores the logical line content WITHOUT a trailing `\n` (e.g., 1 line `"foo"`, 2 lines `"foo\nbar"`, 1 empty line `""`).
2. **`SelectionRange`:**
   - `{ pub start_char: usize, pub end_char: usize, pub linewise: bool, pub start_line: usize, pub end_line: usize }`.
   - **Resolution from Visual / VisualLine:**
     - `Visual` (charwise): `lo = min((anchor_line, anchor_col), (cursor.line, cursor.col))`, `hi = max(...)`. `start_char = char_idx_at(lo.0, lo.1)`; `end_char` = end of `hi` grapheme (if `hi` line non-empty, `grapheme_char_range(hi.0, hi.1).1`, else `char_idx_at(hi.0, 0)`).
     - `VisualLine` (linewise): `start_line = min(anchor_line, cursor.line)`, `end_line = max(anchor_line, cursor.line)`.
   - **Resolution from Normal Operator + Target:**
     - `OperatorTarget::Line`: `start_line = cursor.line`, `end_line = (cursor.line + count - 1).min(line_count - 1)`, `linewise = true`.
     - Linewise motion targets (`Direction::Up`, `Direction::Down`, `Motion::FileStart`, `Motion::FileEnd`): compute target line using the motion with `count`; resolve linewise over `min(cursor.line, target_line)..=max(cursor.line, target_line)`.
     - Charwise motion targets:
       - Inclusive (`Direction::Right`, `Motion::LineEnd`, `Motion::WordEnd`): include the target grapheme.
       - Exclusive (`Direction::Left`, `Motion::LineStart`, `Motion::WordForward`, `Motion::WordBackward`): exclude the target endpoint (`start_char` = smaller offset, `end_char` = larger offset).
       - **Vim `cw` ergonomics *(our call)*:** When `op == Operator::Change` and `target == OperatorTarget::Motion(Motion::WordForward)` and the cursor starts on a non-whitespace grapheme, resolve to `WordEnd` (inclusive) so `cw` replaces the word without eating the trailing space (matching real Vim!).
3. **Unified Execution (`Delete`, `Yank`, `Change`):**
   - **Yank:** stores text in `registers.unnamed` (linewise or charwise); exits Visual if active; moves cursor to start of range; sets info message when yanking multiple lines (e.g., `"3 lines yanked"`). Never modifies buffer or history.
   - **Delete:** stores deleted text in `registers.unnamed`; removes range via a single `EditOp::Delete` (using the exact M2 last-line newline rule for linewise deletes so no phantom empty line is left on `"a\nb"` or `"a\nb\n"`!); commits one atomic `Transaction`; exits Visual → Normal; clamps cursor cleanly.
   - **Change:** stores deleted text in `registers.unnamed`; enters `Mode::Insert`, calls `history.begin_group(before_cursor)` FIRST, then executes the delete via `history.record_op(...)` inside that group:
     - For linewise change (`cc`, `c2j`, VisualLine `c`): replaces the target lines with a single empty line (keeping the surrounding newlines intact!) and places cursor at `(start_line, 0)` in `Mode::Insert`.
     - For charwise change (`cw`, `c$`, Visual `c`): deletes `[start_char, end_char)` and places cursor at the deletion point in `Mode::Insert`.
     - Exiting Insert mode (`Esc`) commits the entire change + typed text as **one** undoable `Transaction`!
4. **Paste (`p` / `P`):**
   - No-op if `registers.unnamed()` is `None`.
   - Repeats content `count` times (for linewise, joined by `"\n"`).
   - Charwise `p`: inserts after current grapheme (at `col + 1` if line non-empty, else `0`); `P`: inserts at current `col`. Places cursor on the last pasted grapheme.
   - Linewise `p`: inserts `"\n" + repeated` at EOL of `cursor.line`, moves cursor to `(cursor.line + 1, first_non_blank_col)`. Linewise `P`: inserts `repeated + "\n"` at start of `cursor.line`, moves cursor to `(cursor.line, first_non_blank_col)`.
   - Commits one atomic `Transaction`.

### 5.3 Incremental Literal Search (`crates/vix-core/src/search.rs`)
- `SearchMatch { pub line: usize, pub start_col: usize, pub end_col: usize }` (half-open grapheme indices `[start_col, end_col)` on `line`).
- `SearchState`:
  - `pub query: String` (confirmed query)
  - `pub input: String` (live typing buffer in `Mode::Search`)
  - `pub direction: SearchDirection`
  - `pub active_direction: SearchDirection` (direction of current live prompt)
  - `pub matches: Vec<SearchMatch>`
  - `pub current_match: Option<usize>`
  - `pub highlighted: bool` (cleared by `:noh`, re-enabled on new search or `n`/`N`)
  - `pub pre_search_cursor: Cursor`
- **Matching:** For each logical line `0..line_count`, scans non-overlapping literal occurrences of `pattern` (case-sensitive) and converts byte offsets to grapheme column intervals `[start_col, end_col)` so highlighting aligns cleanly with grapheme clusters!
- **Navigation:**
  - Live typing previews nearest match in `active_direction` from `pre_search_cursor` (wrapping if needed).
  - `Enter` confirms: if `input` is empty and `query` is non-empty, reuses `query`; if no matches, sets error `E486: Pattern not found: <pattern>` and restores `pre_search_cursor`; else keeps cursor at match and returns to `Mode::Normal`.
  - `Esc` or `Backspace` on empty `input`: returns to `Mode::Normal`, restores `pre_search_cursor`, restores previous confirmed highlights (or clears if none).
  - `n` / `N`: recomputes matches if needed, jumps strictly past current cursor (forward or backward depending on `direction ^ reverse`), wrapping around with info message `"Search hit BOTTOM, continuing at TOP"` / `"Search hit TOP, continuing at BOTTOM"`. If `query` is empty, sets error `"E35: No previous search pattern"`.
- **Buffer-edit safety:** After any buffer mutation (edit, delete, paste, undo, redo) or `:e`/`:e!`, if `search.highlighted` is true, recompute `search.matches` from the updated buffer (or clear on `:e`/`:e!`) so match ranges can NEVER go out of bounds!

### 5.4 Display-Column `HighlightSpan` Layer & TUI (`vix-core` → `vix-tui`)
1. **`vix-core` (`crates/vix-core/src/highlight.rs` or in `app.rs`):**
   - `HighlightKind { Selection, SearchMatch, SearchCurrent }` (`Debug, Copy, Clone, PartialEq, Eq`).
   - `StyledSegment { pub text: String, pub highlight: Option<HighlightKind> }` (`Debug, Clone, PartialEq, Eq`).
   - `AppState::render_styled_line(&self, line_idx: usize, left_col: usize, width: usize) -> Vec<StyledSegment>`:
     - Determines selection grapheme range on `line_idx` (if `Mode::Visual` or `Mode::VisualLine`) and search match grapheme ranges on `line_idx` (if `search.highlighted`).
     - Walks graphemes on `line_idx` with the exact same display-column / `TAB_WIDTH` / wide-char edge clipping math as `Buffer::render_line_slice` (reusing shared helpers so there is zero drift!).
     - Priority per grapheme: `Selection` > `SearchCurrent` > `SearchMatch` > `None`.
     - For `VisualLine` on an empty line (or extending past EOL visually? *(our call)* highlight at least 1 space cell on an empty selected line so empty lines in `V` mode visibly show blue selection!).
     - Coalesces adjacent runs with identical `highlight` into `StyledSegment`s.
2. **`vix-tui` Updates (`theme.rs`, `render.rs`, `terminal.rs`):**
   - `Theme`:
     - `Mode::Visual | Mode::VisualLine` → `self.visual_accent` (blue border + bold blue pill: `" VISUAL "` / `" V-LINE "`).
     - `Mode::Search` → `self.command_accent` (amber border + bold amber `" SEARCH "` pill).
     - `highlight_style(&self, kind: HighlightKind) -> Style`:
       - `Selection`: blue-tinted background (e.g., `Color::Rgb(45, 75, 130)`)
       - `SearchMatch`: muted amber background with dark foreground
       - `SearchCurrent`: bright orange/gold background with black bold foreground
   - `TerminalGuard`: `SteadyBlock` in `Normal`, `Visual`, `VisualLine`; `SteadyBar` in `Insert`, `Command`, `Search`.
   - `render.rs`:
     - Renders each visible text row using `state.render_styled_line(...)` mapped to `Line::from(Vec<Span>)`!
     - Bottom bar in `Mode::Search` renders `format!("{}{}", prefix, state.search.input)` where `prefix` is `'/'` or `'?'`, placing hardware cursor at `1 + UnicodeWidthStr::width(input)` clamped to `layout.command.width.saturating_sub(1)`.
     - Hardware cursor in `Visual` / `VisualLine` renders at the active cursor cell inside the viewport (same display-col math as `Normal`/`Insert`).

---

## 6. What's Left to the Builder

- Exact RGB values for `selection_bg`, `search_match_bg`, and `search_current_bg` within the blue/amber theme.
- Internal helper decomposition for motion target resolution and range calculation inside `vix-core`.
- Whether `StyledSegment` lives in its own `highlight.rs` module or inside `app.rs` / `buffer.rs`.
- Exact wording of multi-line yank info messages (as long as `E32`, `E35`, `E37`, `E471`, `E486`, `E492`, and wrap messages match verbatim).
