# `vix` Milestone 7.2a Design Spec (`v0.2.2`) — Git Paired Workbench (Status Sidebar + Continuous Multi-File Diff + Staging & Commit)

## Intent & Why
Milestone 7.2a delivers `vix`'s Git review workbench built for the AI era: instead of LazyGit's cramped, noisy split, `vix` provides a Zed-inspired **Paired Workbench** using the real `git` CLI under the hood (zero `libgit2` C dependencies, full support for `.gitconfig`, SSH keys, GPG signing, hooks, and worktrees):
- A unified 30-column docked left sidebar switching cleanly between **Files** (`<leader>e`) and **Git** (`<leader>g`) — never stacking two sidebars.
- A full-width **Continuous Multi-File Diff** view right beside the Git sidebar with Vim/vix-native navigation muscle memory (`j`/`k` with counts, `gg`/`G`, `Ctrl+d`/`Ctrl+u`, `Ctrl+f`/`Ctrl+b`, `zz`/`zt`/`zb`, `H`/`M`/`L`, `h`/`l`/`0`/`$`), diff jumps (`]h`/`[h`, `]f`/`[f`), dual old/new line-number gutters, single-hunk & file staging/unstaging/discarding, floating **Commit Message** & **Discard Confirm** popups, and `Enter` jumping directly to that exact `file:line` in the editor.
- Built on a structured `GitState` (`GitDiffFile`, `GitHunk`, `DiffDisplayRow` carrying exact `(file_path, hunk_idx, old_line, new_line, staged)` metadata) so **M7.2b (`v0.2.3`)** can drop inline AI review comment bubbles right beneath any `DiffDisplayRow` with zero refactoring.

## Approaches Considered
1. **Approach A (Selected): Unified Left Dock (`SidebarKind::{Files, Git}`) + Structured `GitState` + `Mode::GitSidebar` & `Mode::GitDiff`**
   - Generalizes the docked left slot outside `SplitNode` (`None`, `Files`, or `Git`).
   - `vix-core` parses `git status --porcelain=v1`, `git diff`, and `git diff --cached` into structured `GitState` rows.
   - `vix-tui` renders the Git sidebar + full-width Continuous Diff + floating Commit/Discard popups while leaving the user's editor splits (`SplitNode`) completely untouched underneath.
2. **Approach B (Rejected): Raw Text `[Git Diff]` Virtual `Buffer` inside `SplitNode`**
   - Loses dual old/new line numbers, requires fragile re-parsing to stage a single hunk, pollutes `:ls`/`:bn`, and makes M7.2b's inline AI comment bubbles awkward.

## Core UX & Keybindings
- **Entry & Exit:**
  - `<leader>g` (Normal/Explorer/Git) or `:Git` / `:G` opens the Paired Workbench: left dock shows `Git (branch)` and main workspace renders the Continuous Diff (focusing `Mode::GitDiff` if there are diff rows, else `Mode::GitSidebar`).
  - Pressing `q` (in `Mode::GitSidebar` or `Mode::GitDiff`) or `<leader>g` while in Git closes the Git workbench and restores the untouched editor splits in `Mode::Normal`.
  - `<leader>e` switches the left dock cleanly from Git to Files (`Mode::Explorer`) and restores the editor view.
  - `Ctrl+h` from `Mode::GitDiff` hops left to `Mode::GitSidebar`; `Ctrl+l` from `Mode::GitSidebar` hops right to `Mode::GitDiff`.
- **Git Sidebar (`Mode::GitSidebar`):**
  - Grouped into `Staged (N)`, `Changes (N)`, and `Untracked (N)` with file icons (`icons.rs`) and colored status codes (`M`, `A`, `D`, `R`, `?`).
  - `j`/`k`/`Down`/`Up` (with counts), `gg`/`G`, `Ctrl+d`/`Ctrl+u`: navigate entries; moving selection syncs/scrolls the Continuous Diff pane to that file's section!
  - `s`: stage selected file (`git add -- <path>`).
  - `u`: unstage selected file (`git restore --staged -- <path>`, falling back to `git reset HEAD -- <path>` on repos with no commits yet).
  - `S`: stage all (`git add -A`).
  - `U`: unstage all (`git reset`).
  - `x`: discard unstaged changes for selected file (opens floating red Confirm Discard popup `y/N`; for untracked files removes file with confirmation).
  - `c`: open floating Commit Message popup (`PromptState` input; `Enter` runs `git commit -m <msg>`).
  - `Enter` / `o`: close Git diff overlay and open the selected file in the active editor pane (`Mode::Normal`).
  - `R`: refresh git status & diffs from disk.
- **Continuous Diff View (`Mode::GitDiff` — Vim/vix-native feel):**
  - Displays all changed files continuously in one full-width buffer: Staged sections (`[Staged]`) and Unstaged sections (`[Unstaged]`), plus untracked files shown as added-line previews!
  - Every file starts with a clear banner (`━━ path (+A -D) [Staged|Unstaged|Untracked] ━━`), followed by hunk headers (`@@ -old +new @@ context`) and dual-gutter lines (` old  new │ + / - /   content`).
  - **Vim motions:** `j`/`k`/`Down`/`Up` (with counts), `gg`/`G`, `Ctrl+d`/`Ctrl+u`, `Ctrl+f`/`Ctrl+b`, `H`/`M`/`L`, `zz`/`zt`/`zb`, `h`/`l`/`Left`/`Right`/`0`/`$` horizontal panning, `y` yank current diff line text into unnamed register.
  - **Diff jumps:** `]h` / `]c` next hunk, `[h` / `[c` previous hunk, `]f` next file banner, `[f` previous file banner.
  - **Git actions:**
    - `s`: stage current hunk via `git apply --cached --unidiff-zero -` (or `git add -- <path>` for untracked/whole-file sections).
    - `u`: unstage current hunk via `git apply --cached --reverse --unidiff-zero -` (when cursor is inside a `[Staged]` hunk).
    - `S`: stage all (`git add -A`).
    - `U`: unstage all (`git reset`).
    - `x`: discard current unstaged hunk via `git apply --reverse --unidiff-zero -` (with floating red Confirm Discard popup `y/N`).
    - `c`: open floating Commit Message popup.
    - `Enter`: jump directly into the real editable file at the current row's `new_line` (or `old_line` / line 1) in `Mode::Normal`!
    - `R`: refresh from git.

## Global Constraints
- `vix-core` remains 100% free of TUI dependencies (`ratatui`, `crossterm`) and free of `println!`/`eprintln!`/`dbg!` outside tests.
- Zero new Cargo dependencies added across the workspace (uses system `git` via `std::process::Command`).
- Every new `Command` variant is `serde::Serialize + Deserialize` and round-trip tested.
- Non-git directories fail gracefully with an Info/Error status message (`"Not inside a git repository"`) — never panicking.
- Both default (`syntax`) AND per-crate `--no-default-features` builds MUST compile and pass `cargo clippy --all-targets --offline --locked -- -D warnings` and `cargo test --offline --locked`.
- Workspace version bumped to `0.2.2` (`Cargo.toml` + `Cargo.lock`), tagged `v0.2.2` upon merge to `main`.
