# `vix` Milestone 1 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the decoupled Rust Cargo workspace (`vix-core`, `vix-tui`, `vix`) and Milestone 1 read-only TUI buffer viewer with `hjkl` navigation, `:e`/`:q`, Ghostty/Kitty keyboard protocol support, mode-colored UI chrome, and `~/.vixrc` leader-key config.

**Architecture:** Three-crate Cargo workspace enforcing a compile-time boundary between `vix-core` (pure headless `ropey` buffer, modal `KeyMapper`, and `serde`-serializable `Command` bus), `vix-tui` (thin `ratatui` 0.30 + `crossterm` 0.29 frontend with RAII terminal/Kitty guard), and `vix` (thin CLI binary). Every state mutation flows exclusively through `AppState::dispatch(Command)` so future AI/IPC clients share the exact same API surface.

**Tech Stack:** Rust (stable, edition 2024 or 2021 if `rustc < 1.85`), `ropey`, `serde`, `toml`, `unicode-segmentation`, `unicode-width`, `ratatui` 0.30, `crossterm` 0.29.

**Spec:** `docs/superpowers/specs/2026-12-12-vix-milestone-1-design.md`

## Global Constraints

- `crates/vix-core` MUST have zero dependency on `ratatui` or `crossterm`.
- Every editor state mutation MUST go through `vix_core::Command` and `AppState::dispatch(&mut self, Command) -> DispatchOutcome`.
- `Command` MUST derive `serde::Serialize` and `serde::Deserialize`.
- All Milestone 1 buffers are strictly read-only (`[RO]`); no text mutation or file writing.
- Tab display width is fixed at `4` spaces (`TAB_WIDTH = 4`); no soft-wrapping in M1 (horizontal scroll via `left_col`).
- `.vixrc` is loaded ONLY from `$HOME/.vixrc` (never `./.vixrc`), defaulting to `' '` when absent.
- `TerminalGuard` MUST restore terminal state (pop Kitty flags if pushed, leave alternate screen, show cursor, disable raw mode) on both normal exit and panic, and degrade gracefully if Kitty keyboard enhancement is unsupported.
- All `vix-core` behavior MUST be unit-testable headlessly without a TTY; `vix-tui` rendering MUST be tested via `ratatui::backend::TestBackend`.
- Write idiomatic, production-grade Rust; `cargo clippy --workspace --all-targets -- -D warnings` MUST pass with zero warnings.

## Review Focus

- **Trailing newline line count (`"a\nb\n"`):** `ropey::Rope::len_lines()` counts a trailing `\n` as an extra empty line; users expect `"a\nb\n"` to have 2 navigable lines, not a phantom blank line 3 (pinned in Task 1).
- **Modified `hjkl` and Kitty `Release` events:** `Ctrl+h` / `Alt+j` / `'H'` must NOT trigger `hjkl` movement in Normal mode, and `KeyEventKind::Release` must be dropped so pressing `j` moves once, not twice (pinned in Tasks 3 & 5).
- **File paths containing spaces in `:e <path>`:** `:e my notes.txt` must open `"my notes.txt"`, not truncate at the first space (pinned in Task 3).
- **Wide characters (CJK/emoji) clipped at viewport edges:** Scrolling horizontally past the first cell of a 2-column glyph or clipping a 2-column glyph at the right viewport boundary must never panic or misalign subsequent columns (pinned in Task 5).
- **Gutter width growth after `:e <path>`:** Loading a 1,000-line file after an empty buffer widens the gutter from 2 to 4 digits; `vix-tui` must recompute and dispatch `Command::SetViewportSize` before drawing, not only on `Event::Resize` (pinned in Task 6).

---

## File Map

| Path | Responsibility |
|------|----------------|
| `.gitignore` | Ignore `/target` and editor swap files |
| `Cargo.toml` | Workspace manifest (`crates/vix-core`, `crates/vix-tui`, `crates/vix`) + shared dependency versions |
| `crates/vix-core/Cargo.toml` | Headless core dependencies (`ropey`, `serde`, `toml`, `unicode-segmentation`, `unicode-width`) |
| `crates/vix-core/src/lib.rs` | Public module declarations and re-exports |
| `crates/vix-core/src/buffer.rs` | `Buffer`, `BufferError`, `TAB_WIDTH`, UTF-8 loading, LF/CRLF stripping, grapheme/display-width math |
| `crates/vix-core/src/config.rs` | `Config`, `ConfigError`, `$HOME/.vixrc` TOML loading and leader normalization |
| `crates/vix-core/src/key.rs` | `Mode`, `KeyCode`, `Modifiers`, `KeyEvent`, `KeyMapper` |
| `crates/vix-core/src/command.rs` | `Direction`, `Command` (`serde`), `ExCommand`, `ExParseError`, `parse_ex_command` |
| `crates/vix-core/src/app.rs` | `Cursor`, `Viewport`, `MessageKind`, `StatusMessage`, `DispatchOutcome`, `AppState` |
| `crates/vix-tui/Cargo.toml` | Frontend dependencies (`vix-core`, `ratatui`, `crossterm`) |
| `crates/vix-tui/src/lib.rs` | Public exports and `run(AppState) -> io::Result<()>` |
| `crates/vix-tui/src/theme.rs` | `Theme` mode color palette (Normal, Command, reserved Insert/Visual) |
| `crates/vix-tui/src/layout.rs` | `PaneLayout`, `compute_layout`, tiny-terminal safety |
| `crates/vix-tui/src/input.rs` | `TuiInput`, `map_crossterm_event` (Press/Repeat filter + modifier preservation) |
| `crates/vix-tui/src/render.rs` | `render(frame, state, theme)` with wide-char/tab slicing and hardware cursor placement |
| `crates/vix-tui/src/terminal.rs` | `TerminalGuard` (RAII + Kitty protocol + panic hook + sync update), `sync_viewport` |
| `crates/vix/Cargo.toml` | Binary dependencies (`vix-core`, `vix-tui`) |
| `crates/vix/src/main.rs` | CLI parsing (`vix`, `vix <path>`, `--help`, `--version`), config load, startup error handling |
| `crates/vix/tests/cli.rs` | End-to-end CLI binary integration tests |

