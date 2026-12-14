# `vix` Milestone 7.2b Design Spec (`v0.2.3`) — AI-Era Inline Diff Review Comments & `vix review` CLI

## Intent & Why
Milestone 7.2b turns `vix`'s Continuous Multi-File Diff (`v0.2.2`) into an **AI-native code review loop**:
- While reviewing agent-authored changes inside `Mode::GitDiff`, the human adds line-anchored review comments directly beneath any diff line — rendered as crisp, tinted inline comment strips/bubbles inside the continuous diff.
- Comments persist in **`<git-dir>/vix-review.json`** (resolved via `git rev-parse --git-dir`, so it works in normal repos AND git worktrees, is automatically invisible to `git status`, and can never be accidentally committed).
- Any AI coding agent (Claude, Gemini, Codex, custom scripts) or human can inspect, add/reply, resolve, reopen, and clear comments via the **`vix review`** CLI (`vix review list --json`, `vix review resolve <id>`, etc.) — zero daemon required yet, ready to plug straight into M8's `vix-server` / MCP bridge!

## Data Model (`<git-dir>/vix-review.json`)
- JSON schema (`version: 1`):
  - `next_id: u64` (starts at `1`, monotonically increments)
  - `comments: Vec<ReviewComment>`:
    - `id: u64`
    - `file: String` (repo-relative forward-slash path)
    - `line: usize` (1-based line number)
    - `side: ReviewSide` (`"new"` | `"old"`)
    - `line_text: String` (exact trimmed diff line snippet at comment creation time, giving agents immediate code context even if line numbers shift)
    - `author: String` (`"human"` from TUI, `"agent"` or `--author` from CLI)
    - `body: String`
    - `resolved: bool`
    - `created_at: u64` (Unix epoch seconds)
- Atomic writes via sibling temp file + `fs::rename` so concurrent TUI & agent CLI access never corrupts the file.

## TUI UX (`Mode::GitDiff` & `Mode::GitSidebar`)
- **Inline Comment Strips (`DiffDisplayRowKind::Comment { comment_id }`):**
  - Anchored right beneath the matching diff line `(file, side, line)` (falling back to under the file's `FileHeader` if a comment's exact line is no longer in the current diff, so comments are never silently lost!).
  - Open comments show a warm accent left-bar strip (`▎ 💬 #1 [human] <body>` in nerd mode, `| #1 [human] <body>` in ascii mode); resolved comments show a dimmed green strip (`▎ ✓ #1 [resolved] <body>`).
  - Left `Git` sidebar shows open comment count badges on files with open comments, and the Continuous Diff header shows open comment count when `> 0`.
- **Keybindings in `Mode::GitDiff`:**
  - `m` (or `i`): if cursor is on a diff line or file header -> opens floating `" Add Review Comment (file:line) "` popup (`PromptState` with full mid-line editing & `PasteText`); if cursor is already on a `Comment` row -> opens `" Edit Review Comment #N "` pre-filled!
  - `t` (or `Space`): when cursor is on a `Comment` row -> toggles `resolved` / `open` and saves immediately.
  - `x` (when cursor is on a `Comment` row) or `D` -> opens floating red `" Delete Comment #N? (y/N) "` confirm popup.
  - `]m` / `[m`: jumps cursor to next / previous review comment row across the continuous diff.
  - `R`: reloads both `git` status/diffs AND `<git-dir>/vix-review.json` (so when an agent resolves a comment via `vix review resolve`, pressing `R` updates the TUI immediately!).

## `vix review` CLI (`crates/vix/src/review_cli.rs`)
- `vix review` / `vix review list [--json] [--all] [--file <path>]`
- `vix review add <file>:<line> <message...> [--side new|old] [--author <name>]`
- `vix review resolve <id>`
- `vix review reopen <id>`
- `vix review delete <id>`
- `vix review clear [--resolved]`
- `vix review path`
- `vix review --help`

## Global Constraints
- `vix-core` remains 100% free of TUI dependencies and `println!`/`eprintln!`/`dbg!` outside tests.
- Zero new crates added to `Cargo.lock` (`serde_json` is already in `Cargo.lock`, simply promoted from `[dev-dependencies]` to `[dependencies]` in `vix-core`).
- Every new `Command` variant is `serde::Serialize + Deserialize` and round-trip tested.
- Both default (`syntax`) AND per-crate `--no-default-features` builds MUST compile and pass `cargo clippy --all-targets --offline --locked -- -D warnings` and `cargo test --offline --locked`.
- Workspace version bumped to `0.2.3` (`Cargo.toml` + `Cargo.lock`), tagged `v0.2.3` upon merge to `main`.
