# `vix` — Milestone 4.1 Design (Motions, Word Search & Substitute, Indentation, Jumps, Marks & Numbers)

**Date:** 2026-12-13  
**Status:** Approved (autonomous progression per user directive; builder-reviewed)  
**Scope:** Milestone 4.1 — first half of pure-Vim core parity (followed immediately by M4.2: Visual-Block, prompt autocomplete/history, relative numbers, and welcome screen)

---

## 1. Intent & Why

After hands-on testing of Milestones 1–4, the user requested completing pure Vim core parity before moving on to multi-pane workspaces (M5). Milestone 4.1 delivers the high-impact core editing & navigation primitives: paragraph/screen motions (`{`/`}`, `H`/`M`/`L`, `g_`), word-under-cursor search (`*`/`#`), `:s`/`:%s` search-and-replace, `>>`/`<<` + auto-indent, jump list (`Ctrl+o`/`Ctrl+i`), marks (`m`/`'`/`` ` ``), `:42` line jump, and `Ctrl+a`/`Ctrl+x` integer inc/dec.

---

## 2. Goals, Non-Goals, and Anti-Goals

### Milestone 4.1 Goals
1. **Motions:** `{` / `}` (paragraph jump across blank lines), `H` / `M` / `L` (screen top/middle/bottom), `g_` (last non-blank grapheme on line) — working in Normal, Visual/VisualLine, and Operator-pending (`d}`, `y{`, `dg_`, etc.).
2. **Word search (`*` / `#`) & Ex substitute (`:s`, `:%s`, `:'<,'>s`):**
   - `*` / `#` searches for the word under cursor forward/backward with **whole-word boundaries** (`whole_word: true` on `SearchState`, so `*` on `"id"` does not match `"next_id"`), setting confirmed `search.query` & highlights so `n`/`N`/`:noh` work seamlessly. (`/`, `?` use `whole_word: false`.)
   - `:s/old/new/[g]`, `:%s/old/new/[g]`, `:'<,'>s/old/new/[g]` performs literal replacement across current line, whole buffer, or last visual line range as a single undoable `Transaction` (supporting non-`/` delimiters like `|` or `#` too!).
3. **Indentation & auto-indent:**
   - `>>` / `<<` (Normal, with count, repeatable via `.`) and `>` / `<` (Visual/VisualLine) shift lines by `TAB_WIDTH` (4 spaces) as a single undoable `Transaction`.
   - Auto-indent preserves leading whitespace (`' '` / `'\t'`) of the current line when pressing `Enter`, `o`, or `O` in Insert mode.
4. **Navigation & quick editing ergonomics:**
   - **Jump list (`Ctrl+o` / `Ctrl+i`):** records pre-jump cursor positions on long jumps (`gg`, `G`, `%`, `{`, `}`, `/`, `?`, `*`, `#`, `:42`, marks) so `Ctrl+o` steps back and `Ctrl+i` steps forward (cleanly disambiguated from `Tab` by Kitty Keyboard Protocol!).
   - **Marks (`m<a-z>`, `'<a-z>`, `` `<a-z> ``):** buffer-local lowercase marks jumping to line first non-blank (`'`) or exact `(line, col)` (`` ` ``), clamped safely after edits.
   - **`:42` line jump:** any positive integer ex-command jumps to 1-based line `N` (clamped to `1..=line_count`) and records a jump list entry.
   - **`Ctrl+a` / `Ctrl+x`:** increments/decrements the signed base-10 integer under or ahead on the current line by `count`, repeatable via `.`, as a single undoable `Transaction`.

### Non-Goals (Covered Next in M4.2)
- Visual-Block (`Ctrl+v`), `o`/`gv`, command-line editing/history/`:e` autocomplete, relative line numbers, and welcome screen (all scheduled in M4.2 immediately after M4.1).
- Regex in `:s` (literal substring replacement in M4.1; zero external crates).

### Anti-Goals
- Adding any external crate dependency or leaking TUI types into `vix-core`.
- Emitting `println!`/`eprintln!`/`dbg!` in `vix-core` (enforced at compile time).

---

## 3. Detailed Design

### 3.1 New Pure Motion Resolvers (`crates/vix-core/src/motion.rs`)
- **`paragraph_backward(buffer, line, count) -> (usize, usize)` (`{`):**
  - A line is "blank" when `buffer.line_str(l).trim().is_empty()`.
  - For each of `count` steps: if `line == 0`, stop at `(0, 0)`. Step upward skipping any blank lines, then skip non-blank lines until landing on a blank line (or line `0`). Returns `(target_line, 0)`.
- **`paragraph_forward(buffer, line, count) -> (usize, usize)` (`}`):**
  - For each of `count` steps: if `line + 1 >= line_count`, stop at `(line_count - 1, 0)`. Step downward skipping any blank lines, then skip non-blank lines until landing on a blank line (or `line_count - 1`). Returns `(target_line, 0)`.
- **`line_last_non_blank_col(buffer, line) -> usize` (`g_`):**
  - Returns the grapheme index of the last non-whitespace grapheme on `line` (or `0` if blank). Inclusive when used with operators (`dg_`, `cg_`, `yg_`)!
- **`word_under_cursor(buffer, line, col) -> Option<String>` (for `*` / `#`):**
  - If cursor is on a `Word` grapheme (alphanumeric or `_`), returns that contiguous word; otherwise scans forward on `line` for the first `Word` run (matching Vim's `*` behavior!). Returns `None` if no word exists on `line`.

### 3.2 Extended `Command`, `Motion`, `ExCommand` & `KeyMapper` (`command.rs`, `key.rs`)
1. **`Motion` additions:** `ParagraphBackward` (`{`), `ParagraphForward` (`}`), `ScreenTop` (`H`), `ScreenMiddle` (`M`), `ScreenBottom` (`L`), `LineLastNonBlank` (`g_`).
2. **`SubstituteRange` enum (`Serialize, Deserialize`):** `CurrentLine`, `AllLines`, `VisualRange`.
3. **New `Command` variants (all `Serialize, Deserialize`):**
   - `SearchWordUnderCursor { backward: bool }` (`*` / `#`)
   - `Substitute { range: SubstituteRange, pattern: String, replacement: String, global: bool }`
   - `IndentLines { outdent: bool, count: usize, visual: bool }` (`>>` / `<<` / Visual `>` / `<`)
   - `SetMark(char)` (`m<a-z>`)
   - `JumpToMark { mark: char, exact_col: bool }` (`'<a-z>` / `` `<a-z> ``)
   - `JumpListStep { forward: bool }` (`Ctrl+o` / `Ctrl+i`)
   - `JumpToLine(usize)` (`:42`, 1-based)
   - `AdjustNumber { delta: isize, count: usize }` (`Ctrl+a` = `+1`, `Ctrl+x` = `-1`)
4. **`ExCommand` additions (`parse_ex_command`):**
   - Positive integer (`"42"`) → `ExCommand::GotoLine(42)`.
   - Substitute syntax: optional range prefix (`""` → `CurrentLine`, `"%"` → `AllLines`, `"'<,'>"` → `VisualRange`) followed by `s` (or `substitute`) + delimiter char `d` (any ASCII punctuation like `/`, `|`, `#`) + `pattern` + `d` + `replacement` + optional `d` + optional flags (`g`) → `ExCommand::Substitute { range, pattern, replacement, global }`. If `pattern` is empty and `search.query` exists, `AppState` can reuse `search.query` (or error `E35: No previous search pattern` if also empty!).
   - Note on `:` from Visual/VisualLine mode: pressing `:` in `Visual`/`VisualLine` records `last_visual_lines = Some((min_line, max_line))`, exits Visual to `Command` mode, and pre-populates `command_input` with `"'<,'>"` just like Vim!!
5. **`KeyMapper` additions:**
   - Pending states: `AwaitingMarkSet` (`m`), `AwaitingMarkJump { exact_col }` (`'` / `` ` ``), `PendingIndent { outdent }` (`>` / `<`), `PrefixG` (`g_` in addition to `gg`/`ge`).
   - Normal single keys: `{`, `}`, `H`, `M`, `L`, `*`, `#`, `Ctrl+o`, `Ctrl+i`, `Ctrl+a`, `Ctrl+x`.
   - Operator-pending targets: `{`, `}`, `H`, `M`, `L`, `g_` (`{`/`}`/`H`/`M`/`L` linewise; `g_` inclusive charwise!).
   - Visual/VisualLine keys: `{`, `}`, `H`, `M`, `L`, `g_`, `>` (`IndentLines { outdent: false, count: 1, visual: true }`), `<` (`IndentLines { outdent: true, count: 1, visual: true }`), `:` (`EnterVisualCommandMode` or `EnterCommandMode` handled cleanly in `AppState` when `mode` is Visual!).

### 3.3 `AppState` Behavior (`crates/vix-core/src/app.rs`)
1. **Screen Motions (`H`/`M`/`L`):**
   - `H`: `line = (viewport.top_line + count.saturating_sub(1)).min(last_visible_line)` (`col = first_non_blank`).
   - `M`: `line = viewport.top_line + (visible_lines / 2)` (`col = first_non_blank`).
   - `L`: `line = last_visible_line.saturating_sub(count.saturating_sub(1)).max(viewport.top_line)` (`col = first_non_blank`).
2. **Word Search (`*` / `#`):**
   - Calls `word_under_cursor`; if `None`, sets info/error `"E348: No string under cursor"`.
   - Sets `search.query = word`, `search.direction = if backward { Backward } else { Forward }`, `search.highlighted = true`, recomputes matches, pushes pre-jump cursor to jump list, and jumps to the next (strictly exclusive) match in `search.direction` (wrapping with standard wrap message if needed).
3. **Ex Substitute (`:s`, `:%s`, `:'<,'>s`):**
   - Resolves target lines (`CurrentLine` = `cursor.line..=cursor.line`; `AllLines` = `0..line_count`; `VisualRange` = `last_visual_lines` or error `"E20: Mark not set"` if none).
   - Walks target lines in reverse order (`.rev()`), finding matches (`match_indices` if `global`, else first `find`), applying `Delete` + `Insert` inside ONE `History` group (`begin_group` / `commit_group`) so a single `u` reverts all substitutions!
   - Shows info message `"{n} substitutions on {lines} lines"` (or error `"E486: Pattern not found: {pattern}"` if 0 matches).
4. **Indentation (`>>`/`<<`, Visual `>`/`<`) & Auto-Indent:**
   - **Indent (`outdent == false`):** inserts `"    "` (4 spaces) at start of each non-empty line in target range (in reverse line order inside ONE `History` group), places cursor at `first_non_blank` of `start_line`, exits Visual if active, records for `.` repeat!
   - **Outdent (`outdent == true`):** removes up to 4 leading `' '` chars (or 1 leading `'\t'`) from each line in target range (in reverse line order inside ONE `History` group), places cursor at `first_non_blank` of `start_line`, exits Visual if active, records for `.` repeat!
   - **Auto-indent (`Enter`, `o`, `O`):** captures leading whitespace prefix (`chars().take_while(|c| *c == ' ' || *c == '\t')`) of the source line:
     - `InsertNewline` (`Enter`): inserts `"\n" + indent` (taking indent from characters *before* cursor on current line, clamped to cursor col) and places cursor at `(line + 1, indent.chars().count())`!
     - `OpenBelow` (`o`) / `OpenAbove` (`O`): inserts `"\n" + indent` (or `indent + "\n"` for `O`) and places cursor at `(new_line, indent.chars().count())`!
5. **Jump List (`Ctrl+o` / `Ctrl+i`) & Marks (`m` / `'` / `` ` ``):**
   - `JumpList { entries: Vec<(usize, usize)>, index: usize }` (capped at 100 entries, deduplicating consecutive identical lines).
   - Pushing a jump truncates forward entries (`entries.truncate(index)`), pushes `(cursor.line, cursor.col)`, sets `index = entries.len()`.
   - `Ctrl+o`: if at tail (`index == entries.len()`), appends current position so `Ctrl+i` can return to it! Moves `index -= 1`, jumps cursor clamped to current buffer bounds.
   - `Ctrl+i`: if `index + 1 < entries.len()`, moves `index += 1` and jumps cursor clamped to bounds.
   - `marks: HashMap<char, (usize, usize)>`: static `(line, col)` coordinates clamped safely to current buffer bounds on jump (keeping `History`/`Transaction` isolated in M4.1). `m<a-z>` stores `(cursor.line, cursor.col)`. `'<a-z>` / `` `<a-z> `` records a jump, jumps to clamped `(line, first_non_blank)` or `(line, col)`; missing mark shows `"E20: Mark not set"`.
   - `:e`/`:e!` clears marks and jump list.
6. **Number Increment/Decrement (`Ctrl+a` / `Ctrl+x`):**
   - Scans current line starting at or before cursor (if cursor is inside a signed base-10 integer `[+-]?[0-9]+`, uses that number; otherwise scans forward on current line for the next signed integer `[+-]?[0-9]+` — matching Vim!).
   - Computes `new_val = val.saturating_add(delta * count as isize)`, replaces the number span as 1 atomic `Transaction`, places cursor on the last digit of the new number, records for `.` repeat!

### 3.4 `vix-tui` Input Note
- Verify `Ctrl+i` (`crossterm::event::KeyCode::Char('i')` + `CONTROL`) already maps cleanly in `crates/vix-tui/src/input.rs` (it does! Because Kitty `DISAMBIGUATE_ESCAPE_CODES` sends `Char('i') + CONTROL` distinct from `Tab`!).
- Ensure `Ctrl+o`, `Ctrl+a`, `Ctrl+x` pass through `input.rs` cleanly (they already map via `KeyCode::Char(c) + CONTROL`!).
