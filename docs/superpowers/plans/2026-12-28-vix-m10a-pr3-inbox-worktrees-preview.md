# Vix Milestone 10a (PR 3) — Workspaces Sidebar, 1-Key Git Worktrees, Global Agent Inbox & Agent File-Link Right-Side Preview Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Complete Milestone 10a (`v0.6.0`) by delivering the docked Workspaces Sidebar (`<leader>w` + 4-tab `ws | files | git | inbox` switcher), 1-key Git Worktree creation (`w` + `Ctrl+a` create-and-spawn-agent), the cross-workspace Global Agent Inbox (`<leader>a` + `Tab` scope + `]a`/`[a` urgent jump), and Agent/Terminal File-Link Click & `gf` into a reusable Right-Side Preview Split (`preview_pane` + transient `preview_doc` replacement + 1-key `q` dismiss), plus updated user/agent documentation.

**Architecture:** `vix-core` adds `SidebarKind::Workspaces` / `Mode::WorkspacesSidebar`, symmetric 2-state sidebar toggles (`<leader>w`/`<leader>e`/`<leader>g`/`<leader>a`) + `H`/`L` tab cycling, `WorktreeManager` (`crates/vix-core/src/worktree.rs` resolving the main checkout via `git worktree list --porcelain` and writing `.worktrees/` to `<git-common-dir>/info/exclude`), cross-workspace `InboxScope` (`AllWorkspaces` | `CurrentWorkspace`) + `]a`/`[a` urgent jump in `WorkspaceHub`, and soft-wrap-aware file-link + OSC 8 `file://` extraction on `TerminalSession` routed into `AppState`'s reusable right-side `preview_pane` & transient `preview_doc`. `vix-tui` upgrades `layout.rs::sidebar_tab_at_col` and `render.rs` to the 4-tab `ws | files | git | inbox` header, renders `Mode::WorkspacesSidebar`, the borderless New Worktree / Remove prompts, 2-row expandable Global Inbox entries, OSC 8 underline cues, and transient italic `"preview"` tab/header badges.

**Tech Stack:** Rust 2024, `alacritty_terminal`, `ratatui 0.30`, `crossterm 0.29` (zero new external crate dependencies).

**Spec:** `docs/superpowers/specs/2026-12-28-vix-milestone-10a-workspaces-ui-design.md` (§6.4–§6.6, §7 PR 3)

## Global Constraints

- `crates/vix-core` MUST have ZERO TUI dependencies (`ratatui`/`crossterm` forbidden) and ZERO `println!`, `eprintln!`, or `dbg!` in non-test code.
- `--no-default-features` MUST compile and pass tests across all 3 crates with zero `tree-sitter` dependencies (`cargo tree -p vix --no-default-features --locked` must contain zero `tree-sitter` lines).
- Never add `#![allow(clippy::...)]` to silence lints; zero `unsafe` blocks.
- Never mutate real `~/.vixrc`, real `~/.local/state/vix/workspaces.json`, or host git config in tests — always pass isolated temp dirs and local `git -c user.name=... -c user.email=...` flags in worktree tests.
- Never mention third-party competitor product names anywhere in code, comments, docs, or commit messages.
- `crates/vix-tui` MUST never panic on narrow/tiny terminals (`0x0`, `width == 0`, `height <= 2`, `1x1`, `4x2`) or multi-byte/wide Unicode (CJK, ZWJ emoji, combining diacritics).
- `layout.rs` (`sidebar_tab_at_col`, `compute_sidebar_layout`, `compute_pane_layout_with_header`) MUST stay 100% synchronized with `render.rs`, `terminal.rs::sync_viewport`, and `lib.rs::route_mouse_event`.

## Review Focus

