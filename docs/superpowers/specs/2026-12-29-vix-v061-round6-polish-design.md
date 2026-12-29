# Vix `v0.6.1` — Round-6 Daily-Driver Polish & Sidebar Power Tools Design

## 1. Intent & Why

Before refactoring `vix-core` into the `Workspace → Tab → Block → Page` engine (`v0.7.0`) and persistent local `vixd` session server (`v0.8.0`), `v0.6.1` resolves all seven non-deferred Round-6 daily-driver UX findings across two focused PRs so `vix` feels fast, predictable, and ergonomic in daily local use.

## 2. Goals, Non-Goals & Anti-Goals

### Goals
1. **PR 1 — Core UX & State Polish (`feat/v061-round6-core-polish`):**
   - **Stable Workspace Order in `<leader>w` (`WorkspacesSidebar`):** Keep workspaces in deterministic registration order (pinned group first, then unpinned, each preserving registration order) so switching workspaces never reshuffles sidebar rows under the user's muscle memory. Keep MRU ordering exclusively for `<leader>fw` (`PickerKind::Workspaces`), `]w`/`[w`, and the Welcome screen's recent list.
   - **`:bd` & Active Terminal Close Neighbor Selection:** Closing the active buffer (`:bd` / `:bd!` / active `KillTerminal`) activates the **next buffer in tabline order** (wrapping from the last buffer back to the first) rather than snapping to an arbitrary `HashMap` bucket / buffer #1.
   - **`zz` / `zt` / `zb` in Terminal Vi Copy Mode:** Align the terminal scrollback viewport (`display_offset`) so `vi_mode_cursor` sits at the center (`zz`), top (`zt`), or bottom (`zb`) row of the terminal pane (clamped cleanly within `0..=history_size`).
   - **Live Explorer Auto-Refresh on External / Terminal Filesystem Changes:** Detect files/directories created, renamed, or deleted by in-editor terminals, coding agents, or external shells while Explorer is visible, refreshing the tree automatically within 500ms without stealing selection or clobbering active Explorer modals.
   - **Dynamic `<leader>` `1`–`9` Tabline Jump Markers:** Keep the top tabline clean and unnumbered by default, and dynamically reveal bold `command_accent` `1`..`9` badges on tabs `1..=9` while `<leader>` (`PendingState::Leader`) is pending in `Mode::Normal`.
2. **PR 2 — Sidebar `/` Filter & Explorer Copy/Cut/Paste (`feat/v061-round6-sidebar-tools`):**
   - **`/` Live Filter Across Sidebars (`Explorer`, `Workspaces`, `Git`, `Inbox`):** Press `/` inside any focused sidebar to filter visible items live (`[EDIT]` typing -> `Enter` locks filter for `j`/`k`/`Enter` navigation; `Esc` clears/exits filter). In `Explorer`, active `/` filtering walks workspace files/directories recursively (respecting `show_hidden`) so nested files match even when parent directories were collapsed.
   - **Explorer File/Directory Copy (`y`), Cut (`x`), Paste (`p`) & Path Copy (`Y`):** Neovim `nvim-tree` / `neo-tree`-style file clipboard in `Mode::Explorer` with `[copy]` / `[cut]` inline badges, recursive directory copy (guarding against copying/moving a directory into itself), non-destructive collision naming (`foo copy.rs`, `foo copy 2.rs`) on copy, safe conflict rejection on cut/move, and open-buffer path updates when moving an open file.

### Non-Goals & Anti-Goals
- **Non-Goal (`v0.7.0` scope):** Per-pane / per-block tabs and workspace layout persistence JSON (scheduled directly on the `Workspace → Tab → Block → Page` schema in `v0.7.0` so no throwaway persistence format is introduced).
- **Anti-Goal:** Never spin at 60Hz polling filesystem metadata; Explorer directory-stamp checks MUST be throttled to `>= 500ms` and touch only `root` + expanded directories.
- **Anti-Goal:** Never overwrite an existing destination file silently during Explorer `p` paste.

## 3. Constraints

- `crates/vix-core` MUST have zero TUI dependencies (`ratatui`/`crossterm` forbidden) and zero `println!`, `eprintln!`, or `dbg!` in non-test code.
- `--no-default-features` MUST compile and pass tests across `vix-core`, `vix-tui`, and `vix` with zero `tree-sitter` dependencies.
- Zero `#![allow(clippy::...)]` attributes and zero `unsafe` blocks.
- Tests MUST never touch real `~/.vixrc`, real `~/.local/state/vix/workspaces.json`, or host git config — always use isolated temporary directories.
- `crates/vix-tui` MUST never panic on narrow/tiny terminals (`0x0`, `1x1`, `4x2`) or wide/ZWJ Unicode.
- Never mention third-party competitor product names anywhere in code, comments, docs, or commit messages.

## 4. Approaches Considered

