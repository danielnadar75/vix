# `vix` Milestone 4 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Complete single-buffer core Vim muscle memory in `vix`: `W`/`B`/`E`/`^`/`ge`/`%`/`f`/`F`/`t`/`T`/`;`/`,`/`Ctrl+f`/`Ctrl+b`/`zz`/`zt`/`zb`, text objects (`iw`/`aw`/`iW`/`aW`/`i"`/`a"`/`i'`/`a'`/`` i` ``/`` a` ``/`i(`/`)`/`b`/`i[`/`]`/`i{`/`}`/`B`) in operator and Visual modes, quick edits (`~`/`r`/`J`/`D`/`C`/`Y`/`s`/`S`), semantic `.` dot-repeat, named registers (`"a`–`"z`, `"A`–`"Z` append), and Ghostty/Kitty OSC 52 system clipboard (`"+`).

**Architecture:** Extract pure motion, bracket-matching, inline char-find, and text-object resolvers into `crates/vix-core/src/motion.rs` feeding our unified `SelectionRange` pipeline; upgrade `register.rs` for named/append/clipboard registers; extend `KeyMapper` and `serde` `Command` bus; add quick edits and command-log `.` repeat in `app.rs`; add zero-dep RFC 4648 base64 + OSC 52 writer in `crates/vix-tui/src/clipboard.rs`.

**Tech Stack:** Rust `1.100.1` (edition `2024`), existing offline-cached workspace crates — zero new external crates.

**Spec:** `docs/superpowers/specs/2026-12-13-vix-milestone-4-design.md`

## Global Constraints

- `crates/vix-core` MUST have zero dependency on `ratatui` or `crossterm`; zero new external crates added anywhere in the workspace.
- Every editor state mutation MUST go through `serde`-serializable `vix_core::Command` variants in `AppState::dispatch`.
- OSC 52 escape sequence generation MUST live strictly in `vix-tui`, triggered via `AppState::take_pending_clipboard_write() -> Option<String>`.
- Numeric counts MUST saturate cleanly at `MAX_COUNT = 100_000`.
- Dot-repeat (`.`): strip `register` to `None` for recorded delete/change/substitute, preserve `register` for recorded `Paste`, reset `recording_insert` on Insert-mode arrow `Command::Move`, and guard against recursive recording via `replaying_dot`.
- `cargo fmt --all -- --check`, `cargo test --workspace --offline`, `cargo clippy --workspace --all-targets --offline -- -D warnings`, and `cargo build --release --offline` MUST pass cleanly.

## Review Focus

- **`.` on `ciw` across differently sized words:** `"foo barrrrr"` → `ciw` `"X"` `Esc` → `w` → `.` must produce `"X X"` (replacing all 7 chars of `"barrrrr"`) and undo in one `u` press (pinned in Task 4).
- **Unmatched text objects, `%`, and `f`/`t` with operators:** `di"` with no quotes, `dfz` with no `'z'`, or `d%` with no brackets must be clean no-ops leaving buffer, `is_dirty()`, mode, and register untouched (pinned in Task 3).
- **Multi-line nested brackets in `%` and `di{`/`da{`:** Inner `di{` inside `{ b }` deletes `" b "`; outer `da{` matches the outer `}` across lines rather than stopping at the inner `}` (pinned in Tasks 1 & 3).
- **Uppercase register append (`"Ayy`) vs lowercase (`"ayy`) and `"+` OSC 52 queue:** `"Ayy` appends linewise with `"\n"`; `"+yy` queues OSC 52 while `"ayy` does NOT (pinned in Tasks 1 & 3).
- **`r<ch>` EOL guard and `J` whitespace normalization:** `5rX` on `"ab"` is a clean no-op; `J` on last line is a clean no-op; `J` joining `"hello"` + `"   world"` yields `"hello world"` (pinned in Task 4).

---

## File Map

