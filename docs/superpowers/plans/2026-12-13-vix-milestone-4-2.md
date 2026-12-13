# Milestone 4.2 — Pure-Vim Parity Part 2 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:subagent-driven-development` to implement this plan task-by-task.

**Goal:** Deliver Visual-Block mode (`Ctrl+v`) + `o`/`gv`, Command & Search prompt editing / history / `:e`/`:w` file path autocomplete, hybrid relative line numbers (`~/.vixrc` + `:set rnu`), `Vi eXpress` welcome screen, and a comprehensive root `README.md`.

**Architecture:** All new editing, prompt, autocomplete, and option logic lives in `vix-core` (zero TUI deps, zero new external crates, `serde`-serializable `Command` bus, `#![deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro)]`). `vix-tui` renders `V-BLOCK`, hybrid relative gutter numbers, exact prompt cursor column, and the `Vi eXpress` welcome overlay as pure views of `AppState`.

**Spec:** `docs/superpowers/specs/2026-12-13-vix-milestone-4-2-design.md`

---

## Global Constraints

- Zero new external crates in any `Cargo.toml`.
- `crates/vix-core` MUST have zero dependency on `ratatui` or `crossterm`.
- No `println!`, `eprintln!`, or `dbg!` anywhere (including tests).
- Always run Cargo with `PATH="/home/user/.cargo/bin:$PATH"` and `--offline`.
- Every task must leave `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings`, and `cargo test --workspace --offline` 100% clean.
- Do NOT leave stray helper scripts (`*.py`, `*.patch`, `test.rs`, `tests_dump.rs`) in the repository.

---

### Task 1: `PromptState` + `complete_ex_path`, `Config.relative_number`, and Blockwise `Registers`

**Files:**
- Create: `crates/vix-core/src/prompt.rs`
- Modify: `crates/vix-core/src/config.rs`
- Modify: `crates/vix-core/src/register.rs`
- Modify: `crates/vix-core/src/lib.rs`

**Interfaces:**
- Produces:
  - `prompt::PromptState` (`new`, `open`, `input`, `cursor`, `push_char`, `backspace`, `delete`, `move_left`, `move_right`, `move_home`, `move_end`, `history_prev`, `history_next`, `submit`, `set_input_end`, `clear_input`, `cursor_display_width`)
  - `prompt::complete_ex_path(input: &str) -> Option<Vec<String>>`
  - `Config.relative_number: bool` (default `false`, optional TOML field `relative_number = true`)
  - `RegisterContent.blockwise: bool` + `Registers::write_blockwise(reg: Option<char>, text: impl Into<String>) -> Option<String>`
  - Re-exports in `crates/vix-core/src/lib.rs` (`PromptState`, `complete_ex_path`)

- [ ] **Step 1: Write failing unit tests in `prompt.rs`, `config.rs`, and `register.rs`**
  - `prompt.rs`:
    1. Mid-line cursor editing (`push_char`, `move_left`, `move_right`, `move_home`, `move_end`, `backspace`, `delete`) with ASCII and multi-byte/wide Unicode (`"a界👍b"`) verifying exact grapheme cursor index and `cursor_display_width()`.
    2. `backspace()` returns `false` on empty input (cancel signal), returns `true` no-op when cursor == 0 on non-empty input.
    3. History (`history_prev`, `history_next`, draft preservation & restoration, consecutive duplicate deduplication, max 100 cap).
    4. `complete_ex_path` using a temporary directory with files, subdirectories (trailing `/`), dotfiles (hidden unless prefix starts with `.`), bare fragment (no `/`), `~/` prefix preservation, and non-file commands (`:q `, `:set `) returning `None`.
  - `config.rs`: `relative_number` defaults to `false`, parses `relative_number = true` / `false`, preserves `leader`.
  - `register.rs`: `write_blockwise` sets `blockwise = true`, works with `"+` OSC 52 return, and named append (`"A`) preserves `blockwise = true` when both are blockwise or merges linewise when mixed.

- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement `prompt.rs`, update `config.rs`, `register.rs`, and re-export in `lib.rs`**
- [ ] **Step 4: Run `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test --workspace --offline`**
- [ ] **Step 5: Commit** (`feat(vix-core): add PromptState with path autocomplete, Config.relative_number, and blockwise registers`)

---

### Task 2: Extend `Mode`, `KeyCode`, `Command`, `ExCommand`, `KeyMapper` & `vix-tui` Input/Exhaustive Arms

