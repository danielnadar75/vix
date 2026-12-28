# Milestone 10a — IDE-Grade Visual Design System & Local Multi-Workspace + Global Agent Inbox Design

**Date:** 2026-12-28  
**Target Release:** `v0.6.0` (Milestone 10a — Phase 1 of 3 in Milestone 10)  
**Interactive Visual Reference:** Self-contained in §5.1–§5.4 below (generated via ratatui 0.30 TestBackend).  
**Status:** Ready for Approval (builder-checked)

---

## 1. Intent & Why

By `v0.5.0` (Milestone 9), `vix` has assembled every core engine needed for AI-era engineering: rope-backed Vim editing, Tree-sitter highlighting, paired Git diff & review comments, embedded VT/PTY Agent & Terminal buffers with OSC 7501/7577 telemetry, streaming repo+terminal search, and opt-in LSP navigation & formatting.

Two ceilings still hold `vix` back from replacing external terminal multiplexers (`tmux`, Zellij) and feeling like a flagship IDE:

1. **Prototype-grade visual chrome (`Color::Reset` + heavy 4-sided rounded boxes everywhere):** Today `Theme` (`crates/vix-tui/src/theme.rs`) has zero surface-elevation tokens, zero `cursorline_bg`, zero text-hierarchy tokens, and zero subtle divider tokens. Every sidebar, split pane, diff view, and popup draws a 4-sided `BorderType::Rounded` box over `Color::Reset` — creating double-walled `││` borders between splits, wasting precious terminal columns/rows, leaving modals visually muddled against underlying code, and breaking light themes (`catppuccin-latte`) on dark host terminals.
2. **Single-directory process lock-in:** `AppState` assumes one working directory (`std::env::current_dir()` across 12 call sites). In AI-native development, engineers routinely orchestrate 3–6 parallel workstreams across multiple repositories and Git worktrees at once. Today that forces opening N separate OS windows or wrapping `vix` inside an external multiplexer that has zero visibility into `vix`'s buffers, dirty states, or blocked OSC 7577 agents.

**Milestone 10** turns `vix` itself into a unified multi-workspace, multi-agent IDE across three clean phases:
- **Milestone 10a (`v0.6.0`, this spec):** **IDE-Grade Visual Design System** (`crates/vix-tui`) + **In-Process Local Multi-Workspace, 1-Key Git Worktrees, and Global Agent Inbox** (`crates/vix-core` + `crates/vix-tui`).
- **Milestone 10b (`v0.6.x`, future):** Background session daemon (`vixd`) over Unix domain sockets so workspaces, PTYs, and agents survive closing the `vix` TUI client.
- **Milestone 10c (`v0.7.0`, future):** Remote `ssh://` workspace slots inside the exact same `WorkspaceHub`, sidebar, and Global Agent Inbox UX.

---

## 2. Goals, Non-Goals, and Anti-Goals

### Goals
- **OpenCode + Zed Layered Surface System:** Upgrade `Theme` with semantic surface elevation (`bg_crust`, `bg_mantle`, `bg_base`, `bg_surface0`, `bg_surface1`, `bg_elevated`), `cursorline_bg`, 3-tier foreground hierarchy (`fg_primary`, `fg_secondary`, `fg_muted`), and `border_subtle` / `border_focus` across **6 built-in themes** — adding a first-class **`opencode`** matte neutral theme alongside **`default` (*Vix Obsidian*)**, `catppuccin-mocha`, `tokyo-night`, `gruvbox`, and `catppuccin-latte`, plus an opt-in `transparent_bg = false` `~/.vixrc` toggle.
- **Borderless Chrome via Visual Subtraction:** Eliminate wireframe `╭───╮` box soup and `|` / `│` pipe clutter across docked sidebars, editor gutters, tabs, toasts, and modals:
  - Separate the docked sidebar (`bg_mantle`) from the editor (`bg_base`) purely by subtle background shade shift (using a 1-cell `▏` hairline *only* when `transparent_bg = true` or between vertical editor splits).
  - Drop the `│` pipe after line numbers (`  146  let ...` with clean whitespace) and omit per-pane header bars when `pane_count == 1` (showing a quiet 1-row pane label only when splits are open).
  - Keep chrome 90% muted monochrome with single-dot status telemetry (`•` warm amber when waiting for input, `•` accent when active) and OpenCode-style two-tone contextual footer hints (`spc w` in `fg_secondary` + `workspaces` in `fg_muted`).
- **Dimmed-Backdrop Borderless Modals & Minimal Startup Screen:** Apply `Modifier::DIM` backdrop dimming behind **borderless `bg_elevated` modals** (`<leader>ff`, `<leader>fb`, `<leader>fg`, `<leader>fw`, `Mode::LspPicker`, theme picker, worktree prompt) with internal breathing room and full-row selection bars, and replace the plain welcome text with an OpenCode-inspired minimal typographic startup screen (`1`–`5` recent workspaces + quick keys).
- **Local Multi-Workspace (`WorkspaceHub`):** Switch instantly (`O(1)`) between multiple local folders/repositories and Git worktrees via `<leader>w` (Workspaces sidebar), `<leader>fw` (fuzzy workspace picker), `]w`/`[w` (next/prev workspace), and `:ws`, keeping live PTYs, agents, buffers, undo history, and LSP pools running in background slots.
- **1-Key Git Worktree Spawning (`w`):** Create, exclude-protect, checkout, register, and jump into `<repo>/.worktrees/<slug>` (optionally auto-spawning an agent session via `Ctrl+a`) without leaving `vix`.
- **Global Agent Inbox (`<leader>a`):** Aggregate live agent & terminal sessions across **all** open workspaces (`Tab` toggles `All Workspaces` ↔ `Current Workspace`), sorted by urgency (`Blocked` first), with cross-workspace attention toasts, `]a`/`[a` urgent-agent jump, and 1-key `Enter` switching directly to the target workspace + agent pane.
- **Agent & Terminal File-Link Preview Split (Click / `gf`):** Clicking any file path, `path:line(:col)` compiler/grep span, or OSC 8 `file://` hyperlink inside an Agent or Terminal pane (or pressing `gf` in Terminal Normal mode) opens or reuses a dedicated **Right-Side File Preview Pane** jumped to the exact line/col, using transient preview replacement so browsing agent-referenced files never litters open buffers (`q` dismisses an unmodified preview split in 1 key).

### Non-Goals (Explicitly Deferred to M10b / M10c)
- **Out-of-process `vixd` persistence across TUI restarts (M10b):** In M10a, background workspaces stay live for the lifetime of the `vix` process; `workspaces.json` persists the workspace/worktree registry and MRU order across restarts.
- **Remote `ssh://` workspaces & remote port/PTY forwarding (M10c):** M10a scopes `WorkspaceKind` so `RemoteSsh` slots plug in cleanly later without UI rework, but implements `Local` and `Worktree` only.
- **Per-workspace `.vixrc` security sandboxing:** `~/.vixrc` remains global to the user; untrusted repos cannot override shell/LSP binaries automatically.
- **Mouse drag-to-resize dividers:** Keyboard resize (`Ctrl+w >/<`/`+/-`/`=`) remains authoritative in M10a.

