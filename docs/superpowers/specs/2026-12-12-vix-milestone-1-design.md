# `vix` — Core Architecture & Milestone 1 Design

**Date:** 2026-12-12  
**Status:** Approved  
**Scope:** Project foundation + Milestone 1 (read-only TUI buffer viewer)

---

## 1. Intent & Why

`vix` is an open-source, scratch-built Rust TUI editor and workspace designed for the AI coding era, where agents write most of the code and humans review, navigate, edit, and orchestrate alongside them.

### What's broken today
- **LazyVim / Neovim stacks are flimsy and high-maintenance:** too many fragile plugins, manual Tree-sitter wiring, legacy features that aren't needed anymore, and clunky focus hopping between files and embedded terminals.
- **Modern GUI editors like Zed feel clean and integrated, but aren't Vim-native:** Vim mode is layered on top rather than being the native interaction grammar.
- **Human–AI asymmetry:** existing editors treat humans as first-class UI users and AI agents as bolted-on external tools that edit files behind the editor's back.

### What makes `vix` different
1. **Human–AI parity:** One canonical command/API surface drives the entire editor. Opening a file, moving focus, editing a buffer, or opening panes works identically whether triggered by human keystrokes or an AI agent.
2. **Vim-native, batteries-included:** True Vim modal grammar (composable motions, operators, text objects, counts, `:commands`) built cleanly in Rust — no Vimscript/Lua plugin sprawl.
3. **Modern terminal first:** Targets Ghostty, Kitty, and other modern terminals with native Kitty Keyboard Protocol (`CSI u`) and synchronized output out of the box, without legacy terminal patching.
4. **Right Rust over easy Rust:** Built as an idiomatic, production-grade Rust codebase (also serving as a long-term open-source project for the author to grow deep Rust mastery).

---

## 2. Goals, Non-Goals, and Anti-Goals

### Long-Term Vision (Phased Context — Out of Scope for M1)
`vix` will evolve into a client-server workspace with:
- Full Vim-native modal editing (Insert, Visual/Select, operator-pending, counts, text objects, registers, undo/redo, search).
- Multi-pane layout and seamless focus navigation.
- A client-server daemon over a Unix socket (`vix-server` + `vix ctl` / MCP) so external AI agents and TUI clients share the exact same live workspace.
- Structured IDE panels (file explorer, git status/diff, structured agent panels) and built-in Tree-sitter syntax highlighting.

### Milestone 1 Goals (In Scope Now)
1. Establish the clean multi-crate Rust workspace (`vix-core`, `vix-tui`, `vix`) with strict separation between headless editor logic and terminal I/O.
2. Launch an empty read-only window (`vix`) or open a file directly (`vix <path>`), plus load files dynamically with `:e <path>`.
3. Navigate read-only buffers with `h`/`j`/`k`/`l` using Vim-accurate cursor clamping, sticky preferred column, Unicode grapheme safety, and smooth viewport scrolling.
4. Support Command mode (`:`) with `:q` (clean exit) and `:e <path>`.
5. Negotiate the Kitty Keyboard Protocol on startup (with safe fallback on older terminals) and guarantee terminal restoration on normal exit or panic via RAII.
6. Deliver a modern, minimal, colorful TUI aesthetic: mode-colored active pane border, line-number gutter, colorful mode pill in the status strip, and bottom command/message bar.
7. Load a minimal `.vixrc` configuration solely for the prefix/leader key.

### Non-Goals
- **No full VT/PTY terminal emulator** inside `vix`. External CLI agents run in the user's outer terminal/multiplexer and will control `vix` via its API; built-in agent panels will be structured UI panels.
- **No Vimscript/Lua compatibility** or plugin-manager ecosystem.
- **No editing, saving, multi-pane splits, client-server sockets, or syntax highlighting** in Milestone 1.
- **No legacy terminal hacks** (e.g., 8-color fallbacks or timeout-based Escape disambiguation patches).

### Anti-Goals (Failure Modes Even If It Technically Works)
- Leaking `crossterm` or `ratatui` types into `vix-core`.
- Hardcoding keystroke handling directly to buffer mutations instead of routing through the canonical `Command` bus.
- Leaving the user's terminal stuck in raw mode, alternate screen, or with pushed Kitty keyboard flags after a crash or `:q`.
- Dumbing down Rust architecture or data structures (e.g., `Vec<String>` buffers) in ways that force a rewrite in Milestone 2.

---

## 3. Constraints