1. **Explorer Auto-Refresh:**
   - *Option A (Chosen):* Zero-dependency throttled (`500ms`) directory-stamp fingerprint over `explorer.root` + `explorer.expanded` directories (hashing sorted child `(file_name, is_dir)` pairs + `modified()` metadata), polled in `AppState::poll_terminals_inner` / `poll_background` and via a `500ms` `crossterm::event::poll` fallback in `vix-tui` when `explorer.visible` is true and no live PTYs are running. Zero platform-specific `inotify`/`FSEvents` crate bloat, deterministic headless unit testing, and immune to 1-second `mtime` granularity on tmpfs/APFS/ext4.
   - *Option B:* Pull in external `notify` crate + background watcher threads per workspace. Rejected: adds heavy transitive OS watcher dependencies (`fsevent-sys`, `inotify`, `mio`) for watching a handful of expanded directories.
2. **Dynamic `<leader>` Jump Markers:**
   - *Option A (Chosen):* Expose `AppState::is_leader_pending(&self) -> bool` (`self.mode == Mode::Normal && self.key_mapper.is_leader_pending()`) and render `1`..`9` badges in `render_tabline` only while `is_leader_pending()` is true. Zero config clutter, zero permanent tab width tax, immediate visual feedback on `<Space>`.
   - *Option B:* Always render `1:`..`9:` prefixes on every tab. Rejected: reintroduces visual noise that M10a's clean design system intentionally removed.

## 5. Detailed Design

### 5.1 Stable Fixed Workspace Order (`PR 1`)
- `cap_records(records, open_order)` in `crates/vix-core/src/workspace_hub.rs`:
  - Identify unpinned cold records (`!rec.pinned && !open_order.contains(&rec.id)`). If their count exceeds `MAX_UNPINNED_RECORDS`, sort only a temporary list of `(index, last_opened_unix, name)` to find the excess oldest IDs and `records.retain(|r| !evicted_ids.contains(&r.id))`. Never reorder surviving `records`!