### Anti-Goals (Failure Conditions Even If Technically Working)
- **Calling `std::env::set_current_dir` during workspace switches:** Mutating process-global POSIX `cwd` while background PTY, LSP, CLI formatter, or `GlobalSearch` threads run is racy and breaks background workspaces. Every path resolution MUST flow through `AppState.root_dir`.
- **Viewport / PTY / Mouse geometry desync:** Changing pane chrome from 4-sided `Block` borders to 1-row header + hairline dividers MUST stay 100% synchronized across `layout.rs`, `render.rs`, `terminal.rs::sync_viewport`, and `lib.rs::route_mouse_event`.
- **Startup latency regression (`> 5ms` cold start):** Having 20+ saved workspaces in `workspaces.json` MUST NOT eagerly walk 20 file trees or spawn 20 `git status` / LSP processes on startup. Parked registry entries stay cold (`SlotState::Cold`) until visited.
- **Orphan child processes or silent data loss on `:qa`:** `:qa` MUST guard dirty buffers across *all* live workspaces, and `:qa!` / `Drop` MUST cleanly kill and reap every PTY and LSP child across both active and parked workspaces.
- **Mutating real user state in tests:** Unit and integration tests MUST never read or write `~/.local/state/vix/workspaces.json` or `~/.vixrc`.
- **Crate boundary or `--no-default-features` regressions:** Zero TUI deps in `vix-core`, zero new heavy Cargo crates, zero `tree-sitter` in `cargo tree -p vix --no-default-features`, and zero panics on `0x0` / `width == 0` / `height <= 2` terminals or CJK/ZWJ/combining Unicode.

---

## 3. Architectural & Crate Constraints

1. **Strict `vix-core` vs `vix-tui` split (`AGENTS.md`):**
   - `WorkspaceHub`, `WorkspaceStore`, `WorktreeManager`, `WorkspacesSidebarState`, and cross-workspace `GlobalSessionEntry` aggregation live purely in `crates/vix-core` (zero `ratatui`/`crossterm` types; uses `serde` + `serde_json` already in `vix-core`).
   - Surface elevation tokens, hairline dividers, backdrop dimming (`dim_rect`), segmented sidebar pills, and Welcome Dashboard rendering live purely in `crates/vix-tui`.
2. **Single source of truth for Pane & Sidebar inner geometry (`crates/vix-tui/src/layout.rs`):**
   - Today `terminal.rs:204` and `lib.rs:67` hardcode `lr.width.saturating_sub(2)` and `lr.height.saturating_sub(2)` assuming a 4-sided `Block` border.
   - In M10a, `compute_pane_layout` and `compute_sidebar_layout` in `layout.rs` become the **sole** geometry functions called by `render.rs`, `terminal.rs::sync_viewport`, and `lib.rs::route_mouse_event`. Hardcoded `.saturating_sub(2)` pane border offsets outside `layout.rs` are forbidden.
3. **0% idle CPU invariant (`crates/vix-tui/src/lib.rs`):**
   - `WorkspaceHub::needs_background_poll()` returns `true` if and only if the active `AppState` or any `parked` `AppState` has live terminals, active `GlobalSearch`, a pending CLI format job, or active LSP work (or a pending async git worktree job). When idle across all slots, `vix-tui` blocks on `crossterm::event::read()` at 0% CPU, and animations (like working agent indicators) never force 60fps redraws when nothing changed.

---

## 4. Approaches Considered & Chosen

| Approach | Summary | Tradeoffs | Verdict |
| :--- | :--- | :--- | :--- |
| **A. `WorkspaceHub` with `O(1)` `AppState` Swap-Slots + Lazy Cold Registry** *(Selected)* | Introduce `WorkspaceHub` in `vix-core` owning `active: AppState`, `parked: BTreeMap<WorkspaceId, AppState>`, and `registry: Vec<WorkspaceRecord>`. Switching workspaces swaps `AppState` slots in `O(1)` (lazily instantiating `Cold` workspaces on first visit) while polling background PTYs/LSPs across `parked`. Pair with Part 1 IDE Design System overhaul in `vix-tui`. | **Preserves 100% of existing `AppState` invariants & 21.5k lines of tests**, `< 2ms` startup regardless of registry size, background PTYs/agents/LSPs stay live across switches, and cleanly generalizes to `DaemonSlot` (M10b) and `SshSlot` (M10c). Requires explicit sync of shared session fields (`theme`, `clipboard`, `registers`, `config`) across swaps. | **Selected** |
| **B. Multi-Root Refactor Inside a Single `AppState`** | Key `other_docs`, `other_panes`, `layout`, `explorer`, `git`, and `lsp` by `WorkspaceId` inside `AppState` itself. | Invasive rewrite touching 500+ methods in `app.rs`; tangles per-workspace undo/marks/jump-lists; high regression risk with no upside for M10b/M10c. | Rejected |
| **C. Immediate Out-of-Process `vixd` Daemon Multiplexer** | Build Unix-socket client/server protocol first and run every workspace in a daemon worker. | Doubles scope before validating multi-workspace UX, layout chrome, and Global Agent Inbox ergonomics. Deferred cleanly to **M10b**, where `WorkspaceHub` slots become IPC-backed. | Deferred to M10b |

**Sequencing Decision:** Deliver **Part 1 (IDE Visual Design System)** first within M10a so every new M10a surface (Top Workspace Pill, Segmented Sidebar Dock, Workspaces Tab, Worktree Modal, and 2-Row Global Agent Inbox Cards) is built directly on the new surface-elevated, hairline-divided visual language rather than written twice.

---

## 5. Part 1 Spec — OpenCode + Zed Visual Design System (`crates/vix-tui`)

### 5.1 Semantic Surface, Text, and Border Tokens (`crates/vix-tui/src/theme.rs`)

Extend `Theme` with 12 semantic surface & typography tokens (all concrete `Color::Rgb` values in built-in themes):

```rust
pub struct Theme {
    // --- New M10a Surface Elevation & Hierarchy Tokens ---
    pub bg_crust: Color,       // Top bar, bottom contextual key-hint / command bar
    pub bg_mantle: Color,      // Docked sidebar, statusbar, subtle home/composer blocks
    pub bg_base: Color,        // Active & inactive editor/terminal canvas + active flush tab
    pub bg_surface0: Color,    // Active sidebar row/tab fill, modal search input, toast surface
    pub bg_surface1: Color,    // Secondary hover/selection fill
    pub bg_elevated: Color,    // Borderless floating modals, hover cards
    pub cursorline_bg: Color,  // Subtle active cursor line highlight in Normal/Insert mode
    pub fg_primary: Color,     // Default code & primary UI foreground (fixes Latte on dark terms!)
    pub fg_secondary: Color,   // Keybind caps, breadcrumbs, secondary labels
    pub fg_muted: Color,       // Line numbers, inactive tabs, section labels, hint descriptions
    pub border_subtle: Color,  // 1-cell split hairlines (▏) and transparent-mode dividers
    pub border_focus: Color,   // Focused accent bar (▎) & active selection highlight
    // ... all existing M1–M9 accent, syntax, diff, review, and LSP diagnostic tokens preserved
}
```

#### Exact Palette Table Across All 6 Built-In Themes (`VALID_THEMES`)

