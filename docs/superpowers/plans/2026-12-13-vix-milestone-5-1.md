# Milestone 5.1 — Built-In Help (`:help`), Rich `--help`, and Man Page (`man/vix.1`) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:subagent-driven-development` to implement this plan task-by-task.

**Goal:** Deliver in-editor `:help [topic]` (searchable read-only `[Help]` split buffer with Tab topic completion & read-only edit protection), a rich `vix --help` CLI menu, and a complete Unix man page (`man/vix.1`).

**Spec:** `docs/superpowers/specs/2026-12-13-vix-milestone-5-1-design.md`

---

## Global Constraints

- Zero new external crates in any `Cargo.toml`.
- `crates/vix-core` MUST have zero dependency on `ratatui` or `crossterm`.
- No `println!`, `eprintln!`, or `dbg!` anywhere in `vix-core` or `vix-tui` (including tests).
- Always run Cargo with `PATH="/home/user/.cargo/bin:$PATH"` and `--offline`.
- Every task MUST leave `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings`, and `cargo test --workspace --offline` 100% clean.
- Do NOT leave stray helper scripts (`*.py`, `*.patch`, `test.rs`, `scratch/`) in the repository.

---

### Task 1: Embedded Help Manual (`help.rs`), Read-Only Virtual `Buffer`, `:help` Command/Parser & Topic Tab Completion

