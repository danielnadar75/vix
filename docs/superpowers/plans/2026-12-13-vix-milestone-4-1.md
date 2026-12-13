# `vix` Milestone 4.1 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver Milestone 4.1 pure-Vim core parity: `{`/`}` paragraph motions, `H`/`M`/`L` screen motions, `g_` last non-blank, whole-word `*`/`#` search, `:s`/`:%s`/`:'<,'>s` literal substitute, `>>`/`<<` + Visual `>`/`<` + auto-indent (`Enter`/`o`/`O`), jump list (`Ctrl+o`/`Ctrl+i`), marks (`m`/`'`/`` ` ``), `:42` line jump, and `Ctrl+a`/`Ctrl+x` integer inc/dec.

**Architecture:** Extend `motion.rs` and `search.rs` with pure resolvers and whole-word boundary matching, add `serde`-serializable `Command`/`ExCommand` variants and `KeyMapper` states in `command.rs`/`key.rs`, and wire all state transitions cleanly in `app.rs` reusing `History` transactions and `.` dot-repeat.

**Tech Stack:** Rust `1.100.1` (edition `2024`), existing offline-cached workspace crates — zero new external crates.

**Spec:** `docs/superpowers/specs/2026-12-13-vix-milestone-4-1-design.md`

## Global Constraints

- `crates/vix-core` MUST have zero dependency on `ratatui` or `crossterm`; zero new external crates added; `#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]` remains enforced.
- Every state mutation MUST route through `serde`-serializable `vix_core::Command` variants in `AppState::dispatch`.
- `*`/`#` MUST enforce whole-word boundaries (`whole_word: true`); `/` and `?` use substring matching (`whole_word: false`).
- Marks & Jump List store static `(line, col)` coordinates clamped safely to buffer bounds on jump and cleared on `:e`/`:e!`.
- Exact Vim strings: `"E20: Mark not set"`, `"E35: No previous search pattern"`, `"E348: No string under cursor"`, `"E486: Pattern not found: {pattern}"`, `"{n} substitutions on {lines} lines"`.
- `cargo fmt --all -- --check`, `cargo test --workspace --offline`, `cargo clippy --workspace --all-targets --offline -- -D warnings`, and `cargo build --release --offline` MUST pass cleanly.

## Review Focus

- **Whole-word `*` / `#` boundary safety:** Searching `"id"` via `*` must match `"id"` and `"id,"` but NOT `"next_id"` or `"valid"`, while `/` `"id"` matches all three (pinned in Tasks 1 & 3).
- **`:%s/a/aa/g` non-infinite replacement & single-undo atomicity:** Replacing `"a"` with `"aa"` across multiple lines in one pass must not loop infinitely and must revert ALL lines in a single `u` press (pinned in Task 3).
- **Auto-indent on `Enter` mid-line vs indented line:** Pressing `Enter` inside `"    let x = 1;"` at col 2 (`"  |  let x = 1;"`) must take indent only from chars *before* cursor (2 spaces), while at col 14 it preserves all 4 spaces (pinned in Task 3).
- **`Ctrl+a` / `Ctrl+x` on negative numbers and overflow:** `Ctrl+a` on `"-1"` yields `"0"`; `Ctrl+x` on `"0"` yields `"-1"`; `Ctrl+a` on `"x = 99"` with cursor at col 0 scans forward and increments `99` → `100` (pinned in Task 4).
- **Jump list `Ctrl+o` / `Ctrl+i` after deleting lines:** Jumping back to a recorded `(line, col)` that is now past EOF must clamp safely without panicking (pinned in Task 4).

---

### Task 1: Pure Paragraph/`g_`/Word Resolvers (`motion.rs`) & Whole-Word Search (`search.rs`)

**Files:**
- Modify: `crates/vix-core/src/motion.rs`
- Modify: `crates/vix-core/src/search.rs`
- Modify: `crates/vix-core/src/lib.rs` (re-export new motion helpers if needed)

**Interfaces:**
- Produces:
  - `motion::paragraph_backward(buffer: &Buffer, line: usize, count: usize) -> (usize, usize)`
  - `motion::paragraph_forward(buffer: &Buffer, line: usize, count: usize) -> (usize, usize)`
  - `motion::line_last_non_blank_col(buffer: &Buffer, line: usize) -> usize`
  - `motion::word_under_cursor(buffer: &Buffer, line: usize, col: usize) -> Option<String>`
  - `SearchState.whole_word: bool` (default `false`)
  - `SearchState::find_all_with_options(buffer: &Buffer, pattern: &str, whole_word: bool) -> Vec<SearchMatch>` (`find_all` delegates with `false`)
  - `SearchState::update_matches_with_options(&mut self, buffer: &Buffer, pattern: &str, whole_word: bool)` (`update_matches` delegates with `false`; `recompute_confirmed` uses `self.whole_word`)

- [ ] **Step 1: Write failing unit tests in `motion.rs` and `search.rs`**