`VALID_THEMES` adds **`opencode`** (pure matte neutral charcoal `#0a0a0a` / `#111113` / `#0d0d0f` + warm `#fab283` peach accent) alongside **`default` (*Vix Obsidian* — Zed + OpenCode neutral slate-obsidian)**, `catppuccin-mocha`, `tokyo-night`, `gruvbox`, and `catppuccin-latte`. All 6 themes meet WCAG AA contrast (`>= 4.5:1` for `fg_primary` and `fg_secondary` on `bg_base`/`bg_mantle`/`bg_elevated`):

| Token | `opencode` | `default` (*Vix Obsidian*) | `catppuccin-mocha` | `tokyo-night` | `gruvbox` | `catppuccin-latte` |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `bg_crust` | `#0a0a0a` `(10,10,10)` | `#0b0d11` `(11,13,17)` | `#11111b` `(17,17,27)` | `#13141c` `(19,20,28)` | `#161819` `(22,24,25)` | `#dce0e8` `(220,224,232)` |
| `bg_mantle` | `#111113` `(17,17,19)` | `#0f1117` `(15,17,23)` | `#181825` `(24,24,37)` | `#16161e` `(22,22,30)` | `#1d2021` `(29,32,33)` | `#e6e9ef` `(230,233,239)` |
| `bg_base` | `#0d0d0f` `(13,13,15)` | `#14171e` `(20,23,30)` | `#1e1e2e` `(30,30,46)` | `#1a1b26` `(26,27,38)` | `#242424` `(36,36,36)` | `#eff1f5` `(239,241,245)` |
| `bg_surface0` | `#1a1a1e` `(26,26,30)` | `#1c202a` `(28,32,42)` | `#2a2b3c` `(42,43,60)` | `#24283b` `(36,40,59)` | `#32302f` `(50,48,47)` | `#d6dae4` `(214,218,228)` |
| `bg_surface1` | `#24242a` `(36,36,42)` | `#262b38` `(38,43,56)` | `#383a4e` `(56,58,78)` | `#2f3549` `(47,53,73)` | `#403b39` `(64,59,57)` | `#c6cbd8` `(198,203,216)` |
| `bg_elevated` | `#16161a` `(22,22,26)` | `#191d26` `(25,29,38)` | `#242536` `(36,37,54)` | `#1f2335` `(31,35,53)` | `#2c2a28` `(44,42,40)` | `#ffffff` `(255,255,255)` |
| `cursorline_bg` | `#141418` `(20,20,24)` | `#191d26` `(25,29,38)` | `#242536` `(36,37,54)` | `#202434` `(32,36,52)` | `#2c2a28` `(44,42,40)` | `#e7ebf2` `(231,235,242)` |
| `fg_primary` | `#eeeeee` `(238,238,238)` | `#e2e8f0` `(226,232,240)` | `#cdd6f4` `(205,214,244)` | `#c0caf5` `(192,202,245)` | `#ebdbb2` `(235,219,178)` | `#2c2f45` `(44,47,69)` |
| `fg_secondary` | `#a6a6ae` `(166,166,174)` | `#94a3b8` `(148,163,184)` | `#a6adc8` `(166,173,200)` | `#9aa5ce` `(154,165,206)` | `#bdae93` `(189,174,147)` | `#4c4f69` `(76,79,105)` |
| `fg_muted` | `#6c6c76` `(108,108,118)` | `#5c687e` `(92,104,126)` | `#6c7086` `(108,112,134)` | `#565f89` `(86,95,137)` | `#7c6f64` `(124,111,100)` | `#5c5f77` `(92,95,119)` |
| `border_subtle` | `#222227` `(34,34,39)` | `#222733` `(34,39,51)` | `#313244` `(49,50,68)` | `#272c3f` `(39,44,63)` | `#383432` `(56,52,50)` | `#d0d4de` `(208,212,222)` |
| `border_focus` | `#fab283` `(250,178,131)` | `#73b9ff` `(115,185,255)` | `#b4befe` `(180,190,254)` | `#7aa2f7` `(122,162,247)` | `#83a598` `(131,165,152)` | `#1e66f5` `(30,102,245)` |
| `normal_accent` | `#fab283` `(250,178,131)` | `#73b9ff` `(115,185,255)` | `#b4befe` `(180,190,254)` | `#7aa2f7` `(122,162,247)` | `#83a598` `(131,165,152)` | `#1e66f5` `(30,102,245)` |

#### `~/.vixrc` Additions (`crates/vix-core/src/config.rs`)
- **`tabline = true`** *(changed default from `false` to `true`)*: Shows the quiet 1-row Top Bar (`workspace` context + flat flush buffer/agent tabs) out of the box when `area.height >= 4`. Users who want zero top bar can set `tabline = false` in `~/.vixrc` or `:set showtabline=0` / `:set tabline!`.
- **`transparent_bg = false`** *(new boolean key, default `false`, toggleable via `:set transparent_bg!`)*: When `true`, `Theme::with_transparency(true)` maps `bg_crust`, `bg_mantle`, and `bg_base` to `Color::Reset` (and enables a faint `▏` sidebar separator in `border_subtle` since opaque shade separation is absent), while retaining `bg_surface0`, `bg_surface1`, `bg_elevated`, `cursorline_bg`, and `selection_bg` so active rows, cursorlines, and modals remain crisp.

---

### 5.2 Exact Cell-Grid Geometry & Synchronization (`layout.rs` ↔ `render.rs` ↔ `sync_viewport` ↔ `route_mouse_event`)

#### A. Outer Frame (`compute_workspace_areas_full`)
Unchanged outer vertical math, preserving tiny-terminal safety:
- `y = 0` (`height = 1` when `tabline && area.height >= 4`): `areas.tabline` (`bg_crust`).
- `y = content_y` (`height = workspace_height`):
  - `areas.explorer`: `Some(Rect::new(area.x, content_y, 28.min(area.width / 2), workspace_height))` when `sidebar_visible && area.width >= 20`.
  - `areas.workspace`: remaining right rectangle (`bg_base`).
- `y = area.bottom() - 2` (`height = 1` when `area.height >= 2`): `areas.status` (`bg_mantle`).
- `y = area.bottom() - 1` (`height = 1` when `area.height >= 1`): `areas.command` (`bg_crust`).

#### B. Quiet 1-Row Top Bar (`render_tabline`, `bg_crust`, Zero Pipe Separators)
1. **Left — Subtle Workspace Context (aligned with sidebar width `28` when sidebar is open, else compact):**
   - `"  {ws_name} "` (`fg_primary` bold) + `"{branch}"` (`fg_muted`) on `bg_crust` (zero heavy pills or brackets).
   - **Subtle Waiting Dot (only when `bg_urgent_count > 0`):** `" • {n}"` (`•` in `command_accent`, `{n}` in `fg_secondary`). Clicking the workspace name dispatches `OpenPicker(PickerKind::Workspaces)`; clicking `" • {n}"` opens `SidebarKind::Agents` (`InboxScope::AllWorkspaces`).
2. **Center — Flat Flush Buffer / Agent / Terminal Tabs (Active Workspace):**
   - **Active tab:** `bg_base` surface fill (melts directly into the editor canvas below with zero horizontal border, Zed-style!) + `"  {title}{dirty}  "` (`fg_primary`, `dirty` is `" •"` in `command_accent` or `" *"` in `ascii`).
   - **Inactive tabs:** `bg_crust` + `fg_muted`, separated purely by whitespace (`"   • {agent_title}   "` with colored state dot, `"   {file}   "` — **zero `|` separators**).
