# `vix` — Milestone 4 Design (Complete Core Vim Muscle Memory)

**Date:** 2026-12-13  
**Status:** Approved (autonomous progression per user directive; builder-reviewed)  
**Scope:** Milestone 4 — tying up core single-buffer Vim motions, text objects, quick edits, registers/clipboard, and `.` dot-repeat before multi-pane workspaces

---

## 1. Intent & Why

Milestones 1–3 delivered a solid single-buffer Vim editor (Insert red theme, Visual/Visual-Line blue theme, unnamed yank/paste, incremental `/` & `?` search, undo/redo, and `[count][operator][motion]`). Before adding multi-pane workspaces (M5) or syntax highlighting (M6), Milestone 4 completes authentic single-buffer Vim muscle memory so daily editing feels effortless: WORD motions, inline char find/till, bracket matching, text objects (`ciw`, `di"`, `va{`), quick edits (`~`, `r`, `J`, `D`, `C`, `Y`, `s`, `S`), `.` dot-repeat, viewport recentering (`zz`/`zt`/`zb`), and named + OSC 52 clipboard registers.

---

## 2. Goals, Non-Goals, and Anti-Goals

### Milestone 4 Goals
1. **Complete motions:** `W`/`B`/`E` (WORD), `^` (first non-blank), `ge` (backward word end), `%` (matching `()[]{}`), `f`/`F`/`t`/`T` + `;`/`,` (inline char find/till, composable with counts and operators), `Ctrl+f`/`Ctrl+b` (full-page scroll), and `zz`/`zt`/`zb` (viewport recentering).
2. **Text objects (`i`/`a`):** `iw`/`aw`, `iW`/`aW`, `i"`/`a"`, `i'`/`a'`, `` i` ``/`` a` ``, `i(`/`)`/`b` & `a(`/`)`/`b`, `i[`/`]` & `a[`/`]`, `i{`/`}`/`B` & `a{`/`}`/`B` — working in **both** operator-pending (`ciw`, `di"`, `ya{`) and Visual/VisualLine (`viw`, `va(`) modes.
3. **Quick single-key edits:** `~` (toggle case in Normal and Visual), `r<ch>` (replace char), `J` (join lines), `D` (`d$`), `C` (`c$`), `Y` (`yy`), `s` (substitute char → Insert), `S` (`cc`).
4. **Dot-repeat (`.`):** Repeats the last edit (atomic edits, operator+motion, operator+text-object, `s`/`S`, and Insert/Change sessions including typed text) as a single undoable `Transaction`, with optional count override (`3.`).
5. **Named registers (`"a`–`"z`, `"A`–`"Z` append) & Ghostty/Kitty OSC 52 clipboard (`"+`):** `vix-core` stays 100% terminal-agnostic by queueing clipboard text for `vix-tui` to emit via OSC 52 (`\x1b]52;c;<base64>\x07`) with zero external crates.
6. **Code hygiene:** Extract pure motion/text-object resolution helpers into `crates/vix-core/src/motion.rs` so `app.rs` stays manageable and testable.

### Non-Goals (Deferred to M5+)
- Visual-Block mode (`Ctrl+v`), macros (`q`/`@`), marks (`m`/`'`), jump list (`Ctrl+o`/`Ctrl+i`), `:s` search-and-replace.
- Reading *from* the system clipboard over OSC 52 (write-only OSC 52 on `"+y`/`"+d` in M4; `"+p` reads from `Registers::clipboard` stored in-session).
- Multi-buffer/multi-pane splits, Tree-sitter, or `vix-server`.

### Anti-Goals
- Adding any external crate dependency (base64 for OSC 52 is ~25 lines of pure Rust in `vix-tui`).
- Leaking terminal escape sequences or `ratatui`/`crossterm` types into `vix-core`.
- Breaking existing M1–M3 keybindings or tests.

---

## 3. Constraints

- Zero new external crates; `vix-core` remains 100% terminal-agnostic; every mutation routes through `serde`-serializable `Command` variants in `AppState::dispatch`.
- `cargo fmt --all -- --check`, `cargo test --workspace --offline`, `cargo clippy --workspace --all-targets --offline -- -D warnings`, and `cargo build --release --offline` MUST pass cleanly.

---

## 4. Approaches Considered

