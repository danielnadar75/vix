# `vix` Milestone 6.1 Design Spec (`v0.1.1`)

## Overview
Milestone 6.1 addresses all Round-1 user feedback from `.dan/bugs` and adds YAML & TOML Tree-sitter grammars before releasing `v0.1.1`:
1. **Soft line wrapping (Vim-native, default ON):** `wrap = true` in `~/.vixrc`, `:set wrap` / `:set nowrap` / `:set wrap!`, blank continuation gutter rows, display-width-aware wrapping across tabs and wide Unicode graphemes, independent per-pane wrapping widths, accurate screen cursor positioning, and `gj` / `gk` visual-line navigation.
2. **Built-in color themes:** Zero-dependency palettes (`default`, `catppuccin-mocha`, `catppuccin-latte`, `tokyo-night`, `gruvbox`) configurable via `theme = "catppuccin-mocha"` in `~/.vixrc` and switched live via `:colorscheme <name>` / `:colo <name>`.
3. **YAML & TOML Tree-sitter grammars:** Optional under the existing `syntax` Cargo feature (`default = ["syntax"]`), lazy-loaded via `OnceLock` for `.yml`/`.yaml` and `.toml` (plus `Cargo.lock`? No, extension-based `.toml` & `.yml`/`.yaml`), while preserving a 100% pure-Rust `--no-default-features` build with zero `tree-sitter` deps.
4. **Visual-mode system clipboard paste:** `Command::PasteText` in `Mode::Visual`, `Mode::VisualLine`, and `Mode::VisualBlock` deletes the active visual selection and inserts the pasted text in a single atomic undoable transaction, then exits back to `Mode::Normal` (respecting read-only buffers with `E21`).
5. **Live config reload:** `:source [path]` / `:so [path]` / `:reload` re-reads `~/.vixrc` (or the given path) and live-applies `leader`, `relative_number`, `syntax`, `wrap`, and `theme` without restarting `vix`.
6. **Release workflow & `install.sh` hardening:** Resolve latest release via `https://github.com/danielnadar75/vix/releases/latest` HTTP redirect (avoiding GitHub REST API 60 req/hr rate limits) with clear errors, add `workflow_dispatch` to `.github/workflows/release.yml`, and always push `main` before pushing tag `v0.1.1`.

## Global Constraints
- `vix-core` MUST remain 100% free of TUI dependencies (`ratatui`, `crossterm`) and free of `println!`/`eprintln!`/`dbg!`.
- Every state mutation flows through `serde`-serializable `Command` variants on `AppState::dispatch`.
- All new features MUST pass both default (`syntax` enabled) AND per-crate `--no-default-features` (`vix-core`, `vix-tui`, `vix`) builds, clippy (`-D warnings`), and tests offline (`--offline`).
- `Cursor.col` remains a grapheme index (never raw byte or char offset).
- Built-in theme names are case-insensitive lowercase canonical IDs: `"default"`, `"catppuccin-mocha"`, `"catppuccin-latte"`, `"tokyo-night"`, `"gruvbox"`.
- `Config::default()` sets `wrap = true` and `theme = "default"`.
- Soft wrap NEVER splits inside a grapheme cluster and NEVER infinite-loops when a single tab or wide glyph exceeds `viewport.width` (min width clamped to `1`).
- In wrap mode (`wrap == true`), wrapped continuation rows display a blank gutter (`" {:>w$} │ "` with spaces instead of a line number) so line numbers are never duplicated.
- `vix-tui` resolves `Theme::by_name(&state.theme_name).unwrap_or_default()` dynamically on render so `:colorscheme` and `:source` take effect immediately on the next frame.