3. **Right — Minimal Workspace Counter:** `"{idx}/{total} ws  "` in `fg_muted` when `total > 1` *(where `total` is the count of **live session workspaces** in `open_order`, not cold registry entries — `[Controller Call]`)*.

#### C. Borderless Docked Left Sidebar (`compute_sidebar_layout(exp_rect: Rect, transparent_bg: bool) -> SidebarLayout`)
Replaces the 4-sided `Block` box on `exp_rect` with pure `bg_mantle` surface separation:
- **Zero Border Columns by Default:** In standard opaque mode (`!transparent_bg`), `bg_mantle` meets `bg_base` directly with **zero `│` / `▏` border column**, giving `usable_w = exp_rect.width` (+2 columns wider than v0.5.0!). When `transparent_bg == true`, column `exp_rect.right().saturating_sub(1)` renders a faint `▏` in `border_subtle` (`usable_w = exp_rect.width.saturating_sub(1)`).
- **Row 0 (`tabs_row: Option<Rect>` when `exp_rect.height >= 2`):** Quiet lowercase switcher on `bg_mantle`:
  - `"  ws   files   git   inbox"` — active tab gets `" {name} "` on `bg_surface0` (`fg_primary` bold); inactive tabs stay `fg_muted`; `inbox` appends a single warm dot `"•"` (`"*"` in `ascii`) when any workspace has an attention-needing session.
- **Row 1 (`breathing_row` when `exp_rect.height >= 3`):** Empty `bg_mantle` breathing row (or compact inline filter indicator only when non-default scope/filter is active — **no** `── URGENCY SORT ──` or stacked `Scope:` subheader clutter).
- **List Body (`body: Rect`):**
  - When `exp_rect.height >= 4`: `Rect::new(exp_rect.x, exp_rect.y + 2, usable_w, exp_rect.height - 3)` with 1 bottom row (`exp_rect.bottom() - 1`) reserved for calm OpenCode-style two-tone key hints (`"  w worktree  a add"`). When `exp_rect.height <= 3`, footer is omitted so list rows are never starved.
  - All sidebar scroll math in `sync_viewport` and mouse row hit-testing in `route_mouse_event` call `compute_sidebar_layout` directly.

#### D. Split Hairlines, Gutter Whitespace & Conditional Split Headers (`SplitNode` + `compute_pane_layout`)
1. **1-Cell Vertical Split Hairline in `SplitNode` (`crates/vix-core/src/layout_tree.rs`):**
   - Update `SplitNode::collect_rects` for `SplitAxis::Vertical` (`area.width >= 3`) to reserve `1` column (`x = area.x + first_w, width = 1`) between `first` and `second`, exposed via `SplitNode::compute_dividers(&self, area: LayoutRect)` and painted by `render.rs` as a continuous `▏` (`U+258F`) in `border_subtle` on `bg_base`.
   - For `SplitAxis::Horizontal`: **0 extra divider rows** — when `pane_count > 1`, each split's 1-row header (`bg_mantle` on inactive splits / `bg_base` with subtle top tint) cleanly separates stacked splits.
2. **Canonical `PaneInnerLayout` (`crates/vix-tui/src/layout.rs`):**
   ```rust
   #[derive(Debug, Clone, PartialEq, Eq)]
   pub struct PaneInnerLayout {
       pub pane: Rect,
       pub header: Option<Rect>, // Some(1 row) ONLY when show_header && pane.height >= 2
       pub content: Rect,        // Full width `pane.width`, height `pane.height - header_h`
       pub gutter: Rect,         // Sign col + right-aligned digits + 2 spaces (NO `│` pipe!)
       pub text: Rect,           // Code canvas to the right of `gutter` inside `content`
       pub gutter_digits: usize,
   }
   ```
   - **Zero Single-Pane Header Duplication:** `show_header` is `pane_count > 1 || state.git.active`. When editing a single unsplit buffer (`pane_count == 1`), `header = None` and `content = pane_rect` — giving a completely uninterrupted canvas from top tab bar to statusbar! When `show_header && pane_rect.height >= 2`, `header = Some(1 row)` renders a quiet path/session label (`"  crates/vix-core/src/workspace_hub.rs"` + right-aligned muted diagnostic summary or `"live"`).
   - **Pipe-Free Gutter:** Drop the `│` vertical line after line numbers! Format becomes `"{sign}{num:>w$}  "` (`gutter_width = (gutter_digits as u16 + 3).min(content.width)`), where `sign` is `" "` or a subtle colored `"•"` (`"E"`/`"W"` in `ascii`) for LSP diagnostics.
3. **Exact 3-Way Parity (`render.rs`, `terminal.rs::sync_viewport`, `lib.rs::route_mouse_event`):**
   - `render.rs`, `terminal.rs::sync_viewport`, and `lib.rs::route_mouse_event` all call `compute_pane_layout(pane_rect, show_header, line_count, line_numbers_enabled)` so editor viewport size, PTY `cols × rows`, and mouse `(col, row)` translation can never drift.

#### E. Borderless Modals, Quiet Statusbar & Minimal Startup Screen (OpenCode Signature)
1. **`cursorline_bg` & `fg_primary` Canvas Fill:**
   - Fill `areas.workspace` with `Style::default().bg(theme.bg_base).fg(theme.fg_primary)` at start of frame.
   - In the active editor pane when `matches!(state.mode, Mode::Normal | Mode::Insert)`, apply `theme.cursorline_bg` across `gutter` and `text` on the cursor line and render the active line number in `fg_primary` + `Modifier::BOLD`.
2. **Dimmed-Backdrop Borderless Modals (`dim_backdrop`):**
   - Before rendering any floating modal (`Mode::Picker`, `Mode::GlobalSearch`, `Mode::LspPicker`, sidebar/git/worktree prompts, terminal comment popup), apply `Modifier::DIM` (and `bg_crust` when `!transparent_bg`) across the full viewport.
   - Render the modal as a **borderless `bg_elevated` surface** (zero `╭───╮` wireframe borders!) with `2`–`3` cols internal horizontal padding and `1` row top/bottom breathing room:
     - Header row: bold title on the left + muted `"esc"` on the right.
     - Input row: clean `bg_surface0` bar (`"  > {query}"`).
     - Selected result row: full-width highlight bar (`theme.normal_accent` with high-contrast dark/light fg, or `bg_surface1` + `▎` accent bar).
     - Footer row: OpenCode two-tone key hints (`"↵"` in `fg_secondary` + `" switch"` in `fg_muted`).
   - Attention toasts similarly render as a compact 2-row **borderless `bg_surface0` banner** with a `▎` warm left edge, inset 2 columns from the top-right of `areas.workspace` so they never straddle split dividers.
3. **Quiet Statusbar + Contextual Two-Tone Footer:**
   - `areas.status` (`bg_mantle`): typographic mode label (`"  NORMAL  "` in bold mode accent on `bg_mantle` — **not** an inverted neon block!) + buffer label + right-aligned muted LSP server / `line:col`.
   - `areas.command` (`bg_crust`): when `:command` / `/search` / status message is inactive, renders calm contextual OpenCode-style hints (`"  spc w"` in `fg_secondary` + `" workspaces   "` in `fg_muted`, adapting to current mode).