| Path | Responsibility |
|------|----------------|
| `crates/vix-core/src/register.rs` | Unnamed, named (`a`–`z`, `A`–`Z` append), and clipboard (`+`) registers returning optional OSC 52 payload |
| `crates/vix-core/src/motion.rs` | Pure resolvers for `W`/`B`/`E`, `ge`, `%` nested brackets, `f`/`F`/`t`/`T`, and all 8 `TextObjectKind`s (`Inner`/`Around`) |
| `crates/vix-core/src/command.rs` | `CharFindKind`, `TextObjectScope`, `TextObjectKind`, `ViewportAlign`, extended `Motion`/`OperatorTarget`/`Command` (`serde`) |
| `crates/vix-core/src/key.rs` | `KeyMapper` pending states for `"<reg>`, `f`/`F`/`t`/`T`, `r`, `i`/`a` text objects, `ge`, `zz`/`zt`/`zb`, `D`/`C`/`Y`/`s`/`S`/`~`/`J`/`.` |
| `crates/vix-core/src/app.rs` | Wire M4 motions, text objects, named/clipboard registers, quick edits (`~`/`r`/`J`/`s`), `zz`/`zt`/`zb`, and `.` dot-repeat |
| `crates/vix-core/src/lib.rs` | Export `motion` and all new public types |
| `crates/vix-tui/src/clipboard.rs` | Pure RFC 4648 base64 encoder & OSC 52 writer (`\x1b]52;c;<b64>\x07`) |
| `crates/vix-tui/src/lib.rs` | Export `clipboard` and flush pending OSC 52 clipboard writes in `run()` |
| `crates/vix-tui/src/render.rs` | `TestBackend` check for `"\"+y"` pending register display in status strip |

---

### Task 1: Named/Clipboard `Registers` (`register.rs`) & Pure Motion / Text-Object Resolver (`motion.rs`)

**Files:**
- Modify: `crates/vix-core/src/register.rs`
- Create: `crates/vix-core/src/motion.rs`
- Modify: `crates/vix-core/src/command.rs` (add `CharFindKind`, `TextObjectScope`, `TextObjectKind`, `ViewportAlign` enum definitions so `motion.rs` can use them directly without circular imports!)
- Modify: `crates/vix-core/src/lib.rs` (export `motion` and re-export `CharFindKind`, `TextObjectScope`, `TextObjectKind`, `ViewportAlign`, `TextRange`)

**Interfaces:**
- Consumes: `Buffer`
- Produces:
  - `CharFindKind { FindForward, FindBackward, TillForward, TillBackward }` (`Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq`)
  - `TextObjectScope { Inner, Around }` (`Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq`)
  - `TextObjectKind { Word, BigWord, DoubleQuote, SingleQuote, Backtick, Paren, Bracket, Brace }` (`Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq`)
  - `ViewportAlign { Center, Top, Bottom }` (`Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq`)
  - `Registers::write(&mut self, reg: Option<char>, text: impl Into<String>, linewise: bool) -> Option<String>` (always writes `unnamed`; writes `named` for `'a'..='z'`, appends for `'A'..='Z'`, writes `clipboard` + returns `Some(text)` for `'+'`)
  - `Registers::read(&self, reg: Option<char>) -> Option<&RegisterContent>`
  - `pub struct TextRange { pub start_line: usize, pub start_col: usize, pub end_line: usize, pub end_col: usize, pub start_char: usize, pub end_char: usize }` (inclusive `(end_line, end_col)` grapheme and half-open `[start_char, end_char)` rope char indices)
  - Pure resolvers in `crates/vix-core/src/motion.rs`:
    - `pub fn big_word_forward(buffer: &Buffer, line: usize, col: usize, count: usize) -> (usize, usize)`
    - `pub fn big_word_backward(buffer: &Buffer, line: usize, col: usize, count: usize) -> (usize, usize)`
    - `pub fn big_word_end(buffer: &Buffer, line: usize, col: usize, count: usize) -> (usize, usize)`
    - `pub fn word_end_backward(buffer: &Buffer, line: usize, col: usize, count: usize) -> (usize, usize)`
    - `pub fn find_matching_bracket(buffer: &Buffer, line: usize, col: usize) -> Option<(usize, usize)>`
    - `pub fn find_char_on_line(buffer: &Buffer, line: usize, col: usize, kind: CharFindKind, target: char, count: usize) -> Option<usize>`
    - `pub fn resolve_text_object(buffer: &Buffer, line: usize, col: usize, scope: TextObjectScope, kind: TextObjectKind) -> Option<TextRange>`

