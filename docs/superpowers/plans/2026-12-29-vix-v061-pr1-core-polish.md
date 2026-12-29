# Vix `v0.6.1` (PR 1) — Round-6 Core UX Polish Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver the five core Round-6 daily-driver UX improvements: deterministic registration-order workspaces in `<leader>w`, next-neighbor `:bd` buffer closing, `zz`/`zt`/`zb` viewport alignment in Terminal Vi Copy Mode, live throttled Explorer filesystem auto-refresh, and dynamic `<leader>` `1`–`9` tabline jump markers.

**Architecture:** `vix-core` preserves registration slot order in `WorkspaceHub::cap_records` and `WorkspacesSidebarState::rebuild` (keeping MRU exclusively for `<leader>fw` & `]w`/`[w`), computes tabline-ordered neighbor fallback in `AppState::next_doc_after_closing`, implements `TerminalSession::vi_align_viewport` for `Command::AlignViewport` in Terminal Copy Mode, adds a `500ms`-throttled directory-entry fingerprint check on `ExplorerState`, and exposes `AppState::is_leader_pending()`. `vix-tui` polls idle visible Explorer changes every `500ms` and renders bold `command_accent` `1`..`9` tab badges when `state.is_leader_pending()` is true.

**Tech Stack:** Rust 2024, `alacritty_terminal`, `ratatui 0.30`, `crossterm 0.29` (zero new crate dependencies).

**Spec:** `docs/superpowers/specs/2026-12-29-vix-v061-round6-polish-design.md` (§5.1–§5.5)

## Global Constraints

- `crates/vix-core` MUST have ZERO TUI dependencies (`ratatui`/`crossterm` forbidden) and ZERO `println!`, `eprintln!`, or `dbg!` in non-test code.
- `--no-default-features` MUST compile and pass tests across all 3 crates with zero `tree-sitter` dependencies (`cargo tree -p vix --no-default-features --locked` must contain zero `tree-sitter` lines).
- Never add `#![allow(clippy::...)]` to silence lints; zero `unsafe` blocks.
- Never mutate real `~/.vixrc`, real `~/.local/state/vix/workspaces.json`, or host git config in tests — always use isolated temporary directories.
- Never mention third-party competitor product names anywhere in code, comments, docs, or commit messages.
- `crates/vix-tui` MUST never panic on narrow/tiny terminals (`0x0`, `1x1`, `4x2`) or multi-byte/wide Unicode.

## Review Focus

1. **Workspace persistence & eviction order (`cap_records` + `WorkspacesSidebarState::rebuild`):** Switching workspaces (`switch_to_id`) and saving `workspaces.json` must NEVER reorder surviving `self.records` by `last_opened_unix`, even when cold unpinned records exceed `MAX_UNPINNED_RECORDS` — only the excess oldest unpinned cold entries are evicted while surviving slots stay in exact registration order (pinned Task 1).
2. **`:bd` & `KillTerminal` neighbor wrap-around & `:tabs` filter awareness:** Deleting middle buffer `B` in `[A, B, C, D]` must activate `C` (next right neighbor); deleting last buffer `D` must wrap around to `A`; deleting the only buffer creates a fresh empty buffer cleanly; and if `:tabs agents` filter is active with `>= 2` agents, `:bd` / `KillTerminal` prefers the next visible filtered tab before falling back to all buffers (pinned Task 1).
3. **Terminal Copy Mode `zz`/`zt`/`zb` clamping at live bottom & scrollback top:** Pressing `zt` or `zz` on the bottom-most live line (`display_offset == 0`) or `zb` at the oldest scrollback row (`display_offset == history_size`) must clamp `desired_offset` cleanly to `0..=history_size` without underflow/overflow or panicking on `0`-row headless grids (pinned Task 2).
4. **Coarse filesystem `mtime` & active modal safety in Explorer auto-refresh:** Creating or deleting a file inside `root` or an expanded subdirectory within the same millisecond (identical `mtime` second) must still be detected via child `(name, is_dir)` hashing, MUST NOT run or clobber state while an `ExplorerPrompt` (`Create`/`Rename`/`Delete`) is open, and MUST throttle to `>= 500ms` during 60Hz PTY output bursts (pinned Task 2).
5. **Dynamic `<leader>` `1`–`9` tabline markers width & non-leader isolation:** `1`..`9` badges appear ONLY when `state.is_leader_pending()` (`Mode::Normal` after `<Space>`, NOT on `g`, `[`, `d`, `Ctrl+w`, or `Mode::Insert`), cap cleanly at `1..=9` even when 12+ buffers are open, and never panic on tiny widths (`width <= 10`) (pinned Task 3).

---

### Task 1: Stable Workspace Sidebar Order & Next-Neighbor `:bd` Buffer Switching (`vix-core`)

**Files:**
- Modify: `crates/vix-core/src/workspace_hub.rs`
- Modify: `crates/vix-core/src/workspaces_sidebar.rs`
- Modify: `crates/vix-core/src/app.rs`