4. **Minimal Typographic Startup Screen (`view.show_welcome`):**
   - Centered `max_width = 62` borderless layout on `bg_base`:
     - Clean typographic header: `vix  vi express · v0.6.0` (`vix` bold `fg_primary`, subtitle `fg_muted`).
     - Subtle 2-row `bg_mantle` quick-start block with `▎` accent bar showing current `root_dir · branch`.
     - **Recent Workspaces (`1`–`5`):** clean 1-line rows (`1  vix   ~/dev/vix   main`, showing `"• 1 waiting"` in warm amber if active).
     - Single muted keybind row (`spc ff files   spc fg grep   spc w workspaces   spc a inbox`).

---

## 6. Part 2 Spec — `WorkspaceHub`, Workspaces Sidebar, Git Worktrees & Global Agent Inbox

### 6.1 Eliminating Process `current_dir()` Assumptions (`AppState.root_dir`)

Add `pub root_dir: PathBuf` to `AppState` (`crates/vix-core/src/app.rs`) and constructor `AppState::new_in(root_dir: PathBuf, buffers: Vec<Buffer>, config: &Config) -> Self` (`AppState::new` / `AppState::from_buffers` resolve `std::env::current_dir()` once at construction for backward compatibility with all existing tests).

- **`[Controller Call]` CLI Startup `root_dir` Normalization:** In `crates/vix/src/main.rs::build_startup_state`, resolve any CLI file path arguments against literal `std::env::current_dir()` **first**, then normalize `initial_state.root_dir`:
  - If `vix <dir>` was passed: canonicalize `<dir>` (or upward Git worktree/repo root if `<dir>` is inside a Git worktree).
  - Else if launch `cwd` is inside a Git repo/worktree (detected via lightweight upward `.git` dir/file walk, zero subprocesses, ignoring `.git/` internal edit paths like `.git/COMMIT_EDITMSG`): use that enclosing Git worktree/repo root so launching from `crates/vix-core` never fractures one repo into multiple `WorkspaceId`s.
  - Otherwise keep canonicalized launch `cwd`.

Add `pub fn resolve_path(&self, path: &Path) -> PathBuf` on `AppState`:
- Expands leading `~` via `expand_tilde(path)`.
- Returns `expanded` if `expanded.is_absolute()`, else `self.root_dir.join(expanded)`.

Replace **all 12 `std::env::current_dir()` call sites** plus implicit relative-path sites with `self.root_dir` / `self.resolve_path(...)`:
1. `crates/vix-core/src/app.rs:809` — LSP definition external-file check (`!path.starts_with(&self.root_dir)`).
2. `crates/vix-core/src/app.rs:1156` — `ExplorerState::new(root_dir.clone())`.
3. `crates/vix-core/src/app.rs:1162` — `LspManager::new(config.lsp.clone(), root_dir.clone())`.
4. `crates/vix-core/src/app.rs:1297` — `resolve_abs_path(&self, path)` using `&self.root_dir`.
5. `crates/vix-core/src/app.rs:1987` — `resolve_terminal_review_store_path` fallback `&self.root_dir`.
6. `crates/vix-core/src/app.rs:3169` — `Command::ToggleGit` fallback `self.root_dir.clone()`.
7. `crates/vix-core/src/app.rs:4561` — `Command::OpenFile` resolves `let resolved = self.resolve_path(&path)` before `canonicalize` AND passes `&resolved` to `Buffer::open_or_new(&resolved)`!
8. `crates/vix-core/src/app.rs:5875` — `Command::SplitPane` resolves `let resolved = self.resolve_path(&p)` before `canonicalize` AND `Buffer::open_or_new(&resolved)`.
9. `crates/vix-core/src/app.rs:6242` — `PickerKind::Files` calls `self.open_file_picker_in(&self.root_dir)`.
10. `crates/vix-core/src/app.rs:6453` — `Command::OpenGlobalSearch` calls `self.open_global_search_in(self.root_dir.clone(), initial_query)`.
11. `crates/vix-core/src/app.rs:10781` — `format_full_buffer_for_path` CLI formatter `cwd = self.root_dir.clone()`.
12. `crates/vix-tui/src/render.rs:4246` — `render_lsp_picker` passes `Some(state.root_dir.as_path())`.
13. **Implicit relative-path sites also routed via `self.root_dir`:**
    - `Command::SaveFile` (`app.rs:4748`) and `export_terminal_scrollback`: resolve relative `save_path` via `self.resolve_path(p)`.
    - `Command::OpenTerminal` (`app.rs:7938`): spawn PTY in `Some(self.root_dir.as_path())` (or `explorer.root` if inside directory).
    - `complete_ex_path(input, &self.root_dir)` (`crates/vix-core/src/prompt.rs`): scan relative path completions against `&self.root_dir` rather than `Path::new(".")`!

---

### 6.2 `WorkspaceHub` Data Model & API Boundary (`crates/vix-core/src/workspace_hub.rs`)

```rust
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WorkspaceId(pub String); // deterministic 8-hex fnv/sha256 prefix of canonical root_dir, e.g. "ws_7f3a91c2"

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WorkspaceKind {
    Local,
    Worktree { parent_repo: PathBuf },
    // Reserved for M10c: RemoteSsh { host: String, remote_path: String }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceRecord {
    pub id: WorkspaceId,
    pub name: String,                  // custom name or directory basename
    pub root_dir: PathBuf,             // canonicalized path
    pub kind: WorkspaceKind,
    pub branch_hint: Option<String>,   // cached lightweight HEAD branch name
    pub pinned: bool,
    pub last_opened_unix: u64,
}

pub struct WorkspaceHub {
    active_id: WorkspaceId,
    active: AppState,
    parked: BTreeMap<WorkspaceId, AppState>,
    open_order: Vec<WorkspaceId>,      // stable session ring order for ]w/[w & {idx}/{total} ws
    records: Vec<WorkspaceRecord>,     // MRU + pinned registry (used by <leader>fw & Welcome)
    store_path: Option<PathBuf>,       // None in tests; Some(~/.local/state/vix/workspaces.json) in CLI
    config: Config,
    pub inbox_scope: InboxScope,       // AllWorkspaces (default) | CurrentWorkspace
    pub workspaces_sidebar: WorkspacesSidebarState,
    pub global_toast: Option<GlobalAttentionToast>,
}
```

#### Core Lifecycle & Slot Semantics
1. **Cold vs Live Slots (Instant Startup):**
   - At CLI launch, `WorkspaceHub::open_startup(initial_state, config, store_path)` loads `workspaces.json` metadata (~100µs), registers/updates the startup `initial_state.root_dir` as `active`, and leaves all other saved `WorkspaceRecord`s **Cold** (not in `parked`).
   - Lightweight git branch hints for `records` read `<root>/.git/HEAD` (or gitdir file for worktrees) directly via `fs::read_to_string` (zero `git` subprocess spawns on startup!).
   - First switch to a `Cold` `WorkspaceRecord` constructs `AppState::new_in(record.root_dir.clone(), vec![Buffer::empty()], &self.config)`, syncs shared session state, and swaps it into `active`.
   - Switching away from an already-opened workspace parks its `AppState` in `self.parked` — keeping its open buffers, split layout, undo stacks, running PTYs/agents, and `LspManager` servers **live in the background**!