- [ ] **Step 1: Write failing unit tests in `register.rs` and `motion.rs`**

```rust
// register.rs:
#[test]
fn named_append_and_clipboard_registers() {
    // write(Some('a'), "l1", true) -> None, read(Some('a')) == ("l1", true), read(None) == ("l1", true)
    // write(Some('A'), "l2", true) -> None, read(Some('a')) == ("l1\nl2", true)
    // write(Some('b'), "hi", false) -> write(Some('B'), "!", false) -> read(Some('b')) == ("hi!", false)
    // write(Some('+'), "clip", false) -> Some("clip"), read(Some('+')) == ("clip", false)
}

// motion.rs:
#[test]
fn big_word_and_ge_motions_handle_punctuation_and_line_boundaries() {
    // "foo.bar baz-qux\nend":
    // W from (0,0) -> (0,8) ("baz-qux", skipping over '.'!), W -> (1,0) ("end")
    // B from (1,0) -> (0,8), B -> (0,0)
    // E from (0,0) -> (0,6) ('r' of "foo.bar"), E -> (0,14) ('x' of "baz-qux")
    // ge from (0,8) -> (0,6) ('r' of "bar"), ge -> (0,3) ('.'), ge -> (0,2) ('o')
}

#[test]
fn matching_bracket_handles_multiline_nesting_and_forward_scan() {
    // "fn f() {\n  if (a) { b }\n}":
    // % from (0, 7) ('{') -> Some((2, 0)) ('}') — NOT inner '}' on line 1!
    // % from (2, 0) ('}') -> Some((0, 7))
    // % from (1, 9) ('{') -> Some((1, 13))
    // % from (0, 0) ('f') scans forward on line 0 to '(' at (0, 4) -> Some((0, 5))
    // % on "no brackets" -> None
}

#[test]
fn char_find_f_F_t_T_with_counts_and_unicode() {
    // "a,b,界,d":
    // f ',' count 1 from 0 -> Some(1); f ',' count 2 from 0 -> Some(3); t ',' count 2 from 0 -> Some(2)
    // F ',' count 1 from 6 -> Some(5); T ',' count 1 from 6 -> Some(6) or from 6 -> Some(6)? Wait: 'd' is col 6, ',' is col 5 -> T ',' from 6 lands at col 6 (Wait: if cursor is at col 6 and ',' is at col 5, 1 after col 5 is col 6 — test from col 6 searching 'b' (col 2) -> T 'b' lands at col 3 (',')!)
    // Missing char -> None
}

#[test]
fn text_objects_word_bigword_quotes_and_nested_multiline_brackets() {
    // "  foo.bar  ": iw at col 2 -> "foo"; aw at col 2 -> "foo"; iW at col 2 -> "foo.bar"; aW at col 2 -> "foo.bar  "
    // "say \"hi there\" ok": i" at col 6 -> "hi there"; a" at col 6 -> "\"hi there\""; i" at col 0 scans forward -> "hi there"
    // "fn f() {\n  if (a) { b }\n}":
    //   i{ at (1, 11) -> " b "; a{ at (1, 11) -> "{ b }"
    //   a{ at (0, 7) -> "{\n  if (a) { b }\n}" (outer pair!)
    //   i( at (1, 6) -> "a"; a( at (1, 6) -> "(a)"
    // Unmatched "hello" -> i" == None, i( == None
}
```