---

### Task 1: Toolchain, Repo Setup, Workspace Scaffold & `Buffer` (`vix-core`)

**Files:**
- Create: `.gitignore`
- Create: `Cargo.toml`
- Create: `crates/vix-core/Cargo.toml`
- Create: `crates/vix-core/src/lib.rs`
- Create: `crates/vix-core/src/buffer.rs`

**Interfaces:**
- Consumes: none
- Produces:
  - `pub const TAB_WIDTH: usize = 4;`
  - `pub enum BufferError { Io { path: PathBuf, source: std::io::Error }, IsDirectory(PathBuf), InvalidUtf8(PathBuf) }` (implements `Display`, `std::error::Error`)
  - `pub struct Buffer` with:
    - `pub fn empty() -> Self`
    - `pub fn from_text(text: &str, path: Option<PathBuf>) -> Self`
    - `pub fn from_file(path: &Path) -> Result<Self, BufferError>`
    - `pub fn line_count(&self) -> usize` (always `>= 1`)
    - `pub fn line_str(&self, line_idx: usize) -> Cow<'_, str>` (without trailing `\r`/`\n`)
    - `pub fn line_grapheme_count(&self, line_idx: usize) -> usize`
    - `pub fn display_col_for_grapheme(&self, line_idx: usize, grapheme_idx: usize) -> usize`
    - `pub fn grapheme_for_display_col(&self, line_idx: usize, target_display_col: usize) -> usize`
    - `pub fn grapheme_width_at(&self, line_idx: usize, grapheme_idx: usize) -> usize`
    - `pub fn render_line_slice(&self, line_idx: usize, left_col: usize, width: usize) -> String` (slices by display column `[left_col, left_col + width)`, expanding `\t` to `TAB_WIDTH` spaces and replacing partially-clipped wide glyphs at either edge with spaces)
    - `pub fn path(&self) -> Option<&Path>`
    - `pub fn display_name(&self) -> String`
    - `pub fn is_read_only(&self) -> bool`

- [ ] **Step 1: Verify or install Rust toolchain and initialize git repository**

Check `command -v cargo && rustc --version`. If missing, install stable Rust via `rustup` (`curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y` and ensure `~/.cargo/bin` is on `PATH`). Note edition `2024` if `rustc >= 1.85`, else `2021`.
Run `git init` in `/home/user/dev/vix`, create `.gitignore` ignoring `/target`, and commit the existing `docs/` spec & plan files.
Expected: `cargo --version` and `rustc --version` succeed; `git status` is clean.

- [ ] **Step 2: Create workspace `Cargo.toml` and `crates/vix-core/Cargo.toml` with stub `lib.rs` and `buffer.rs`**

In root `Cargo.toml`, define `[workspace]` with `resolver = "2"` (or `"3"` on edition 2024), `members = ["crates/vix-core"]` (Task 5 and Task 6 add `vix-tui` and `vix`), and `[workspace.dependencies]` for `ropey = "1"`, `serde = { version = "1", features = ["derive"] }`, `toml = "0.8"`, `unicode-segmentation = "1"`, `unicode-width = "0.2"`.
In `crates/vix-core/Cargo.toml`, depend only on those five workspace crates (NO `ratatui` or `crossterm`).
Add stub `crates/vix-core/src/lib.rs` exporting `pub mod buffer;` and re-exporting `Buffer`, `BufferError`, `TAB_WIDTH`, and stub `Buffer` methods returning `todo!()`.

- [ ] **Step 3: Write failing unit tests in `crates/vix-core/src/buffer.rs`**