2. **Shared Session State Sync Across Swaps (`sync_shared_state`):**
   - Before swapping `outgoing` → `parked` and `incoming` → `active`, copy global user/session properties from `outgoing` to `incoming`: `theme_name`, `icon_style`, `tabline`, `transparent_bg`, `clipboard` mode, `registers` (so `y` in Workspace A and `p` in Workspace B works seamlessly!), and `global_search_history`.
   - On `:reload` / `:colo` Ctrl+s: reload `self.config` and call `slot.apply_config(&self.config)` across `active` and all `parked` slots.
3. **Cross-Workspace Background Polling (`poll_background`):**
   - `WorkspaceHub::needs_background_poll(&self) -> bool` checks `self.active.needs_background_poll() || self.parked.values().any(AppState::needs_background_poll)`.
   - `WorkspaceHub::poll_background(&mut self) -> bool` polls `self.active.poll_background()` and each `(ws_id, slot)` in `self.parked`.
   - If a `parked` slot produces a new `slot.attention_toast.take()`, `WorkspaceHub` promotes it into `self.global_toast = Some(GlobalAttentionToast { workspace_id: ws_id, workspace_name, toast })` so the user immediately sees `⚠ [vix-wt] claude: Allow bash cargo test? · ]a jump` while editing in another repo!
4. **Dirty-Buffer & Multi-Workspace Quit Guards (`:q`, `:qa`, `:qa!`, `:wqa`):**
   - `:q` (`Command::Quit { force }`):
     - If `active.pane_count() > 1`: closes active pane (unchanged).
     - Else if `parked.is_empty()`: checks `active.any_doc_dirty()` (unless `force`), then returns `DispatchOutcome::Quit` (100% identical to single-workspace `vix`!).
     - Else (`!parked.is_empty()`): if `!force && active.any_doc_dirty()`, shows `E37`. If `!force && active.has_live_terminals()`, parks `active` and switches to the MRU live workspace in `parked` with status message `"Parked workspace '{}' (live session running · use :qa to quit all)"`; otherwise drops `active` cleanly and focuses the MRU live workspace in `parked`.
   - `:qa` (`Command::QuitAll { force }`):
     - Checks `any_doc_dirty()` across `active` AND every `parked` `AppState`. If a parked workspace `ws` has a dirty buffer `buf_name` and `!force`, blocks quit with:
       `"E37: Unsaved changes in workspace '{}' ({}) — <leader>fw to review or :qa! to override"`.
     - `:wqa` (`Command::WriteQuitAll`): dispatches `Command::WriteAll` across `active` and all `parked` slots; exits if zero dirty buffers remain anywhere.
     - On `DispatchOutcome::Quit` or `Drop` of `WorkspaceHub`: every `AppState` in `active` and `parked` drops cleanly, running `TerminalSession::drop` (kill + wait) and `LspManager::drop` (shutdown + kill + wait) with zero orphan processes.

---

### 6.3 Persistence (`workspaces.json`) & Strict Test Isolation

- **Default Path Resolution:** `$XDG_STATE_HOME/vix/workspaces.json` if `XDG_STATE_HOME` is non-empty, else `$HOME/.local/state/vix/workspaces.json`.
- **Test Isolation Rule:** `WorkspaceHub::from_single(state: AppState)` sets `store_path: None` (zero disk I/O). Persistence unit/integration tests pass `Some(temp_dir.join("workspaces.json"))` explicitly.
- **Atomic Persistence:** Write pretty JSON to `workspaces.json.tmp.<pid>` in the parent directory (creating parent dirs `0700`/`create_dir_all`), `sync_all`, and `fs::rename` over `workspaces.json`. Corrupt or unknown-version files log a non-fatal status warning and start with an empty registry rather than crashing `vix`.
- **`[Controller Call]` Auto-Registration Hygiene & Eviction Cap:** `open_startup` only persists a startup directory into `workspaces.json` when it is a Git repo/worktree root, an explicit `vix <dir>` directory argument, or already present in `records` (plus explicit `:ws add` / `<leader>w` `a`). Ad-hoc `$EDITOR` invocations (`git commit` `.git/COMMIT_EDITMSG`, `$HOME`, `/tmp` files) run in `active` for the session without polluting `workspaces.json`. Unpinned `records` are capped at `25` by MRU (`pinned: true` entries are never auto-evicted).

---

### 6.4 Workspaces Sidebar (`<leader>w`), `<leader>fw` Picker & 1-Key Git Worktrees (`w`)

1. **Modes, Enums & Keybindings (`crates/vix-core/src/key.rs`, `command.rs`):**
   - Extend `SidebarKind` with `Workspaces` and `Mode` with `WorkspacesSidebar`.
   - Extend `PickerKind` with `Workspaces`.
   - Make all 4 sidebar shortcuts symmetric 2-state tab toggles from Normal mode AND from inside any sidebar mode:
     - `<leader>w` → `Command::ToggleWorkspacesSidebar`
     - `<leader>e` → `Command::ToggleExplorer` *(fix existing quirk where `<leader>e` closed Git/Agents instead of switching to Files!)*
     - `<leader>g` → `Command::ToggleGit`
     - `<leader>a` → `Command::ToggleAgentsPanel`
   - Inside any focused sidebar (`WorkspacesSidebar`, `Explorer`, `GitSidebar`, `AgentsSidebar`), pressing **`H` / `L`** cycles the active docked sidebar tab left/right (`Workspaces ↔ Files ↔ Git ↔ Inbox`).
   - Global workspace navigation from Normal mode:
     - `<leader>fw` → `Command::OpenPicker(PickerKind::Workspaces)` (sorted by blocked-agent urgency + MRU, with right-hand workspace summary preview in wide terminals!).
     - `]w` / `[w` → `Command::NextWorkspace` / `Command::PrevWorkspace` *(cycles **live session workspaces** in stable `open_order` so repeated `]w` visits every open workspace without waking cold disk entries or MRU ping-ponging; `<leader>fw` and `<leader>w` open cold entries — `[Controller Call]`)*.
   - Ex commands:
     - `:ws` / `:workspace` → opens `PickerKind::Workspaces`
     - `:ws <name-or-path>` → switches to matching workspace by name, or adds & opens `<path>` if it is a directory on disk
     - `:ws add <path>` → registers directory & switches to it
     - `:ws wt <branch> [base]` → creates git worktree `<repo>/.worktrees/<slug>` (optional `<base>` ref) & switches to it
     - `:ws close[!]` → closes active workspace slot (if multiple slots open)