**Interfaces:**
- Consumes: `WorkspaceHub`, `WorkspacesSidebarState`, `AppState::visible_tabline_summaries`, `AppState::buffer_summaries`
- Produces:
  - Order-preserving `cap_records(records: &mut Vec<WorkspaceRecord>, open_order: &[WorkspaceId])` in `crates/vix-core/src/workspace_hub.rs`
  - Registration-order-preserving `WorkspacesSidebarState::rebuild` in `crates/vix-core/src/workspaces_sidebar.rs` (pinned first, then unpinned, preserving slice order; zero `last_opened_unix` sorting in the sidebar, while `workspace_picker_items` and `recent_workspaces` keep MRU!)
  - `AppState::next_doc_after_closing(&self, closing_id: DocId) -> Option<DocId>` used by `Command::DeleteBuffer` and active-doc `Command::KillTerminal`

- [ ] **Step 1: Write failing unit tests in `workspaces_sidebar.rs`, `workspace_hub.rs`, and `app.rs`**

Add tests verifying:
- `workspaces_sidebar_preserves_registration_order_across_switches_and_cap_eviction`: Register `ws_alpha`, `ws_beta`, `ws_gamma`; switch between `ws_gamma` and `ws_beta` updating `last_opened_unix`; assert `<leader>w` sidebar rows stay `[ws_alpha, ws_beta, ws_gamma]` (and pinning `ws_gamma` puts `[ws_gamma, ws_alpha, ws_beta]`), while `<leader>fw` (`workspace_picker_items`) still orders MRU first! Also verify `cap_records` over `MAX_UNPINNED_RECORDS + 3` evicts only the oldest cold unpinned entries without shuffling surviving slots.
- `delete_buffer_activates_next_neighbor_and_wraps_last_to_first`: Open 4 buffers `[D1, D2, D3, D4]`; switch to `D2` and `:bd` -> active becomes `D3`; switch to `D4` (last) and `:bd` -> wraps around to `D1`! Also verify active `:tabs agents` filter neighbor preference and single-buffer `:bd` empty fallback.

- [ ] **Step 2: Run tests to verify they fail**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core delete_buffer_activates_next_neighbor --locked`
Expected: FAIL.

- [ ] **Step 3: Implement registration-order preservation in `workspace_hub.rs` & `workspaces_sidebar.rs` and `next_doc_after_closing` in `app.rs`**

Check any existing `workspaces_sidebar` tests that previously asserted MRU sidebar row order and update them to assert stable registration order (pinned first) while keeping `<leader>fw` MRU tests intact. Also update any `:bd` test that assumed arbitrary `HashMap` fallback if affected.

- [ ] **Step 4: Run `vix-core` test suite**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo clippy -p vix-core --all-targets --locked -- -D warnings && CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core --locked`
Expected: PASS.

- [ ] **Step 5: Commit**

Commit as: `feat(vix-core): preserve fixed workspace sidebar order and switch :bd to next tab neighbor`

---

### Task 2: Terminal Copy Mode `zz`/`zt`/`zb` Alignment & Live Explorer Filesystem Auto-Refresh (`vix-core` + `vix-tui`)

**Files:**
- Modify: `crates/vix-core/src/terminal_buf.rs`
- Modify: `crates/vix-core/src/explorer.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-tui/src/lib.rs`

**Interfaces:**
- Consumes: `ViewportAlign` (`Center`, `Top`, `Bottom`), `TerminalSession`, `ExplorerState`, `WorkspaceHub::poll_background`
- Produces:
  - `pub fn vi_align_viewport(&mut self, align: crate::command::ViewportAlign)` on `TerminalSession` (`crates/vix-core/src/terminal_buf.rs`) wired into `Command::AlignViewport(align)` in `crates/vix-core/src/app.rs` when `self.terminal.is_some() && self.mode != Mode::Terminal`
  - `ExplorerState::poll_fs_changes(&mut self, min_interval: std::time::Duration) -> bool` and `ExplorerState::poll_fs_changes_now(&mut self) -> bool` (`crates/vix-core/src/explorer.rs`), wired into `AppState::poll_terminals_inner` (`Duration::from_millis(500)`) and `crates/vix-tui/src/lib.rs` (`EXPLORER_IDLE_POLL_INTERVAL = Duration::from_millis(500)` when `hub.active().explorer.visible && hub.active().explorer.prompt.is_none()`)

- [ ] **Step 1: Write failing unit tests in `terminal_buf.rs`, `explorer.rs`, and `app.rs`**

Add tests verifying:
- `terminal_vi_align_viewport_zz_zt_zb_centers_tops_bottoms_and_clamps`: Feed 60 numbered lines into a `40x10` headless `TerminalSession`, enter Copy Mode, move `vi_mode_cursor` 20 lines into scrollback (`line = -20`), dispatch `zz` -> `snapshot().vi_cursor.unwrap().0 == 5`, `zt` -> `0`, `zb` -> `9`, plus boundary clamping at live bottom (`line = 8`) and scrollback top!
- `explorer_auto_refreshes_when_file_created_or_deleted_on_disk_while_visible`: Open Explorer (`<leader>e`), create `new_from_term.rs` inside `root` (and inside an expanded subdir `src/`), call `poll_fs_changes_now()` / `app.poll_terminals()` (after advancing/bypassing throttle), assert `new_from_term.rs` appears in `explorer.entries` while preserving current selection, and assert `poll_fs_changes_now()` returns `false` while an `ExplorerPrompt` is open or when `!explorer.visible`!