Add `#[cfg(test)] mod tests` covering:
```rust
#[test]
fn empty_buffer_has_one_empty_line_and_no_name() {
    let buf = Buffer::empty();
    assert_eq!(buf.line_count(), 1);
    assert_eq!(buf.line_str(0), "");
    assert_eq!(buf.line_grapheme_count(0), 0);
    assert_eq!(buf.display_name(), "[No Name]");
    assert!(buf.is_read_only());
}

#[test]
fn trailing_newline_does_not_create_phantom_line() {
    assert_eq!(Buffer::from_text("a\nb\n", None).line_count(), 2);
    assert_eq!(Buffer::from_text("a\nb", None).line_count(), 2);
    assert_eq!(Buffer::from_text("\n", None).line_count(), 1);
    assert_eq!(Buffer::from_text("a\n\n", None).line_count(), 2);
    assert_eq!(Buffer::from_text("a\n\n", None).line_str(1), "");
}

#[test]
fn crlf_line_endings_are_stripped_from_logical_lines() {
    let buf = Buffer::from_text("hello\r\nworld\r\n", None);
    assert_eq!(buf.line_count(), 2);
    assert_eq!(buf.line_str(0), "hello");
    assert_eq!(buf.line_str(1), "world");
}

#[test]
fn unicode_graphemes_wide_chars_and_tabs_compute_display_columns() {
    // '\t' (width 4) + 'a' (1) + '界' (2) + '👍' (2)
    let buf = Buffer::from_text("\ta界👍", None);
    assert_eq!(buf.line_grapheme_count(0), 4);
    assert_eq!(buf.display_col_for_grapheme(0, 0), 0);
    assert_eq!(buf.display_col_for_grapheme(0, 1), 4);
    assert_eq!(buf.display_col_for_grapheme(0, 2), 5);
    assert_eq!(buf.display_col_for_grapheme(0, 3), 7);
    assert_eq!(buf.grapheme_width_at(0, 0), 4);
    assert_eq!(buf.grapheme_width_at(0, 2), 2);
    assert_eq!(buf.grapheme_for_display_col(0, 6), 2); // middle of '界' stays on '界'
    assert_eq!(buf.grapheme_for_display_col(0, 99), 3); // clamped to last grapheme
    // Slicing from col 6 (second half of '界') for width 2 yields " " + clipped '👍' -> "  "
    assert_eq!(buf.render_line_slice(0, 6, 2), "  ");
    assert_eq!(buf.render_line_slice(0, 5, 4), "界👍");
}

#[test]
fn from_file_loads_utf8_and_rejects_missing_dir_and_invalid_utf8() {
    // Use std::env::temp_dir() unique files/dir:
    // 1. Valid UTF-8 file -> Ok with path() == Some(path) and display_name() == path string
    // 2. Missing path -> Err(BufferError::Io { .. })
    // 3. Directory path -> Err(BufferError::IsDirectory(_))
    // 4. Invalid UTF-8 bytes ([0xff, 0xfe]) -> Err(BufferError::InvalidUtf8(_))
}
```

- [ ] **Step 4: Run tests to verify they fail**

Run: `cargo test -p vix-core buffer::tests`
Expected: FAIL with `not yet implemented`.

- [ ] **Step 5: Implement `Buffer` and `BufferError` in `crates/vix-core/src/buffer.rs`**

Use `ropey::Rope::from_str` for storage. For `line_count`, compute `rope.len_lines()`, subtract 1 when `rope.len_bytes() > 0 && rope.byte(rope.len_bytes() - 1) == b'\n'`, and clamp with `.max(1)`. Strip trailing `\n` then `\r` in `line_str`. Compute grapheme boundaries via `unicode_segmentation::UnicodeSegmentation::graphemes(line.as_ref(), true)` and display widths via `TAB_WIDTH` for `"\t"` and `unicode_width::UnicodeWidthStr::width(g)` otherwise. Implement `render_line_slice` by walking graphemes with their display intervals `[col, col + w)`, expanding `\t` to spaces and emitting spaces for any cell of a 2-cell glyph that is partially clipped by `left_col` or `left_col + width`. In `Buffer::from_file`, check `path.is_dir()` first (`IsDirectory`), read raw bytes (`Io`), then validate `String::from_utf8` (`InvalidUtf8`).

- [ ] **Step 6: Run tests and clippy to verify pass**

Run: `cargo test -p vix-core && cargo clippy -p vix-core --all-targets -- -D warnings`
Expected: All 5 `buffer::tests` PASS, 0 warnings.

- [ ] **Step 7: Commit**

```bash
git add .gitignore Cargo.toml Cargo.lock crates/vix-core
git commit -m "feat(vix-core): scaffold workspace and ropey-backed Buffer"
```

---

### Task 2: Minimal `~/.vixrc` Config (`vix-core/src/config.rs`)

**Files:**
- Create: `crates/vix-core/src/config.rs`
- Modify: `crates/vix-core/src/lib.rs` (export `pub mod config;` and re-export `Config`, `ConfigError`)

**Interfaces:**
- Consumes: none
- Produces:
  - `pub struct Config { pub leader: char }` (`Debug, Clone, PartialEq, Eq`, `Default` -> `leader: ' '`)
  - `pub enum ConfigError { Io(std::io::Error), Parse(String), InvalidLeader(String) }` (`Debug`, `Display`, `std::error::Error`)
  - `Config::parse_toml(input: &str) -> Result<Self, ConfigError>`
  - `Config::load_from_path(path: &Path) -> Result<Option<Self>, ConfigError>`
  - `Config::load_default() -> Result<Self, ConfigError>` (reads `$HOME/.vixrc` only; returns `Ok(Config::default())` if `$HOME` is unset or file does not exist)

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/config.rs`**

Add stub `Config`/`ConfigError` and `#[cfg(test)] mod tests`:
```rust
#[test]
fn default_leader_is_space() {
    assert_eq!(Config::default().leader, ' ');
}

#[test]
fn parse_toml_accepts_single_char_and_named_space() {
    assert_eq!(Config::parse_toml(r#"leader = ",""#).unwrap().leader, ',');
    assert_eq!(Config::parse_toml(r#"leader = " ""#).unwrap().leader, ' ');
    assert_eq!(Config::parse_toml(r#"leader = "<Space>""#).unwrap().leader, ' ');
    assert_eq!(Config::parse_toml(r#"leader = "<space>""#).unwrap().leader, ' ');
    assert_eq!(Config::parse_toml("").unwrap().leader, ' ');
}

#[test]
fn parse_toml_rejects_empty_multi_char_and_malformed_toml() {
    assert!(matches!(Config::parse_toml(r#"leader = """#), Err(ConfigError::InvalidLeader(_))));
    assert!(matches!(Config::parse_toml(r#"leader = "ab""#), Err(ConfigError::InvalidLeader(_))));
    assert!(matches!(Config::parse_toml("leader = [1, 2]"), Err(ConfigError::Parse(_))));
}

#[test]
fn load_from_path_returns_none_when_missing_and_some_when_present() {
    // Missing file -> Ok(None); temp file with `leader = ";"` -> Ok(Some(Config { leader: ';' }))
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p vix-core config::tests`
Expected: FAIL with `not yet implemented`.

