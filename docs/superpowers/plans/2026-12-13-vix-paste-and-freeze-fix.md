# Bugfix Plan — `f`/`t` Multi-Line Freeze Fix, Bracketed Paste, and Install Docs

**Root Causes Confirmed:**
1. **Freeze while browsing multi-line files (`crates/vix-core/src/motion.rs:321-334`):** `find_char_on_line` for `FindForward`/`TillForward` looped `while let Some((_, c)) = next_pos(buffer, line, current_col)`. On any non-last line of a multi-line buffer, reaching EOL caused `next_pos` to return `Some((line + 1, 0))`, discarding `line + 1` and resetting `current_col = 0` on the same `line` in a 100% CPU infinite loop!
2. **Mangled / cut terminal paste (`crates/vix-tui/src/{terminal.rs,input.rs,lib.rs}`):** `TerminalGuard` never enabled `EnableBracketedPaste`, and `map_crossterm_event` silently dropped `Event::Paste(String)`. Pasting multi-line config (e.g. `~/.vixrc`) sent raw keystrokes that triggered Normal-mode commands or Insert-mode auto-indent/escape garbling.

---

### Task 1: Fix `find_char_on_line` Infinite Loop & Implement `Command::PasteText` in `vix-core`

**Files:**
- Modify: `crates/vix-core/src/motion.rs`
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/app.rs`

- [ ] **Step 1: Write failing unit tests in `motion.rs`, `command.rs`, and `app.rs`**
  - `motion.rs`: `find_char_on_line` on a multi-line buffer (`"first line\nsecond line\nthird line"`) searching for a missing char (`'z'`) with `FindForward` and `TillForward` on line 0 and line 1 returns `None` immediately (no hang!), plus multi-byte/grapheme char finds.
  - `command.rs`: `Command::PasteText("leader = \" \"\nrelative_number = true\n".into())` passes `command_serde_round_trip`.
  - `app.rs`: `Command::PasteText` with `\r\n` and bare `\r` line endings in:
    - `Mode::Insert` (inserts verbatim without auto-indenting pasted lines, places cursor at end of pasted text, single Undo reverts entire Insert session!),
    - `Mode::Normal` (inserts at cursor in a single undoable transaction, stays in `Mode::Normal`, blocked with `E21` on read-only `[Help]` buffer!),
    - `Mode::Command` & `Mode::Search` & `Mode::Picker` (strips/normalizes newlines and appends cleanly to prompt/query).
- [ ] **Step 2: Run tests to verify RED** (note: run `motion.rs` test only after fixing or test via compile/assertion — do NOT hang `cargo test` intentionally on the infinite loop!).
- [ ] **Step 3: Fix `find_char_on_line` in `motion.rs` (scan strictly on `line`'s graphemes, never call multi-line `next_pos`!) and implement `Command::PasteText` in `command.rs` & `app.rs`.**
- [ ] **Step 4: Run `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test --workspace --offline`.**
- [ ] **Step 5: Commit** (`fix(vix-core): fix f/t multi-line infinite loop and add atomic Command::PasteText`)

---

### Task 2: Enable Bracketed Paste in `vix-tui`, Add Mac/Linux Install Commands to `README.md`, & Polish `man/vix.1`

**Files:**
- Modify: `crates/vix-tui/src/terminal.rs`
- Modify: `crates/vix-tui/src/input.rs`
- Modify: `crates/vix-tui/src/lib.rs`
- Modify: `README.md`
- Modify: `man/vix.1`

- [ ] **Step 1: Write failing unit test in `crates/vix-tui/src/input.rs`** verifying `map_crossterm_event(Event::Paste("leader = \" \"\r\nrelative_number = true".into()))` returns `Some(TuiInput::Paste(...))`.
- [ ] **Step 2: Run test to verify RED**
- [ ] **Step 3: Implement:**
  - `terminal.rs`: emit `EnableBracketedPaste` in `TerminalGuard::new()` and `DisableBracketedPaste` in `restore_terminal()`.
  - `input.rs`: add `TuiInput::Paste(String)` and handle `Event::Paste(text)`.
  - `lib.rs`: handle `TuiInput::Paste(text)` -> `state.dispatch(Command::PasteText(text))`.
  - `README.md`: add crisp **Install (macOS & Linux)** shell commands (`cargo install --git https://github.com/danielnadar75/vix.git vix` + clone/build + optional man page install).
  - `man/vix.1`: fix Text Objects line (`iw`/`aw`, `iW`/`aW`, `i"`/`a"`, `i'`/`a'`, `` i` ``/`` a` ``, `i(`/`)`/`b`, `i[`/`]`, `i{`/`}`/`B` — removing non-existent `ap`/`ip`).
- [ ] **Step 4: Verify `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test --workspace --offline`, `cargo build --release --offline`.**
- [ ] **Step 5: Commit** (`fix(vix-tui): enable bracketed paste and add macOS/Linux install instructions`)