Test `{`/`}` across multiple blank lines + BOF/EOF clamping, `g_` with trailing whitespace and blank lines, `word_under_cursor` (on word, before word scanning forward, no word -> `None`), and `find_all_with_options(..., true)` matching `"id"` and `"id,"` while excluding `"next_id"` and `"valid"`.

- [ ] **Step 2: Run tests to verify RED**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test -p vix-core --offline`
Expected: FAIL.

- [ ] **Step 3: Implement Task 1 helpers in `motion.rs` and `search.rs`**

In `find_all_with_options`: when `whole_word` is true, verify that the grapheme immediately preceding `start_col` (if `start_col > 0`) and the grapheme at `end_col` (if `end_col < line_graphemes.len()`) are NOT word graphemes (`c.is_alphanumeric() || c == '_'`).

- [ ] **Step 4: Run `cargo fmt --check`, `cargo test --workspace --offline`, `cargo clippy --workspace --all-targets --offline -- -D warnings`**

- [ ] **Step 5: Commit** (`feat(vix-core): add paragraph/g_/word resolvers and whole-word search support`)

---

### Task 2: Extended `Motion`, `Command`, `ExCommand` (`:42`, `:s`/`:%s`/`:'<,'>s`) & `KeyMapper` (`command.rs`, `key.rs`)

**Files:**
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/lib.rs` (re-export `SubstituteRange`)
- Modify: `crates/vix-core/src/app.rs` (minimal exhaustive-match arms so workspace stays green before Tasks 3–4)

**Interfaces:**
- Produces:
  - `Motion::{ParagraphBackward, ParagraphForward, ScreenTop, ScreenMiddle, ScreenBottom, LineLastNonBlank}`
  - `pub enum SubstituteRange { CurrentLine, AllLines, VisualRange }` (`Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq`)
  - `Command` additions (all `Serialize, Deserialize`):
    - `SearchWordUnderCursor { backward: bool }`
    - `Substitute { range: SubstituteRange, pattern: String, replacement: String, global: bool }`
    - `IndentLines { outdent: bool, count: usize, visual: bool }`
    - `SetMark(char)`
    - `JumpToMark { mark: char, exact_col: bool }`
    - `JumpListStep { forward: bool }`
    - `JumpToLine(usize)`
    - `AdjustNumber { delta: isize, count: usize }`
  - `ExCommand::{GotoLine(usize), Substitute { range: SubstituteRange, pattern: String, replacement: String, global: bool }}`
  - `KeyMapper`: `{`, `}`, `H`, `M`, `L`, `g_`, `*`, `#`, `>>`, `<<`, Visual `>`/`<`/`:`, `m<a-z>`, `'<a-z>`, `` `<a-z> ``, `Ctrl+o`, `Ctrl+i`, `Ctrl+a`, `Ctrl+x`.

- [ ] **Step 1: Write failing unit tests in `command.rs` and `key.rs`**

Test `parse_ex_command` for `"42"`, `"s/foo/bar/"`, `"%s/foo/bar/g"`, `"'<,'>s|a/b|c/d|g"`, `"%s//new/g"` (empty pattern), invalid `"s/foo"` -> `Err`, plus `serde_json` round-trip for ALL new `Command`/`Motion`/`SubstituteRange` variants; test `KeyMapper` for `{`/`}`/`H`/`M`/`L`/`g_`/`*`/`#`/`>>`/`3>>`/`<<`/Visual `>`/`<`/`:`/`ma`/`'a`/`` `a ``/`Ctrl+o`/`Ctrl+i`/`Ctrl+a`/`Ctrl+x` + operator combos `d}`, `dg_`, `y{`.

- [ ] **Step 2: Run tests to verify RED**

- [ ] **Step 3: Implement `command.rs`, `key.rs`, `lib.rs`, and minimal `app.rs` exhaustive match arms**