- [ ] **Step 3: Implement `Config` and `ConfigError` in `crates/vix-core/src/config.rs`**

Deserialize an internal `#[derive(Deserialize)] struct RawConfig { leader: Option<String> }` via `toml::from_str`. If `leader` is `None`, return `Config::default()`. Normalize `"<space>"` (case-insensitive) to `' '`; otherwise require `s.chars().count() == 1` or return `ConfigError::InvalidLeader`. In `load_from_path`, map `io::ErrorKind::NotFound` to `Ok(None)`. In `load_default`, check `std::env::var_os("HOME")` and call `load_from_path(&PathBuf::from(home).join(".vixrc"))`.

- [ ] **Step 4: Run tests and clippy**

Run: `cargo test -p vix-core && cargo clippy -p vix-core --all-targets -- -D warnings`
Expected: All `config::tests` PASS, 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core/src/config.rs crates/vix-core/src/lib.rs
git commit -m "feat(vix-core): add minimal ~/.vixrc leader-key config loader"
```

---

### Task 3: Modal Key Types, `KeyMapper` & Serializable `Command` Bus (`vix-core`)

**Files:**
- Create: `crates/vix-core/src/command.rs`
- Create: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/lib.rs` (export `command`, `key`, and re-export public types)

**Interfaces:**
- Consumes: none
- Produces:
  - `pub enum Direction { Left, Down, Up, Right }` (`Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq`)
  - `pub enum Command { Move(Direction), OpenFile { path: PathBuf }, EnterCommandMode, CancelCommandMode, CommandPushChar(char), CommandBackspace, SubmitCommandLine, ExecuteExCommand(String), SetViewportSize { width: u16, height: u16 }, Quit }` (`Serialize, Deserialize, Debug, Clone, PartialEq, Eq`)
  - `pub enum ExCommand { Quit, Edit(PathBuf), Empty }`
  - `pub enum ExParseError { MissingArgument { command: String }, UnknownCommand(String) }` (`Display`: `UnknownCommand(cmd)` formats `"E492: Not a vix command: {cmd}"`; `MissingArgument` formats `"E471: Argument required: :{command} <path>"`)
  - `pub fn parse_ex_command(input: &str) -> Result<ExCommand, ExParseError>`
  - `pub enum Mode { Normal, Command }` (`Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize`)
  - `pub enum KeyCode { Char(char), Enter, Esc, Backspace, Tab, Left, Right, Up, Down, F(u8) }`
  - `pub struct Modifiers { pub shift: bool, pub ctrl: bool, pub alt: bool, pub super_key: bool }` with `NONE`, `SHIFT`, `CTRL`, `ALT`, `SUPER` consts and `pub fn has_non_shift(self) -> bool`
  - `pub struct KeyEvent { pub code: KeyCode, pub modifiers: Modifiers }` with `pub fn new(code: KeyCode, modifiers: Modifiers) -> Self` and `pub fn plain(code: KeyCode) -> Self`
  - `pub struct KeyMapper` with `pub fn new(leader: char) -> Self`, `pub fn leader(&self) -> char`, `pub fn map(&self, mode: Mode, event: KeyEvent) -> Option<Command>`

- [ ] **Step 1: Write failing unit tests in `command.rs` and `key.rs`**