- [ ] **Step 2: Run tests to verify RED**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test -p vix-core --offline`
Expected: FAIL.

- [ ] **Step 3: Implement `register.rs` upgrades, `motion.rs`, enum defs in `command.rs`, and re-exports in `lib.rs`**

Keep `Registers::set_unnamed` and `Registers::unnamed` working for backward compatibility (delegating to `write(None, ...)` and `read(None)`). For `resolve_text_object` on quotes (`"`, `'`, `` ` ``), find paired delimiter positions `(q0, q1), (q2, q3), ...` on `line` (non-overlapping pairs); pick the pair containing `col`, else the first pair with `q0 > col`. For brackets (`()`, `[]`, `{}`), scan balanced opener/closer pairs across the buffer (or stack-based scan tracking innermost enclosing pair around `cursor_char_idx`, falling back to forward scan on `line` for the first opener and its matching closer).

- [ ] **Step 4: Run tests, clippy, and fmt check**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo fmt --all -- --check && PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline && PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings`
Expected: All PASS, 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core/src/register.rs crates/vix-core/src/motion.rs crates/vix-core/src/command.rs crates/vix-core/src/lib.rs
git commit -m "feat(vix-core): add named/clipboard Registers and pure motion/text-object resolvers"
```

---

### Task 2: Extended `Command` Bus & `KeyMapper` for M4 Motions, Text Objects, Quick Edits & Registers (`vix-core`)

**Files:**
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/app.rs` & `crates/vix-tui/src/render.rs` (minimal signature compatibility for `register: Option<char>` and new `Command`/`Motion` arms so workspace compiles and existing tests stay green before Tasks 3–4!)

**Interfaces:**
- Consumes: `CharFindKind`, `TextObjectScope`, `TextObjectKind`, `ViewportAlign` (Task 1)
- Produces:
  - Extended `Motion`: adds `LineFirstNonBlank`, `BigWordForward`, `BigWordBackward`, `BigWordEnd`, `WordEndBackward`, `MatchBracket`, `CharFind { kind: CharFindKind, target: char }`, `RepeatCharFind { reverse: bool }`, `PageDown`, `PageUp`
  - Extended `OperatorTarget`: adds `TextObject { scope: TextObjectScope, kind: TextObjectKind }`
  - Updated/Added `Command` variants (all `Serialize, Deserialize`):
    - `ApplyOperator { op: Operator, target: OperatorTarget, count: usize, register: Option<char> }`
    - `DeleteCharUnderCursor { count: usize, register: Option<char> }`
    - `Paste { before: bool, count: usize, register: Option<char> }`
    - `SelectTextObject { scope: TextObjectScope, kind: TextObjectKind }`
    - `ToggleCase { count: usize }`
    - `ReplaceChar { ch: char, count: usize }`
    - `JoinLines { count: usize }`
    - `SubstituteChar { count: usize, register: Option<char> }`
    - `AlignViewport(ViewportAlign)`
    - `RepeatLastEdit { count: Option<usize> }`
  - `KeyMapper`: parses `"<reg>`, `f`/`F`/`t`/`T` (standalone & after `pending_op`), `r<ch>`, `i`/`a` text objects (after `pending_op` & in Visual/VisualLine), `ge`, `zz`/`zt`/`zb`, `W`/`B`/`E`/`^`/`%`/`;`/`,`/`Ctrl+f`/`Ctrl+b`/`~`/`J`/`.`/`D`/`C`/`Y`/`s`/`S`, displaying live pending sequences cleanly in `pending_keys()` (e.g. `"\"+y"`, `"ci"`, `"df"`, `"r"`, `"z"`).

- [ ] **Step 1: Write failing unit tests in `command.rs` and `key.rs`**

```rust
// command.rs: update command_serde_round_trip to include ALL new Motion, OperatorTarget, and Command variants!

// key.rs:
#[test]
fn maps_m4_motions_char_find_viewport_and_quick_edits() {
    // W/B/E/^/%/;/,/Ctrl+f/Ctrl+b -> Motion(...)
    // g+e -> Motion(WordEndBackward); z+z/z+t/z+b -> AlignViewport(...)
    // f+')' -> Motion(CharFind(FindForward, ')')); 2+f+',' -> count Some(2)
    // d+f+')' -> ApplyOperator(Delete, Motion(CharFind(FindForward, ')')), count: 1, register: None)
    // ~ / 3~ -> ToggleCase { count }; r+'X' / 2r'X' -> ReplaceChar { ch: 'X', count }; J / 3J -> JoinLines
    // . / 3. -> RepeatLastEdit { count: None / Some(3) }
    // D -> d$, C -> c$, Y -> yy, s -> SubstituteChar, S -> cc
}

