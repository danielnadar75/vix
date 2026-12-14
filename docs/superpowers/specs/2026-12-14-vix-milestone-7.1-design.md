# `vix` Milestone 7.1 Design Spec (`v0.2.0`) — Built-In File Explorer & `vix --update`

## Intent & Why
Milestone 7 begins `vix`'s IDE panels without losing its core promise: fast, zero-plugin-sprawl, Vim-native, and 100% drivable through `vix-core`'s `serde`-serializable `Command` bus for future human–AI parity.
Milestone 7.1 delivers two high-impact features together as **`v0.2.0`** (all M7.x releases will use `v0.2.x` bumps):
1. **Docked File Explorer Sidebar** (Approach 1): persistent collapsible left tree panel with zero LazyVim focus traps (`Ctrl+h`/`Ctrl+l` hopping), full file CRUD (`a`/`r`/`d`) rendered as floating `vix-tui` popup dialogs, and `vix <dir>` startup support.
2. **`vix --update [version]` Self-Updater**: zero-dependency CLI self-updater using the same hardened GitHub release redirect + SHA-256 verification pipeline as `install.sh`, so every future `v0.2.x` release is one command away.

## Approaches Considered
1. **Approach 1 (Selected): Dedicated Docked Slot + `Mode::Explorer` + Floating TUI Popups**
   - `AppState` owns a persistent `ExplorerState` outside `SplitNode`. `vix-tui` carves a fixed ~30-column left area out of `workspace` whenever `explorer.visible` is true.
   - Trade-off: Adds one explicit focus-handoff branch between the leftmost editor pane and the explorer, in exchange for rock-solid layout stability (`:vsp`, `:sp`, `:only` never crush or stretch the sidebar) and a clean `EXPLORER` mode pill/border.
2. **Approach 2 (Rejected): Explorer as a Special Leaf inside `SplitNode`**
   - Would reuse `SplitNode::neighbor`, but `:only` unexpectedly closes the sidebar and fractional `SplitNode` ratios make keeping a fixed-width sidebar across splits and terminal resizes messy.

## Goals & Non-Goals
### Goals
- **Toggle & Focus:**
  - `<leader>e` (Normal/Explorer mode) and `:Ex` / `:Explorer` toggle the sidebar:
    - If closed -> opens & focuses `Mode::Explorer`.
    - If open & unfocused -> focuses `Mode::Explorer`.
    - If open & focused -> closes sidebar and returns to `Mode::Normal` (preserving expanded folders & selection!).
  - `q` in `Mode::Explorer` (when no popup is active) also closes the sidebar and returns to `Mode::Normal`.
  - `Ctrl+h` from the leftmost editor pane (when no editor pane lies to its left and `explorer.visible` is true) hops smoothly into `Mode::Explorer`.
  - `Ctrl+l` (or `Esc` when no popup prompt is active) from `Mode::Explorer` hops smoothly back to the active editor pane (`Mode::Normal`) while keeping the sidebar open.
  - `vix <dir>` (single directory argument on CLI, e.g., `vix .`) opens an empty editor pane alongside the docked File Explorer rooted at `<dir>` and focused in `Mode::Explorer`.
- **Tree Navigation & Opening Files (`Mode::Explorer`):**
  - `j` / `k` / `Down` / `Up` (with counts) move selection; `gg` / `G` jump to top/bottom; `Ctrl+d` / `Ctrl+u` half-page scroll.
  - `Enter` / `l` / `Right`: expand collapsed directory, or open selected file in the active editor pane (reusing existing open `DocId` if already open, respecting unsaved changes cleanly, and focusing `Mode::Normal`).
  - `h` / `Left`: collapse expanded directory, or jump selection to parent directory if on a file or collapsed dir.
  - `v`: open selected file in a new vertical split (`:vsp` equivalent) and focus it.
  - `s`: open selected file in a new horizontal split (`:sp` equivalent) and focus it.
  - `.`: toggle showing hidden dotfiles (hidden by default; `.git` stays hidden when dotfiles are off, shown when on).
  - `R`: refresh tree from disk (preserving expanded directories that still exist).
  - Directories always sort before files, alphabetically (case-insensitive tie-broken case-sensitively).
