pub const HELP_TOPICS: &[&str] = &[
    "agents",
    "buffers",
    "colorscheme",
    "commands",
    "config",
    "daemon",
    "detach",
    "diagnostics",
    "editing",
    "explorer",
    "format",
    "git",
    "lsp",
    "modes",
    "motions",
    "options",
    "perf",
    "picker",
    "registers",
    "relativenumber",
    "rnu",
    "search",
    "skill",
    "splits",
    "substitute",
    "syntax",
    "tabline",
    "tabs",
    "telemetry",
    "terminal",
    "theme",
    "transparent_bg",
    "visual",
    "vixd",
    "vixrc",
    "windows",
    "workspaces",
    "wrap",
    "zoom",
];

pub const HELP_TEXT: &str = r#"*vix-help*
Welcome to Vix!

*modes* *colorscheme* *theme*
Modes & Color Themes:
  :theme / :colorscheme / :colo          Open interactive theme picker (live preview)
    Enter: apply · Ctrl+s: save to ~/.vixrc · Esc: cancel
  :theme <name> / :colorscheme <name> / :colo <name>
    Apply theme directly (supports Tab completion)
  Built-in themes: default (Vix Obsidian), opencode, catppuccin-mocha, catppuccin-latte, tokyo-night, gruvbox
  Terminal transparency: :set transparent_bg (:set trans / :set transbg) preserves terminal background on base layers

*motions*
Navigation: h/j/k/l, w/b/e/ge, {}/H/M/L/g_, f/F/t/T/;/,, %, Jump List, Marks, :42
Visual line navigation: gj (down visual row), gk (up visual row)
Matching brackets: automatic highlighting for (), [], {} pairs in Normal & Insert modes

*editing*
Insert + Auto-Indent, Smart 4-space soft-tab Backspace, Operators (including dj/dk/cj/ck/dh/dl),
Text Objects, Quick Edits (~/r/J/D/C/Y/s/S/p/P/gp/gP/Ctrl+a/Ctrl+x/.), Undo/Redo
  gp / gP               Paste and leave cursor immediately after pasted text
  Backspace (Insert)    Smart soft-tab dedent (removes up to 4 spaces to previous tab stop)

*visual*
Visual (v), V-Line (V), Visual-Block (Ctrl+v I/A/c/d/y/~/r, blockwise p/P), o, gv
Visual paste: p/P replaces the visual selection

*registers*
"", "a–"z, "A–"Z, "+ OSC 52 system clipboard
  clipboard = "unnamedplus" (or "unnamed") in ~/.vixrc or :set clipboard=unnamedplus
  automatically syncs default unnamed yanks to the system clipboard via OSC 52.
  Every yank displays a concise status notification (with (+clipboard) when synced).

*search* *substitute*
In-Buffer Search & Substitute:
  /, ?, *, #, n/N, :noh, :s, :%s, :'<,'>s

Unified Global Search (Project Files, Open Buffers, Live Agents & Terminals):
  <leader>fg            Open interactive unified search modal with live preview
  :Rg [query]           Open unified search modal (aliases: :rg, :Grep, :grep)
  Disk search walks the process working directory (cwd); launch vix from your
  project root to search the entire repository.
  Navigation (Typing [EDIT] sub-mode):
    Up / Down / Ctrl+p / Ctrl+n / Ctrl+k / Ctrl+j
                                      Select previous / next hit
    PageUp / PageDown / Ctrl+u / Ctrl+d
                                      Scroll hits by page
    Alt+Up / Alt+Down                 Recall previous / next search history
    Left / Right / Home / End / Ctrl+a / Ctrl+e
                                      Move cursor in search prompt
  2-Step Esc & Results Normal [NAV] sub-mode:
    Esc (1st press, in [EDIT])        Switch to Results Normal [NAV] sub-mode
    j / k / Up / Down                 Move selection down / up
    g / Home, G / End                 Jump to first / last hit
    Ctrl+d / PageDown, Ctrl+u / PageUp
                                      Scroll hits by page
    Enter, v, s                       Open in active pane / vertical split / horizontal split
    Tab / Shift+Tab, c, r, h          Cycle filter, cycle case, toggle regex, toggle hidden
    i / a / /                         Return to typing [EDIT] sub-mode
    Esc (2nd press) / q / Ctrl+c      Close modal
  Open & Split (in [EDIT]):
    Enter                             Jump to selected match in active pane
    Ctrl+v                            Open selected match in vertical split
    Ctrl+x / Ctrl+s                   Open selected match in horizontal split
    Ctrl+c                            Close modal immediately
  Filters & Toggles (in [EDIT]):
    Tab / Shift+Tab                   Cycle source filter (All -> Files -> Buffers -> Agents -> Terms)
    Ctrl+t / Ctrl+i / Alt+c           Cycle case sensitivity (Smart -> Exact -> Ignore)
    Ctrl+r / Alt+r                    Toggle Regex vs Literal matching
    Alt+h / Ctrl+h                    Toggle hidden files (dotfiles)