Add stubs and tests:
```rust
// In command.rs:
#[test]
fn parse_ex_command_handles_quit_edit_empty_and_errors() {
    assert_eq!(parse_ex_command("q"), Ok(ExCommand::Quit));
    assert_eq!(parse_ex_command("  quit  "), Ok(ExCommand::Quit));
    assert_eq!(parse_ex_command("e src/main.rs"), Ok(ExCommand::Edit(PathBuf::from("src/main.rs"))));
    assert_eq!(parse_ex_command("edit  my notes.txt "), Ok(ExCommand::Edit(PathBuf::from("my notes.txt"))));
    assert_eq!(parse_ex_command("   "), Ok(ExCommand::Empty));
    assert_eq!(
        parse_ex_command("e").unwrap_err().to_string(),
        "E471: Argument required: :e <path>"
    );
    assert_eq!(
        parse_ex_command("wq").unwrap_err().to_string(),
        "E492: Not a vix command: wq"
    );
}

#[test]
fn command_serde_round_trip() {
    // Use toml or serde_json? Keep vix-core deps minimal: add `serde_json = "1"` under [dev-dependencies] in vix-core/Cargo.toml.
    // Round-trip Move(Down), OpenFile { path }, SetViewportSize { width: 80, height: 24 }, Quit.
}

// In key.rs:
#[test]
fn normal_mode_maps_hjkl_and_colon_only_without_non_shift_modifiers() {
    let mapper = KeyMapper::new(' ');
    assert_eq!(mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('h'))), Some(Command::Move(Direction::Left)));
    assert_eq!(mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('j'))), Some(Command::Move(Direction::Down)));
    assert_eq!(mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('k'))), Some(Command::Move(Direction::Up)));
    assert_eq!(mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('l'))), Some(Command::Move(Direction::Right)));
    assert_eq!(mapper.map(Mode::Normal, KeyEvent::new(KeyCode::Char(':'), Modifiers::SHIFT)), Some(Command::EnterCommandMode));
    assert_eq!(mapper.map(Mode::Normal, KeyEvent::new(KeyCode::Char('h'), Modifiers::CTRL)), None);
    assert_eq!(mapper.map(Mode::Normal, KeyEvent::new(KeyCode::Char('j'), Modifiers::ALT)), None);
    assert_eq!(mapper.map(Mode::Normal, KeyEvent::new(KeyCode::Char('H'), Modifiers::SHIFT)), None);
}

#[test]
fn command_mode_maps_typing_backspace_esc_and_enter() {
    let mapper = KeyMapper::new(' ');
    assert_eq!(mapper.map(Mode::Command, KeyEvent::plain(KeyCode::Char('q'))), Some(Command::CommandPushChar('q')));
    assert_eq!(mapper.map(Mode::Command, KeyEvent::plain(KeyCode::Backspace)), Some(Command::CommandBackspace));
    assert_eq!(mapper.map(Mode::Command, KeyEvent::plain(KeyCode::Esc)), Some(Command::CancelCommandMode));
    assert_eq!(mapper.map(Mode::Command, KeyEvent::plain(KeyCode::Enter)), Some(Command::SubmitCommandLine));
    assert_eq!(mapper.map(Mode::Command, KeyEvent::new(KeyCode::Char('c'), Modifiers::CTRL)), None);
}
```
Add `serde_json = "1"` to `[dev-dependencies]` in `crates/vix-core/Cargo.toml` so `command_serde_round_trip` tests JSON serialization directly.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p vix-core`
Expected: FAIL with `not yet implemented`.

- [ ] **Step 3: Implement `command.rs` and `key.rs`**

In `parse_ex_command`, trim `input`; if empty return `ExCommand::Empty`. Split at the first ASCII whitespace into `(cmd, rest)`. Match `cmd`: `"q" | "quit"` (with empty trimmed `rest` -> `ExCommand::Quit`; non-empty `rest` -> `UnknownCommand`), `"e" | "edit"` -> trim `rest`, error `MissingArgument` if empty, else `ExCommand::Edit(PathBuf::from(rest))`, anything else -> `ExParseError::UnknownCommand(cmd.to_string())`.
In `KeyMapper::map`, reject any `event.modifiers.has_non_shift()` for character commands (`hjkl`, `:`, and Command-mode text input).

- [ ] **Step 4: Run tests and clippy**

Run: `cargo test -p vix-core && cargo clippy -p vix-core --all-targets -- -D warnings`
Expected: All `command::tests` and `key::tests` PASS, 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core/Cargo.toml Cargo.lock crates/vix-core/src/command.rs crates/vix-core/src/key.rs crates/vix-core/src/lib.rs
git commit -m "feat(vix-core): add modal KeyMapper and serializable Command bus"
```

---

### Task 4: `AppState`, `Cursor`, `Viewport` & `dispatch()` (`vix-core/src/app.rs`)

**Files:**
- Create: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/lib.rs` (export `app` and re-export `AppState`, `Cursor`, `Viewport`, `MessageKind`, `StatusMessage`, `DispatchOutcome`)

**Interfaces:**
- Consumes: `Buffer`, `Config`, `Mode`, `KeyEvent`, `KeyMapper`, `Command`, `Direction`, `ExCommand`, `parse_ex_command`
- Produces:
  - `pub struct Cursor { pub line: usize, pub col: usize, pub desired_display_col: usize }`
  - `pub struct Viewport { pub top_line: usize, pub left_col: usize, pub width: usize, pub height: usize }`
  - `pub enum MessageKind { Info, Error }`
  - `pub struct StatusMessage { pub kind: MessageKind, pub text: String }`
  - `pub enum DispatchOutcome { Continue, Quit }`
  - `pub struct AppState` with `new`, `buffer`, `cursor`, `viewport`, `mode`, `command_input`, `message`, `set_message`, `key_mapper`, `dispatch(&mut self, Command) -> DispatchOutcome`, `handle_key(&mut self, KeyEvent) -> DispatchOutcome`

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/app.rs`**

Add stubs and tests covering:
```rust
#[test]
fn hjkl_clamps_and_preserves_sticky_display_col_across_short_and_empty_lines() {
    // Buffer: "abcdefghij\nxy\n\n0123456789"
    // Move Right x5 -> col 5, desired_display_col 5
    // Move Down -> line 1, col 1 (clamped to 'y'), desired_display_col still 5
    // Move Down -> line 2 (empty), col 0, desired_display_col still 5
    // Move Down -> line 3, col 5 (restored!)
    // Move Left -> line 3, col 4, desired_display_col 4
    // Move Left x20 -> clamped at col 0; Move Up x20 -> clamped at line 0
}

#[test]
fn viewport_scrolls_vertically_and_horizontally_to_keep_cursor_visible() {
    // 10 lines of "0123456789abcdef", SetViewportSize { width: 5, height: 3 }
    // Move Down x3 -> cursor line 3, viewport.top_line == 1
    // Move Right x6 -> cursor col 6, viewport.left_col == 2 (display col 6 fits in [2, 7))
    // Move Up x3 -> cursor line 0, viewport.top_line == 0
    // Move Left x6 -> cursor col 0, viewport.left_col == 0
}

#[test]
fn wide_char_at_right_edge_scrolls_viewport_so_full_glyph_fits() {
    // Line "abc界d", viewport width 4: 'a'(0), 'b'(1), 'c'(2), '界'(3..5)
    // Moving to '界' (col 3, display cols 3..5) must advance left_col to 1 so both cells of '界' are visible.
}

#[test]
fn command_mode_lifecycle_and_backspace_on_empty_cancels() {
    // EnterCommandMode -> Mode::Command
    // CommandBackspace on empty -> returns to Mode::Normal
    // EnterCommandMode -> PushChar('q') -> SubmitCommandLine -> DispatchOutcome::Quit
    // EnterCommandMode -> PushChar('x') -> CancelCommandMode -> Mode::Normal, command_input == ""
}

#[test]
fn ex_edit_loads_file_resets_cursor_and_preserves_buffer_on_error() {
    // Temp file "line1\nline2\n":
    // Start on buffer with cursor at (0, 2), dispatch ExecuteExCommand("e <missing>") ->
    //   buffer unchanged, message is Some(StatusMessage { kind: Error, .. })
    // Next Move(Left) clears transient message.
    // Dispatch ExecuteExCommand("e <valid>") ->
    //   buffer replaced, cursor reset to (0, 0), viewport top_line/left_col reset to 0.
}

#[test]
fn unknown_ex_command_sets_e492_error_and_returns_to_normal() {
    // EnterCommandMode -> push "foo" -> SubmitCommandLine ->
    //   Mode::Normal, message == Some(Error, "E492: Not a vix command: foo")
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p vix-core app::tests`
Expected: FAIL with `not yet implemented`.