- **File CRUD with Floating `vix-tui` Popup Modals:**
  - `a` (Add / Create): opens a centered floating popup (`New File or Directory` — trailing `/` creates a directory, otherwise creates an empty file and parent dirs if needed, then selects it in the tree!). Created relative to the selected directory if a directory is selected, or the selected file's parent directory.
  - `r` (Rename): opens a centered floating popup pre-filled with the selected entry's current name (`PromptState` with full mid-line cursor editing `Left`/`Right`/`Home`/`End`/`Backspace`/`Delete`). Renames on disk and updates any open `Buffer` path pointing to the old file!
  - `d` (Delete): opens a centered floating confirmation popup (`Delete '<name>'? (y/N)` — for directories notes recursive delete `(directory & contents)`). Pressing `y`/`Y` deletes the file or directory (`remove_file` / `remove_dir_all`), refreshes the tree, and reports status; any other key or `Esc` cancels cleanly.
  - Path traversal / invalid-name guard: reject empty names, `.`/`..`, and names escaping outside the intended parent cleanly with an Error status message (never panicking).
- **`vix --update [version]` (`crates/vix/src/update.rs`):**
  - Zero new Cargo dependencies (uses system `curl`, `tar`, and `sha256sum`/`shasum`).
  - Compile-time target detection (`aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`).
  - Resolves latest tag via `https://github.com/danielnadar75/vix/releases/latest` redirect (unless explicit `<version>` argument is provided, normalizing leading `v`).
  - Exits 0 with `"vix is already up to date (vX.Y.Z)"` if current binary already matches target tag.
  - Downloads `.tar.gz` + `SHA256SUMS.txt`, verifies SHA-256 strictly (fixed-string filename match), extracts `vix`, stages next to `std::env::current_exe()` for atomic same-filesystem `rename` replacement (plus updates `~/.local/share/man/man1/vix.1` if present), and prints `Updated vix vA.B.C -> vX.Y.Z (<path>)`.

### Non-Goals (Deferred to M7.2+)
- Git status badges/gutter signs inside the file tree (deferred to M7.2 Git Diff & Status Panel).
- Live OS filesystem watchers (`notify` crate / inotify / FSEvents) — manual `R` refresh + automatic refresh after `a`/`r`/`d` and `:w` keeps zero background threads and zero extra dependencies.
- Drag-and-drop / mouse clicks / resizable divider drag (keyboard-first).

## Global Constraints
- `vix-core` MUST remain 100% free of TUI dependencies (`ratatui`, `crossterm`) and free of `println!`/`eprintln!`/`dbg!` outside tests.
- All explorer actions flow through `serde`-serializable `Command` variants on `AppState::dispatch`.
- Zero new Cargo dependencies added across the entire workspace.
- Both default (`syntax`) AND per-crate `--no-default-features` builds MUST pass `cargo clippy --all-targets --offline --locked -- -D warnings` and `cargo test --offline --locked`.
- Sidebar width defaults to `30` cols (clamped to `area.width / 2` on narrow terminals, and gracefully hidden if `area.width < 20` so editor panes never collapse to 0 width). BOTH `vix-tui`'s `sync_viewport` and `render` MUST use the exact same explorer-aware workspace rect so soft-wrap widths and `SplitNode` rects stay in sync.
- Saving a file via `:w` automatically refreshes the explorer tree when visible.
- Workspace version bumped to `0.2.0` (`Cargo.toml` + `Cargo.lock`), tagged `v0.2.0` upon merge to `main`.

## Decisions Left to Builder
- Exact tree-indent glyphs (`▸ ` / `▾ ` for dirs, `  ` / `● ` for files) and popup dimensions (clamped safely on tiny terminals).
- Internal storage structure of `ExplorerState` (`HashSet<PathBuf>` for `expanded_dirs` + flat `Vec<ExplorerEntry>` visible list rebuilt on expand/collapse/refresh).
- Updating `crates/vix/src/main.rs` CLI parsing so `vix --update` / `vix --update v0.2.0` works cleanly alongside `--help`, `--version`, `--log`, and `vix <dir>`.