#[test]
fn maps_text_objects_and_named_or_clipboard_registers() {
    // c+i+w -> ApplyOperator(Change, TextObject(Inner, Word), 1, None)
    // d+a+'"' -> ApplyOperator(Delete, TextObject(Around, DoubleQuote), 1, None)
    // y+i+'{' / y+i+'B' -> ApplyOperator(Yank, TextObject(Inner, Brace), 1, None)
    // Visual: v then i+w -> SelectTextObject(Inner, Word); ~ -> ToggleCase { count: 1 }
    // "+yy -> ApplyOperator(Yank, Line, 1, Some('+')); "ap -> Paste { before: false, count: 1, register: Some('a') }
    // "Adw -> ApplyOperator(Delete, Motion(WordForward), 1, Some('A'))
    // Visual "+y -> ApplyOperator(Yank, VisualSelection, 1, Some('+'))
}
```

- [ ] **Step 2: Run tests to verify RED**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test -p vix-core --offline`
Expected: FAIL.

- [ ] **Step 3: Implement `command.rs`, `key.rs`, and minimal compatibility updates in `app.rs` & `vix-tui`**

Keep `KeyMapper`'s state machine cleanly structured with explicit enums for pending sub-states (`PendingState::None | AwaitingRegister | AwaitingReplace | AwaitingCharFind(CharFindKind) | AwaitingTextObject(TextObjectScope) | PrefixG | PrefixZ`) alongside `pre_count`, `pending_op`, `post_count`, and `pending_register`. Update `pending_display` cleanly on every state transition and clear all pending state on `Esc`, invalid follow-ups, or non-Normal/Visual modes!

- [ ] **Step 4: Run full workspace tests, clippy, and fmt check**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo fmt --all -- --check && PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline && PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings`
Expected: All PASS, 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core crates/vix-tui
git commit -m "feat(vix-core): extend Command bus and KeyMapper for M4 motions, text objects, quick edits, and registers"
```

---

### Task 3: Wire M4 Motions, Text Objects, Named/Clipboard Registers & Viewport Alignment into `AppState` (`vix-core/src/app.rs`)

**Files:**
- Modify: `crates/vix-core/src/app.rs`

**Interfaces:**
- Consumes: `motion::*`, `Registers::{write, read}` (Task 1), `Command` M4 variants (Task 2)
- Produces:
  - `AppState::take_pending_clipboard_write(&mut self) -> Option<String>`
  - Full `AppState::dispatch` handling for:
    - `W`/`B`/`E`, `^`, `ge`, `%`, `f`/`F`/`t`/`T`, `;`/`,`, `Ctrl+f`/`Ctrl+b` (in Normal, Visual, VisualLine, AND as operator targets!)
    - `OperatorTarget::TextObject` (`ciw`, `di"`, `da(`, `ya{`, etc.) and `SelectTextObject` (`viw`, `va"`, `vi(` replacing selection in `Mode::Visual`)
    - `AlignViewport(Center | Top | Bottom)` (`zz`/`zt`/`zb`)
    - Named (`"a`–`"z`, `"A`–`"Z` append) and clipboard (`"+`) registers on `ApplyOperator`, `DeleteCharUnderCursor`, and `Paste`, queueing `pending_clipboard_write` ONLY on `Some('+')`.

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/app.rs`**

```rust
#[test]
fn m4_motions_char_find_repeat_brackets_and_viewport_align() {
    // Test W/B/E, ^, ge, %, f/F/t/T + ;/, (including count 2f,), Ctrl+f/Ctrl+b, and zz/zt/zb!
    // Test operator+motion: df), dt), d% across nested braces!
    // Unmatched dfz and d% -> clean no-op (buffer, is_dirty(), mode, unnamed register untouched!)
}