- **Language:** Rust (latest stable; edition 2024 preferred if supported by the installed `rustc`, otherwise 2021).
- **Environment prerequisite:** `rustc`/`cargo` are not currently installed in this environment; installing a Rust toolchain via `rustup` is required before implementation starts.
- **Terminal protocol:** Negotiate Kitty Keyboard Protocol flags (`DISAMBIGUATE_ESCAPE_CODES | REPORT_EVENT_TYPES | REPORT_ALTERNATE_KEYS`) when supported by the host terminal, and use synchronized output (`DECSET 2026`) around frame draws to prevent flicker. Must degrade gracefully (no crash/hang) if the terminal does not support progressive keyboard enhancement.
- **Headless testability:** All core editor behavior (buffer loading, cursor movement, sticky column, Unicode graphemes, viewport scrolling, modal transitions, command parsing, `.vixrc` parsing) must be unit-testable in `vix-core` without a TTY.

---

## 4. Approaches Considered

### Approach 1: Decoupled Cargo Workspace + `ratatui` (`crossterm`) — **Selected**
A Cargo workspace (`vix-core`, `vix-tui`, `vix`) running in-process for Milestone 1. `vix-core` is a pure, terminal-agnostic engine built on `ropey::Rope` and a `serde`-serializable `Command` bus. `vix-tui` uses `ratatui` 0.30 + `crossterm` behind a thin input/terminal adapter and RAII guard.
- **Pros:** Clean, idiomatic Rust boundaries from day one; fast path to a verified Milestone 1; zero throwaway code when adding `vix-server` (Unix socket RPC) later; best-supported Rust TUI ecosystem (`ratatui` + `crossterm` supports Kitty keyboard enhancement flags and synchronized output natively).
- **Cons:** Milestone 1 runs single-process (external AI agents cannot attach over a socket until `vix-server` is added in a follow-up milestone).

### Approach 2: Same Decoupled Workspace + `ratatui` (`termina` Backend)
Identical `vix-core` design, but `vix-tui` uses `ratatui-termina` (a newer low-level VT-first backend) instead of `crossterm`.
- **Pros:** Thinner modern-VT-first abstraction with less legacy terminal baggage.
- **Cons:** Much smaller ecosystem and younger Ratatui integration; higher risk of spending early effort debugging backend quirks. Because Approach 1 isolates backend types inside `vix-tui`, swapping `crossterm` → `termina` later only touches one adapter module.

### Approach 3: Client-Server Daemon + Unix Socket RPC from Day One
Build Milestone 1 immediately as a `tokio` daemon (`vix-server`), remote Ratatui client (`vix-tui`), and control CLI (`vix ctl`) over a Unix domain socket.
- **Pros:** Proves live client-server + AI control on day one with no later transition.
- **Cons:** High upfront systems complexity (async runtime, daemon lifecycle, socket discovery, framing, reconnects, state-diff sync) before core buffer, Vim modal engine, and rendering ergonomics are established.

**Why Approach 1 was picked:** It delivers the exact production-grade Rust boundaries required for human–AI parity and future client-server architecture without bogging down Milestone 1 in daemon plumbing, while keeping both future extensions (`vix-server` and optional backend swaps) cleanly additive.

---

## 5. Architecture & Detailed Design

### 5.1 Workspace Layout
```text
vix/
├── Cargo.toml                  # Workspace manifest
├── crates/
│   ├── vix-core/               # Pure headless editor engine (zero TUI deps)
│   ├── vix-tui/                # Ratatui 0.30 + Crossterm frontend & terminal guard
│   └── vix/                    # Thin CLI binary wiring config, core, and tui
└── docs/
```

### 5.2 `vix-core` — Headless Engine & Canonical Command Bus
`vix-core` has **zero dependency** on `ratatui` or `crossterm`.

1. **Buffer (`ropey::Rope`):**
   - Stores file contents in a `ropey::Rope` alongside optional `path: Option<PathBuf>` and `read_only: bool` (always `true` in M1).
   - Handles both LF (`\n`) and CRLF (`\r\n`) line endings cleanly: logical line content excludes trailing `\r` and `\n`, so the cursor can never land on line-ending characters.
   - An empty buffer (`vix` with no args, or an empty 0-byte file) represents 1 logical empty line (line index `0`, length `0`), with cursor at `(0, 0)`.

