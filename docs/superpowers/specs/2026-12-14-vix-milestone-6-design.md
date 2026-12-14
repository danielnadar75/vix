# `vix` Milestone 6 Design Spec — Opt-In Tree-sitter Syntax Highlighting, `log_path` Config & Prebuilt Releases

**Date:** 2026-12-14
**Goal:** Deliver fast, lazy, viewport-only Tree-sitter syntax highlighting for **Rust, TypeScript/TSX, JavaScript/JSX, Go, JSON, and Markdown** (Option A: enabled by default at runtime with `:syntax on|off|toggle`, `~/.vixrc` `syntax = false`, and `--no-default-features` zero-C-grammar pure-Rust build), add `log_path` to `~/.vixrc` + `vixrc.example`, and ship GitHub Actions prebuilt releases + `install.sh` (`curl | sh`).

---

## 1. Two-Level Opt-In Architecture

### Compile-Time (`syntax` Cargo feature)
- Root `Cargo.toml` defines workspace dependencies: `tree-sitter`, `tree-sitter-rust`, `tree-sitter-typescript`, `tree-sitter-javascript`, `tree-sitter-go`, `tree-sitter-json`, `tree-sitter-md`.
- `crates/vix-core/Cargo.toml`: `default = ["syntax"]`, `syntax = ["dep:tree-sitter", ...]`.
- `crates/vix-tui/Cargo.toml`: `default = ["syntax"]`, `syntax = ["vix-core/syntax"]`.
- `crates/vix/Cargo.toml`: `default = ["syntax"]`, `syntax = ["vix-core/syntax", "vix-tui/syntax"]`.
- Both `cargo test --workspace --offline` AND `cargo test --workspace --no-default-features --offline` MUST compile with zero warnings and pass 100%.

### Runtime (`~/.vixrc` + `:syntax` / `:set syntax`)
- `Config` (`crates/vix-core/src/config.rs`):
  - `pub leader: char` (default `' '`)
  - `pub relative_number: bool` (default `false`)
  - `pub syntax: bool` (default `true`)
  - `pub log_path: Option<PathBuf>` (default `None`; empty string `""` treated as `None`; `~` expanded via `expand_tilde`)
- Log path precedence in `crates/vix/src/main.rs`:
  1. `--log <PATH>` / `--log=<PATH>` CLI flag
  2. `VIX_LOG` env var (non-empty)
  3. `config.log_path` from `~/.vixrc` (non-empty)
- Ex commands (`crates/vix-core/src/command.rs`):
  - `:syntax on`, `:set syntax` -> `ExCommand::SetSyntax(Some(true))`
  - `:syntax off`, `:set nosyntax` -> `ExCommand::SetSyntax(Some(false))`
  - `:syntax toggle`, `:syntax!`, `:set syntax!` -> `ExCommand::SetSyntax(None)`
  - `Command::SetSyntax(Option<bool>)` (`serde`-serializable, covered in `command_serde_round_trip`).
- Provide commented-out `vixrc.example` at repo root.

---

## 2. Layered `SyntaxKind` & `StyledSegment` (`crates/vix-core/src/highlight.rs`)

- Add terminal-agnostic `SyntaxKind`:
  `Keyword`, `Type`, `Function`, `String`, `Number`, `Comment`, `Operator`, `Property`, `Constant`, `Punctuation`, `Heading`, `Code`, `Link`.
- Extend `StyledSegment`:
  ```rust
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub struct StyledSegment {
      pub text: String,
      pub highlight: Option<HighlightKind>,
      pub syntax: Option<SyntaxKind>,
  }
  ```
- Exists unconditionally (under `--no-default-features`, `syntax` is always `None`), avoiding `#[cfg]` noise across `vix-tui`.

---

## 3. Lazy, Viewport-Only Tree-sitter Engine (`crates/vix-core/src/syntax.rs`)

- `LanguageId::{Rust, TypeScript, Tsx, JavaScript, Go, Json, Markdown}` detected from file extension (`LanguageId::from_path`):
  - `.rs` -> `Rust`
  - `.ts`, `.mts`, `.cts` -> `TypeScript`
  - `.tsx` -> `Tsx`
  - `.js`, `.jsx`, `.mjs`, `.cjs` -> `JavaScript`
  - `.go` -> `Go`
  - `.json` -> `Json`
  - `.md`, `.markdown` -> `Markdown`