#[test]
fn text_objects_in_operator_and_visual_modes_with_unmatched_noop() {
    // ciw on "foo bar" + type "baz" + Esc -> "baz bar", single Undo -> "foo bar"
    // di" on "say \"hello\"!" -> "say \"\"!", da" -> "say !"
    // Multi-line nested braces: inner di{ deletes " b ", outer da{ deletes outer block
    // Visual: EnterVisual(Char) -> SelectTextObject(Inner, Word) -> Delete deletes whole word
    // Unmatched di" on "no quotes" -> clean no-op (is_dirty() == false, mode == Normal)
}

#[test]
fn named_append_and_clipboard_registers_with_osc52_queue() {
    // "ayy on line 0, "Ayy on line 1 -> "ap pastes "l0\nl1" (linewise!)
    // take_pending_clipboard_write() is None after "ayy!
    // "+yy -> take_pending_clipboard_write() == Some("l0"), second call == None, "+p pastes "l0"
}
```

- [ ] **Step 2: Run tests to verify RED**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test -p vix-core app::tests --offline`
Expected: FAIL on new tests.

- [ ] **Step 3: Implement M4 motions, text objects, viewport alignment, and named/clipboard registers in `crates/vix-core/src/app.rs`**

Ensure unmatched `CharFind` / `MatchBracket` / `TextObject` returns `None` from `resolve_operator_range` so `apply_operator` becomes a pure no-op (never enters Insert mode on unmatched `ci"` or marks buffer dirty!). On `AlignViewport`, clamp `top_line` safely to `0..line_count` without calling `ensure_cursor_visible` in a way that undoes the alignment (cursor is guaranteed visible by `zz`/`zt`/`zb` formulas when `viewport.height > 0`).

- [ ] **Step 4: Run full workspace tests, clippy, and fmt check**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo fmt --all -- --check && PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline && PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings`
Expected: All PASS, 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core/src/app.rs
git commit -m "feat(vix-core): wire M4 motions, text objects, viewport alignment, and named/clipboard registers"
```

---

### Task 4: Quick Edits (`~`, `r`, `J`, `s`) & Semantic Dot-Repeat (`.`) in `AppState` (`vix-core/src/app.rs`)

**Files:**
- Modify: `crates/vix-core/src/app.rs`

**Interfaces:**
- Consumes: `Command::{ToggleCase, ReplaceChar, JoinLines, SubstituteChar, RepeatLastEdit}` (Task 2), `History`, `Registers`
- Produces:
  - Complete `AppState::dispatch` for `ToggleCase`, `ReplaceChar`, `JoinLines`, `SubstituteChar`, and `RepeatLastEdit` (`.`, `3.`).

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/app.rs`**

```rust
#[test]
fn quick_edits_toggle_case_replace_join_and_substitute() {
    // ~ in Normal: "aBc" with 2~ at col 0 -> "Abc", cursor at col 2; ~ in Visual toggles whole selection
    // r<ch>: "abcd" with 2rX at col 1 -> "aXXd", cursor at col 2; 5rX on "ab" -> clean no-op!
    // J: "hello\n   world\n  !" -> J -> "hello world\n  !", 3J on 3 lines -> joins 2 breaks; J on last line -> clean no-op!
    // s: "hello" with 2s + "XY" + Esc -> "XYllo", single Undo restores "hello"!
}

#[test]
fn dot_repeat_works_across_atomic_edits_ciw_insert_registers_and_arrow_reset() {
    // ciw across differently sized words: "foo barrrrr" -> ciw + "X" + Esc -> w -> . -> "X X", single Undo -> "X barrrrr"!
    // Atomic edits: x, dd, dw, rZ, ~, J, o+"hi"+Esc all repeat cleanly via . (and 2. overrides count!)
    // Register rules: "adw followed by . deletes into unnamed register (does NOT overwrite "a!);
    //   "ap followed by . DOES paste register "a again!
    // Arrow key in Insert mode resets recording_insert so . replays only the post-arrow typed burst (or keeps prior last_edit if nothing typed after arrow).
}
```

- [ ] **Step 2: Run tests to verify RED**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test -p vix-core app::tests --offline`
Expected: FAIL on new tests.