Note on `:` in Visual/VisualLine: map `KeyCode::Char(':')` in `Mode::Visual | Mode::VisualLine` to `Command::EnterCommandMode` (Task 3 updates `AppState`'s `Command::EnterCommandMode` handler to record `last_visual_lines` and pre-fill `"'<,'>"` when entering from Visual/VisualLine!).

- [ ] **Step 4: Verify `cargo fmt --check`, `cargo test --workspace --offline`, `cargo clippy -- -D warnings`**

- [ ] **Step 5: Commit** (`feat(vix-core): extend Command bus, ExCommand (:42, :s), and KeyMapper for M4.1`)

---

### Task 3: Wire `{`/`}`, `H`/`M`/`L`, `g_`, `*`/`#`, `:s`/`:%s`/`:'<,'>s`, `>>`/`<<` & Auto-Indent into `AppState` (`app.rs`)

**Files:**
- Modify: `crates/vix-core/src/app.rs`

**Interfaces:**
- Consumes: Task 1 (`motion::*`, `SearchState` whole_word) & Task 2 (`Command`, `ExCommand`)
- Produces:
  - `AppState.last_visual_lines: Option<(usize, usize)>`
  - Complete `AppState::dispatch` for `{`/`}`, `H`/`M`/`L`, `g_` (Normal, Visual, Operator-pending), `*`/`#`, Visual `:` + `:s`/`:%s`/`:'<,'>s`, `>>`/`<<` + Visual `>`/`<` (repeatable via `.`!), and auto-indent on `Enter`, `o`, `O`.

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/app.rs`**

Test:
1. `{`/`}`/`H`/`M`/`L`/`g_` in Normal, Visual, and Operator-pending (`d}`, `dg_`).
2. `*`/`#` whole-word search (`"id next_id id"` -> `*` skips `"next_id"` and lands on second `"id"`, `#` jumps back; no word -> `E348`).
3. `:s/old/new/`, `:%s/a/aa/g` (no infinite loop, single Undo reverts ALL lines, info message `"{n} substitutions on {lines} lines"`), Visual `:` pre-filling `"'<,'>"` + `:'<,'>s/x/y/g` replacing only selected lines!
4. `>>`/`<<` (with counts, repeatable with `.`, single Undo), Visual `>`/`<`, and auto-indent on `Enter` (mid-line vs EOL), `o`, `O`!

- [ ] **Step 2: Run tests to verify RED**

- [ ] **Step 3: Implement Task 3 in `crates/vix-core/src/app.rs`**

Keep `buffer_changed = true` on `Substitute` and `IndentLines` so search highlights refresh cleanly! On `Enter`, compute leading `' '`/`'\t'` from the prefix of `line_str` strictly before `cursor.col` so splitting mid-indentation never duplicates spaces. On `Substitute`, use a single `History` group (`begin_group` / `commit_group`) applying replacements in reverse offset order across lines so a single `u` reverts all changes!

- [ ] **Step 4: Verify `cargo fmt --check`, `cargo test --workspace --offline`, `cargo clippy -- -D warnings`**

- [ ] **Step 5: Commit** (`feat(vix-core): wire paragraph/screen motions, */# whole-word search, :s substitute, indent, and auto-indent`)

---

### Task 4: Jump List (`Ctrl+o`/`Ctrl+i`), Marks (`m`/`'`/`` ` ``), `:42` & Number Inc/Dec (`Ctrl+a`/`Ctrl+x`) in `AppState` (`app.rs`)

**Files:**
- Modify: `crates/vix-core/src/app.rs`

**Interfaces:**
- Consumes: Task 2 (`SetMark`, `JumpToMark`, `JumpListStep`, `JumpToLine`, `AdjustNumber`, `ExCommand::GotoLine`)
- Produces:
  - `JumpList` struct (max 100 entries) and `marks: HashMap<char, (usize, usize)>` in `AppState`
  - Complete `AppState::dispatch` for `SetMark`, `JumpToMark`, `JumpListStep`, `JumpToLine`, and `AdjustNumber` (repeatable via `.`!, refreshes search highlights!).

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/app.rs`**

Test:
1. Jump list: `gg` -> `G` -> `:5` -> `Ctrl+o` -> `Ctrl+o` -> `Ctrl+i`, plus deleting lines and pressing `Ctrl+o` clamping safely without panic!
2. Marks: `ma` at `(2, 4)` -> move away -> `'a` jumps to `(2, first_non_blank)`, `` `a `` jumps to `(2, 4)`; unset `'z` -> `"E20: Mark not set"`; `:e` clears marks & jump list.
3. `:42` clamps to `line_count` and records a jump list entry.
4. `Ctrl+a` / `Ctrl+x`: `"x = 99"` at col 0 -> `Ctrl+a` -> `"x = 100"` (cursor on `'0'`), `"-1"` -> `Ctrl+a` -> `"0"`, `"0"` -> `Ctrl+x` -> `"-1"`, `5` + `Ctrl+a` -> `"+5"`, repeatable via `.`, single Undo, refreshes active search highlights!

- [ ] **Step 2: Run tests to verify RED**

- [ ] **Step 3: Implement Task 4 in `crates/vix-core/src/app.rs`**

Record jumps via a helper `record_jump(&mut self)` before `gg`, `G`, `%`, `{`, `}`, `SearchNext`, `SubmitSearch`, `SearchWordUnderCursor`, `JumpToLine`, and `JumpToMark`. Ensure `AdjustNumber` sets `buffer_changed = true` and records in `last_edit` for `.`!

- [ ] **Step 4: Run full workspace verification**

```bash
PATH="/home/user/.cargo/bin:$PATH" cargo fmt --all -- --check
PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline
PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings
PATH="/home/user/.cargo/bin:$PATH" cargo build --release --offline
```

- [ ] **Step 5: Commit** (`feat(vix-core): add jump list (Ctrl+o/i), marks, :line jump, and Ctrl+a/x number inc/dec`)