2. **Cursor, Unicode & Viewport:**
   - Cursor tracks `line: usize` (0-based logical line), `col: usize` (0-based grapheme-cluster index within that line), and `desired_display_col: usize` (sticky target display column).
   - Uses `unicode-segmentation` + `unicode-width` so `h`/`l` move by extended grapheme cluster (never splitting UTF-8 codepoints or multi-codepoint emoji) and screen positioning accounts for wide characters (CJK, emoji).
   - *(Proposal / our call)* Tab characters (`\t`) render with a fixed tab stop width of **4 spaces** for display-column calculation.
   - `h`/`l` clamp within `[0, max_col]` of the current line (`max_col = grapheme_count.saturating_sub(1)` in Normal mode, matching Vim so cursor sits on the last character rather than past EOL) and update `desired_display_col`.
   - `j`/`k` clamp `line` within `[0, line_count - 1]` and position `col` on the grapheme whose display column is closest to (without exceeding) `desired_display_col`.
   - Viewport tracks `top_line: usize` and `left_col: usize` (horizontal scroll in display columns; *(our call)* no soft-wrapping in M1 so line numbers and `hjkl` navigation stay 1:1). After every move or resize, viewport adjusts minimally to keep the cursor visible.

3. **Modal State & Input Types:**
   - `Mode` enum: `Normal`, `Command` (structured so `Insert` and `Visual` slot in cleanly later).
   - `vix-core` defines its own `KeyEvent { code: KeyCode, modifiers: Modifiers }` (supporting `Char(char)`, `Enter`, `Esc`, `Backspace`, `Tab`, arrows, function keys, and `SHIFT | CTRL | ALT | SUPER` modifiers) so Kitty-disambiguated keys pass through losslessly without coupling to `crossterm`.
   - `KeyMapper` translates `(Mode, KeyEvent)` → `Option<Command>`:
     - **Normal mode:** `h`/`j`/`k`/`l` (no Ctrl/Alt/Super) → `Command::Move(Direction::...)`; `:` → `Command::EnterCommandMode`.
     - **Command mode:** printable `Char(c)` → `Command::CommandPushChar(c)`; `Backspace` → `Command::CommandBackspace`; `Esc` → `Command::CancelCommandMode`; `Enter` → `Command::SubmitCommandLine`.

4. **Canonical `Command` Bus (Human–AI Parity):**
   - `Command` derives `Serialize, Deserialize, Debug, Clone, PartialEq, Eq`:
     - `Move(Direction)` (`Left | Down | Up | Right`)
     - `OpenFile { path: PathBuf }`
     - `EnterCommandMode`
     - `CancelCommandMode`
     - `CommandPushChar(char)`
     - `CommandBackspace`
     - `SubmitCommandLine`
     - `ExecuteExCommand(String)`
     - `SetViewportSize { width: u16, height: u16 }` *(our call: inner text-viewport dimensions in cells, excluding borders, status/command bars, and line-number gutter, keeping `vix-core` 100% presentation-agnostic)*
     - `Quit`
   - `AppState::dispatch(&mut self, cmd: Command) -> DispatchResult` is the **only** mutation path. It returns a typed outcome (e.g., `Continue`, `Quit`) and updates status/error messages in state.
   - Any transient status/error message is cleared automatically on the next user command.

5. **Ex-Command Parser (M1 subset):**
   - Trims leading/trailing whitespace.
   - `q` or `quit` → dispatches `Command::Quit`.
   - `e <path>` or `edit <path>` → dispatches `Command::OpenFile { path }`. (If `<path>` is omitted, shows a usage error message.)
   - Empty input (`:` followed by `Enter`) → returns to Normal mode with no error.
   - Any other command → returns to Normal mode and sets error message `E492: Not a vix command: <cmd>`.

6. **File Loading Error Handling *(our call)*:**
   - **CLI startup (`vix <path>`):** If `<path>` does not exist, is a directory, cannot be read, or is not valid UTF-8, print a clear error to `stderr` and exit with a non-zero status code (before entering raw mode / alternate screen).
   - **Runtime (`:e <path>`):** If `<path>` fails to load for any of the same reasons, keep the current buffer intact and show a concise error message in the bottom message bar.

