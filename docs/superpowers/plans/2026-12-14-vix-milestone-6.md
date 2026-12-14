# Milestone 6 — Opt-In Tree-sitter Syntax Highlighting, `log_path` Config & Prebuilt Releases Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:subagent-driven-development` to implement this plan task-by-task.

**Goal:** Add lazy, viewport-only Tree-sitter syntax highlighting for Rust, TypeScript/TSX, JavaScript/JSX, Go, JSON, and Markdown (`syntax` Cargo feature, default ON at runtime with `:syntax on|off|toggle` and `--no-default-features` zero-C-grammar build), add `log_path` to `~/.vixrc`, and ship GitHub Actions prebuilt releases + `install.sh`.

**Spec:** `docs/superpowers/specs/2026-12-14-vix-milestone-6-design.md`

---

## Global Constraints

- `crates/vix-core` MUST have zero dependency on `ratatui` or `crossterm`.
- No `println!`, `eprintln!`, or `dbg!` anywhere in `vix-core` or `vix-tui` (including tests).
- Always run Cargo with `PATH="/home/user/.cargo/bin:$PATH"` and `--offline` (Tree-sitter crates are pre-fetched into `~/.cargo/registry` before Task 1).
- **Dual-build gate:** Every task MUST leave BOTH default features (`syntax`) AND `--no-default-features` 100% clean:
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets --offline -- -D warnings`
  - `cargo clippy --workspace --all-targets --no-default-features --offline -- -D warnings`
  - `cargo test --workspace --offline`
  - `cargo test --workspace --no-default-features --offline`
- Do NOT leave stray helper scripts (`*.py`, `*.sh`, `*.patch`, `scratch/`) in the repository.

---

### Task 1: `Config` (`syntax`, `log_path`), `SyntaxKind`/`StyledSegment`, `Buffer` Version/Byte Helpers, & `:syntax` Ex Command

**Files:**
- Modify: `crates/vix-core/src/config.rs`
- Modify: `crates/vix-core/src/highlight.rs`
- Modify: `crates/vix-core/src/buffer.rs`
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/lib.rs`
- Modify: `crates/vix-core/src/app.rs` (minimal exhaustive arms + `StyledSegment { syntax: None }` updates so workspace compiles cleanly)
- Modify: `crates/vix/src/main.rs` (add `config.log_path` fallback after `--log` and `VIX_LOG`)

**Interfaces:**
- Produces:
  - `Config.syntax: bool` (default `true`), `Config.log_path: Option<PathBuf>` (default `None`, expands `~`, empty string -> `None`)
  - `highlight::SyntaxKind`, `StyledSegment.syntax: Option<SyntaxKind>`
  - `Buffer::version(&self) -> u64` (incremented on every `apply_edit`), `Buffer::chunk_at_byte(&self, byte_idx: usize) -> &[u8]`, `Buffer::line_byte_range(&self, line_idx: usize) -> (usize, usize)`, `Buffer::byte_slice(&self, start_byte: usize, end_byte: usize) -> Cow<'_, str>`
  - `ExCommand::SetSyntax(Option<bool>)` (`:syntax on|off|toggle`, `:syntax!`, `:set syntax|nosyntax|syntax!`), `Command::SetSyntax(Option<bool>)` (in `command_serde_round_trip`)
  - CLI precedence: `--log` > `VIX_LOG` > `config.log_path`

- [ ] **Step 1: Write failing unit tests in `config.rs`, `buffer.rs`, and `command.rs`**
- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement Task 1 cleanly**
- [ ] **Step 4: Verify dual-build fmt, clippy, and tests (`default` + `--no-default-features`)**
- [ ] **Step 5: Commit** (`feat(vix-core,vix): add syntax/log_path config, SyntaxKind, Buffer byte/version helpers, and :syntax parser`)

---

### Task 2: Lazy Viewport-Only Tree-sitter Syntax Engine (`crates/vix-core/src/syntax.rs`)

**Files:**
- Create: `crates/vix-core/src/syntax.rs`
- Modify: `crates/vix-core/src/lib.rs` (`pub mod syntax;` + re-exports `LanguageId`, `SyntaxState`)