**Files:**
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/app.rs` (minimal exhaustive arms only so workspace compiles cleanly)
- Modify: `crates/vix-tui/src/input.rs`
- Modify: `crates/vix-tui/src/theme.rs`
- Modify: `crates/vix-tui/src/terminal.rs`
- Modify: `crates/vix-tui/src/render.rs` (minimal exhaustive arms for `Mode::VisualBlock`)

**Interfaces:**
- Produces:
  - `Mode::VisualBlock`, `VisualKind::Block`
  - `KeyCode::{Home, End, BackTab}` (mapped in `vix-tui/src/input.rs`)
  - `ExCommand::SetRelativeNumber(Option<bool>)`, `ExParseError::UnknownOption(String)`
  - `Command::{SwapVisualAnchor, ReselectVisual, VisualBlockInsert { append: bool }, PromptMoveLeft, PromptMoveRight, PromptMoveHome, PromptMoveEnd, PromptDelete, PromptHistoryPrev, PromptHistoryNext, PromptComplete { reverse: bool }, SetRelativeNumber(Option<bool>)}`
  - `KeyMapper` mappings:
    - `Ctrl+v` -> `EnterVisual(VisualKind::Block)` (Normal, Visual, VisualLine, VisualBlock)
    - `o` -> `SwapVisualAnchor` (Visual, VisualLine, VisualBlock)
    - `gv` -> `ReselectVisual` (Normal `PendingState::G`)
    - `I` / `A` in `VisualBlock` -> `VisualBlockInsert { append: false/true }`
    - `d`/`x`/`y`/`c`/`~`/`r`/`>`/`<`/`:`/`Esc` + motions work in `VisualBlock`
    - `Left`/`Right`/`Home`/`End`/`Delete`/`Up`/`Down` in `Command` & `Search` -> `Prompt*` commands; `Tab` / `Shift+Tab` / `BackTab` in `Command` -> `PromptComplete`

- [ ] **Step 1: Write failing unit tests in `command.rs`, `key.rs`, and `vix-tui/src/input.rs`**
  - `:set rnu`, `:set relativenumber`, `:set nornu`, `:set norelativenumber`, `:set rnu!`, `:set relativenumber!`, `:set unknown` (`E518`).
  - `command_serde_round_trip` covering ALL newly added `Command` and `VisualKind::Block` variants.
  - `key.rs`: `Ctrl+v`, `o` in all 3 visual modes, `gv`, `VisualBlock` `I`/`A`/`d`/`y`/`c`/`~`/`r`/`>`/`<`/`:`, prompt keys (`Left`/`Right`/`Home`/`End`/`Delete`/`Up`/`Down`/`Tab`/`Shift+Tab`/`BackTab`).
  - `input.rs`: `Home`, `End`, `BackTab`, `Shift+Tab`.

- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement Task 2 across `command.rs`, `key.rs`, `input.rs`, plus minimal exhaustive arms in `app.rs`, `theme.rs`, `terminal.rs`, `render.rs`**
- [ ] **Step 4: Run `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test --workspace --offline`**
- [ ] **Step 5: Commit** (`feat: add M4.2 modes, commands, :set rnu parser, and KeyMapper/input bindings`)

---

### Task 3: Visual-Block Mode (`Ctrl+v`), `o`, `gv` & Blockwise Paste in `AppState`

**Files:**
- Modify: `crates/vix-core/src/app.rs`

**Interfaces:**
- Consumes: Task 1 (`Registers::write_blockwise`, `RegisterContent.blockwise`) & Task 2 (`Mode::VisualBlock`, `VisualKind::Block`, `SwapVisualAnchor`, `ReselectVisual`, `VisualBlockInsert`)
- Produces:
  - `LastVisual` & `BlockInsertState` tracking in `AppState`
  - Complete `AppState::dispatch` & `render_styled_line` support for `Mode::VisualBlock`, `d`/`x`/`y`/`c`/`I`/`A`/`~`/`r`/`>`/`<`/`:`, blockwise `p`/`P`, `o`, and `gv`.

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/app.rs`**
  - Rectangular `render_styled_line` highlighting (including ragged/short lines & wide Unicode).
  - Block `d` / `x` across ragged lines + single Undo + blockwise register check.
  - Block `y` + blockwise `p` / `P` (including short target lines & EOF extension) + `"+` OSC 52 queue.
  - Block `~` (with Unicode length-changing chars like `ß`) & `r<ch>` across ragged lines + single Undo.
  - Block `I`, `A`, and `c` typing across multiple lines -> `Esc` replicates to all selected lines -> single `u` undoes ALL lines cleanly! Also test backspace during block insert and `Enter` cancelling replication gracefully.
  - `o` swapping anchor & cursor in `Visual`, `VisualLine`, and `VisualBlock`.
  - `gv` reselecting last visual (`Visual`, `VisualLine`, `VisualBlock`), clamping safely after buffer deletions, and clearing on `:e`.
  - `:` and `>`/`<` from `VisualBlock`.

- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement Task 3 in `crates/vix-core/src/app.rs`**
- [ ] **Step 4: Run `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test --workspace --offline`**
- [ ] **Step 5: Commit** (`feat(vix-core): implement Visual-Block mode, blockwise paste, o, and gv`)

---

### Task 4: Wire `PromptState` (Editing/History/Autocomplete), `:set rnu`, and `show_welcome()` into `AppState`

**Files:**
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-tui/src/render.rs` (only if field/method accessors for `command_prompt`/`search_prompt` change so workspace compiles cleanly)

**Interfaces:**
- Consumes: Task 1 (`PromptState`, `complete_ex_path`, `Config.relative_number`) & Task 2 (`Prompt*`, `SetRelativeNumber`, `ExCommand::SetRelativeNumber`)
- Produces:
  - `AppState.command_prompt: PromptState`, `AppState.search_prompt: PromptState`, `AppState.relative_number: bool`, `AppState::prompt_cursor_display_width(&self) -> usize`, `AppState::show_welcome(&self) -> bool`
  - Complete `AppState::dispatch` for prompt editing (`Left`/`Right`/`Home`/`End`/`Backspace`/`Delete`), separate Command & Search `Up`/`Down` histories (updating live search preview on `Search` history browse!), `Tab`/`Shift+Tab` `:e`/`:e!`/`:w`/`:wq` autocomplete cycling, `:set rnu`/`nornu`/`rnu!`, and welcome-screen dismissal lifecycle.

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/app.rs`**
  - Command mode mid-line editing (`Left`/`Right`/`Home`/`End`/`Delete`/`Backspace`), Unicode cursor display width, history `Up`/`Down` with draft preservation, separate history from Search mode.
  - Search mode mid-line editing + history `Up`/`Down` updating live search preview matches cleanly!
  - Command mode `Tab` & `Shift+Tab` autocomplete cycling on `:e <tempdir>/` and `:w <tempdir>/`, verifying wrap-around and reset on typing.
  - `relative_number` initialized from `Config`, toggled via `:set rnu`, `:set nornu`, `:set rnu!`, and unknown `:set foo` reporting `E518`.
  - `show_welcome()` true on empty unnamed Normal buffer, false when file path is set, false in Insert/Command/Visual modes, permanently false after Insert entry or edit or `:e`.

- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement Task 4 in `crates/vix-core/src/app.rs` (and adjust `vix-tui/src/render.rs` prompt accessors if needed)**
- [ ] **Step 4: Run `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test --workspace --offline`**
- [ ] **Step 5: Commit** (`feat(vix-core): wire prompt editing, history, path autocomplete, :set rnu, and welcome state`)

---

### Task 5: `vix-tui` Rendering (`V-BLOCK`, Hybrid Relative Numbers, Prompt Cursor, Welcome Screen) & Root `README.md`

**Files:**
- Modify: `crates/vix-tui/src/render.rs`
- Create: `README.md`

**Interfaces:**
- Consumes: Tasks 1–4 (`Mode::VisualBlock`, `AppState.relative_number`, `AppState::prompt_cursor_display_width`, `AppState::show_welcome`)
- Produces:
  - `V-BLOCK` blue border + `" V-BLOCK "` pill + rectangular selection highlight rendering
  - Hybrid relative line numbers in gutter (current line absolute + accented/bold, other lines `line_idx.abs_diff(cursor.line)`)
  - Exact mid-line prompt cursor positioning in Command & Search modes (Unicode-width safe)
  - Centered minimal `Vi eXpress` welcome overlay when `state.show_welcome()` is true (tiny-terminal safe)
  - Comprehensive `TestBackend` render tests for all 4 UI features
  - Complete root `README.md` listing every supported mode, motion, text object, operator, quick edit, register, search/replace, Ex command, config option, and what is not yet supported.

- [ ] **Step 1: Write failing `TestBackend` tests in `crates/vix-tui/src/render.rs`**
  - `renders_visual_block_blue_border_pill_and_rectangular_highlight`
  - `renders_hybrid_relative_line_numbers_and_highlights_current_line`
  - `renders_mid_line_prompt_cursor_for_command_and_search_with_unicode`
  - `renders_vi_express_welcome_screen_on_empty_unnamed_startup_and_hides_on_edit_or_tiny_terminal`

- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement rendering in `crates/vix-tui/src/render.rs` and write root `README.md`**
- [ ] **Step 4: Run full workspace verification:**
  ```bash
  PATH="/home/user/.cargo/bin:$PATH" cargo fmt --all -- --check
  PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings
  PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline
  PATH="/home/user/.cargo/bin:$PATH" cargo build --release --offline
  ```
- [ ] **Step 5: Commit** (`feat(vix-tui): render V-BLOCK, relative line numbers, prompt cursor, welcome screen, and add README`)