- `Buffer` (`crates/vix-core/src/buffer.rs`):
  - Add monotonic `version: u64` incremented on every `apply_edit`.
  - Add read-only helpers `pub fn version(&self) -> u64`, `pub fn chunk_at_byte(&self, byte_idx: usize) -> &[u8]`, `pub fn line_byte_range(&self, line_idx: usize) -> (usize, usize)`, and `pub fn byte_slice_chunks(&self, start_byte: usize, end_byte: usize)` (or `rope()` slice helper) so Tree-sitter parses and queries directly off `ropey::Rope` with zero full-file `String` clones!
- `SyntaxState` (per `Document`, plus active doc slot in `AppState`):
  - Under `#[cfg(feature = "syntax")]`:
    - Per-language `OnceLock<CompiledLanguage>` holding `Language`, compiled `Query`, and pre-mapped `Vec<Option<SyntaxKind>>` capture table (zero per-frame string matching, zero runtime cost for unused languages!).
    - Caches `Option<tree_sitter::Tree>` and `parsed_version: u64`.
    - `ensure_parsed(&mut self, buffer: &Buffer)`: no-op if `tree.is_some() && parsed_version == buffer.version()`; otherwise parses directly from `buffer.chunk_at_byte` and records `parsed_version = buffer.version()`.
    - `line_syntax_cols(&self, buffer: &Buffer, line_idx: usize) -> Vec<Option<SyntaxKind>>` (indexed by grapheme column `0..line_grapheme_count`): runs `QueryCursor::set_byte_range(line_start_byte..line_end_byte)` ONLY on `line_idx` (viewport-only!), converts byte offsets within the line safely to grapheme columns (Unicode/CJK/emoji/tab safe!), and returns per-grapheme `Option<SyntaxKind>`!
  - Under `#[cfg(not(feature = "syntax"))]`:
    - Zero-overhead no-op stub returning empty spans.
- `AppState` (`crates/vix-core/src/app.rs`):
  - `pub syntax_enabled: bool` (initialized from `config.syntax`).
  - `pub fn ensure_syntax_ready(&mut self)`: when `syntax_enabled` is true, ensures the active document AND every visible pane's document has its `SyntaxState` initialized (if path matches `LanguageId`) and parsed up to `buffer.version()`. Called in `vix-tui` right before rendering (and in tests), so `render(&AppState)` remains pure `&self` and never blocks on off-screen documents!
  - `render_styled_line` & `render_pane_styled_line`: layer `syntax` foreground with `highlight` background per grapheme, coalescing consecutive graphemes with identical `(highlight, syntax)`.
  - `:syntax on|off|toggle`: updates `self.syntax_enabled` (under `--no-default-features`, `:syntax on` reports a clean info/error message `"Syntax highlighting not compiled in (built without syntax feature)"`).

---

## 4. Modern Syntax Palette in `vix-tui` (`theme.rs`, `render.rs`, `lib.rs`)

- `Theme::syntax_style(&self, kind: SyntaxKind) -> Style`: harmonious dark-terminal palette (soft purple keywords, sky-blue functions, amber types, sage green strings, peach numbers/constants, muted italic comments, cyan operators/properties, bold accent Markdown headings, teal code, underlined blue links).
- `Theme::segment_style(&self, syntax: Option<SyntaxKind>, highlight: Option<HighlightKind>) -> Style`:
  - Applies syntax foreground, then overlays `Selection` / `SearchMatch` background while preserving syntax foreground; for `SearchCurrent`, uses high-contrast black-on-gold so the active search match always stands out.
- `vix-tui/src/lib.rs`: calls `state.ensure_syntax_ready()` right before `draw_sync` (included in render/frame timing so `:perf` verifies syntax performance live!).

---

## 5. Automated Prebuilt Releases & `curl | sh` Installer

- **`.github/workflows/release.yml`:** triggered on `v*` tags; builds `aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`; bundles `vix`, `man/vix.1`, `vixrc.example`, `README.md` into `vix-<tag>-<target>.tar.gz` + `SHA256SUMS.txt`; publishes GitHub Release via `softprops/action-gh-release@v2`.
- **`install.sh`:** POSIX `sh` installer supporting macOS (Apple Silicon & Intel) and Linux (x86_64 & arm64), verifying SHA-256 checksums, installing `vix` into `~/.local/bin` (override via `VIX_INSTALL_DIR`) and `man/vix.1` into `~/.local/share/man/man1/` without requiring `sudo`.
- **`vixrc.example` + updated `README.md`, `man/vix.1`, `help.rs`:** document `curl | sh` install, `cargo install --no-default-features`, `~/.vixrc` (`syntax`, `log_path`), and `:syntax on|off|toggle`.