**Interfaces:**
- Produces:
  - `LanguageId::{Rust, TypeScript, Tsx, JavaScript, Go, Json, Markdown}` + `LanguageId::from_path(&Path) -> Option<Self>`
  - `SyntaxState` (`new(lang: LanguageId)`, `language(&self) -> LanguageId`, `ensure_parsed(&mut self, buffer: &Buffer)`, `line_syntax_cols(&self, buffer: &Buffer, line_idx: usize) -> Vec<Option<SyntaxKind>>`)
  - Under `#[cfg(feature = "syntax")]`: lazy `OnceLock<CompiledLanguage>` per grammar (Rust, TS, TSX, JS, Go, JSON, Markdown), zero-clone `Rope` chunk parsing & `TextProvider`, viewport-only `QueryCursor::set_byte_range`, safe byte->grapheme column mapping (Unicode/CJK/emoji/tabs).
  - Under `#[cfg(not(feature = "syntax"))]`: zero-cost no-op stub.

- [ ] **Step 1: Write comprehensive failing unit tests in `crates/vix-core/src/syntax.rs`**
  - Extension detection for `.rs`, `.ts`, `.tsx`, `.js`, `.jsx`, `.go`, `.json`, `.md`, `.markdown`, and unknown `.txt` -> `None`.
  - Under `#[cfg(feature = "syntax")]`: verify real `SyntaxKind` tokens for ALL 6 language families:
    - Rust (`fn main() { let s = "hi"; // comment\n }`) -> `Keyword`, `Function`, `String`, `Comment`
    - TypeScript & TSX (`const x: number = 42; const el = <div />;`) -> `Keyword`, `Type`, `Number`
    - JavaScript (`function greet() { return "hello"; }`) -> `Keyword`, `Function`, `String`
    - Go (`package main\nfunc main() { x := 10 }`) -> `Keyword`, `Function`, `Number`
    - JSON (`{"key": "val", "num": 123, "ok": true}`) -> `Property`/`String`, `Number`, `Constant`
    - Markdown (`# Title\nSome \`code\` and [link](https://example.com)`) -> `Heading` (and/or `Code`/`Link` per grammar query)
  - Unicode safety: multi-byte CJK/emoji (`"let s = \"界🚀\"; // テスト"`) maps byte spans accurately to grapheme columns without panicking!
  - Incremental version cache: `ensure_parsed` skips re-parse when `buffer.version()` is unchanged and updates highlights immediately after `buffer.apply_edit`!
- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement `crates/vix-core/src/syntax.rs` and exports in `lib.rs`**
- [ ] **Step 4: Verify dual-build fmt, clippy, and tests (`default` + `--no-default-features`)**
- [ ] **Step 5: Commit** (`feat(vix-core): add lazy viewport-only Tree-sitter syntax engine for Rust, TS/JS, Go, JSON, Markdown`)

---

### Task 3: Wire `SyntaxState` & Layered Highlighting into `Workspace` & `AppState` (`workspace.rs`, `app.rs`, `help.rs`)