2. **Workspaces Sidebar (`Mode::WorkspacesSidebar`) Actions:**
   - Grouped under calm lowercase section labels **`  projects`** and **`  worktrees · {repo}`** (zero ASCII `────` dashes!). Each 1-line row displays: `▎ ` left accent bar on `bg_surface0` when selected (or `"  "` otherwise), clean dot (`•` warm amber = waiting, `•` accent = active, `·` muted = clean/cold), workspace name, and right-aligned muted branch or waiting summary (`"1 waiting"`).
   - Keys in `Mode::WorkspacesSidebar`:
     - `j` / `k` / `gg` / `G`: navigate rows
     - `Enter` / `l`: switch to selected workspace (and focus editor)
     - `a`: prompt **Add Workspace Folder** (`PromptState` with `~` + directory path completion)
     - `w`: prompt **New Git Worktree** (scoped to the selected workspace's git common repo root)
     - `r`: prompt **Rename Workspace** (sets custom display `name` in `WorkspaceRecord`)
     - `p`: toggle `pinned`
     - `x` / `d`: remove/close prompt:
       - For `WorkspaceKind::Local`: `Unregister '<name>' from workspace list? (files on disk are untouched) [y/N]`.
       - For `WorkspaceKind::Worktree`: `[u] Unregister from list  [D] Delete worktree (.worktrees/<slug>)  [Esc] Cancel` (`D` runs `git worktree remove <path>` and refuses cleanly if uncommitted changes exist unless confirmed).
     - `q` / `Esc`: `q` closes sidebar; `Esc` returns focus to editor.

3. **1-Key Git Worktree Creation (`WorktreeManager` in `crates/vix-core/src/worktree.rs`):**
   - Given `repo_root` (resolved from the first `worktree <path>` entry of `git worktree list --porcelain` so pressing `w` while *already inside* a worktree creates sibling worktrees under the main repo checkout's `.worktrees/`, never nested `.worktrees/.worktrees/`, and works cleanly under `git init --separate-git-dir`!):
   - Slug sanitization: `feat/m10a-ui` → directory `<main_repo>/.worktrees/feat-m10a-ui` (replaces `/`, whitespace, and non-`[A-Za-z0-9._-]` with `-`; rejects empty, `.` or `..`).
   - **Zero-noise Git ignore hygiene:** Checks `git check-ignore -q .worktrees`; if not ignored, appends `.worktrees/` to `<git-common-dir>/info/exclude` so `.worktrees/` never appears as untracked noise in `git status` and never dirties tracked `.gitignore`!
   - **Base ref (`<start-point>`) selection (`[Controller Call]`):** When creating a new branch (`-b <branch> <start-point>`), defaults `<start-point>` to the **selected/active workspace's `HEAD`** (so creating a stacked worktree from an existing feature worktree branches off that feature, while creating from `main` branches off `main`), with `Tab` in the New Worktree modal toggling `Base: HEAD (<current_branch>)` ↔ `Base: origin/main` (when `origin/main` exists; existing local branches automatically omit `-b`), and `:ws wt <branch> [base]` accepting an explicit `[base]` ref.
   - Executes `std::process::Command::new("git")` directly (never via `/bin/sh -c`) with `.current_dir(&main_repo)`.
   - **`Ctrl+a` ("Create & Spawn Agent"):** In the New Worktree modal, pressing `Ctrl+a` creates the worktree, switches into the new workspace, and immediately opens the New Agent prompt (`AgentsPromptKind::NewAgent`) so spinning up an isolated branch + coding agent takes 3 seconds!

---

### 6.5 Global Agent Inbox (`<leader>a`) & Cross-Workspace Jump

1. **`InboxScope` & `GlobalSessionEntry` (`crates/vix-core/src/agents_panel.rs`):**
   - Add `pub enum InboxScope { AllWorkspaces, CurrentWorkspace }` (default: **`AllWorkspaces`**).
   - Extend `SessionEntry` with:
     ```rust
     pub workspace_id: WorkspaceId,
     pub workspace_name: String,
     pub is_current_workspace: bool,
     ```
   - `WorkspaceHub::rebuild_global_inbox()` collects `SessionEntry` snapshots from `self.active` and every slot in `self.parked` (filtering to `self.active_id` when `inbox_scope == InboxScope::CurrentWorkspace`), then sorts globally by `(entry.status.sort_rank(), !entry.needs_attention, !entry.is_current_workspace, entry.doc_id.0)`.
2. **Restrained Inbox Row Rendering (`render_agents_sidebar`):**
   - Grouped under calm lowercase labels (`  waiting for input`, `  active`, `  idle`) with blank breathing rows instead of dashed headers.
   - Non-selected active/idle sessions render as crisp **1-line** rows: `"  {dot} {title}"` + right-aligned `"{workspace_name}  "` in `fg_muted` (`dot` is `•` in `command_accent` when waiting/blocked, `•` in `normal_accent` when working, `✓` in `diff_add_fg` when done, `·` in `fg_muted` when idle).
   - **Focused or `Blocked` (`needs_attention`) rows** highlight on `bg_surface0` with a continuous `▎` left accent bar and expand at most **1 muted subtitle line** (`"▎ {truncated_status_msg}"`) when `status_msg` is non-empty — zero noisy `[perm]` brackets or fake progress bars!
3. **Cross-Workspace Actions:**
   - `Tab` inside `Mode::AgentsSidebar`: toggles `InboxScope::AllWorkspaces` ↔ `InboxScope::CurrentWorkspace` (`f` continues cycling `All` / `Agents` / `Terminals`).
   - `Enter` (`Command::AgentsOpenSelected`): calls `WorkspaceHub::jump_to_session(entry.workspace_id, entry.doc_id)`:
     - If `entry.workspace_id != self.active_id`, swaps `active` to `entry.workspace_id` first.
     - Focuses an existing split pane displaying `entry.doc_id` if visible, else switches `active_pane` to `entry.doc_id`, clears `needs_attention` & matching `global_toast`, and focuses the session!
   - `R` (restart/resume) and `x`/`d` (kill) and `r` (rename) in `Mode::AgentsSidebar` operate cleanly on `(entry.workspace_id, entry.doc_id)` whether the session lives in `active` or in `parked`!
   - **`]a` / `[a` from Normal mode (`Command::JumpUrgentAgent { next: bool }`):** Jumps immediately to the highest-priority `Blocked` / `needs_attention` session across all workspaces (or cycles working agents if none are blocked) in a single chord without opening the sidebar.

---

### 6.6 Agent & Terminal File-Link Click / `gf` → Right-Side File Preview Pane

When collaborating with coding agents, agent output constantly references files (`crates/vix-core/src/app.rs:146`, `Updated src/render.rs`, `[app.rs](file:///.../app.rs#L146-L152)`, `a/crates/...`, or OSC 8 terminal hyperlinks). Clicking or pressing `gf` on any file reference inside a Terminal or Agent pane opens it directly in a **Right-Side Preview Split** beside the agent:

1. **Path & Hyperlink Extraction (`crates/vix-core/src/terminal_buf.rs`):**
   - **OSC 8 Hyperlinks:** Capture `cell.hyperlink()` (`file://` URI, percent-decoded, with optional `#L<line>` / `#L<line>C<col>` fragment) onto `TermCell` / `TerminalSession::file_link_at_viewport(col_1based, row_1based)` and `file_link_under_vi_cursor()`.
   - **Plain-Text Path + `:line(:col)` Parser (`extract_file_target_at`):**
     - Reconstruct the logical (soft-wrap-joined!) terminal line around `(col, row)` so paths wrapped across narrow agent split widths still resolve cleanly!
     - Extract path-like spans around the clicked/cursor column, stripping surrounding quotes, backticks, parentheses, brackets, Markdown `[label](file://...)` wrappers, trailing punctuation (`.`, `,`, `;`, `)`), and unified-diff `a/` or `b/` prefixes when the stripped path exists.
     - Parse optional suffixes: `:146`, `:146:28`, `(146,28)`, `#L146`, `#L146-L152`, `#L146C28` → `(path_str, Option<usize> /* 1-based line */, Option<usize> /* 1-based col */)`.
     - Resolve against `(session.meta.launch_cwd / cwd) -> AppState.root_dir` (plus `~` expansion), verifying `resolved.is_file()` (and canonicalizing safely) so arbitrary words in terminal output never false-trigger file opens!
2. **Mouse & Keyboard Triggers (`crates/vix-core/src/app.rs` + `crates/vix-tui`):**
   - **Mouse Click in Agent / Terminal Pane:**
     - `Ctrl+LeftClick` / `Alt+LeftClick`: **always** checks `file_target_at` first (even when a full-screen TUI agent has `TermMode::MOUSE_MODE` enabled) and opens in the Right-Side Preview Pane without forwarding the click to the PTY.
     - Plain `LeftClick`:
       - In `Mode::Normal` (scrollback mode) or when `!session.mouse_mode_active()` (standard primary-screen CLI agents & shells): checks `file_target_at` on `MouseKind::Down(MouseButton::Left)` and opens the Right-Side Preview Pane!
       - Even when `session.mouse_mode_active()` is true (alt-screen agent TUIs): if `(col, row)` hits an explicit OSC 8 `file://` hyperlink or a verified existing file path under `AppState.root_dir`, opens the Right-Side Preview Pane!
     - Visual hover cue: OSC 8 hyperlinks and underlined paths render with subtle underline styling.
   - **Keyboard (`gf` in Terminal `Mode::Normal`):**
     - Pressing `gf` while focused on a Terminal/Agent pane in `Mode::Normal` resolves `file_link_under_vi_cursor()` and opens it in the Right-Side Preview Pane (`Command::OpenTerminalFileLink { split_preview: true }`).
3. **Dedicated Right-Side Preview Pane & Transient Buffer Lifecycle (`AppState`):**
   - `AppState` tracks `preview_pane: Option<PaneId>` and `preview_doc: Option<DocId>`:
     - **Split Reuse (No Split Explosion):**
       - If `preview_pane` is still open in `self.layout` (and `!= source_pane`), reuse `preview_pane`.
       - Else create a vertical split to the **right** of the Agent/Terminal pane (`SplitAxis::Vertical`, ratio `0.48` agent left / `0.52` file preview right) and record `self.preview_pane = Some(right_pane_id)`.
     - **Transient Preview Buffer Replacement:**
       - If the target file is already open in an existing `DocId`, display that `DocId` in `preview_pane` without marking it transient.
       - Otherwise open the file as `self.preview_doc = Some(new_doc_id)`: clicking a *different* file in the agent pane while the previous `preview_doc` is still unmodified (`!buffer.is_dirty()`) **replaces** `preview_doc` in-place rather than accumulating 20 read-only tabs!
       - Any buffer mutation (entering `Mode::Insert` and editing, `:w`, etc.) clears `self.preview_doc` ("promotes" it to a permanent open buffer, rendered in italic on the tabline/split header + `"preview"` muted right badge while transient).
     - **Jump, Center & 1-Key Dismiss:**
       - Moves cursor to `(line.saturating_sub(1), col.saturating_sub(1))`, centers viewport (`zz`), triggers the subtle post-jump line highlight, and focuses `preview_pane` in `Mode::Normal` so `j`/`k`/`gd`/`K` work immediately — while pressing **`q`** inside an unmodified `preview_pane` closes the preview split (and transient `preview_doc` if unreferenced elsewhere) and returns focus straight back to the Agent pane!

---

## 7. Suggested Multi-PR Delivery Breakdown Within Milestone 10a

To keep PRs focused, reviewable, and independently green per `AGENTS.md`:

1. **PR 1 — OpenCode + Zed Visual Design System (`feat(vix-tui): borderless surface elevation, pipe-free gutter, and elevated modals`):**
   - Upgrade `Theme` with all 12 surface/text/border/cursorline tokens across all 6 themes (`opencode`, `default` *Vix Obsidian*, `catppuccin-mocha`, `tokyo-night`, `gruvbox`, `catppuccin-latte`) + `transparent_bg` & `tabline = true` in `Config`.
   - Implement `PaneInnerLayout` (pipe-free gutter + conditional split-only `header`), 1-cell vertical `▏` split hairlines in `SplitNode`, borderless `bg_mantle` docked sidebar, `cursorline_bg`, borderless `dim_backdrop` elevated modals, two-tone contextual footer hints, and full `sync_viewport` + `route_mouse_event` parity tests.
2. **PR 2 — `AppState.root_dir`, `WorkspaceHub`, Persistence & `<leader>fw` (`feat(workspace): local multi-workspace hub, persistence, and fuzzy switcher`):**
   - Replace all 12 `std::env::current_dir()` call sites + relative path completions/open/save with `AppState.root_dir`.
   - Implement `WorkspaceHub` (`active` + `parked` + cold `WorkspaceRecord` registry), atomic `workspaces.json` store with strict test isolation, `:ws` Ex commands, `]w`/`[w`, `<leader>fw` (`PickerKind::Workspaces`), Top Bar Workspace Pill, Welcome Dashboard recent workspaces, and cross-workspace `:q`/`:qa`/`:wqa` guards.
3. **PR 3 — Workspaces Sidebar, 1-Key Git Worktrees, Global Agent Inbox & Agent File-Link Preview (`feat(agents): workspaces dock, worktrees, global inbox, and file-link preview split`):**
   - Add `SidebarKind::Workspaces` (`<leader>w`), quiet 4-tab sidebar switcher (`ws | files | git | inbox` via `H`/`L` + mouse clicks), and `WorktreeManager` (`w` borderless modal + `.git/info/exclude` hygiene + `Ctrl+a` create-and-spawn-agent).
   - Upgrade `<leader>a` into the **Global Agent Inbox** (`Tab` scope toggle, clean 1-line rows expanding a 2nd `▎` subtitle line when waiting/focused, cross-workspace `poll_background` borderless toast alerts, `Enter` cross-workspace jump, and `]a`/`[a` urgent-agent jump).
   - Implement **Agent/Terminal File-Link Click & `gf` → Right-Side Preview Pane** (soft-wrap-aware path + `:line:col` + OSC 8 `file://` extraction, reusable `preview_pane`, transient `preview_doc` replacement, `q` 1-key dismiss) + update `README.md`, `man/vix.1`, `:help`, and `skills/vix/SKILL.md`.

---

## 8. What's Left to the Builder

- Exact method split between `AppState` and `WorkspaceHub` for routing workspace-level `Command` variants (`ToggleWorkspacesSidebar`, `SwitchWorkspace`, `CreateWorktree`, `JumpUrgentAgent`) vs delegating buffer-local commands straight to `self.active.dispatch(cmd)`.
- Exact truncation thresholds on narrow widths (`20..40` cols) for the Top Bar Workspace Pill, 4-tab segmented sidebar header, and 2-row Inbox cards (must never panic down to `0x0`).
- Updating existing `layout.rs`, `terminal.rs`, and `render.rs` unit test assertions that previously expected `78x20` (`width - 2`, `height - 2` 4-sided borders) to assert the new `80x20` / `80x21` borderless-pane + 1-row-header geometry.