- [ ] **Step 3: Implement `AppState`, `Cursor`, `Viewport`, and `dispatch()` in `crates/vix-core/src/app.rs`**

In `dispatch`:
- Clear `self.message` on every user command except `SetViewportSize` (so a resize event never wipes an active error message).
- `Move(dir)`: update `cursor` with Normal-mode clamping (`max_col = line_grapheme_count.saturating_sub(1)`); update `desired_display_col` on `Left`/`Right` only; preserve `desired_display_col` on `Up`/`Down` via `buffer.grapheme_for_display_col`. Call `ensure_cursor_visible()`.
- `ensure_cursor_visible()`: if `viewport.height > 0`, adjust `top_line` minimally so `cursor.line` is inside `[top_line, top_line + height)`. If `viewport.width > 0`, compute cursor `start_col = display_col_for_grapheme` and `glyph_w = grapheme_width_at.max(1)`; adjust `left_col` minimally so `start_col >= left_col` and `start_col + glyph_w <= left_col + width` (clamping safely when `glyph_w > width`).
- `OpenFile { path }`: load via `Buffer::from_file(&path)`; on `Ok(buf)` replace `self.buffer`, reset `cursor = Cursor::default()`, reset `viewport.top_line = 0` and `viewport.left_col = 0`; on `Err(e)` keep buffer intact and set `Error` message.
- `SubmitCommandLine`: take `self.command_input`, reset `self.mode = Mode::Normal`, dispatch `Command::ExecuteExCommand(line)`.

- [ ] **Step 4: Run tests and clippy**