**Files:**
- Modify: `crates/vix-core/src/workspace.rs` (add `syntax: Option<SyntaxState>` to `Document`)
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/help.rs` (add `*syntax*` help topic & update `*config*`)

**Interfaces:**
- Consumes: Task 1 (`Config.syntax`, `SyntaxKind`, `Command::SetSyntax`, `ExCommand::SetSyntax`) & Task 2 (`LanguageId`, `SyntaxState`)
- Produces:
  - `AppState.syntax_enabled: bool` (from `config.syntax`)
  - Active doc slot & `Document` store `syntax: Option<SyntaxState>` (swapped cleanly with `other_docs`, reset when `:e` replaces scratch buffer or `:e!` reloads, shared live across split panes viewing the same document!)
  - `AppState::ensure_syntax_ready(&mut self)` (lazily initializes & parses active doc + any visible inactive panes' docs when `syntax_enabled` is true)
  - `render_styled_line` & `render_pane_styled_line` composing `syntax: Option<SyntaxKind>` + `highlight: Option<HighlightKind>` cleanly across active & inactive splits!
  - `Command::SetSyntax(Option<bool>)` toggling `syntax_enabled` (and gracefully reporting not-compiled-in under `--no-default-features`).

- [ ] **Step 1: Write failing unit tests in `crates/vix-core/src/app.rs`**
  - Opening a `.rs` buffer with `syntax = true` + `ensure_syntax_ready()` produces `StyledSegment`s with `syntax: Some(SyntaxKind::Keyword)` etc.; `:syntax off` clears syntax segments to `None`; `:syntax on` restores them!
  - Composed styling: Visual selection AND Search highlights over Rust keywords preserve `syntax: Some(SyntaxKind::Keyword)` alongside `highlight: Some(HighlightKind::Selection | SearchMatch)`!
  - Multi-pane shared doc: editing in split 2 + `ensure_syntax_ready()` updates syntax segments in split 1 via `render_pane_styled_line`!
  - Switching buffers via `:bn`/`:bp` swaps `syntax` state cleanly without leaking languages between `.rs` and `.json` buffers!
- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement Task 3 cleanly**
- [ ] **Step 4: Verify dual-build fmt, clippy, and tests (`default` + `--no-default-features`)**
- [ ] **Step 5: Commit** (`feat(vix-core): wire lazy Tree-sitter syntax state and layered highlighting into AppState`)

---

### Task 4: Syntax Theme Palette & Rendering (`vix-tui`) + Release Workflow, `install.sh`, `vixrc.example` & Docs

**Files:**
- Modify: `crates/vix-tui/src/theme.rs`
- Modify: `crates/vix-tui/src/render.rs`
- Modify: `crates/vix-tui/src/lib.rs` (call `state.ensure_syntax_ready()` before `draw_sync`)
- Create: `.github/workflows/release.yml`
- Create: `install.sh` (executable `chmod +x`)
- Create: `vixrc.example`
- Modify: `crates/vix/src/main.rs` (mention `:syntax` & `log_path` in `--help`)
- Modify: `man/vix.1`
- Modify: `README.md`

**Interfaces:**
- Produces:
  - `Theme::syntax_style(&self, kind: SyntaxKind) -> Style` & `Theme::segment_style(&self, syntax: Option<SyntaxKind>, highlight: Option<HighlightKind>) -> Style`
  - `render.rs` styling every `StyledSegment` via `theme.segment_style(seg.syntax, seg.highlight)` + `TestBackend` tests verifying Rust syntax foreground colors AND composed Visual selection / Search highlight styling!
  - `.github/workflows/release.yml` (4-target matrix + SHA256SUMS + GitHub Release on `v*` tags)
  - `install.sh` (POSIX `sh` macOS/Linux installer with SHA-256 verification & non-sudo man-page install; syntax-checked via `sh -n install.sh`)
  - `vixrc.example` (commented-out config template covering `leader`, `relative_number`, `syntax`, `log_path`)
  - Updated `README.md`, `man/vix.1`, and `vix --help`!

- [ ] **Step 1: Write failing `TestBackend` render tests in `crates/vix-tui/src/render.rs`**
- [ ] **Step 2: Run tests to verify RED**
- [ ] **Step 3: Implement `theme.rs`, `render.rs`, `lib.rs`, `release.yml`, `install.sh`, `vixrc.example`, and docs**
- [ ] **Step 4: Run full dual-build verification:**
  ```bash
  sh -n install.sh
  PATH="/home/user/.cargo/bin:$PATH" cargo fmt --all -- --check
  PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --offline -- -D warnings
  PATH="/home/user/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --no-default-features --offline -- -D warnings
  PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --offline
  PATH="/home/user/.cargo/bin:$PATH" cargo test --workspace --no-default-features --offline
  PATH="/home/user/.cargo/bin:$PATH" cargo build --release --offline
  PATH="/home/user/.cargo/bin:$PATH" cargo build --release --no-default-features --offline
  ```
- [ ] **Step 5: Commit** (`feat(vix-tui,release): add syntax theme rendering, GitHub release workflow, install.sh, and vixrc.example`)