1. **Nested worktree & `--separate-git-dir` safety (`WorktreeManager`):** Pressing `w` (or running `:ws wt feat/sub`) while *already inside* a linked worktree OR inside a repo initialized with `git init --separate-git-dir` must resolve the main checkout via the first `worktree <path>` stanza of `git worktree list --porcelain` (never nesting `.worktrees/.worktrees/` and never assuming `--git-common-dir` parent is a checkout!), and must add `.worktrees/` to `<git-common-dir>/info/exclude` without dirtying tracked `.gitignore` (pinned in Task 1).
2. **Symmetric 4-tab sidebar switching (`<leader>w`, `<leader>e`, `<leader>g`, `<leader>a`, `H`/`L`, mouse clicks):** Pressing `<leader>e` while `Git` or `Agents` or `Workspaces` sidebar is open must switch directly to `Files` in 1 chord (not close the sidebar!), pressing the *already-focused* sidebar's leader chord closes it, and `H`/`L` + top-row mouse clicks (`ws | files | git | inbox`) cycle cleanly across all 4 tabs with exact column parity between `render.rs` and `layout.rs::sidebar_tab_at_col` (pinned in Task 2 & Task 5).
3. **Cross-workspace Global Agent Inbox actions (`Enter`, `R`, `x`/`d`, `r`, `]a`/`[a`):** Operating on a session belonging to a *parked* workspace in `Mode::AgentsSidebar` must mutate/focus/restart/kill/rename that parked workspace's `DocId` (not accidentally target a same-numbered `DocId(1)` in `active`!), and `Enter` / `]a` must swap to that workspace, focus an existing split showing `doc_id` (or active pane), and clear both `needs_attention` and `global_toast` (pinned in Task 3).
4. **Soft-wrapped terminal paths, Markdown/diff wrappers & non-existent token false-positives (`extract_file_target_at`):** Clicking or pressing `gf` on a path soft-wrapped across 2 narrow terminal rows (`crates/vix-core/src/\napp.rs:146:12`), `[app.rs](file:///.../app.rs#L146-L152)`, `b/crates/vix-core/src/lib.rs`, or OSC 8 `file://` links must resolve and jump to line 146 col 12, while clicking ordinary prose (`error: failed`, `https://example.com`, `12:34:56`) must NOT open a bogus `[New]` buffer (pinned in Task 4).
5. **Right-Side Preview Split reuse, transient replacement & edit promotion (`preview_pane` / `preview_doc`):** Clicking 5 different files in an Agent pane must reuse the single right-side `preview_pane` and replace the unmodified transient `preview_doc` in-place (zero split explosion, zero 5-tab clutter!); typing any edit in `preview_doc` promotes it so clicking a 6th file keeps the edited buffer open; and pressing `q` in an unmodified `preview_pane` closes the preview split in 1 key and returns focus to the Agent pane (pinned in Task 4 & Task 5).

---

### Task 1: `WorktreeManager` (`crates/vix-core/src/worktree.rs`) & `:ws wt` Integration (`vix-core`)