### Approach 1: Pure `motion.rs` Resolver + Command-Log Dot-Repeat + Decoupled OSC 52 Queue — **Selected**
Extract motion, bracket, char-find, and text-object math into pure functions in `crates/vix-core/src/motion.rs` feeding our existing `SelectionRange` pipeline. Record repeatable edits as a compact `RecordedEdit` struct (initial `Command` + optional `Vec<Command>` of Insert-mode keystrokes) replayed through `AppState::dispatch`. Keep OSC 52 emission inside `crates/vix-tui/src/clipboard.rs` driven by `AppState::take_pending_clipboard_write()`.
- **Pros:** Clean module boundaries, 100% headless-testable `.` repeat and text objects, zero new crates, reuses `SelectionRange` and `History` transaction grouping automatically.
- **Cons:** Must guard against recursive recording while replaying `.`.

### Approach 2: Direct Rope-Delta Dot-Repeat
Replay raw `EditOp`s at the new cursor offset for `.`.
- **Pros:** Fewer recorded commands.
- **Cons:** Breaks completely on motions/text-objects (`ciw` on a 3-letter word repeated on a 9-letter word must delete 9 chars, not 3!). Rejected.

**Why Approach 1 was picked:** Replaying semantic `Command`s is the only way `.` works authentically on `dw`, `ciw`, `di"`, `rX`, `~`, and `o<text><Esc>` across differently sized words and lines.

---

## 5. Detailed Design

### 5.1 Extended Motions & Text Objects (`crates/vix-core/src/motion.rs`, `command.rs`)
1. **New Enums (all `Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq`):**
   - `CharFindKind`: `FindForward` (`f`), `FindBackward` (`F`), `TillForward` (`t`), `TillBackward` (`T`).
   - `TextObjectScope`: `Inner`, `Around`.
   - `TextObjectKind`: `Word`, `BigWord`, `DoubleQuote`, `SingleQuote`, `Backtick`, `Paren`, `Bracket`, `Brace`.
   - `ViewportAlign`: `Center` (`zz`), `Top` (`zt`), `Bottom` (`zb`).
2. **`Motion` Additions:**
   - `LineFirstNonBlank` (`^`)
   - `BigWordForward` (`W`), `BigWordBackward` (`B`), `BigWordEnd` (`E`)
   - `WordEndBackward` (`ge`)
   - `MatchBracket` (`%`)
   - `CharFind { kind: CharFindKind, target: char }` (`f`/`F`/`t`/`T`)
   - `RepeatCharFind { reverse: bool }` (`;`/`,`)
   - `PageDown` (`Ctrl+f`), `PageUp` (`Ctrl+b`)
3. **`OperatorTarget` Addition:**
   - `TextObject { scope: TextObjectScope, kind: TextObjectKind }`
4. **Pure Resolution Rules (`crates/vix-core/src/motion.rs`):**
   - **WORD (`W`/`B`/`E`):** 2 classes (`Whitespace` vs `NonWhitespace`), same line-crossing & clamping behavior as `w`/`b`/`e`.
   - **`ge`:** moves backward to the last grapheme of the previous word/punctuation run (crossing line boundaries, clamping at `(0, 0)`).
   - **`%`:** checks if cursor is on one of `()[]{}`; if not, scans forward on the current line to the first bracket. Walks forward (for openers) or backward (for closers) across lines tracking nesting depth; no-op if unmatched. Inclusive when used with operators (`d%`, `y%`, `c%`).
   - **`f`/`F`/`t`/`T` + `;`/`,`:** searches only on the current logical line (by grapheme!). `f`/`F` lands ON the `count`-th occurrence of `target`; `t`/`T` lands 1 grapheme before (for `t`) or 1 grapheme after (for `T`) the `count`-th occurrence. `AppState` remembers `last_char_find: Option<(CharFindKind, char)>`; `;` repeats in same direction, `,` repeats in opposite direction (`f`↔`F`, `t`↔`T`). When used with operators, forward `f`/`t` are inclusive of the landing grapheme; backward `F`/`T` are exclusive of the starting grapheme (matching Vim!). If not found on current line, motion is a no-op (and operator does nothing).
   - **Text Objects (`resolve_text_object(buffer, line, col, scope, kind) -> Option<SelectionRange>`):**
     - `Word` / `BigWord`: finds contiguous run of cursor's class (`Word`/`Punctuation`/`Whitespace` for `Word`; `NonWhitespace`/`Whitespace` for `BigWord`). `Inner` selects the run; `Around` extends to include trailing whitespace (or leading whitespace if no trailing whitespace exists on the line).
     - `DoubleQuote` / `SingleQuote` / `Backtick`: single-line delimiter pair. If cursor is between or on a valid pair on `line`, selects that pair; otherwise scans forward on `line` for the next pair. `Inner` excludes quotes; `Around` includes both quotes. Returns `None` if no pair found.
     - `Paren` (`()`), `Bracket` (`[]`), `Brace` (`{}`): multi-line balanced nesting search. If cursor is on an opener/closer or inside a balanced pair, selects the innermost enclosing pair; else scans forward on `line` for the first opener and its matching closer. `Inner` excludes both delimiters; `Around` includes both delimiters. Returns `None` if unmatched.