7. **Minimal Configuration (`.vixrc`):**
   - **User decision:** `.vixrc` exists solely to configure the prefix/leader key.
   - *(Our call)* Syntax: minimal TOML key-value file, e.g.:
     ```toml
     leader = " "
     ```
   - *(Our call)* Lookup: `$HOME/.vixrc` only. If it does not exist, default to Space (`" "`).
   - *(Our call)* Validation: `leader` must be a single character (or named key like `"<Space>"`, normalized to `' '`). If `.vixrc` exists but is malformed, print a clear error on startup or surface a startup warning message and fall back to default Space (builder may choose startup warning in the message bar so a typo doesn't lock the user out of opening a file).
   - Stored in `vix_core::Config` and accessible to `KeyMapper` so leader-key chords plug directly into the state machine in Milestone 2+.

### 5.3 `vix-tui` — Ratatui 0.30 + Kitty Protocol Frontend
1. **RAII `TerminalGuard`:**
   - On initialization: enables raw mode, enters alternate screen, queries/pushes Kitty keyboard enhancement flags (`DISAMBIGUATE_ESCAPE_CODES | REPORT_EVENT_TYPES | REPORT_ALTERNATE_KEYS`) — ignoring/logging gracefully if the terminal does not support the query or flags — and installs a panic hook that restores the terminal before printing the panic.
   - On `Drop` (normal exit or unwind): pops keyboard enhancement flags (if pushed), leaves alternate screen, shows cursor, disables raw mode.
   - Wraps each Ratatui frame draw in `BeginSynchronizedUpdate` / `EndSynchronizedUpdate` (`DECSET 2026`) for tear-free rendering in Ghostty and Kitty.

2. **Input Adapter (`crossterm` → `vix-core`):**
   - Handles only `KeyEventKind::Press` and `KeyEventKind::Repeat` (ignoring `Release` events so Kitty's `REPORT_EVENT_TYPES` doesn't double-fire `hjkl`).
   - Maps `crossterm::event::KeyEvent` into `vix_core::KeyEvent` cleanly, preserving exact modifiers (`SHIFT`, `CTRL`, `ALT`, `SUPER`).
   - Computes the exact inner text-viewport dimensions `(width, height)` from the terminal size (subtracting the pane border, status strip, command bar, and dynamic line-number gutter width) and dispatches `Command::SetViewportSize { width, height }` on startup, on `Event::Resize`, and whenever buffer `line_count` changes the gutter width (e.g., after `:e <path>`).

3. **Visual Layout & Aesthetic:**
   ```text
   ╭───────────────────────────────────────────────────────────╮
   │  1 │ fn main() {                                          │
   │  2 │     println!("hello, vix");                          │
   │  3 │ }                                                    │
   │  ~ │                                                      │
   ╰───────────────────────────────────────────────────────────╯
    NORMAL  src/main.rs [RO]                          2:5  67%
   :q█
   ```
   - **Active pane border:** Rounded border (`BorderType::Rounded`) colored by active mode:
     - `Normal`: cool cyan/slate accent *(our call)*
     - `Command`: amber/gold *(our call)*
     - *(Reserved in theme struct for future modes)* `Insert`: red *(user preference)*, `Visual`: blue *(user preference)*.
   - **Gutter:** Right-aligned 1-based line numbers dynamically sized to `max(2, digits(line_count))` plus a subtle separator; `~` in muted color for lines past EOF.
   - **Status strip (1 line):** High-contrast colorful pill for the active mode (` NORMAL `, ` COMMAND `), buffer display name (`path` or `[No Name]`), `[RO]` badge, and right-aligned 1-based `line:col` plus scroll/line indicator.
   - **Command / message bar (1 line):** In `Command` mode renders `:<input>` and positions the terminal cursor at the end of the input (steady bar cursor). In `Normal` mode renders any active error/info message (styled distinctly for errors) or stays blank, with the terminal cursor positioned at the active buffer cell (block cursor).
   - **Tiny terminal safeguard:** Never panics if the terminal is resized to very small dimensions (e.g., `< 10x5`).

### 5.4 `vix` — Binary Crate
- Accepts zero or one positional file path argument (`vix` or `vix <path>`), plus `--help` / `--version`.
- Loads `.vixrc` into `Config`, constructs `AppState` (loading `<path>` if provided), starts `vix-tui` event loop, and exits cleanly with status 0 on `:q`.

---

## 6. What's Left to the Builder

- Exact RGB/ANSI color hex values within the agreed mode palette (Normal cool cyan/slate, Command amber, future Insert red, future Visual blue).
- Internal file/module breakdown inside `crates/vix-core/src` and `crates/vix-tui/src`.
- Exact compatible crate versions (`ratatui` 0.30, `crossterm` 0.29, `ropey`, `serde`, `toml`, `unicode-segmentation`, `unicode-width`, etc.) and whether CLI parsing uses manual `std::env::args` or `clap`.
- Exact handling of `~` home expansion in `:e ~/foo` (nice-to-have, builder's call).
- Test suite structure: `vix-core` unit tests + `vix-tui` headless frame tests via Ratatui's `TestBackend`.