**Files:**
- Create: `crates/vix-core/src/worktree.rs`
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/workspace_hub.rs`
- Modify: `crates/vix-core/src/lib.rs`

**Interfaces:**
- Consumes: `WorkspaceHub`, `WorkspaceId`, `WorkspaceKind`
- Produces (re-exported from `vix_core`):
  - `WorktreeBaseMode` (`Head`, `OriginMain`)
  - `WorktreeRepoInfo { pub main_checkout: PathBuf, pub git_common_dir: PathBuf, pub head_branch: Option<String>, pub has_origin_main: bool }`
  - `pub fn inspect_worktree_repo(cwd: &Path) -> Result<WorktreeRepoInfo, String>` (runs `git worktree list --porcelain` + `git rev-parse --path-format=absolute --git-common-dir` + `refs/remotes/origin/main` check directly via `std::process::Command::new("git")`)
  - `pub fn sanitize_worktree_slug(branch: &str) -> Result<String, String>` (`feat/m10a-ui` -> `feat-m10a-ui`; rejects empty, `.` or `..`, leading `-` stripped/guarded so `git` never sees an option flag!)
  - `pub fn ensure_worktrees_excluded(git_common_dir: &Path, main_checkout: &Path) -> Result<(), String>` (checks `git check-ignore -q .worktrees`; if not ignored, appends `.worktrees/` to `<git_common_dir>/info/exclude`)
  - `pub fn create_git_worktree(cwd: &Path, branch: &str, base_ref: Option<&str>) -> Result<PathBuf, String>`
  - `pub fn remove_git_worktree(main_checkout: &Path, wt_path: &Path, force: bool) -> Result<(), String>`
  - `ExCommand::WorkspaceWorktree { branch: String, base: Option<String> }` (`:ws wt <branch> [base]`, `:workspace wt <branch> [base]`) and `Command::CreateWorktree { branch: String, base: Option<String>, spawn_agent: bool }`
  - `WorkspaceHub::create_worktree_and_switch(&mut self, repo_cwd: &Path, branch: &str, base_ref: Option<&str>, spawn_agent: bool) -> Result<WorkspaceId, String>`

- [ ] **Step 1: Write failing unit & git integration tests in `crates/vix-core/src/worktree.rs`**

Using isolated `temp_dir` git repos (`git init`, local `-c user.name=Test -c user.email=test@example.com` — never mutating global git config):
- `sanitize_worktree_slug_handles_slashes_unicode_and_rejects_dot_or_dash_flags`
- `create_worktree_from_main_and_from_linked_worktree_places_sibling_in_main_dot_worktrees_and_writes_info_exclude` (verifies `git status --porcelain` in `main_checkout` is completely clean — `.worktrees/` is excluded via `info/exclude`, tracked `.gitignore` is untouched, and creating a 2nd worktree while `cwd` is inside worktree #1 still creates `<main_checkout>/.worktrees/<slug2>`, never nested!)
- `inspect_and_create_worktree_supports_separate_git_dir_repo` (`git init --separate-git-dir ...` resolves `main_checkout` via `git worktree list --porcelain` first `worktree ` line!)
- `create_worktree_existing_branch_omits_b_and_remove_refuses_dirty_unless_forced`
- `workspace_hub_ws_wt_ex_command_creates_registers_and_switches_to_worktree`

- [ ] **Step 2: Run tests to verify they fail**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core worktree --locked`
Expected: FAIL (`worktree` module not yet created).

- [ ] **Step 3: Implement `crates/vix-core/src/worktree.rs`, `:ws wt` Ex parsing, and `WorkspaceHub::create_worktree_and_switch`**

Always pass `--` where appropriate and guard against leading `-` in branch/path arguments so `git worktree add` and `git worktree remove` are option-injection-safe. When `spawn_agent == true`, after switching into the new worktree workspace, open `SidebarKind::Agents` + `Mode::AgentsSidebar` with `agents_panel.start_new_agent()` ready for command input!

- [ ] **Step 4: Run verification**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo clippy --workspace --all-targets --locked -- -D warnings && CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core --locked`
Expected: PASS (`0` warnings, all `vix-core` tests green).

- [ ] **Step 5: Commit**

Commit as: `feat(vix-core): add WorktreeManager with info/exclude hygiene and :ws wt command`

---

### Task 2: Workspaces Sidebar (`<leader>w`), Symmetric 4-Tab Sidebar Switching (`H`/`L`) & Prompts (`vix-core` + minimal `vix-tui` enum arms)

**Files:**
- Create: `crates/vix-core/src/workspaces_sidebar.rs`
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/workspace_hub.rs`
- Modify: `crates/vix-core/src/lib.rs`
- Modify: `crates/vix-tui/src/lib.rs`
- Modify: `crates/vix-tui/src/terminal.rs`
- Modify: `crates/vix-tui/src/render.rs` (minimal exhaustive arms for `SidebarKind::Workspaces` / `Mode::WorkspacesSidebar`; full rendering lands in Task 5)

