# `vix` Milestone 5.1 Design Spec — Built-In Help (`:help`), Rich `--help`, and Man Page (`man/vix.1`)

**Date:** 2026-12-13
**Goal:** Make every supported feature of `vix` immediately discoverable from the terminal (`vix --help`, `man vix`) and inside the editor (`:help [topic]` with Tab topic completion, searchable read-only `[Help]` split buffer).
**Constraints:** Zero new external crates; `vix-core` retains zero TUI deps and `#![deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro)]`; all help content must accurately match implemented behavior.

---

## 1. Embedded Help Manual & Topic Resolver (`crates/vix-core/src/help.rs`)

- `pub const HELP_TOPICS: &[&str]` — sorted canonical topic list for Tab completion:
  `["buffers", "commands", "config", "editing", "modes", "motions", "options", "picker", "registers", "relativenumber", "rnu", "search", "splits", "substitute", "visual", "vixrc", "windows"]`.
- `pub const HELP_TEXT: &str` — clean, scannable, Vim-style plain-text manual with `*tag*` anchors covering every implemented feature:
  - `*vix-help*` — Quick Start & Navigating Help (`/` search, `n`/`N`, `Ctrl+h/j/k/l` switch pane, `:q` close)
  - `*modes*` — Modes & Color Theme (Normal, Insert, Visual, V-Line, V-Block, Command, Search, Picker)
  - `*motions*` — Navigation, `{}`/`H`/`M`/`L`/`g_`, `f`/`F`/`t`/`T`/`;`/`,`, `%`, Jump List (`Ctrl+o`/`Ctrl+i`), Marks (`m`/`'`/`` ` ``), `:42`
  - `*editing*` — Insert (`i`/`a`/`I`/`A`/`o`/`O` + auto-indent), Operators (`d`/`c`/`y`/`>`/`<`/`>>`/`<<`), Text Objects (`iw`/`aw`/`i"`/`i{`...), Quick Edits (`~`/`r`/`J`/`D`/`C`/`Y`/`s`/`S`/`Ctrl+a`/`Ctrl+x`/`.`), Undo/Redo (`u`/`Ctrl+r`)
  - `*visual*` — Visual (`v`), V-Line (`V`), Visual-Block (`Ctrl+v` `I`/`A`/`c`/`d`/`y`/`~`/`r`, blockwise `p`/`P`), `o`, `gv`
  - `*registers*` — Unnamed (`""`), Named (`"a`–`"z`, `"A`–`"Z`), System Clipboard (`"+` OSC 52)
  - `*search*` / `*substitute*` — `/`, `?`, `*`, `#`, `n`/`N`, `:noh`, `:s`, `:%s`, `:'<,'>s`
  - `*buffers*` — `:e`, `:bn`, `:bp`, `:b`, `:bd`, `:bd!`, `:ls`, `:w`, `:wa`, `:wq`, `:qa`, `:wqa`, multi-file CLI
  - `*splits*` / `*windows*` — `:sp`, `:vsp`, `:only`, `:q`, `Ctrl+h/j/k/l`, `Ctrl+w ...`, `<leader>v`/`s`/`q`
  - `*picker*` — Fuzzy File (`<leader>ff`) & Buffer (`<leader>fb`) Picker (`Enter`, `Ctrl+v`, `Ctrl+s`/`Ctrl+x`, `Up`/`Down`/`Ctrl+p`/`Ctrl+n`, `Esc`)
  - `*options*` / `*rnu*` / `*relativenumber*` / `*config*` / `*vixrc*` — `:set rnu`, `:set nornu`, `:set rnu!`, `~/.vixrc` TOML (`leader`, `relative_number`)
  - `*commands*` — Full Ex Command & Prompt Editing/History/Autocomplete Reference
- `pub fn find_help_topic_line(topic: &str) -> Option<usize>`:
  1. Trim & lowercase `topic`. If empty, return `Some(0)`.
  2. Exact tag match: scan `HELP_TEXT.lines().enumerate()` for `*{topic}*` (case-insensitive).
  3. Alias map for common lookups (`"set"` -> `"options"`, `"relative"` -> `"relativenumber"`, `"vsp"`/`"sp"`/`"split"`/`"ctrl-w"` -> `"splits"`, `"block"`/`"ctrl-v"` -> `"visual"`, `"clipboard"`/`"osc52"` -> `"registers"`, `"s"`/`"%s"` -> `"substitute"`, `"leader"` -> `"config"`, `"ff"`/`"fb"`/`"fuzzy"` -> `"picker"`).
  4. Case-insensitive substring fallback across `HELP_TEXT` lines (so `:help clipboard`, `:help indent`, `:help undo` jump right to the matching line!).
  5. If nothing matches anywhere, return `None`.

---

## 2. Read-Only Virtual Buffers & `:help [topic]` in `vix-core`

- **`crates/vix-core/src/buffer.rs`:**
  - Add `virtual_name: Option<String>` to `Buffer` (`None` for normal/file buffers).
  - Add `pub fn from_read_only_virtual(text: &str, name: impl Into<String>) -> Self` (`path: None`, `virtual_name: Some(name.into())`, `read_only: true`).
  - Update `Buffer::display_name(&self)` to return `virtual_name` if `Some`, else filename from `path`, else `""`.
  - Add `pub fn is_virtual(&self) -> bool { self.virtual_name.is_some() }`.
- **`crates/vix-core/src/command.rs`:**
  - Add `ExCommand::Help(Option<String>)` parsing `:h`, `:help`, `:h <topic>`, `:help <topic>` (trimming whitespace around `<topic>`).
  - Add `Command::OpenHelp(Option<String>)` (covered in `command_serde_round_trip`!).
- **`crates/vix-core/src/prompt.rs`:**
  - Extend `complete_ex_path` (or add `complete_ex_command(input: &str) -> Option<Vec<String>>` called by `AppState` on `PromptComplete`) so `:h <prefix>` / `:help <prefix>` autocompletes matching `HELP_TOPICS`!
- **`crates/vix-core/src/app.rs`:**
  - **Read-only guard:** Add `fn reject_if_read_only(&mut self) -> bool` returning `true` (and setting `MessageKind::Error`, `"E21: Cannot make changes, buffer is read-only"`) when `self.buffer.is_read_only()`. Call at the top of mutating commands (`EnterInsertMode`, `VisualBlockInsert`, `InsertChar`, `InsertNewline`, `InsertTab`, `Backspace`, `DeleteCharForward`, `DeleteCharUnderCursor`, `DeleteLine`, `Operator(Delete|Change)`, `Paste`, `ToggleCase`, `ReplaceChar`, `JoinLines`, `Substitute`, `IndentLines`, `AdjustNumber`, `Undo`, `Redo`). Note: `Operator(Yank)`, motions, Visual selection, search, splits, and `:q` MUST remain 100% allowed!
  - **`:help [topic]` (`Command::OpenHelp(topic)`):**
    1. Resolve `target_line`: if `Some(ref t)` -> `find_help_topic_line(t)`; if `None`, set error `"E149: Sorry, no help for {t}"` and return without opening a split! If `topic` is `None`, `target_line = 0`.
    2. Check if a `[Help]` `Document` already exists (matching `buffer.is_virtual() && buffer.display_name() == "[Help]"`):
       - If a pane is already displaying that `[Help]` `DocId`, focus that pane cleanly!
       - Else if `[Help]` doc exists in `other_docs`, open it in a horizontal split (`SplitAxis::Horizontal`).
       - Else create a new `Document` with `Buffer::from_read_only_virtual(HELP_TEXT, "[Help]")` and open it in a horizontal split (`SplitAxis::Horizontal`) — OR if the current pane is an untouched empty unnamed welcome buffer (`self.show_welcome()`), open `[Help]` in a horizontal split or replace? Opening in a horizontal split (just like Vim's `:help`) works consistently everywhere, and `:q` closes just the help split!
    3. Move cursor to `(target_line, 0)` (clamped safely), `update_desired_display_col()`, and scroll viewport cleanly (`ensure_cursor_visible()`, ideally placing `target_line` near the top with `top_line = target_line.saturating_sub(2)` when jumping to a topic!).

---

## 3. Welcome Screen Hint, Rich `vix --help`, Man Page (`man/vix.1`), & `README.md`

- **`crates/vix-tui/src/render.rs`:** Add `:help      Open built-in help` to the `Vi eXpress` welcome screen hints (update `h` / tiny-terminal height guard if line count increases from 7 to 8!).
- **`crates/vix/src/main.rs` & `crates/vix/tests/cli.rs`:**
  - Rich, clean, well-formatted `vix --help` / `-h` text covering Synopsis, Options (`-h/--help`, `-V/--version`), Essential Keybindings, Splits/Buffers/Picker, Options (`:set rnu`), `~/.vixrc` config, `:help [topic]`, and `man vix`.
  - Update `cli_help_and_version_exit_zero` to verify key sections appear in `--help`.
- **`man/vix.1`:**
  - Standard Unix troff man page (`TH VIX 1 ...`) with `NAME`, `SYNOPSIS`, `DESCRIPTION`, `OPTIONS`, `MODES`, `KEYBINDINGS`, `EX COMMANDS`, `CONFIGURATION`, `FILES`, `EXAMPLES`, `SEE ALSO`. Verify clean formatting via `man -l man/vix.1` or `nroff -man man/vix.1` if available.
- **`README.md`:** Document `:help [topic]`, `vix --help`, and `man ./man/vix.1` (plus optional install to `/usr/local/share/man/man1/vix.1`).