- [ ] **Step 2: Run tests to verify they fail**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core vi_align_viewport --locked`
Expected: FAIL.

- [ ] **Step 3: Implement `TerminalSession::vi_align_viewport` and `ExplorerState::poll_fs_changes` + TUI idle poll**

In `ExplorerState::compute_dir_fingerprint`, hash `self.show_hidden` plus, for `&self.root` and each sorted path in `&self.expanded`, the sorted visible child `(file_name, is_dir)` pairs so same-millisecond file creations on coarse-`mtime` filesystems are always detected! Keep `EXPLORER_FS_POLL_INTERVAL = Duration::from_millis(500)` so 60Hz PTY polling never hammers `read_dir`.

- [ ] **Step 4: Run workspace clippy & tests**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo clippy --workspace --all-targets --locked -- -D warnings && CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test --workspace --locked`
Expected: PASS.

- [ ] **Step 5: Commit**

Commit as: `feat(terminal,explorer): add Copy Mode zz/zt/zb alignment and live Explorer filesystem auto-refresh`

---

### Task 3: Dynamic `<leader>` `1`–`9` Tabline Jump Markers & Documentation (`vix-core` + `vix-tui` + Docs)

**Files:**
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-tui/src/render.rs`
- Modify: `crates/vix-core/src/help.rs`
- Modify: `README.md`
- Modify: `man/vix.1`

**Interfaces:**
- Consumes: `KeyMapper` (`PendingState::Leader`), `AppState`, `render_tabline`
- Produces:
  - `pub fn is_leader_pending(&self) -> bool` on `KeyMapper` (`crates/vix-core/src/key.rs`)
  - `pub fn is_leader_pending(&self) -> bool` on `AppState` (`crates/vix-core/src/app.rs`: `self.mode == Mode::Normal && self.key_mapper.is_leader_pending()`)
  - Dynamic `1`..`9` bold `theme.command_accent` badges on tabs `0..9` in `render_tabline` (`crates/vix-tui/src/render.rs`) when `state.is_leader_pending()` is `true` (and hidden otherwise!)
  - Updated `:help` (`buffers`, `terminal`, `explorer`, `workspaces`), `README.md`, and `man/vix.1`

- [ ] **Step 1: Write failing unit & render tests in `app.rs` and `render.rs`**

Add tests verifying:
- `leader_pending_reveals_1_to_9_jump_markers_on_tabline_and_hides_otherwise`: Open 3 buffers (`alpha.rs`, `beta.rs`, `gamma.rs`); render `100x24` frame in `Mode::Normal` -> top row contains `"alpha.rs"` without `"1 "`; press `<Space>` (`state.is_leader_pending() == true`) -> top row renders `"1 "` before `alpha.rs`, `"2 "` before `beta.rs`, `"3 "` before `gamma.rs` in `theme.command_accent`; press `2` -> switches to `beta.rs`, `is_leader_pending() == false`, and `"1 "`/`"2 "` badges disappear! Also verify pressing `g` or `d` does NOT set `is_leader_pending()`, and tiny width `8x4` never panics.

- [ ] **Step 2: Run tests to verify they fail**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-tui leader_pending_reveals --locked`
Expected: FAIL.

- [ ] **Step 3: Implement `is_leader_pending()`, tabline `1`–`9` jump badges, and doc updates**

In `render_tabline` (`crates/vix-tui/src/render.rs`), enumerate `tab_summaries.into_iter().enumerate()` (`(tab_idx, summary)`). When `state.is_leader_pending() && tab_idx < 9`, push `Span::styled(format!("{} ", tab_idx + 1), Style::default().bg(tab_bg).fg(theme.command_accent).add_modifier(Modifier::BOLD))` right after the leading `"  "` span so `tab_widths` precomputation automatically accounts for the badge width! Document `<leader>` `1`–`9` jump markers, Copy Mode `zz`/`zt`/`zb`, `:bd` next-tab behavior, Explorer live refresh, and stable workspace order in `help.rs`, `README.md`, and `man/vix.1`.

- [ ] **Step 4: Run full 7-gate verification suite**

```bash
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo fmt --all -- --check
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo clippy --workspace --all-targets --locked -- -D warnings
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test --workspace --locked
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core --no-default-features --locked
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-tui --no-default-features --locked
CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix --no-default-features --locked
TREE_OUT="$(CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo tree -p vix --no-default-features --locked)" && ! printf '%s\n' "$TREE_OUT" | grep -q tree-sitter
```
Expected: All 7 checks exit `0`.

- [ ] **Step 5: Commit**

Commit as: `feat(vix-tui,docs): show 1-9 tabline jump markers on <leader> press and update docs`