**Interfaces:**
- Consumes: `WorktreeManager` from Task 1, `WorkspaceHub`, `PromptState`
- Produces (re-exported from `vix_core`):
  - `SidebarKind::Workspaces` and `Mode::WorkspacesSidebar`
  - `WorkspacesSidebarItem` (`SectionHeader(String)` or grouped `WorkspaceRow { id: WorkspaceId, name: String, root_dir: PathBuf, kind: WorkspaceKind, branch_hint: Option<String>, pinned: bool, is_active: bool, is_live: bool, waiting_count: usize, group_repo: Option<String> }`)
  - `WorkspacesPromptKind` (`AddFolder`, `NewWorktree { main_checkout: PathBuf, head_branch: Option<String>, has_origin_main: bool, base_mode: WorktreeBaseMode }`, `Rename { id: WorkspaceId }`, `ConfirmRemoveLocal { id: WorkspaceId, name: String }`, `ConfirmRemoveWorktree { id: WorkspaceId, name: String, path: PathBuf, confirm_dirty_delete: bool }`)
  - `WorkspacesSidebarState` (`rows`, `selected`, `scroll`, `viewport_height`, `prompt: Option<WorkspacesPrompt>`)
  - Symmetric sidebar commands & bindings:
    - `<leader>w` → `Command::ToggleWorkspacesSidebar`
    - `<leader>e` → `Command::ToggleExplorer` (switches directly to `SidebarKind::Files` + `Mode::Explorer` when another sidebar is open; closes only when `Explorer` is already focused!)
    - `<leader>g` → `Command::ToggleGit`
    - `<leader>a` → `Command::ToggleAgentsPanel`
    - `H` / `L` inside any focused sidebar (`WorkspacesSidebar`, `Explorer`, `GitSidebar`, `AgentsSidebar`) → `Command::CycleSidebarTab { next: bool }` cycling `Workspaces <-> Files <-> Git <-> Agents`!
    - Inside `Mode::WorkspacesSidebar`: `j`/`k`/`gg`/`G` move, `Enter`/`l` switch to selected workspace & focus editor, `a` add folder prompt (with `~`/dir Tab completion), `w` New Git Worktree modal (`Tab` toggles `HEAD` <-> `origin/main`, `Enter` creates & switches, `Ctrl+a` creates, switches & opens New Agent prompt!), `r` rename, `p` toggle pin, `x`/`d` remove/delete prompt (`u` unregister / `D` delete worktree), `q` close sidebar, `Esc` focus editor.

- [ ] **Step 1: Write failing tests in `crates/vix-core/src/workspaces_sidebar.rs` and `crates/vix-core/src/workspace_hub.rs`**

Pin:
- Grouping of `Local` projects vs `Worktree` entries under their parent repo, preserving selection across rebuilds.
- Symmetric `<leader>w` / `<leader>e` / `<leader>g` / `<leader>a` switching (e.g. `<Space>w` -> `WorkspacesSidebar`, then `<Space>e` -> switches directly to `Explorer` without closing, then `H` -> back to `WorkspacesSidebar`, `L` -> `Explorer` -> `GitSidebar` -> `AgentsSidebar` -> `WorkspacesSidebar`).
- `Mode::WorkspacesSidebar` `a` (add folder), `r` (rename), `p` (pin), `w` + `Tab` + `Ctrl+a` (create worktree & open New Agent prompt!), and `x` (`u` unregister vs `D` delete worktree).

- [ ] **Step 2: Run tests to verify they fail**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core workspaces_sidebar --locked`
Expected: FAIL.

- [ ] **Step 3: Implement `workspaces_sidebar.rs`, symmetric sidebar switching, `H`/`L` cycling, and `WorkspaceHub` prompt handlers**

Ensure `AppState::has_modal_prompt()` returns `true` when `workspaces_sidebar.prompt.is_some()`, and update existing `test_toggle_explorer_2_state_cycle` tests if needed (when `Explorer` is focused, `<leader>e` closes it; when `Explorer` is visible unfocused, `<leader>e` focuses it; when *another* sidebar like `Git`/`Agents`/`Workspaces` is open, `<leader>e` switches to `Files` + `Mode::Explorer` per Spec §6.4.1!).

- [ ] **Step 4: Run verification**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo clippy --workspace --all-targets --locked -- -D warnings && CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test --workspace --locked`
Expected: PASS.