- [ ] **Step 3: Implement `ToggleCase`, `ReplaceChar`, `JoinLines`, `SubstituteChar`, and `RecordedEdit` / `RepeatLastEdit` in `crates/vix-core/src/app.rs`**

Keep `buffer_changed` accurate for all 4 new edits so active search highlights refresh cleanly too! For `RepeatLastEdit`: clone `last_edit`, apply optional `count` override helper (`with_count_override(cmd, count)`), set `self.replaying_dot = true`, dispatch `initial`, then if `self.mode == Mode::Insert` (important! If `ci"` failed to match on replay, `self.mode` stays `Normal` and we MUST NOT replay `insert_ops` into Normal mode!), dispatch each op in `insert_ops` followed by `Command::ExitInsertMode`, then reset `self.replaying_dot = false`.

- [ ] **Step 4: Run full workspace tests, clippy, and fmt check**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo fmt --all -- --check && PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline && PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings`
Expected: All PASS, 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core/src/app.rs
git commit -m "feat(vix-core): implement quick edits (~, r, J, s) and semantic dot-repeat (.)"
```

---

### Task 5: Zero-Dep OSC 52 Clipboard Writer in `vix-tui` & Full Release Verification

**Files:**
- Create: `crates/vix-tui/src/clipboard.rs`
- Modify: `crates/vix-tui/src/lib.rs` (export `clipboard` and flush `write_osc52` in `run()` when `state.take_pending_clipboard_write()` is `Some`)
- Modify: `crates/vix-tui/src/render.rs` (add `TestBackend` test confirming pending register sequence `"\"+y"` renders cleanly in status bar)

**Interfaces:**
- Consumes: `AppState::take_pending_clipboard_write(&mut self) -> Option<String>`
- Produces:
  - `pub fn encode_base64(input: &[u8]) -> String`
  - `pub fn format_osc52(text: &str) -> String`
  - `pub fn write_osc52<W: std::io::Write>(writer: &mut W, text: &str) -> std::io::Result<()>`

- [ ] **Step 1: Write failing unit tests in `crates/vix-tui/src/clipboard.rs` and `render.rs`**

```rust
// clipboard.rs:
#[test]
fn base64_matches_rfc4648_vectors_and_utf8() {
    assert_eq!(encode_base64(b""), "");
    assert_eq!(encode_base64(b"f"), "Zg==");
    assert_eq!(encode_base64(b"fo"), "Zm8=");
    assert_eq!(encode_base64(b"foo"), "Zm9v");
    assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
    assert_eq!(encode_base64("hello 世界 🚀".as_bytes()), "aGVsbG8g5LiW55WMIPCfmoA=");
}

#[test]
fn format_and_write_osc52_emits_valid_sequence() {
    let mut buf = Vec::new();
    write_osc52(&mut buf, "vix").unwrap();
    assert_eq!(String::from_utf8(buf).unwrap(), "\x1b]52;c;dml4\x07");
}

// render.rs (inside existing mod tests):
#[test]
fn renders_pending_clipboard_register_sequence_in_status_bar() {
    // Send '"', '+', 'y' via state.handle_key -> status line contains "\"+y"
}
```

- [ ] **Step 2: Run tests to verify RED**

Run: `PATH="/home/user/.cargo/bin:$PATH" cargo test -p vix-tui --offline`
Expected: FAIL.

- [ ] **Step 3: Implement `clipboard.rs` and wire `write_osc52` into `vix_tui::run()`**

In `vix_tui::run()`: right after `let outcome = state.handle_key(k);`, check `if let Some(clip) = state.take_pending_clipboard_write() { let _ = clipboard::write_osc52(&mut io::stdout(), &clip); }`.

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
git commit -m "feat(vix-tui): add zero-dep RFC 4648 base64 OSC 52 clipboard writer"
```