*lsp* *format* *diagnostics*
LSP, Formatting & Diagnostics (Opt-In)
By default, zero background LSP servers are spawned.
Format-on-save is disabled by default.
Manual formatting works out of the box using built-in CLI formatter presets on PATH, with built-in brace-indent fallback.

LSP Features:
  K                     Focused Hover: show documentation under cursor. 
                        Hover modal keys: j/k, Ctrl+d/Ctrl+u to scroll, Esc to close.
  gd                    Go to Definition
  gD                    Go to Declaration
  gi                    Go to Implementation
  gy                    Go to Type Definition
  gr                    Find References
  [d / ]d               Go to previous / next diagnostic
  <leader>d             Open workspace Diagnostics picker
  Ctrl+o / Ctrl+i       Cross-file jump list navigation (works seamlessly with LSP jumps)

Formatting:
  =, ==, gg=G           Format selection or buffer
  :Format               Format entire buffer

Ex Commands:
  :Diagnostics          Open workspace Diagnostics picker
  :LspInfo              Show active LSP servers, status, and log path
  :LspRestart           Restart the current document's active LSP server
  :LspStop              Stop the current document's active LSP server
  :LspStop all          Stop every active LSP server

Configuration (~/.vixrc):
  [lsp]
  format_on_save = true
  rust = true
  
  [lsp.python]
  enabled = true
  cmd = ["pyright", "--stdio"]
  formatter = ["black", "-"]
  
  Note: autocomplete, rename, and code actions are deferred non-goals and not yet supported.