Run: `cargo test -p vix-core && cargo clippy -p vix-core --all-targets -- -D warnings`
Expected: All `vix-core` tests PASS, 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/vix-core/src/app.rs crates/vix-core/src/lib.rs
git commit -m "feat(vix-core): implement AppState, Cursor, Viewport, and Command dispatch"
```

---

### Task 5: `vix-tui` Theme, Layout, Input Adapter & Headless Renderer

**Files:**
- Modify: `Cargo.toml` (add `"crates/vix-tui"` to workspace members, add `ratatui = "0.30"` and `crossterm = "0.29"` to `[workspace.dependencies]`)
- Create: `crates/vix-tui/Cargo.toml`
- Create: `crates/vix-tui/src/lib.rs`
- Create: `crates/vix-tui/src/theme.rs`
- Create: `crates/vix-tui/src/layout.rs`
- Create: `crates/vix-tui/src/input.rs`
- Create: `crates/vix-tui/src/render.rs`

**Interfaces:**
- Consumes: `vix_core::{AppState, KeyCode, KeyEvent, MessageKind, Mode, Modifiers, TAB_WIDTH}`
- Produces:
  - `pub struct Theme` (`normal_accent`, `command_accent`, `insert_accent`, `visual_accent`, etc.) with `Default`, `border_style(&self, Mode) -> Style`, `mode_pill_style(&self, Mode) -> Style`
  - `pub struct PaneLayout { pub pane: Rect, pub gutter: Rect, pub text: Rect, pub status: Rect, pub command: Rect, pub gutter_digits: usize }`
  - `pub fn compute_layout(area: Rect, line_count: usize) -> PaneLayout`
  - `pub enum TuiInput { Key(vix_core::KeyEvent), Resize { width: u16, height: u16 } }`
  - `pub fn map_crossterm_event(event: crossterm::event::Event) -> Option<TuiInput>`
  - `pub fn render(frame: &mut ratatui::Frame<'_>, state: &AppState, theme: &Theme)`

- [ ] **Step 1: Add `crates/vix-tui` to workspace and create stub files**

Configure `crates/vix-tui/Cargo.toml` depending on `vix-core = { path = "../vix-core" }`, `ratatui.workspace = true`, `crossterm.workspace = true`. Create stubs for `theme.rs`, `layout.rs`, `input.rs`, `render.rs`, and `lib.rs`.

- [ ] **Step 2: Write failing unit tests across `layout.rs`, `input.rs`, and `render.rs`**

```rust
// In layout.rs:
#[test]
fn compute_layout_subtracts_border_gutter_and_bars() {
    let l = compute_layout(Rect::new(0, 0, 80, 24), 50);
    assert_eq!(l.pane, Rect::new(0, 0, 80, 22));
    assert_eq!(l.status, Rect::new(0, 22, 80, 1));
    assert_eq!(l.command, Rect::new(0, 23, 80, 1));
    assert_eq!(l.gutter_digits, 2);
    // inner width = 78; gutter = " NN │ " (digits + 4 = 6 cols), text = 72 cols, height = 20
    assert_eq!(l.gutter.width, 6);
    assert_eq!(l.text.width, 72);
    assert_eq!(l.text.height, 20);
}

#[test]
fn compute_layout_grows_gutter_for_large_files_and_handles_tiny_terminals() {
    assert_eq!(compute_layout(Rect::new(0, 0, 80, 24), 1000).gutter_digits, 4);
    let tiny = compute_layout(Rect::new(0, 0, 4, 2), 10);
    assert!(tiny.text.width <= 4 && tiny.text.height <= 2); // never panics or underflows
}

// In input.rs:
#[test]
fn input_adapter_accepts_press_and_repeat_drops_release_and_preserves_modifiers() {
    // Crossterm KeyEventKind::Press 'j' -> Some(TuiInput::Key(plain 'j'))
    // Crossterm KeyEventKind::Repeat 'j' -> Some(TuiInput::Key(plain 'j'))
    // Crossterm KeyEventKind::Release 'j' -> None
    // Crossterm KeyEventKind::Press 'h' + CONTROL -> Some(KeyEvent { Char('h'), ctrl: true })
    // Crossterm Event::Resize(120, 40) -> Some(TuiInput::Resize { width: 120, height: 40 })
}

// In render.rs (using ratatui::backend::TestBackend + Terminal::new):
#[test]
fn renders_normal_mode_border_gutter_eof_tildes_status_pill_and_cursor() {
    // 40x8 TestBackend, buffer "fn main() {}\n", cursor (0, 3)
    // Verify frame buffer contains: rounded border chars '╭', line " 1 │ fn main() {}",
    // '~' on rows past EOF, " NORMAL ", "[No Name]", "[RO]", "1:4",
    // and terminal cursor positioned at (layout.text.x + 3, layout.text.y).
}

#[test]
fn renders_command_mode_pill_input_and_command_cursor() {
    // EnterCommandMode + push 'q' -> frame contains " COMMAND ", ":q" on bottom row,
    // cursor positioned at (2, layout.command.y).
}

#[test]
fn renders_wide_chars_clipped_at_left_and_right_viewport_edges_without_panic() {
    // 20x8 TestBackend, buffer "a界b界c界", scroll left_col = 2 (middle of first '界')
    // and verify render completes cleanly with aligned columns and no panic.
}

#[test]
fn renders_tiny_terminal_without_panic() {
    // 4x2 and 1x1 TestBackend -> render completes cleanly without panic.
}
```

- [ ] **Step 3: Run tests to verify they fail**

Run: `cargo test -p vix-tui`
Expected: FAIL with `not yet implemented`.

- [ ] **Step 4: Implement `theme.rs`, `layout.rs`, `input.rs`, and `render.rs`**

- `theme.rs`: define `Theme` with `Color::Rgb` palette: `Normal` cool cyan/slate, `Command` amber/gold, reserved `Insert` red, reserved `Visual` blue, muted gutter/tilde color, distinct error message color.
- `layout.rs`: reserve bottom 1 row for `command` and 1 row above it for `status` (gracefully collapsing to 0-height rects if `area.height < 2`); remaining top rect is `pane`. Inside `pane`'s 1-cell border, split horizontally into `gutter` (width `gutter_digits + 4` for ` {num:>w} │ `, capped to `inner.width`) and `text`.
- `input.rs`: map `Event::Key(k)` only when `matches!(k.kind, KeyEventKind::Press | KeyEventKind::Repeat)`; map `Event::Resize(w, h)` to `TuiInput::Resize`.
- `render.rs`: render `Block::bordered().border_type(BorderType::Rounded).border_style(theme.border_style(mode))`, draw visible lines `[top_line .. top_line + text.height)` with right-aligned 1-based line numbers or `~` past EOF using `state.buffer().render_line_slice(line_idx, viewport.left_col, text.width as usize)`, render status strip with colorful mode pill + display name + `[RO]` + right-aligned `line:col  pct%`, render command/message bar, and call `frame.set_cursor_position(...)` when cursor fits inside its rect.

- [ ] **Step 5: Run tests and clippy**

Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`
Expected: All `vix-core` and `vix-tui` tests PASS, 0 warnings.

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml Cargo.lock crates/vix-tui
git commit -m "feat(vix-tui): add Theme, PaneLayout, input adapter, and TestBackend-verified renderer"
```

---

### Task 6: RAII `TerminalGuard`, Live Event Loop & `vix` CLI Binary

**Files:**
- Modify: `Cargo.toml` (add `"crates/vix"` to workspace members)
- Create: `crates/vix-tui/src/terminal.rs`
- Modify: `crates/vix-tui/src/lib.rs` (export `terminal`, implement `pub fn run(state: AppState) -> io::Result<()>`)
- Create: `crates/vix/Cargo.toml`
- Create: `crates/vix/src/main.rs`
- Create: `crates/vix/tests/cli.rs`

**Interfaces:**
- Consumes: `vix_core::{AppState, Buffer, Command, Config, DispatchOutcome, MessageKind, Mode}`, `vix_tui::{Theme, compute_layout, map_crossterm_event, render}`
- Produces:
  - `pub struct TerminalGuard` (`new() -> io::Result<Self>`, `terminal_mut(&mut self) -> &mut Terminal<CrosstermBackend<Stdout>>`, `draw_sync<F>(&mut self, mode: Mode, f: F) -> io::Result<()>`, `Drop`)
  - `pub fn sync_viewport(state: &mut AppState, terminal_area: Rect)` (dispatches `Command::SetViewportSize` whenever computed `layout.text` differs from `state.viewport()`)
  - `pub fn run(state: AppState) -> io::Result<()>`
  - `vix` binary: `vix`, `vix <path>`, `vix --help`, `vix --version`

- [ ] **Step 1: Write failing unit tests for `sync_viewport` and CLI integration tests in `crates/vix/tests/cli.rs`**

Add `crates/vix` to workspace, create stub `terminal.rs` and `main.rs`, and write:
```rust
// In crates/vix-tui/src/terminal.rs (#[cfg(test)]):
#[test]
fn sync_viewport_updates_width_when_e_changes_gutter_digits() {
    // Start with empty buffer (line_count = 1, gutter_digits = 2), area 80x24 ->
    //   sync_viewport sets viewport.width == 72, height == 20.
    // Open a temp file with 1000 lines (gutter_digits = 4) via Command::OpenFile ->
    //   sync_viewport updates viewport.width == 70, height == 20.
}

// In crates/vix/tests/cli.rs (using std::process::Command on env!("CARGO_BIN_EXE_vix")):
#[test]
fn cli_help_and_version_exit_zero() {
    // `--help` exits 0 and stdout mentions "vix" and "<path>"
    // `--version` exits 0 and stdout contains env!("CARGO_PKG_VERSION")
}

#[test]
fn cli_missing_file_directory_and_invalid_utf8_exit_nonzero_with_stderr() {
    // Missing path -> non-zero exit, non-empty stderr
    // Directory path -> non-zero exit, stderr mentions directory
    // Invalid UTF-8 file -> non-zero exit, stderr mentions UTF-8
    // Extra unexpected positional args (`vix a b`) -> non-zero exit with usage on stderr
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test --workspace`
Expected: FAIL with `not yet implemented` / binary assertion failure.

- [ ] **Step 3: Implement `TerminalGuard`, `sync_viewport`, `vix_tui::run`, and `crates/vix/src/main.rs`**

- `TerminalGuard::new()`:
  - Enable raw mode, enter alternate screen.
  - Check `crossterm::event::supports_keyboard_enhancement().unwrap_or(false)`; if true, execute `PushKeyboardEnhancementFlags(DISAMBIGUATE_ESCAPE_CODES | REPORT_EVENT_TYPES | REPORT_ALTERNATE_KEYS)` and record `kitty_enabled` in both the guard and an `AtomicBool` so the panic hook knows whether to pop flags.
  - Install a panic hook wrapping the previous hook that performs best-effort terminal restore (`PopKeyboardEnhancementFlags` if enabled, `SetCursorStyle::DefaultUserShape`, `Show`, `LeaveAlternateScreen`, `disable_raw_mode`) before printing the panic.
- `TerminalGuard::draw_sync(mode, f)`:
  - Queue `SetCursorStyle::SteadyBlock` (`Mode::Normal`) or `SetCursorStyle::SteadyBar` (`Mode::Command`) only when cursor style changes.
  - Wrap `terminal.draw(f)` with `BeginSynchronizedUpdate` / `EndSynchronizedUpdate` (`DECSET 2026`).
- `Drop for TerminalGuard`: best-effort restore in reverse order (`PopKeyboardEnhancementFlags` if pushed, `SetCursorStyle::DefaultUserShape`, `Show`, `LeaveAlternateScreen`, `disable_raw_mode`).
- `vix_tui::run(mut state)`: create `TerminalGuard`, `Theme::default()`, loop:
  1. Query `let sz = guard.terminal_mut().size()?;` and call `sync_viewport(&mut state, Rect::new(0, 0, sz.width, sz.height))`.
  2. Call `guard.draw_sync(state.mode(), |frame| render(frame, &state, &theme))?`.
  3. Read `crossterm::event::read()?`; if `map_crossterm_event` yields `TuiInput::Key(k)`, call `state.handle_key(k)` and break on `DispatchOutcome::Quit`; if `TuiInput::Resize { width, height }`, loop immediately so step 1 syncs the new size and redraws.
- `crates/vix/src/main.rs`:
  - Parse `std::env::args().skip(1)`: handle `-h`/`--help`, `-V`/`--version`, 0 or 1 positional `<path>`, reject `> 1` args or unknown flags with usage on `stderr` and exit code `2`.
  - Load `Config::load_default()`: on `Err(e)`, fall back to `Config::default()` and store a startup warning message via `state.set_message(MessageKind::Error, format!("~/.vixrc error (using default leader): {e}"))`.
  - If `<path>` provided, call `Buffer::from_file(&path)`: on `Err(e)`, print `vix: {e}` to `stderr` and exit with code `1` (before touching the terminal!).
  - Construct `AppState::new(buffer, config)` and call `vix_tui::run(state)`.

- [ ] **Step 4: Run full workspace verification**

Run:
```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release
```
Expected: All unit, headless `TestBackend`, and CLI integration tests PASS; 0 clippy warnings; release binary builds cleanly at `target/release/vix`.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml Cargo.lock crates/vix-tui crates/vix
git commit -m "feat(vix): add RAII TerminalGuard with Kitty protocol and CLI binary"
```