- [ ] **Step 5: Commit**

Commit as: `feat(vix-core): add WorkspacesSidebar (<leader>w), H/L tab cycling, and worktree modal state`

---

### Task 3: Cross-Workspace Global Agent Inbox (`<leader>a`, `Tab` Scope, Cross-Workspace Actions & `]a`/`[a` Urgent Jump) (`vix-core`)

**Files:**
- Modify: `crates/vix-core/src/agents_panel.rs`
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/workspace_hub.rs`
- Modify: `crates/vix-core/src/lib.rs`

**Interfaces:**
- Consumes: `WorkspaceId`, `WorkspaceHub`, `AgentsPanelState`, `SessionEntry`
- Produces:
  - `InboxScope` (`AllWorkspaces` [default], `CurrentWorkspace`) in `crates/vix-core/src/agents_panel.rs`
  - Extended `SessionEntry` fields: `pub workspace_id: WorkspaceId`, `pub workspace_name: String`, `pub is_current_workspace: bool` (defaulting cleanly in single-workspace `AppState` helpers)
  - `AgentsPanelPromptKind` carries `(workspace_id: WorkspaceId, doc_id: DocId)` on `Rename` and `ConfirmKill` so renaming/killing a session in a *parked* workspace targets the exact `(workspace_id, doc_id)`!
  - `Tab` in `Mode::AgentsSidebar` → `Command::AgentsToggleScope` (`AllWorkspaces <-> CurrentWorkspace`)
  - `]a` / `[a` in `Mode::Normal` → `Command::JumpUrgentAgent { next: bool }` (jumps across all workspaces to the highest-priority `Blocked`/`Error`/`needs_attention` session, or cycles `Working` agents if none are blocked!)
  - `WorkspaceHub::jump_to_session(&mut self, workspace_id: &WorkspaceId, doc_id: DocId)` (swaps workspace if needed, focuses existing split showing `doc_id` or switches `active_pane` to `doc_id`, clears `needs_attention` & matching `global_toast`, and enters `Mode::Terminal` if live or `Mode::Normal` if exited).

- [ ] **Step 1: Write failing tests in `crates/vix-core/src/agents_panel.rs` and `crates/vix-core/src/workspace_hub.rs`**

Pin:
- Global inbox sorting across 2+ workspaces: `(status.sort_rank(), !needs_attention, !is_current_workspace, workspace_name, doc_id.0)` for Agents, followed by Terminals, with `Tab` toggling `AllWorkspaces` <-> `CurrentWorkspace` while preserving `(workspace_id, doc_id)` selection!
- `Enter` on a parked workspace's blocked session swaps `WorkspaceHub` to that workspace, focuses its pane, and clears `needs_attention` + `global_toast`.
- Renaming (`r`) and killing (`x` -> `y`) a parked workspace's session from `Mode::AgentsSidebar` mutates ONLY the parked workspace's `DocId(1)`, leaving the active workspace's `DocId(1)` untouched!
- `]a` / `[a` jumps directly from Normal mode in WS 1 to a blocked agent in parked WS 2 in a single chord!

- [ ] **Step 2: Run tests to verify they fail**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core global_inbox --locked`
Expected: FAIL.

- [ ] **Step 3: Implement `InboxScope`, cross-workspace `SessionEntry` identity, `WorkspaceHub::rebuild_global_inbox`, cross-workspace `Enter`/`r`/`x`/`R`, and `]a`/`[a`**

Keep single-workspace `AppState` standalone behavior working seamlessly when `has_parked_workspaces == false`.

- [ ] **Step 4: Run verification**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo clippy --workspace --all-targets --locked -- -D warnings && CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test --workspace --locked`
Expected: PASS.

- [ ] **Step 5: Commit**

Commit as: `feat(vix-core): upgrade <leader>a to cross-workspace Global Agent Inbox and add ]a/[a jump`

---

### Task 4: Agent & Terminal File-Link Click / `gf` → Right-Side File Preview Pane (`vix-core`)

**Files:**
- Modify: `crates/vix-core/src/terminal_buf.rs`
- Modify: `crates/vix-core/src/command.rs`
- Modify: `crates/vix-core/src/key.rs`
- Modify: `crates/vix-core/src/workspace.rs`
- Modify: `crates/vix-core/src/app.rs`
- Modify: `crates/vix-core/src/lib.rs`

**Interfaces:**
- Consumes: `TerminalSession`, `TermCell`, `SplitNode`, `AppState.root_dir`
- Produces (re-exported from `vix_core`):
  - `pub hyperlink: Option<String>` on `TermCell` (populated from `cell.hyperlink().map(|h| h.uri().to_string())`, also setting `underline: flags.intersects(Flags::ALL_UNDERLINES) || cell.hyperlink().is_some()`)
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct TerminalFileTarget { pub path: PathBuf, pub line: Option<usize>, pub col: Option<usize> }` (`1`-based `line` and `col`)
  - `TerminalSession::file_target_at_viewport(&self, col_1based: u16, row_1based: u16, fallback_roots: &[&Path]) -> Option<TerminalFileTarget>` and `TerminalSession::file_target_under_vi_cursor(&self, fallback_roots: &[&Path]) -> Option<TerminalFileTarget>`
  - `TerminalSession::mouse_mode_active(&self) -> bool` (`self.term.mode().intersects(TermMode::MOUSE_MODE)`)
  - `Command::OpenTerminalFileLink` mapped to **`gf`** in `KeyMapper` (`PendingState::PrefixG` `'f'`) when focused on a Terminal/Agent buffer in `Mode::Normal` (and also supporting `gf` on regular file buffers or no-op message `"E447: Can't find file under cursor"` if no valid file exists!)
  - `AppState` preview split state & lifecycle:
    - `pub preview_pane: Option<PaneId>` and `pub preview_doc: Option<DocId>`
    - `pub is_preview: bool` on `BufferSummary` and `PaneView` (true when `Some(doc_id) == self.preview_doc && !doc.is_dirty()`)
    - `AppState::open_file_in_right_preview(&mut self, source_pane: PaneId, target: TerminalFileTarget)`:
      - Reuses `self.preview_pane` if still present in `self.layout` and `!= source_pane`; else splits `source_pane` vertically (`SplitAxis::Vertical`, ratio `0.48` left agent / `0.52` right preview) and stores `self.preview_pane = Some(new_pane_id)`.
      - If `target.path` is already open in an existing permanent `DocId`, displays that `DocId` in `preview_pane`; else replaces the previous unmodified `preview_doc` in-place (cleaning up the old transient `DocId` if not shown in any other pane!) and marks `self.preview_doc = Some(doc_id)`.
      - Jumps to `(line.unwrap_or(1).saturating_sub(1), col.unwrap_or(1).saturating_sub(1))`, centers viewport (`ViewportAlign::Center`), activates post-jump line highlight, and focuses `preview_pane` in `Mode::Normal`!
    - **Edit promotion:** Any text mutation or `:w` on `active_doc` when `Some(self.active_doc) == self.preview_doc` clears `self.preview_doc = None` so the buffer becomes permanent!
    - **1-Key `q` Dismiss:** Pressing plain `q` (`Modifiers::NONE`, no pending operator/count/register — note Vim macro recording isn't bound to `q` in `vix`, verify in `key.rs` first!) while `Some(self.active_pane) == self.preview_pane` and `!self.is_dirty()` closes `preview_pane` (and removes `preview_doc` if transient and unreferenced elsewhere) and focuses the adjacent source pane!

- [ ] **Step 1: Write failing unit & E2E tests in `crates/vix-core/src/terminal_buf.rs` and `crates/vix-core/src/app.rs`**

Pin all 6 scenarios from Spec §6.6:
- `extract_file_target_parses_colon_line_col_hash_L_diff_prefixes_markdown_and_osc8_hyperlinks`:
  - `crates/vix-core/src/app.rs:146:12` -> `(path, Some(146), Some(12))`
  - `b/src/main.rs:42` -> `(root/src/main.rs, Some(42), None)`
  - `[main.rs](file:///.../src/main.rs#L18-L24)` -> `(path, Some(18), None)`
  - OSC 8 `\x1b]8;;file:///.../src/main.rs#L9C4\x1b\\main.rs\x1b]8;;\x1b\\` -> `(path, Some(9), Some(4))` and `TermCell.underline == true`
  - Soft-wrapped path across narrow 24-col `TerminalSession::new_headless(24, 6, ...)` (`src/deeply/nested/\nmodule.rs:17`) -> clicking either row resolves `(module.rs, Some(17), None)`!
  - Non-existent tokens (`error: failed`, `12:34:56`, `/nonexistent/foo.rs`) -> `None`!
- `clicking_multiple_agent_file_links_reuses_right_preview_pane_replaces_transient_doc_promotes_on_edit_and_q_dismisses`:
  - Spawn headless agent pane, feed output mentioning `a.rs:10`, `b.rs:20`, `c.rs:5` in `temp_dir`.
  - Left-click `a.rs:10` -> `pane_count() == 2`, `active_pane == preview_pane`, cursor at line `9` (`0`-based), `is_preview == true`.
  - Click `b.rs:20` in agent pane -> `pane_count()` is STILL `2` (no 3rd split!), `doc_count()` is STILL `2` (`a.rs` transient buffer replaced in-place by `b.rs`!), cursor at line `19`.
  - Edit `b.rs` (`i` + `'/'` + `Esc`) -> `b.rs` promoted (`preview_doc == None`, `is_preview == false`).
  - Click `c.rs:5` in agent pane -> `pane_count()` is STILL `2`, `b.rs` remains open in buffer list (`doc_count() == 3`), `c.rs` opens as new transient `preview_doc` in `preview_pane`.
  - Press `q` in unmodified `c.rs` `preview_pane` -> closes `preview_pane` (`pane_count() == 1`), cleans up transient `c.rs`, and focuses the agent pane!
- `gf_in_terminal_normal_mode_opens_file_under_vi_cursor_in_right_preview`

- [ ] **Step 2: Run tests to verify they fail**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test -p vix-core preview --locked`
Expected: FAIL.

- [ ] **Step 3: Implement `TerminalFileTarget` extraction, mouse/`gf` triggers, `open_file_in_right_preview`, edit promotion, and `q` dismiss**

Check `key.rs` carefully before binding `q`: only trigger `Command::DismissPreviewPane` when `state.is_clean_preview_pane_active()`, otherwise keep `q`'s existing behavior in Normal mode untouched! In `handle_pane_mouse`:
- On `MouseKind::Down(MouseButton::Left)` inside a Terminal/Agent pane:
  - If `modifiers.contains(Modifiers::CTRL)` or `modifiers.contains(Modifiers::ALT)`, OR `!in_terminal_mode`, OR `!session.mouse_mode_active()`, OR `file_target_at_viewport` hits an explicit OSC 8 `file://` hyperlink or existing file under `self.root_dir`: call `self.open_file_in_right_preview(pane_id, target)` and return `true` without forwarding the click to the PTY!

- [ ] **Step 4: Run verification**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo clippy --workspace --all-targets --locked -- -D warnings && CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test --workspace --locked`
Expected: PASS.

- [ ] **Step 5: Commit**

Commit as: `feat(vix-core): add terminal/agent file-link click and gf right-side preview pane`

---

### Task 5: 4-Tab Sidebar TUI (`ws | files | git | inbox`), Worktree Modals, 2-Row Global Inbox Cards, Preview Badges & Docs (`vix-tui` + Docs)

**Files:**
- Modify: `crates/vix-tui/src/layout.rs`
- Modify: `crates/vix-tui/src/lib.rs`
- Modify: `crates/vix-tui/src/terminal.rs`
- Modify: `crates/vix-tui/src/render.rs`
- Modify: `crates/vix-core/src/help.rs`
- Modify: `README.md`
- Modify: `man/vix.1`
- Modify: `vixrc.example`
- Modify: `skills/vix/SKILL.md`
- Modify: `crates/vix/src/main.rs` (`print_help`)

**Interfaces:**
- Consumes: All PR 3 `vix-core` types from Tasks 1–4 (`SidebarKind::Workspaces`, `WorkspacesSidebarState`, `InboxScope`, `PaneView.is_preview`, `BufferSummary.is_preview`)
- Produces:
  - 4-tab `layout.rs::sidebar_tab_at_col(tabs_row, col)` matching `"  ws   files   git   inbox"` (`0..6` -> `Workspaces`, `6..14` -> `Files`, `14..20` -> `Git`, `20..` -> `Agents`) + click routing in `vix-tui/src/lib.rs`
  - `render_workspaces_sidebar` & `render_workspaces_prompt` in `crates/vix-tui/src/render.rs` (calm lowercase `  projects` / `  worktrees · <repo>` sections, `▎` selected row on `bg_surface0`, warm `•` waiting dot, and borderless `dim_backdrop` `bg_elevated` modals for Add Folder, New Git Worktree showing `Base: HEAD (<branch>)` <-> `origin/main` + `↵ create   tab base   ctrl+a +agent   esc cancel`, Rename, and Remove/Delete Worktree)
  - Upgraded `render_agents_sidebar` for Global Agent Inbox (`all` / `current` scope badge, calm lowercase `  waiting for input` / `  active` / `  idle` sections, right-aligned muted `{workspace_name}` when in `AllWorkspaces` scope, and 2nd `▎ {status_msg}` subtitle line on focused or `Blocked` rows)
  - Transient preview styling: italic label on tabline & split header + muted `"preview  q:close"` right-aligned badge in split header when `view.is_preview` is `true`!
  - Updated `:help workspaces` (added to `HELP_TOPICS` + `HELP_TEXT`), `README.md`, `man/vix.1`, `crates/vix/src/main.rs` `--help`, and `skills/vix/SKILL.md`!

- [ ] **Step 1: Write failing TUI layout, mouse, render, and help tests**

Add tests in `crates/vix-tui/src/layout.rs`, `crates/vix-tui/src/lib.rs`, `crates/vix-tui/src/render.rs`, and `crates/vix-core/src/help.rs`:
- `sidebar_tab_at_col_maps_all_four_tabs_and_matches_rendered_tab_header`
- `render_workspaces_sidebar_and_new_worktree_modal_and_tiny_terminal_safety` (`0x0`, `14x4`, `20x6`, `100x30`, CJK/ZWJ names)
- `render_global_agent_inbox_shows_workspace_tag_and_expands_waiting_subtitle`
- `render_preview_pane_shows_italic_tab_and_preview_split_header_badge`
- `help_topics_include_workspaces_and_resolve_line`

- [ ] **Step 2: Run tests to verify they fail**

Run: `CARGO_TARGET_DIR=/home/user/dev/vix/target /home/user/.cargo/bin/cargo test --workspace workspaces_sidebar --locked`
Expected: FAIL.

- [ ] **Step 3: Implement 4-tab sidebar UI, Workspaces sidebar & worktree modals, Global Inbox cards, preview badges, and docs**

Ensure `terminal.rs::sync_viewport` also syncs `workspaces_sidebar.set_viewport_height(sl.body.height as usize)` and accounts for variable 1- vs 2-row Global Inbox entries so keyboard scrolling in `Mode::AgentsSidebar` never drifts from `render_agents_sidebar`!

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

Commit as: `feat(vix-tui,docs): render 4-tab workspaces dock, worktree modal, global inbox, preview badge, and docs`
