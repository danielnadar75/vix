# AGENTS.md — Repository Rules for `vix` (`Vi eXpress`)

`vix` is a fast, scratch-built Rust TUI Vim-native editor for the AI era targeting macOS and Linux (Ghostty/Kitty).

## Workspace Architecture & Strict Boundaries
- **`crates/vix-core`**: Pure editor, buffer (`ropey`), Vim grammar, Git workbench, Tree-sitter syntax, OSC interceptor, and headless PTY/VT (`alacritty_terminal` + `portable-pty`) engine.
  - **MUST have ZERO TUI dependencies** (never add `ratatui` or `crossterm` to `crates/vix-core/Cargo.toml`).
  - **MUST have ZERO `println!`, `eprintln!`, or `dbg!`** in non-test code (`#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]`).
  - All editor actions flow through `serde`-serializable `Command` variants on `AppState::dispatch`.
  - Keep `--no-default-features` compiling and passing with **zero `tree-sitter` dependencies** (`cargo tree -p vix --no-default-features` must never contain `tree-sitter`).
- **`crates/vix-tui`**: Stateless `ratatui` renderer, `crossterm` input/CSI-u mapping, themes, icons, and hybrid PTY/terminal event loop.
  - **MUST never panic** on narrow/tiny terminals (`width == 0`, `height <= 2`) or multi-byte/wide Unicode (CJK, ZWJ emoji, combining diacritics).
  - Keep `render.rs` layout areas 100% synchronized with `terminal.rs::sync_viewport`.
- **`crates/vix`**: Thin CLI entrypoint, `vix --update` self-updater, and `vix review` CLI for human–agent code review.

## Code Quality & Safety Invariants
- Never add `#![allow(clippy::...)]` to silence lints; fix the code cleanly.
- Maintain exact byte-for-byte undo/redo round-trips and cursor bounds (`cursor.line < buffer.line_count()`, `cursor.col <= max_col_for_mode`).
- Never mutate the user's real `~/.vixrc` or host git config in tests — always use isolated temporary directories.
- PTY child processes must be cleanly killed and reaped on close/`Drop` so no orphan shells linger.

## Git & Commit Style
- Use descriptive **Conventional Commits** (`feat(vix-core): ...`, `fix(vix-tui): ...`, `perf(git): ...`, `chore(ci): ...`, `docs: ...`).
- Keep PRs small and single-purpose (one feature or fix per PR) so history stays clean, searchable, and debuggable.
- Always rebase PR branches onto `origin/main` (`git rebase origin/main`) rather than creating merge commits, so linear history and Rebase & Merge stay unlocked.
- Never push directly to `main`; always open a PR and ensure CI passes before merging.

## Required Verification Commands
```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo test -p vix-core --no-default-features --locked
cargo test -p vix-tui --no-default-features --locked
cargo test -p vix --no-default-features --locked
```