*buffers*
:e, :bn, :bp, :b <N>, :bd, :bd!, :ls, :w, :wa, :wq, :qa, :wqa, multi-file CLI
Closing the active buffer (:bd / :bd!) or active terminal selects the next buffer in order (wrapping from last to first).
Per-Block Buffer Switching:
  ]b / [b                 Next / previous buffer in the focused Split Block
  <leader>b / <leader>fb  Open Buffers fuzzy picker (Tab cycles All/Files/Agents/Terms)
  Ctrl+^ / Ctrl+6 / :b#   Toggle per-Block alternate buffer
  :tabs all|files|agents|terms
                          Filter visible tabline items by kind (files, agents, terminals)

*tabs* *tabline*
Task Tabs (Outer Workspace Tabs, Row 0 Pills):
  <leader>c / :tabnew [path] / :tabe [path] / :tabedit [path]
                          Open a new Task Tab (optional file path)
  <leader>T / :tabterm [cmd] / :tabagent [cmd]
                          Open a new Task Tab running a terminal or AI agent
  <leader>1 .. <leader>9  Jump directly to Task Tab 1..9
                          (pressing <leader> temporarily reveals 1–9 jump badges)
  <leader>h / <leader>l   Previous / next Task Tab (also gT / gt / {count}gt)
  ]t / [t                 Next / previous Task Tab (:tabn/:tabnext, :tabp/:tabprev)
  :tabc[!] / :tabclose[!] Close current Task Tab
  :tabo[!] / :tabonly[!]  Close all other Task Tabs
  :tabr [name] / :tabrename [name]
                          Set (or clear) custom Task Tab name
  Ctrl+w T                Break the focused Split Block out into its own Task Tab
  Mouse Click (Row 0)     Click any Task Tab pill to activate it

*splits* *windows* *zoom*
Split Blocks, Zoom & Resizing:
  :sp, :vsp, :only, :q, Ctrl+h/j/k/l, Ctrl+w h/j/k/l/w/v/s/q/c/o, <leader>v/s/q
  <leader>z / Ctrl+w z    Toggle Block Zoom (maximize focused Split Block within Task Tab)
  Ctrl+w > / <            Widen / narrow focused Split Block (accepts [count])
  Ctrl+w + / -            Increase / decrease focused Split Block height (accepts [count])
  Ctrl+w =                Equalize all Split Blocks in the current Task Tab
  Mouse Divider Drag      Drag any vertical or horizontal split divider to resize
  Ctrl+w T                Break focused Split Block out to a new Task Tab

*workspaces*
Workspaces, Git Worktrees, Global Agent Inbox, Layout Persistence & Link Preview:
  <leader>w             2-state toggle for Workspaces sidebar (ws | files | git | inbox)
  <leader>fw            Open workspace switcher fuzzy picker
  ]w / [w               Switch to next / previous workspace
  :ws                   Open workspace fuzzy picker (same as <leader>fw)
  :ws <name|path>       Switch to workspace by name or path
  :ws add <path>        Register and switch to folder
  :ws wt <branch> [base]
                        Create linked Git worktree and switch
  :ws next / prev / close[!]
                        Cycle workspaces or close current workspace
  Per-Workspace Layout Persistence:
    Saved automatically under $XDG_STATE_HOME/vix/layouts/<ws_id>.json
    (default ~/.local/state/vix/layouts/<ws_id>.json) across restarts and cold
    workspace switches: Task Tabs, custom tab names, Split Block ratios, zoom
    state, file cursors, and safe exited terminal/agent placeholders (resumable
    in saved cwd via R in Agents/Terminals or :TermRestart).
  Pure Editor Mode (vix <file>):
    Launching with a single file (or via $EDITOR for COMMIT_EDITMSG /
    git-rebase-todo) runs in-process with zero chrome (tabline = false unless
    set in ~/.vixrc or revealed via :tabnew / :set tabline), never spawns vixd,
    and never loads or overwrites the workspace's saved layout.
  Workspaces sidebar keys (pinned-first registration order within locals and each repo's worktrees):
    j / k, gg / G       Navigate workspaces
    /                   Live filter workspaces (Enter locks [NAV], Esc clears)
    Enter               Switch to selected workspace
    a                   Add folder to workspace list
    w                   Create new Git worktree (Tab: toggle origin/main when present, Ctrl+a: +agent)
    r / p / x           Rename / toggle pin / remove or delete worktree
    q                   Close sidebar
    Esc                 Return focus to editor (keep sidebar open)

  Global Agent Inbox (<leader>a, :Agents):
    Tab                 Toggle scope between all workspaces and current workspace
    ]a / [a             Jump to next / previous waiting agent session (from Normal/Visual mode)
    f                   Cycle filter (All / Agents / Terminals)
    Enter, n, a, r, R, x, q
                        Open, new terminal, new agent, rename, restart, kill, close

  Terminal File-Link Preview:
    Click / gf          Open referenced file path in a transient right-side preview
                        split (italic tab label + 'preview  q:close' header badge;
                        gf requires Terminal Vi Copy Mode: Ctrl+Space or Ctrl+\ Ctrl+n)
    q                   Dismiss clean preview split and return focus

*daemon* *vixd* *detach*
Persistent Background Sessions (vixd):
  vix / vix <dir> / vix <f1> <f2> ...
                        Auto-spawn (if needed) and attach to the background vixd
                        session server at the current workspace.
  vix <file>            Run standalone in-process Pure Editor fast path without
                        spawning or attaching to vixd (also used for $EDITOR).
  <leader>D / :detach (:det)
                        Detach the TUI client while keeping all workspaces,
                        Task Tabs, Split Blocks, live PTY terminals/agents, LSP
                        servers, and unsaved buffers running in vixd.
  :kill-server[!] (:killserver[!])
                        Stop vixd from inside the editor (refuses if unsaved
                        buffers or live sessions exist unless ! is given).
  vix attach [target]   Attach to a running vixd at its active workspace, or
  vix a [target]        switch to target (workspace name, ID, or path).
  vix ls [--json] [--socket <PATH>]
                        List running vixd workspaces, tab counts, dirty buffers,
                        and live agent/terminal sessions.
  vix kill-server [--force | -f] [--socket <PATH>]
                        Gracefully stop vixd (refuses with exit 1 if unsaved
                        buffers or live sessions exist unless --force).
  vix --no-daemon [FILE ...]
                        Run standalone in-process WorkspaceHub without vixd.
  vix --daemon [--socket <PATH>]
                        Start the headless background vixd server explicitly.
  --socket <PATH> / VIX_SOCKET
                        Override the Unix domain socket path (default:
                        $XDG_RUNTIME_DIR/vix/vixd.sock or <state_dir>/run/vixd.sock
                        ($VIX_STATE_DIR -> $XDG_STATE_HOME/vix -> ~/.local/state/vix -> /tmp/vix-<uid>)).

*explorer*
File Explorer:
  <leader>e             2-state sidebar toggle: closes any open sidebar (Files/Git/Agents)
                        from anywhere, or opens File Explorer if no sidebar is open
  :Ex, :Explorer        Toggle file explorer sidebar
  vix <dir>             Open vix with file explorer rooted at <dir>
  Ctrl+h / Ctrl+l       Switch focus between editor splits and explorer

  Navigation:
    j / k               Move cursor down / up (supports [count])
    gg / G              Jump to first / last entry
    Ctrl+d / Ctrl+u     Half-page scroll down / up

  Actions:
    Enter, l            Open file in active split / expand or collapse directory
    h                   Collapse directory or navigate to parent
    v                   Open file in vertical split
    s                   Open file in horizontal split
    .                   Toggle hidden files
    R                   Refresh file tree (also auto-refreshes live on filesystem changes)
    a                   Add new file (end with / to create directory)
    r                   Rename selected file or directory
    d                   Delete selected file or directory (confirms)
    y / x / p           Copy / cut / paste file or directory ([copy]/[cut] badges)
    Y                   Copy workspace-relative path to unnamed register
    /                   Live recursive filter (Enter locks [NAV], Esc clears)
    q                   Close explorer sidebar

*picker*
Fuzzy Picker:
  <leader>ff (Files), <leader>fb (Buffers), :theme / :colo (Themes), :lang / :ft (Languages)
  Navigation: Up/Down/Ctrl+p/Ctrl+n, Esc (cancel)
  Files/Buffers: Enter (open), Ctrl+v (vertical split), Ctrl+s / Ctrl+x (horizontal split)
  Buffers (<leader>fb): Tab cycles type filter (All -> Files -> Agents -> Terms)
  Themes: Enter (apply), Ctrl+s (save to ~/.vixrc), Esc (revert & close)
  Languages: Enter (apply language override for current buffer), Esc (cancel)

*options* *wrap* *rnu* *relativenumber* *tabline* *transparent_bg* *config* *vixrc*
Options:
  :set wrap, :set nowrap, :set wrap!   Toggle soft line wrapping
  :set rnu, :set relativenumber, :set nornu, :set norelativenumber, :set rnu!
  :set tabline (:set tl), :set notabline (:set notl), :set tabline! (:set tl!)
                                       Toggle top Task Tab bar (default: on in workbench; off in vix <file> Pure Editor mode until :tabnew or :set tabline)
  :set transparent_bg (:set trans / :set transbg), :set notransparent_bg (:set notrans / :set notransbg), :set transparent_bg! (:set trans! / :set transbg!)
                                       Preserve terminal emulator transparency on base surfaces (default: off)
  :set clipboard=unnamedplus|unnamed|  Sync default yanks to system clipboard (Tab completion)
  :source [file] (or :so [file], :reload) Reload ~/.vixrc configuration
  Configuration (~/.vixrc):
    leader = " "
    relative_number = true
    wrap = true
    tabline = true
    transparent_bg = false
    clipboard = "unnamedplus"
    theme = "default"        # or "opencode", "catppuccin-mocha", "catppuccin-latte", "tokyo-night", "gruvbox"
    syntax = true
    icons = "nerd"
    log_path = "..."

*commands*
Full Ex Command & Prompt Editing/History/Autocomplete Reference:
  :w, :wa, :wq, :q, :qa, :qa!, :wqa, :x, :e, :e!, :b, :b#, :bn, :bp, :bd, :bd!, :ls
  :sp, :vsp, :only, :help (:h), :perf, :Ex (:Explorer), :Rg [query] (:rg, :Grep, :grep)
  :tabnew (:tabe, :tabedit) [path], :tabterm [cmd], :tabagent [cmd]
  :tabn (:tabnext), :tabp (:tabprev, :tabprevious), :tabc[!] (:tabclose[!]), :tabo[!] (:tabonly[!]), :tabr (:tabrename) [name]
  :term [cmd], :vterm [cmd], :sterm [cmd], :agent [cmd], :rename <name>, :TermRestart[!], :TermResume, :Agents
  :detach (:det), :kill-server[!] (:killserver[!])
  :tabs all|files|agents|terms
  :theme (:colorscheme, :colo) [name], :source (:so), :reload
  :lang (:ft, :filetype) [name|none|auto]
  :set wrap|nowrap|wrap!, :set rnu|relativenumber|nornu|norelativenumber|rnu!
  :set tabline|notabline|tabline! (or tl|notl|tl!)
  :set transparent_bg|notransparent_bg|transparent_bg! (or trans|notrans|trans!, transbg|notransbg|transbg!)
  :set clipboard=unnamedplus|unnamed|
  :syntax on|off|toggle, :set syntax|nosyntax
  Tab completion: file paths (:e/:w/:wq), help topics (:help/:h), theme names (:theme/:colorscheme/:colo), language names (:lang/:ft/:filetype)

*perf* *telemetry*
:perf (performance stats), --log <path> / VIX_LOG=<path> (Flight Recorder), >2s Hang Watchdog

*syntax*
Tree-sitter syntax highlighting is supported for 11 built-in languages:
Rust, TypeScript (TS/TSX), JavaScript (JS/JSX), Go, JSON, Markdown, YAML,
TOML (including ~/.vixrc & vixrc.example), Bash/Shell (including shebangs & shell dotfiles),
C, and Python (including shebangs).

Matching brackets: (), [], {} pairs are automatically highlighted in Normal & Insert modes.

Commands:
  :syntax on            Enable syntax highlighting
  :syntax off           Disable syntax highlighting
  :syntax toggle        Toggle syntax highlighting
  :syntax!              Alias for :syntax toggle
  :set syntax           Alias for :syntax on
  :set nosyntax         Alias for :syntax off
  :lang / :ft           Open interactive language picker for current buffer
  :lang <name>          Override syntax language (:ft / :filetype aliases, Tab completion)
  :lang none / :lang auto
                        Disable syntax or restore automatic detection for current buffer

Configuration (~/.vixrc):
  syntax = true     (default: true)
  log_path = "..."  Set a custom path for the debug log file (e.g. "~/.vix.log")

==============================================================================
*git*           Git Paired Workbench and Continuous Diff

Vix features a built-in Git Paired Workbench to manage version control directly
from your editor. It consists of the Git Sidebar for staging and committing,
and Continuous Diff mode for inline hunk-by-hunk review and editing.

Opening Git Mode:
    <leader>g     2-state Git Sidebar toggle (closes Git from anywhere, or opens/switches to Git).
    :Git or :G    Toggle the Git Sidebar via ex command.

Git Sidebar Keybindings:
    Tab           Toggle between Changes (working tree) and Commits view.
    j / k         Navigate up and down the file/hunk tree or commit list.
    /             Live filter Git files or commits (Enter locks [NAV], Esc clears).
    s             Stage the selected file or hunk (Changes view).
    u             Unstage the selected file or hunk (Changes view).
    S             Stage all changes in the repository (Changes view).
    U             Unstage all changes in the repository (Changes view).
    x             Discard (revert) the selected file or hunk (Changes view).
    c             Open the Commit popup to write a commit message.
    Enter         Open the selected file/hunk or commit diff in Continuous Diff mode.
    Ctrl+l        Focus the editor (Continuous Diff) pane.
    R             Refresh Git status and commits.
    q             Close the Git Sidebar and Continuous Diff pane.

Continuous Diff Vim Motions (Editor Pane):
    Normal Vim motions and operators work as usual, but the file is presented
    as a continuous stream of modified hunks (working tree) or commit-by-commit
    diffs (Commits view).

    Tab           Toggle between Changes and Commits view.
    ]h / [h       Jump to the next / previous hunk.
    ]f / [f       Jump to the next / previous file.
    s             Stage the current hunk (Changes view).
    u             Unstage the current hunk (Changes view).
    x             Discard (revert) the current hunk (Changes view).
    c             Jump to the Commit popup.
    y             Yank the current hunk's text.
    Enter         Edit comment when on a comment row; otherwise jump to the real file buffer.
    Ctrl+h        Focus the Git Sidebar pane.
    q             Close the Git Sidebar and Continuous Diff pane.

Inline Review Comments (Continuous Diff — Changes & Commits views):
    m / i         Add or edit review comment bubble under cursor.
    Enter         Edit review comment when cursor is on a comment row.
    ]m / [m       Jump to the next / previous review comment.
    t / Space     Toggle comment resolved / open status.
    x / D         Delete review comment under cursor.

Review CLI (`vix review`):
    vix review [subcommand] operates on `.git/vix-review.json` for AI agents.
    list [--json] [--all] [--file <path>] [--kind <file|terminal>] [--session <name>]
                  List open (or all) file or terminal review comments.
    add <file>:<line> <msg...> [--side new|old] [--author <name>]
                  Add review comment at line.
    resolve <id>  Mark comment #<id> as resolved.
    reopen <id>   Reopen comment #<id>.
    delete <id>   Delete comment #<id>.
    clear [--resolved]
                  Clear all (or only resolved) comments.
    path          Print path to .git/vix-review.json store.

==============================================================================
*terminal* *agents*   Terminal & Agent Buffers, Agents Sidebar & OSC Integration

Vix embeds first-class PTY-backed Terminal & AI Agent buffers powered by
alacritty_terminal and portable-pty with full scrollback inspection in Vim
Normal mode.

Spawning Terminals & Agents:
    <leader>t           Open a new terminal buffer in the active pane
    :term [cmd]         Open a terminal buffer (:terminal alias; defaults to $SHELL)
    :vterm [cmd]        Open a terminal buffer in a vertical split
    :sterm [cmd]        Open a terminal buffer in a horizontal split
    :agent [cmd]        Open a session explicitly tagged as an AI Agent
                        (known CLIs like claude, agy, codex, aider, opencode are
                        also auto-promoted to Agent buffers)
    :rename <name>      Rename the active terminal or agent session
    :TermRestart / R    Restart or resume an exited terminal/agent in-place (uses OSC 7577 if set)
    :TermResume         Alias for :TermRestart (resumes via signed OSC 7577 argv when available)
    :TermRestart!       Force a fresh restart in-place, bypassing any OSC 7577 resume metadata

Live Mode, Colored Vi Copy Mode & SGR 1006 Mouse Routing:
    Ctrl+Space          Toggle between live Mode::Terminal and colored Vi Copy Mode
    Ctrl+\ Ctrl+n       Standard Vim terminal-normal escape into colored Vi Copy Mode
    i / Enter           Snap to live bottom and return from Vi Copy Mode to Mode::Terminal
    ]c / [c             Jump to next / previous shell prompt zone (OSC 133;A)
    c (in Vi Copy Mode / Visual)
                        Add or edit inline review comment on terminal/agent scrollback
                        (Enter: save to .git/vix-review.json; Ctrl+s: save & bracketed-paste
                        quote+body into live PTY without Enter; Ctrl+r: resolve; Ctrl+d: delete)
    ]m / [m             Jump to next / previous anchored terminal review comment
    PageUp / PageDown   Forwarded to live PTY; Shift+PageUp / Shift+PageDown scrolls local
                        primary-screen scrollback without leaving Mode::Terminal
    Mouse Wheel / Click Forwards SGR 1006 mouse wheel & clicks to alt-screen agents (π, claude,
                        codex, htop), supports Alternate Scroll (?1007h), scrolls primary-screen
                        terminals, file panes, Git Diff, and sidebars, and focuses splits on click
    In colored Vi Copy Mode, Vim motions (hjkl, w/b/e, {/}, gg/G, Ctrl+d/Ctrl+u, zz/zt/zb),
    Visual selection (v, V, Ctrl+v), yanking (y, yy, "+y), and / search highlights operate directly on the
    colored terminal grid across full scrollback history (and forward scroll to alt-screen agents).

Agents & Terminals Sidebar:
    <leader>a / :Agents 2-state toggle for the unified Agents & Terminals sidebar
                        (closes from anywhere if open, or opens/switches to Agents;
                        Agents pinned at top, sorted Blocked -> Error -> Working
                        -> Done -> Idle, followed by plain Terminals)
    j / k               Select next / previous session
    Enter               Focus selected session in the editor
    n                   Spawn a new shell terminal
    a                   Open New Agent prompt (launch agent command)
    r                   Rename selected session
    R                   Restart selected exited session in-place (focuses live Mode::Terminal)
    x / d               Kill selected session (with confirmation popup)
    f                   Cycle sidebar filter (All -> Agents -> Terminals)
    /                   Live filter sessions (Enter locks [NAV], Esc clears)
    Ctrl+l              Return focus to active editor pane
    q / Esc             Close Agents & Terminals sidebar

Tabline & Buffer Picker Filtering:
    :tabs all|files|agents|terms
                        Filter the top tabline with live Agent/Terminal badges
    <leader>fb + Tab    Cycle Buffer Picker filter (All -> Files -> Agents -> Terms)

Supported OSC Sequences:
    OSC 0 / 2           Session window / pane title updates
    OSC 7               Working directory (CWD) tracking
    OSC 9 / 99 / 777    Notifications & floating top-right attention toast
    OSC 9;4             Progress bar percentage (shown in Agents sidebar)
    OSC 133             Semantic prompt zones (]c / [c) and command exit codes
    OSC 7501            Structured agent status (state=blocked|error|working|done|idle,
                        kind=permission|question|auth|notification, progress, title, msg)
    OSC 7577            Signed program resume protocol (MAC-authenticated argv/cwd via
                        OSC7577_TOKEN with 60s replay window; clear=1 discards resume record)

Agent Hook Helper CLI (`vix hook`):
    Writes OSC 7501 / signed OSC 7577 sequences to /dev/tty (never stdout) and exits
    silently outside vix (when VIX_TERMINAL=1 and OSC7577_TOKEN are unset).
    vix hook claude [--stdout] [--force]
                        Read Claude Code hook JSON from stdin (OSC 7501 + OSC 7577)
    vix hook codex [--stdout] [--force]
                        Read Codex hook JSON from stdin (OSC 7501 + OSC 7577)
    vix hook emit --state <working|blocked|done|error|idle|clear>
                  [--kind <permission|input|notification|error>]
                  [--msg <text>] [--progress <0-100>] [--app <name>]
                  [--stdout] [--force]
                        Emit a generic OSC 7501 agent status sequence
    vix hook print-config <claude|codex>
                        Print copy-paste JSON (claude) or TOML (codex) hook config

*skill*
Bundled AI Agent Skill (`skills/vix/SKILL.md`):
    vix --skill         Print the concise built-in AI agent skill (SKILL.md) to stdout
                        (e.g. `vix --skill > ~/.claude/skills/vix/SKILL.md`) covering
                        VIX_TERMINAL=1 checks, `vix review`, `vix hook`, and OSC 7501/7577.
"#;

pub fn find_help_topic_line(topic: &str) -> Option<usize> {
    let topic = topic.trim().to_lowercase();
    if topic.is_empty() {
        return Some(0);
    }
    let target = format!("*{}*", topic);
    for (i, line) in HELP_TEXT.lines().enumerate() {
        if line.to_lowercase().contains(&target) {
            return Some(i);
        }
    }

    // Alias resolution
    let alias = match topic.as_str() {
        "set" => "options",
        "relative" => "relativenumber",
        "vsp" | "sp" | "split" | "ctrl-w" => "splits",
        "block" | "ctrl-v" => "visual",
        "clipboard" | "osc52" => "registers",
        "s" | "%s" => "substitute",
        "leader" => "config",
        "ff" | "fb" | "fuzzy" => "picker",
        "rg" | "grep" | "fg" | "global-search" => "search",
        "colo" | "opencode" => "colorscheme",
        "nowrap" => "wrap",
        "tabline" | "tl" | "notabline" | "notl" => "tabline",
        "transparent" | "transparency" | "trans" | "notrans" | "notransparent_bg" => {
            "transparent_bg"
        }
        "reload" | "so" => "config",
        "ex" | "filetree" => "explorer",
        "diff" | "g" | "review" | "commits" => "git",
        "lang" | "ft" | "filetype" => "syntax",
        "term" | "vterm" | "sterm" | "scrollback" | "osc" | "osc7501" | "osc7577" | "hook"
        | "mouse" => "terminal",
        "agent" => "agents",
        "det" | "attach" | "kill-server" | "killserver" | "sessions" => "daemon",
        _ => "",
    };

    if !alias.is_empty() {
        let alias_target = format!("*{}*", alias);
        for (i, line) in HELP_TEXT.lines().enumerate() {
            if line.to_lowercase().contains(&alias_target) {
                return Some(i);
            }
        }
    }

    // Substring fallback
    for (i, line) in HELP_TEXT.lines().enumerate() {
        if line.to_lowercase().contains(&topic) {
            return Some(i);
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_help_topics() {
        assert_eq!(HELP_TOPICS.len(), 39);
        assert!(
            HELP_TOPICS.windows(2).all(|w| w[0] < w[1]),
            "HELP_TOPICS must be strictly alphabetical"
        );
        for topic in HELP_TOPICS {
            assert!(
                find_help_topic_line(topic).is_some(),
                "Topic missing from HELP_TEXT: {}",
                topic
            );
        }
    }

    #[test]
    fn test_find_help_topic_line() {
        let aliases = [
            "set",
            "relative",
            "vsp",
            "sp",
            "split",
            "ctrl-w",
            "block",
            "ctrl-v",
            "clipboard",
            "osc52",
            "s",
            "%s",
            "leader",
            "ff",
            "fb",
            "fuzzy",
            "rg",
            "grep",
            "fg",
            "global-search",
            "colo",
            "nowrap",
            "reload",
            "so",
            "ex",
            "filetree",
            "diff",
            "g",
            "review",
            "commits",
            "lang",
            "ft",
            "filetype",
            "term",
            "vterm",
            "sterm",
            "scrollback",
            "osc",
            "osc7501",
            "osc7577",
            "hook",
            "agent",
            "tabs",
            "det",
            "attach",
            "kill-server",
            "killserver",
        ];
        for alias in aliases {
            assert!(
                find_help_topic_line(alias).is_some(),
                "Alias missing: {}",
                alias
            );
        }

        assert!(find_help_topic_line("explorer").is_some());
        assert!(find_help_topic_line("git").is_some());
        assert_eq!(
            find_help_topic_line("review"),
            find_help_topic_line("git"),
            "review alias should resolve to the git help section"
        );

        assert!(find_help_topic_line("indent").is_some());
        assert!(find_help_topic_line("perf").is_some());
        assert!(find_help_topic_line("telemetry").is_some());
        assert!(find_help_topic_line("wrap").is_some());
        assert!(find_help_topic_line("colorscheme").is_some());
        assert!(find_help_topic_line("theme").is_some());
        assert!(find_help_topic_line("skill").is_some());
        assert_eq!(find_help_topic_line(""), Some(0));
        assert_eq!(find_help_topic_line("zzz_nonexistent_topic"), None);
    }

    #[test]
    fn help_includes_lsp_and_format_topics() {
        assert!(find_help_topic_line("lsp").is_some(), "missing lsp topic");
        assert!(
            find_help_topic_line("format").is_some(),
            "missing format topic"
        );
        let keys = [
            "gd",
            "gr",
            "K",
            "[d",
            "]d",
            "<leader>d",
            "=",
            ":Format",
            ":LspInfo",
            "[lsp]",
        ];
        for key in keys {
            assert!(HELP_TEXT.contains(key), "HELP_TEXT missing key {}", key);
        }
    }

    #[test]
    fn help_documents_opencode_theme_and_transparent_bg() {
        assert!(
            HELP_TEXT.contains("opencode"),
            "HELP_TEXT must document opencode theme"
        );
        assert!(
            HELP_TEXT.contains("transparent_bg"),
            "HELP_TEXT must document transparent_bg option"
        );
        assert!(
            find_help_topic_line("transparent_bg").is_some(),
            "find_help_topic_line(\"transparent_bg\") must resolve"
        );
    }

    #[test]
    fn help_topics_include_workspaces_and_resolve_line() {
        assert!(
            HELP_TOPICS.contains(&"workspaces"),
            "HELP_TOPICS must include workspaces"
        );
        assert!(
            find_help_topic_line("workspaces").is_some(),
            "find_help_topic_line(\"workspaces\") must resolve"
        );
        for needle in ["<leader>w", "<leader>fw", "]w", ":ws", "Ctrl+a", "gf"] {
            assert!(
                HELP_TEXT.contains(needle),
                "HELP_TEXT missing workspace/preview key {needle}"
            );
        }
    }

    #[test]
    fn help_topics_include_tabs_and_zoom_sorted_and_resolved() {
        assert!(
            HELP_TOPICS.windows(2).all(|w| w[0] < w[1]),
            "HELP_TOPICS must be strictly sorted alphabetically"
        );
        for required in ["tabs", "zoom"] {
            assert!(
                HELP_TOPICS.contains(&required),
                "HELP_TOPICS must include {required}"
            );
        }
        for topic in HELP_TOPICS {
            assert!(
                find_help_topic_line(topic).is_some(),
                "find_help_topic_line(\"{topic}\") must resolve"
            );
        }
    }

    #[test]
    fn help_text_documents_v070_tabs_zoom_and_buffers() {
        for needle in [
            ":tabnew",
            ":tabrename",
            "Ctrl+w T",
            "<leader>z",
            "]b",
            "[b",
            "Ctrl+^",
        ] {
            assert!(
                HELP_TEXT.contains(needle),
                "HELP_TEXT missing v0.7.0 documentation needle: {needle}"
            );
        }
    }

    #[test]
    fn help_topics_include_daemon_vixd_and_detach_sorted_and_resolved() {
        assert!(
            HELP_TOPICS.windows(2).all(|w| w[0] < w[1]),
            "HELP_TOPICS must be strictly sorted alphabetically"
        );
        for required in ["daemon", "detach", "vixd"] {
            assert!(
                HELP_TOPICS.contains(&required),
                "HELP_TOPICS must include {required}"
            );
            assert!(
                find_help_topic_line(required).is_some(),
                "find_help_topic_line(\"{required}\") must resolve"
            );
        }
        for needle in [
            "<leader>D",
            ":detach",
            ":kill-server",
            "vix attach",
            "vix ls",
            "vix kill-server",
            "--no-daemon",
            "VIX_SOCKET",
        ] {
            assert!(
                HELP_TEXT.contains(needle),
                "HELP_TEXT missing daemon documentation needle: {needle}"
            );
        }
        let ws_line = find_help_topic_line("workspaces").unwrap();
        let daemon_line = find_help_topic_line("daemon").unwrap();
        let explorer_line = find_help_topic_line("explorer").unwrap();
        let ws_preview_line = HELP_TEXT
            .lines()
            .position(|l| l.contains("Terminal File-Link Preview:"))
            .expect("Terminal File-Link Preview subsection must exist");
        assert!(
            ws_line < ws_preview_line
                && ws_preview_line < daemon_line
                && daemon_line < explorer_line,
            "*workspaces* section must remain contiguous before *daemon* (*workspaces*={ws_line}, preview={ws_preview_line}, *daemon*={daemon_line}, *explorer*={explorer_line})"
        );
    }
}