**Files:**
- Create: `crates/vix-core/src/help.rs`
- Modify: `crates/vix-core/src/buffer.rs`
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/prompt.rs`
- Modify: `crates/vix-core/src/lib.rs`
- Modify: `crates/vix-core/src/app.rs` (minimal exhaustive arms so workspace compiles cleanly)

**Interfaces:**
- Produces:
  - `help::{HELP_TEXT, HELP_TOPICS, find_help_topic_line}`
  - `Buffer::from_read_only_virtual(text: &str, name: impl Into<String>) -> Self` & `Buffer::is_virtual(&self) -> bool` (with `display_name()` returning virtual name while `path()` stays `None`!)
  - `ExCommand::Help(Option<String>)` (`:h`, `:help`, `:h <topic>`, `:help <topic>`) & `Command::OpenHelp(Option<String>)` (covered in `command_serde_round_trip`)
  - `prompt::complete_ex_command(input: &str) -> Option<Vec<String>>` handling BOTH file-path Ex commands (`:e`, `:w`, `:wq`, `:sp`, `:vsp`) AND `:h`/`:help` topic completion from `HELP_TOPICS`!
  - Re-exports in `crates/vix-core/src/lib.rs` (`HELP_TEXT`, `HELP_TOPICS`, `find_help_topic_line`, `complete_ex_command`).

- [ ] **Step 1: Write failing unit tests in `help.rs`, `buffer.rs`, `command.rs`, and `prompt.rs`**
  - `help.rs`: every topic in `HELP_TOPICS` resolves via `find_help_topic_line`, aliases (`"set"`, `"relative"`, `"vsp"`, `"block"`, `"clipboard"`, `"leader"`, `"fuzzy"`) resolve to valid lines, substring fallback works (`"indent"`), unknown garbage returns `None`, empty string returns `Some(0)`.
  - `buffer.rs`: `Buffer::from_read_only_virtual` has `is_read_only() == true`, `is_virtual() == true`, `path() == None`, `display_name() == "[Help]"`, and `save(None)` returns `Err(BufferError::NoFileName)`.
  - `command.rs`: `:h`, `:help`, `:h rnu`, `:help splits` parse cleanly, and `Command::OpenHelp(None)` / `Command::OpenHelp(Some("rnu".into()))` pass `command_serde_round_trip`.
  - `prompt.rs`: `complete_ex_command(":h r")` / `complete_ex_command("help ")` completes matching `HELP_TOPICS` while `complete_ex_command("e <dir>/")` delegates to `complete_ex_path`.
- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement Task 1 cleanly**
- [ ] **Step 4: Verify `cargo fmt --check`, `cargo clippy -- -D warnings`, and `cargo test --workspace --offline`**
- [ ] **Step 5: Commit** (`feat(vix-core): add embedded help manual, virtual read-only buffer, :help parser, and topic completion`)

---

### Task 2: Wire `:help [topic]`, Read-Only Edit Guard (`E21`), and Topic Completion into `AppState` (`app.rs`)

**Files:**
- Modify: `crates/vix-core/src/app.rs`

**Interfaces:**
- Consumes: Task 1 (`HELP_TEXT`, `find_help_topic_line`, `Buffer::from_read_only_virtual`, `Command::OpenHelp`, `ExCommand::Help`, `complete_ex_command`)
- Produces:
  - `AppState::dispatch` for `Command::OpenHelp(topic)` & `ExCommand::Help(topic)`:
    - Resolves `target_line` (returns `E149: Sorry, no help for {topic}` on unknown topic without splitting).
    - Reuses existing `[Help]` pane if already visible (focusing it!), or opens `[Help]` read-only virtual document in a horizontal split (`SplitAxis::Horizontal`).
    - Jumps cursor to `(target_line, 0)` and aligns viewport cleanly (`top_line = target_line.saturating_sub(2)` when `target_line > 0`).
  - Read-only guard (`E21: Cannot make changes, buffer is read-only`) on all mutating commands while still allowing motions, Visual selection, Yank (`y`), Search (`/`/`?`/`*`/`#`/`n`/`N`), splits, and `:q`!
  - `PromptComplete` uses `complete_ex_command` so `:h r` + `Tab` cycles `relativenumber`, `registers`, `rnu`!

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/app.rs`**
  - `:help` opens read-only `[Help]` buffer in a horizontal split (pane count goes 1 -> 2), `:q` closes just the help split without `E37`.
  - `:help rnu` jumps straight to the relative-number section (`cursor.line > 0`, line text contains `rnu` / `options`).
  - Running `:help splits` while `[Help]` pane is already open reuses & focuses that existing `[Help]` pane (pane count stays 2!) and jumps to `splits`.
  - `:help nonexistent_xyz_topic` sets `E149` error and does NOT split.
  - Inside `[Help]` buffer: `i`, `x`, `dd`, `p`, `~`, `r`, `>>`, `Ctrl+a`, `:s/a/b/` all return `E21` and do NOT modify text or mark dirty; while `j`, `/rnu`, `v` + `y` (yank!) all succeed!
  - `:h r` + `Tab` completes help topics cleanly.
- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement Task 2 cleanly in `crates/vix-core/src/app.rs`**
- [ ] **Step 4: Verify `cargo fmt --check`, `cargo clippy -- -D warnings`, and `cargo test --workspace --offline`**
- [ ] **Step 5: Commit** (`feat(vix-core): wire :help split buffer, E21 read-only guard, and help topic completion`)

---

### Task 3: Welcome Screen `:help` Hint, Rich `vix --help`, Unix Man Page (`man/vix.1`), & Updated `README.md`

**Files:**
- Modify: `crates/vix-tui/src/render.rs`
- Modify: `crates/vix/src/main.rs`
- Modify: `crates/vix/tests/cli.rs`
- Create: `man/vix.1`
- Modify: `README.md`

**Interfaces:**
- Produces:
  - Welcome screen includes `:help      Open built-in help` (with height guard updated cleanly so narrow/tiny terminals never overflow or corrupt borders!).
  - Rich, formatted `vix --help` / `-h` CLI screen with Synopsis, Options, Quick Keys, Splits/Buffers/Picker, `:set rnu`, `~/.vixrc`, `:help [topic]`, and `man vix`.
  - Complete, valid Unix troff man page at `man/vix.1` (verified with `man -l man/vix.1` or `nroff -man man/vix.1` if installed).
  - Updated `README.md` documenting `:help [topic]`, `vix --help`, and `man ./man/vix.1`.

- [ ] **Step 1: Update/add failing tests in `crates/vix/tests/cli.rs` and `crates/vix-tui/src/render.rs`**
- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement `render.rs`, `main.rs`, `man/vix.1`, and `README.md`**
- [ ] **Step 4: Run full workspace verification:**
  ```bash
  PATH="/home/user/.cargo/bin:$PATH" cargo fmt --all -- --check
  PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings
  PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline
  PATH="/home/user/.cargo/bin:$PATH" cargo build --release --offline
  ./target/release/vix --help
  ```
- [ ] **Step 5: Commit** (`feat: add rich --help menu, man/vix.1 man page, welcome :help hint, and update README`)