### 5.2 Quick Edits, Visual Text Objects, Registers & Dot-Repeat (`command.rs`, `register.rs`, `key.rs`, `app.rs`)
1. **New / Updated `Command` Variants (all `serde::{Serialize, Deserialize}`):**
   - `ApplyOperator { op: Operator, target: OperatorTarget, count: usize, register: Option<char> }`
   - `DeleteCharUnderCursor { count: usize, register: Option<char> }`
   - `Paste { before: bool, count: usize, register: Option<char> }`
   - `SelectTextObject { scope: TextObjectScope, kind: TextObjectKind }` (for `viw`, `va"`, `vi(` in Visual/VisualLine — *(our call)* replaces the current selection with the resolved text object in `Mode::Visual`, setting `visual_anchor` to selection start and `cursor` to inclusive end!)
   - `ToggleCase { count: usize }` (`~` in Normal or Visual/VisualLine)
   - `ReplaceChar { ch: char, count: usize }` (`r<ch>`)
   - `JoinLines { count: usize }` (`J`)
   - `SubstituteChar { count: usize, register: Option<char> }` (`s`)
   - `AlignViewport(ViewportAlign)` (`zz`, `zt`, `zb`)
   - `RepeatLastEdit { count: Option<usize> }` (`.`)
2. **`KeyMapper` Extensions (`crates/vix-core/src/key.rs`):**
   - Add pending states for:
     - Register prefix: `"` followed by `'a'..='z' | 'A'..='Z' | '+' | '"'` → sets `pending_register: Option<char>` (shown in `pending_keys()` e.g. `"\"a"`, `"\"+y"`).
     - Char-find awaiting char: `f`/`F`/`t`/`T` (both standalone in Normal/Visual AND after `pending_op` like `df)`) → next printable `Char(c)` emits `Motion(CharFind)` or `ApplyOperator(Motion(CharFind))`!
     - Replace awaiting char: `r` in Normal → next printable `Char(c)` emits `ReplaceChar { ch: c, count }`.
     - Text-object prefix: inside `pending_op` (`d`/`c`/`y`) OR inside `Visual`/`VisualLine`, pressing `'i'` or `'a'` enters pending text-object scope; next key (`w`, `W`, `"`, `'`, `` ` ``, `(`, `)`, `b`, `[`, `]`, `{`, `}`, `B`) emits `ApplyOperator { target: TextObject { .. } }` or `SelectTextObject { .. }`!
     - `'g'` prefix: `'g'`+`'g'` → `FileStart`, `'g'`+`'e'` → `WordEndBackward`.
     - `'z'` prefix in Normal: `'z'`+`'z'` → `AlignViewport(Center)`, `'z'`+`'t'` → `AlignViewport(Top)`, `'z'`+`'b'` → `AlignViewport(Bottom)`.
     - Single-key mappings in Normal: `W`/`B`/`E`, `^`, `%`, `;`, `,`, `Ctrl+f`/`Ctrl+b`, `~`, `J`, `.`, `D` (`d$`), `C` (`c$`), `Y` (`yy`), `s` (`SubstituteChar`), `S` (`cc`).
     - In Visual/VisualLine: `~` → `ToggleCase { count: 1 }`, plus `W`/`B`/`E`, `^`, `%`, `ge`, `f`/`F`/`t`/`T`, `;`/`,`, `Ctrl+f`/`Ctrl+b`, `i`/`a` text objects!
3. **`Registers` (`crates/vix-core/src/register.rs`):**
   - `write(&mut self, reg: Option<char>, text: String, linewise: bool) -> Option<String>`:
     - Always updates `self.unnamed`.
     - If `reg == Some('a'..='z')`, stores in `self.named[&r]`.
     - If `reg == Some('A'..='Z')`, appends to `self.named[&lower]` (joining with `"\n"` if linewise, direct concat if charwise).
     - If `reg == Some('+')`, stores in `self.clipboard` AND returns `Some(clipboard_text)` so `AppState` queues it for OSC 52!
   - `read(&self, reg: Option<char>) -> Option<&RegisterContent>`: reads `unnamed` (`None` or `Some('"')`), `clipboard` (`Some('+')`), or `named[&r.to_ascii_lowercase()]`.
4. **Quick Edit Semantics (`crates/vix-core/src/app.rs`):**
   - **`ToggleCase` (`~`):** in Visual/VisualLine toggles case of every grapheme in `SelectionRange`, exits Visual → Normal, commits 1 `Transaction`. In Normal toggles `count` graphemes on current line starting at cursor, advances cursor by `count` (clamped), commits 1 `Transaction`.
   - **`ReplaceChar` (`r<ch>`):** if `cursor.col + count <= line_grapheme_count`, replaces those `count` graphemes with `ch.to_string().repeat(count)`, sets cursor to `cursor.col + count - 1`, commits 1 `Transaction`; else no-op.
   - **`JoinLines` (`J`):** joins `joins = if count <= 1 { 1 } else { count - 1 }` line breaks starting at `cursor.line` (clamped to available following lines). For each join: trims leading ASCII/Unicode whitespace on the next line, inserts `" "` between lines unless the preceding line is empty or already ends with whitespace, places cursor at the join point, commits 1 `Transaction`.
   - **`SubstituteChar` (`s`):** deletes up to `count` graphemes on current line into register, enters `Mode::Insert` inside `history.begin_group(before_cursor)` so `Esc` + `u` undoes both delete and typed text as 1 `Transaction`!
   - **`AlignViewport` (`zz`/`zt`/`zb`):** `Top` -> `top_line = cursor.line`; `Center` -> `top_line = cursor.line.saturating_sub(viewport.height / 2)`; `Bottom` -> `top_line = cursor.line.saturating_sub(viewport.height.saturating_sub(1))`.
5. **Dot-Repeat (`.`):**
   - `RecordedEdit { initial: Command, insert_ops: Vec<Command> }`.
   - `AppState` tracks `last_edit: Option<RecordedEdit>`, `recording_insert: Option<RecordedEdit>`, and `replaying_dot: bool` (prevents recursive recording!).
   - Repeatable standalone commands (`DeleteCharUnderCursor`, `Paste`, `ToggleCase`, `ReplaceChar`, `JoinLines`, `ApplyOperator { op: Delete, .. }`): save `last_edit = Some(RecordedEdit { initial: cmd_normalized, insert_ops: vec![] })`, where *(our call, matching Vim)* `register` is stripped to `None` on delete/change/substitute commands (so `"adw` followed by `.` deletes into unnamed) while `register` is preserved on `Paste` (so `"ap` followed by `.` pastes `"a` again).
   - Repeatable Insert-entering commands (`EnterInsertMode(_)`, `ApplyOperator { op: Change, .. }`, `SubstituteChar`): start `recording_insert = Some(RecordedEdit { initial: cmd_normalized, insert_ops: vec![] })`; while in `Mode::Insert`, append `InsertChar`/`InsertNewline`/`InsertTab`/`Backspace`/`DeleteCharForward` into `insert_ops`; *(our call, matching Vim)* receiving `Command::Move` (arrow keys) inside `Mode::Insert` resets `recording_insert` to a fresh `EnterInsertMode(BeforeCursor)` with empty `insert_ops`; on `ExitInsertMode`, move `recording_insert` into `last_edit` if it has ops or is an edit-entering command (`Change`/`SubstituteChar`/`OpenBelow`/`OpenAbove`).
   - `Command::RepeatLastEdit { count }`: if `last_edit` is `Some(rec)`, clone `rec`, apply optional `count` override to `rec.initial`, set `replaying_dot = true`, dispatch `rec.initial`, then dispatch each op in `rec.insert_ops` + `Command::ExitInsertMode` (if `rec.initial` entered Insert mode), then set `replaying_dot = false`.
6. **OSC 52 Clipboard in `vix-tui` (`crates/vix-tui/src/clipboard.rs`):**
   - `pub fn encode_base64(input: &[u8]) -> String` (pure RFC 4648 base64, unit-tested).
   - `pub fn format_osc52(text: &str) -> String` (`format!("\x1b]52;c;{}\x07", encode_base64(text.as_bytes()))`).
   - In `vix_tui::run`: after each `state.handle_key(k)`, if `let Some(text) = state.take_pending_clipboard_write()`, write `format_osc52(&text)` to `stdout` and flush!

---

## 6. What's Left to the Builder

- Internal helper decomposition in `motion.rs` and `app.rs`.
- Handling of zero-length / unmatched text objects (graceful no-op, staying in current mode).