- `WorkspacesSidebarState::rebuild` in `crates/vix-core/src/workspaces_sidebar.rs`:
  - Partition/sort `locals` and each `worktrees_by_parent` vector solely by `b.pinned.cmp(&a.pinned)` (Rust's stable sort preserves exact `records` registration order within pinned and unpinned groups).

### 5.2 Adjacent `:bd` Buffer Selection (`PR 1`)
- Helper `AppState::next_doc_after_closing(&self, closing_id: DocId) -> Option<DocId>`:
  - Collect `visible_ids` from `self.visible_tabline_summaries()`; if `visible_ids.contains(&closing_id)` and `visible_ids.len() >= 2`, find `pos` of `closing_id`, remove `closing_id`, and return `Some(visible_ids[pos % visible_ids.len()])`.
  - Otherwise collect `all_ids` from `self.buffer_summaries()`; if `all_ids.len() >= 2`, find `pos` of `closing_id`, remove `closing_id`, and return `Some(all_ids[pos % all_ids.len()])`.
  - Used by both `Command::DeleteBuffer` (`:bd` / `:bd!`) and `Command::KillTerminal` when closing `self.active_doc`.

### 5.3 Terminal Copy Mode `zz` / `zt` / `zb` (`PR 1`)
- `TerminalSession::vi_align_viewport(&mut self, align: ViewportAlign)` in `crates/vix-core/src/terminal_buf.rs`:
  - Calls `self.enter_vi_mode()` if not already in Vi mode.
  - Reads `rows = self.rows as usize` (`if rows == 0 { return; }`), `history_size = self.history_size()`, `cur_offset = self.display_offset() as i32`, and `vi_line = self.term.vi_mode_cursor.point.line.0`.
  - `target_vis_row = match align { Center => (rows / 2) as i32, Top => 0, Bottom => rows.saturating_sub(1) as i32 }`.
  - `desired_offset = (target_vis_row - vi_line).clamp(0, history_size as i32)`.
  - `delta = desired_offset - cur_offset; if delta != 0 { self.scroll_display(delta); }`.
- `Command::AlignViewport(align)` in `crates/vix-core/src/app.rs`:
  - If `self.mode != Mode::Terminal`, also calls `session.vi_align_viewport(align)` when `self.terminal.as_mut()` is `Some(session)`.

### 5.4 Live Explorer Filesystem Auto-Refresh (`PR 1`)
- `ExplorerState` tracks `dir_fingerprint: u64` and `last_fs_poll: Option<Instant>`:
  - `compute_dir_fingerprint(&self) -> u64` hashes `(self.show_hidden)` plus, for `&self.root` and every sorted path in `&self.expanded`, the sorted list of visible child `(file_name, is_dir)` entries using `std::collections::hash_map::DefaultHasher`.
  - `refresh()` updates `self.dir_fingerprint = self.compute_dir_fingerprint()` and `self.last_fs_poll = Some(Instant::now())`.
  - `poll_fs_changes_now(&mut self) -> bool`: if `!self.visible || self.prompt.is_some()`, returns `false`; computes `fp = self.compute_dir_fingerprint()`; if `fp != self.dir_fingerprint`, calls `self.refresh()` and returns `true`.
  - `poll_fs_changes(&mut self, min_interval: Duration) -> bool`: returns `false` if `self.last_fs_poll.is_some_and(|t| t.elapsed() < min_interval)`, else updates `last_fs_poll` and delegates to `poll_fs_changes_now()`.
- Called from `AppState::poll_terminals_inner` (`Duration::from_millis(500)`) AND `vix-tui`'s idle event loop (`EXPLORER_IDLE_POLL_INTERVAL = Duration::from_millis(500)` when `hub.active().explorer.visible && hub.active().explorer.prompt.is_none()`).

### 5.5 Dynamic `<leader>` `1`–`9` Jump Markers (`PR 1`)
- `KeyMapper::is_leader_pending(&self) -> bool` returns `self.pending_state == PendingState::Leader`.
- `AppState::is_leader_pending(&self) -> bool` returns `self.mode == Mode::Normal && self.key_mapper.is_leader_pending()`.
- `render_tabline` in `crates/vix-tui/src/render.rs`: when `state.is_leader_pending()` and `tab_idx < 9`, prepends a bold `theme.command_accent` span `format!("{} ", tab_idx + 1)` inside the tab right after the leading space so pressing `<Space>` immediately lights up `1`..`9` across the visible tabs!

### 5.6 Sidebar `/` Live Filter & Explorer `y` / `x` / `p` (`PR 2`)
- **Sidebar Filter (`/`):**
  - Shared `SidebarFilterState { pub active: bool, pub editing: bool, pub query: PromptState }` (or embedded per sidebar: `ExplorerState`, `WorkspacesSidebarState`, `GitState`, `AgentsPanelState`).
  - Pressing `/` in `Mode::Explorer | Mode::WorkspacesSidebar | Mode::GitSidebar | Mode::AgentsSidebar` enters filter `[EDIT]` sub-mode (`editing = true`, `active = true`).
  - Typing characters / `Backspace` filters the sidebar's displayed items live (case-insensitive smart substring/fuzzy match; in `Explorer`, walks non-ignored workspace tree up to bounded entries when `query` is non-empty so deep files surface immediately with relative path disambiguation or auto-expanded parent tree!).
  - `Up` / `Down` / `Ctrl+p` / `Ctrl+n` moves selection while typing; `Enter` exits `[EDIT]` (`editing = false`) keeping the filtered list active for normal `j`/`k`/`Enter`/`v`/`s` actions; `Esc` exits `[EDIT]` if `editing && !query.is_empty()` or clears the filter completely (`active = false`, `query.clear()`) when pressed again (or immediately if query is empty)!
- **Explorer Clipboard (`y` / `x` / `p` / `Y`):**
  - `ExplorerClipboard { pub path: PathBuf, pub is_dir: bool, pub cut: bool }` on `ExplorerState`.
  - `y`: sets `clipboard = Some(ExplorerClipboard { ..., cut: false })` (`Copied '<name>'`).
  - `x`: sets `clipboard = Some(ExplorerClipboard { ..., cut: true })` (`Cut '<name>'`).
  - `p`: resolves destination directory (`selected` if `is_dir`, else `selected.parent().unwrap_or(&self.root)`):
    - Rejects copying/moving a directory into itself or any descendant (`dest_dir.starts_with(&src)` -> `MessageKind::Error`).
    - On **Copy (`cut == false`)**: if `dest_dir.join(file_name)` exists, generates `"<stem> copy.<ext>"`, `"<stem> copy 2.<ext>"`, etc. so existing files are never overwritten; recursively copies directories (skipping symlinks/special files safely or copying regular files/dirs).
    - On **Cut (`cut == true`)**: if `dest_path == src_path`, clears clipboard as no-op; if `dest_path.exists()`, reports error without overwriting; moves via `fs::rename` (with copy+remove fallback on `CrossesDevices`), updates open `Buffer` paths in `AppState` (including prefix-rewriting open buffers inside moved directories!), and clears `clipboard`.
  - `Y`: copies workspace-relative path of selected entry to unnamed register (and OSC 52 system clipboard when `clipboard = "unnamedplus"`/`"unnamed"`).

## 6. What's Left to the Builder
- Exact helper placement in `explorer.rs` vs `app.rs` for syncing open buffer paths on `Cut` (`x` + `p`) directory moves (reuse existing rename-sync helper in `app.rs`!).
- Exact rendering of the 1-row `/ <query>` filter bar at the top/footer of the docked sidebar in `render.rs` while keeping `sync_viewport` heights aligned.
