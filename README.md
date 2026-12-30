# vix — Vi eXpress

A scratch-built Rust Vim-native TUI for the AI era. `vix` leverages the native Ghostty/Kitty Keyboard Protocol, features zero plugin sprawl, and uses a decoupled `vix-core` `serde` `Command` bus designed for future human–AI parity.

## Quick Start / Installation

**Prebuilt Binary Installer (macOS & Linux — no Rust required)**
```bash
curl -fsSL https://raw.githubusercontent.com/danielnadar75/vix/main/install.sh | sh
```

**Build from Source (Cargo)**
```bash
cargo install --git https://github.com/danielnadar75/vix.git vix

# Pure-Rust zero-C-grammar build option (no syntax highlighting, faster build)
cargo install --git https://github.com/danielnadar75/vix.git --no-default-features vix
```

**In-Place Self-Update (Zero Dependencies)**
```bash
vix --update          # Update to latest GitHub release
vix --update 0.2.4    # Or update to a specific version
```
`vix --update` prints step-by-step progress to `stderr`, enforces explicit `curl` connection/transfer timeouts, and verifies the tarball's SHA-256 digest via `sha256sum` or `shasum -a 256` before atomically replacing the binary.

### Build from Source & Install Man Page

```bash
git clone https://github.com/danielnadar75/vix.git
cd vix
cargo install --path crates/vix

# Optional: install man page (macOS & Linux)
sudo mkdir -p /usr/local/share/man/man1
sudo cp man/vix.1 /usr/local/share/man/man1/vix.1
```

### Local Development

```bash
cargo build --release
cargo run -- [file]
# or
./target/release/vix [file]
```

## Configuration (`~/.vixrc`)

`vix` can be configured using a `~/.vixrc` file. Here is an example:

```toml
# Set leader key (e.g., " ", "<space>", ",")
leader = "<space>"

# Toggle relative line numbers (default is false)
relative_number = true

# Toggle soft line wrapping (default is true)
wrap = true

# Show top buffer tabline (default is true; toggle with :set tabline / :set notabline / :set tabline!)
tabline = true

# Preserve terminal background transparency on base surfaces (default is false; :set transparent_bg!)
transparent_bg = false

# Sync default yanks to the system clipboard via OSC 52 (default is ""; valid: "", "unnamed", "unnamedplus")
clipboard = "unnamedplus"

# Set color theme (default is "default" — Vix Obsidian)
# Available: "default", "opencode", "catppuccin-mocha", "catppuccin-latte", "tokyo-night", "gruvbox"
theme = "default"

# Enable Tree-sitter syntax highlighting (default is true)
syntax = true

# Set icons style for file explorer (default is "nerd")
# Available: "nerd", "ascii"
icons = "nerd"

# Path for flight recorder telemetry/performance log
log_path = "/tmp/vix_telemetry.jsonl"
```
*(See `vixrc.example` for a complete template).*

## CLI Usage & Manual

`vix` provides rich command-line help and a traditional Unix man page:
```bash
# View the rich CLI help menu
vix --help

# View the local man page
man ./man/vix.1

# Install the man page system-wide
sudo cp man/vix.1 /usr/local/share/man/man1/ && sudo mandb

# Launch vix (auto-spawns and attaches to persistent background vixd server)
vix
vix .
vix path/to/project

# Single-file or $EDITOR fast path (in-process Pure Editor mode, never spawns vixd)
vix src/main.rs

# Attach, inspect, or stop the background vixd session server
vix attach                  # Reattach to active workspace (alias: vix a)
vix a my-project            # Reattach and switch to workspace by name, ID, or path
vix ls                      # List running workspaces, dirty buffers, and live sessions
vix ls --json               # Machine-readable JSON session report
vix kill-server             # Stop vixd (refuses if unsaved buffers or live sessions exist)
vix kill-server --force     # Force-stop vixd and terminate active sessions

# Run standalone in-process without vixd
vix --no-daemon [file ...]

# Or use a custom Unix socket (requires a private 0700 directory)
mkdir -m 0700 -p /tmp/vix-dev
VIX_SOCKET=/tmp/vix-dev/vixd.sock vix
vix --socket /tmp/vix-dev/vixd.sock ls

# Update vix in-place to latest GitHub release (or specific version)
vix --update [version]

# Print/install the bundled concise AI agent skill (skills/vix/SKILL.md)
mkdir -p ~/.claude/skills/vix && vix --skill > ~/.claude/skills/vix/SKILL.md

# Enable opt-in JSONL Flight Recorder + Hang Watchdog (>2s freeze detector)
vix --log /tmp/vix.jsonl [file ...]
# or via environment variable
VIX_LOG=/tmp/vix.jsonl vix [file ...]

# Manage code review comments for AI agents and scripts (.git/vix-review.json)
vix review list --json
vix review add src/main.rs:42 "Refactor this match block" --side new --author agent

# Print copy-paste Claude Code / Codex hook snippets for OSC 7501 & OSC 7577
vix hook print-config claude
vix hook print-config codex
```

Inside `vix`, run `:perf` at any time to open a live read-only `[Perf]` split showing dispatch & render latency percentiles (`p50`/`p95`/`p99`/`max`), slow-frame counts (`>16ms`), and recent commands.

## Workspace Architecture

The workspace is organized into three decoupled crates:
- **`vix-core`**: The pure engine. Contains the decoupled, TUI-independent state, command bus, and editing logic. All actions flow through `serde`-serializable `Command`s.
- **`vix-tui`**: The ratatui-based TUI renderer. Translates the `vix-core` state into the terminal interface.
- **`vix`**: The executable CLI entry point that wires `vix-core` and `vix-tui` together.

## LSP, Formatting & Diagnostics



By default, zero background LSP servers are spawned, and `format_on_save` is disabled. Manual formatting (`=`, `:Format`) works out of the box using built-in CLI formatter presets on your `PATH`, with built-in brace-indent fallback.



```toml

# ~/.vixrc

[lsp]

format_on_save = true       # enable format on save globally

rust = true                 # quick boolean opt-in for rust-analyzer

typescript = true           # quick boolean opt-in for typescript-language-server



[lsp.python]

enabled = true

format_on_save = false

cmd = ["pyright", "--stdio"]

formatter = ["black", "-"]

```



*See `:help lsp` for all keybindings (`gd`, `gr`, `K`, `[d`, `]d`, `<leader>d`, etc.) and Ex commands (`:Format`, `:Diagnostics`, `:LspInfo`, `:LspRestart`, `:LspStop`). Note: autocomplete, rename, and code actions are deferred non-goals and not yet supported.*


## Supported Operations

### Modes & Visual Theme
| Mode | Appearance |
|---|---|
| **Normal** | Cyan status, standard block cursor |
| **Insert** | Red status, bar cursor |
| **Visual / V-Line / V-Block** | Blue status, blue selection bounds |
| **Command / Search** | Amber status, bar cursor |
| **Terminal** | Teal/cyan status, live PTY hardware cursor (block) |
| **Agents Sidebar** | Magenta/violet/orange accent, docked left session manager |

`vix` supports 6 built-in color themes: `default` (*Vix Obsidian*), `opencode`, `catppuccin-mocha`, `catppuccin-latte`, `tokyo-night`, and `gruvbox`. Run `:theme` (or `:colo` / `:colorscheme`) without arguments to open the interactive **Theme Picker** with live preview (`Enter` to apply, `Ctrl+s` to save to `~/.vixrc`, `Esc` to revert), pass a name directly with `Tab` completion (`:theme <name>` / `:colo <name>` / `:colorscheme <name>`), or configure `theme = "<name>"` and `transparent_bg = true` in `~/.vixrc`.

### Motions
| Category | Keys |
|---|---|
| **Basic** | `h` / `j` / `k` / `l` / arrows |
| **Line Jumps** | `0` / `$` / `^` / `g_` |
| **Visual Line Jumps** | `gj` (down visual row) / `gk` (up visual row) |
| **Words** | `w` / `b` / `e` / `ge` (and `W` / `B` / `E` for big words) |
| **Paragraphs** | `{` / `}` |
| **Viewport Align** | `H` (top) / `M` (mid) / `L` (bottom) / `zz` / `zt` / `zb` |
| **File Jumps** | `gg` / `G` |
| **Scroll** | `Ctrl+d` / `Ctrl+u` / `Ctrl+f` / `Ctrl+b` |
| **Search/Find** | `f` / `F` / `t` / `T` + `;` / `,` |
| **Brackets** | `%` (plus automatic matching-bracket highlight for `()`, `[]`, `{}` in Normal & Insert modes) |
| **Lists & Marks** | `Ctrl+o` / `Ctrl+i` (jump list), `m<a-z>` / `'<a-z>` / `` `<a-z> `` (marks) |

### Syntax Highlighting
Tree-sitter based syntax highlighting is supported for 11 built-in languages:
- Rust
- TypeScript / TSX
- JavaScript / JSX
- Go
- JSON
- Markdown
- YAML
- TOML (including `~/.vixrc` & `vixrc.example`)
- Bash / Shell (`.sh`, `.bash`, `.zsh`, `.ksh`, shell dotfiles, and `#!/...` shebang detection)
- C (`.c`, `.h`)
- Python (`.py`, `.pyi`, `.pyw`, and `#!/...python*` shebang detection)

Toggle at runtime with `:syntax toggle` or `:set syntax`. Override a buffer's language with `:lang <name>` (aliases `:ft` / `:filetype`, with `none`, `auto`, and `Tab` completion), or run `:lang` / `:ft` with no arguments to open the interactive language picker. Matching brackets (`()`, `[]`, `{}`) are also automatically highlighted in Normal and Insert modes.

### Text Objects
| Object | Keys |
|---|---|
| **Words** | `iw` / `aw`, `iW` / `aW` |
| **Quotes** | `i"` / `a"`, `i'` / `a'`, `` i` `` / `` a` `` |
| **Brackets** | `i(` / `)` / `b` & `a(` / `)` / `b` |
| **Square Brackets** | `i[` / `]` & `a[` / `]` |
| **Curly Braces** | `i{` / `}` / `B` & `a{` / `}` / `B` |

### Operators & Composable Grammar
Format: `[count][register][operator][motion|text-object]`
| Operator | Action |
|---|---|
| `d` | Delete / Cut (including directional `dj`, `dk`, `dh`, `dl`) |
| `c` | Change (including directional `cj`, `ck`) |
| `y` | Yank / Copy |
| `>` / `<` | Indent / Dedent |
| `>>` / `<<` | Line Indent / Dedent |
| `.` | Dot-repeat |

### Insert & Quick Edits
| Key | Action |
|---|---|
| `i` / `a` / `I` / `A` / `o` / `O` | Insert modes (with auto-indent on `Enter` / `o` / `O` and smart 4-space soft-tab `Backspace`) |
| `x` | Delete char under cursor |
| `dd` / `D` / `C` / `Y` / `s` / `S` | Line-based or rest-of-line quick edits |
| `~` / `r<char>` / `J` | Toggle case / Replace char / Join lines |
| `p` / `P` / `gp` / `gP` | Paste (charwise, linewise, or blockwise; `gp`/`gP` leaves cursor after pasted text) |
| `Ctrl+a` / `Ctrl+x` | Increment / Decrement numbers |
| `u` / `Ctrl+r` | Undo / Redo |

### Visual Modes
| Key | Action |
|---|---|
| `v` | Visual Character |
| `V` | Visual Line |
| `Ctrl+v` | Visual Block |
| *Inside Visual* | `d` / `x` / `y` / `c` / `I` / `A` / `~` / `r` / `>` / `<` / `:` |
| `p` / `P` | Paste (replaces visual selection) |
| `o` | Swap anchor / cursor |
| `gv` | Reselect previous visual selection |

### Registers & Clipboard
| Register | Name / Content |
|---|---|
| `""` | Unnamed register (auto-syncs to OSC 52 system clipboard when `clipboard = "unnamedplus"` or `"unnamed"` is enabled) |
| `"a`–`"z` | Named registers (never clobber system clipboard) |
| `"A`–`"Z` | Append to named register |
| `"+` | OSC 52 System clipboard (native Ghostty/Kitty integration; always works regardless of `clipboard` setting) |

Every yank (`y`, `yy`, `Y`, `y<motion>`, `y<textobj>`, Visual `y`, and Terminal Vi Copy Mode yanks) displays a concise status notification (e.g. `3 lines yanked`, `12 chars yanked (+clipboard)`). Enable system clipboard sync in `~/.vixrc` with `clipboard = "unnamedplus"` or at runtime with `:set clipboard=unnamedplus` (`:set clipboard=` disables it).

### Search & Substitute
| Command | Action |
|---|---|
| `/` / `?` | Search forward / backward in current buffer |
| `*` / `#` | Whole-word search under cursor |
| `n` / `N` | Next / Previous match |
| `:noh` | Clear search highlights |
| `:s/old/new/[g]` | Substitute on current line |
| `:%s/old/new/[g]` | Substitute across file |
| `:'<,'>s/old/new/[g]` | Substitute in visual selection |

*(Note: In-buffer `/` search currently uses literal string matching; use `<leader>fg` / `:Rg` with `Ctrl+r` for project-wide regex search.)*

### Unified Global Search (`<leader>fg`, `:Rg` / `:Grep`)
Live streaming search across **project files** (`.gitignore`-aware, walking the process working directory `cwd` — launch `vix` from your project root to search the whole repo), **open buffers** (including unsaved edits), and **live AI Agents & Terminals** (full scrollback), with a responsive side-by-side preview pane (`inner width >= 72`).

| Key / Command | Action |
|---|---|
| `<leader>fg` | Open Unified Global Search modal (starts in `[EDIT]` typing sub-mode) |
| `:Rg [query]` / `:Grep [query]` | Open Unified Global Search with optional initial query (`:rg` / `:grep` aliases) |
| `Enter` | Jump to selected match in active pane (switches buffer/file or enters Terminal Vi Copy Mode on exact hit) |
| `Ctrl+v` | Open selected match in a vertical split |
| `Ctrl+x` / `Ctrl+s` | Open selected match in a horizontal split |
| `Up` / `Down` / `Ctrl+p` / `Ctrl+n` / `Ctrl+k` / `Ctrl+j` | Navigate hits while typing |
| `PageUp` / `PageDown` / `Ctrl+u` / `Ctrl+d` | Page through hits |
| `Alt+Up` / `Alt+Down` | Recall search query history |
| `Tab` / `Shift+Tab` | Cycle source filter (`All` → `Files` → `Buffers` → `Agents` → `Terms`) |
| `Ctrl+t` / `Ctrl+i` / `Alt+c` | Cycle case sensitivity (`Smart` → `Exact` → `Ignore`) |
| `Ctrl+r` / `Alt+r` | Toggle Regex vs Literal matching |
| `Alt+h` / `Ctrl+h` | Toggle searching hidden files (dotfiles) |
| `Esc` (1st press, in `[EDIT]`) | Switch to Results Normal sub-mode (`[NAV]`) for single-key Vim navigation |
| `[NAV]` keys | `j`/`k` move, `g`/`G` (or `Home`/`End`) top/bottom, `Ctrl+d`/`Ctrl+u` page, `Enter` open, `v`/`s` vertical/horizontal split, `Tab`/`Shift+Tab` filter, `c`/`r`/`h` case/regex/hidden, `i`/`a`/`/` return to `[EDIT]` |
| `Esc` (2nd press, in `[NAV]`) / `q` / `Ctrl+c` | Close modal |

### Ex Commands & Prompt Editing
| Command | Action |
|---|---|
| `:<line>` | Jump to line |
| `:set wrap` | `wrap` / `nowrap` / `wrap!` (toggle soft line wrapping) |
| `:set rnu` | `rnu` / `relativenumber` / `nornu` / `norelativenumber` / `rnu!` |
| `:set tabline` | `tabline` / `notabline` / `tabline!` (aliases `tl` / `notl` / `tl!`; default: on) |
| `:set transparent_bg` | `transparent_bg` / `notransparent_bg` / `transparent_bg!` (aliases `trans` / `notrans` / `trans!` or `transbg` / `notransbg` / `transbg!`; preserve terminal transparency) |
| `:set clipboard=<mode>` | `unnamedplus` / `unnamed` / `` (empty disables; Tab completion supported; syncs default yanks via OSC 52) |
| `:tabnew [path]` / `:tabe [path]` | Open a new outer Task Tab (`:tabedit` alias; `<leader>c` opens an empty Task Tab) |
| `:tabterm [cmd]` / `:tabagent [cmd]` | Open a new Task Tab running a terminal or AI agent (`<leader>T`) |
| `:tabc[!]` / `:tabo[!]` / `:tabr [name]` | Close current Task Tab, close others, or rename current Task Tab (`:tabclose[!]`, `:tabonly[!]`, `:tabrename`) |
| `:tabn` / `:tabp` | Next / previous Task Tab (`:tabnext`, `:tabprev`, `:tabprevious`) |
| `:tabs all\|files\|agents\|terms` | Filter visible tabline items by kind (shows active filter pill & Agent/Terminal status badges) |
| `:term [cmd]` | Open a PTY terminal buffer in the active pane (`:terminal` alias; defaults to `$SHELL`) |
| `:vterm [cmd]` / `:sterm [cmd]` | Open a PTY terminal buffer in a vertical / horizontal split |
| `:agent [cmd]` | Open a PTY session tagged as an AI Agent (known CLIs like `claude`, `agy`, `codex`, `aider`, `opencode` auto-promote) |
| `:rename <name>` | Rename the active terminal or agent session |
| `:TermRestart` / `:TermResume` | Restart or resume an exited terminal or agent buffer in-place (uses signed `OSC 7577` argv when present; also `R` in Normal mode or Agents sidebar) |
| `:TermRestart!` | Force a fresh restart of an exited terminal or agent buffer in-place, bypassing any `OSC 7577` resume metadata |
| `:Agents` | Toggle unified `Agents & Terminals` left-dock sidebar (`:Agent` / `:agents` aliases) |
| `:detach` / `:det` | Detach the TUI client while workspaces, Task Tabs, live PTYs/agents, LSP servers, and unsaved buffers keep running in `vixd` (also `<leader>D`) |
| `:kill-server[!]` | Stop the background `vixd` session server from inside the editor (`:killserver[!]` alias; `!` forces shutdown with unsaved buffers or live sessions) |
| `:theme [name]` | Open interactive live-preview theme picker (no args) or apply `<name>` with `Tab` completion (`:colorscheme`, `:colo` aliases) |
| `:source [file]` | Reload configuration (`:so`, `:reload` aliases) |
| `:perf` | Open performance telemetry buffer |
| `:Ex` / `:Explorer` | Open or toggle file explorer sidebar |
| `:Rg [query]` / `:Grep [query]` | Open Unified Global Search across files, open buffers, agents & terminals (`:rg`, `:grep` aliases) |
| `:syntax on|off|toggle` | Enable, disable, or toggle syntax highlighting |
| `:set syntax|nosyntax` | Alias for `:syntax on|off` |
| `:lang [name]` | Open interactive language picker (no args) or override current buffer language (`:ft`, `:filetype` aliases; supports `none`, `auto`, and `Tab` completion) |
| `:help [topic]` | Open built-in help buffer (`:h [topic]` also works). Includes Tab topic completion! |
| **Prompt Editing** | `Left` / `Right` / `Home` / `End` / `Backspace` / `Delete` |
| **History** | `Up` / `Down` (separate histories for search and command) |
| **Autocomplete** | `Tab` / `Shift+Tab` completion for file paths (`:e` / `:w` / `:wq`), help topics (`:help` / `:h`), theme names (`:theme` / `:colorscheme` / `:colo`), and language names (`:lang` / `:ft` / `:filetype`) |

### Workspaces, Persistent Sessions (`vixd`), Task Tabs, Split Blocks & Buffers
`vix` organizes each workspace as **`Workspace → Task Tab → Split Block`**. Launching `vix`, `vix <dir>`, or `vix <file1> <file2> ...` automatically starts (if needed) and attaches to the local **`vixd`** background session server over a `0700`-secured Unix domain socket (`$XDG_RUNTIME_DIR/vix/vixd.sock` or `<state_dir>/run/vixd.sock` (falling back through `$VIX_STATE_DIR`, `$XDG_STATE_HOME/vix`, `~/.local/state/vix`, `/tmp/vix-<uid>`), overridable via `--socket <PATH>` or `VIX_SOCKET`). Press **`<leader>D`** or run **`:detach`** (`:det`) at any time to exit the TUI client while all workspaces, Task Tabs, Split Blocks, live PTY terminals/AI agents, LSP servers, and unsaved buffers stay alive in the background — then resume instantly with `vix attach [target]` (`vix a [target]`) or `vix`. Inspect active workspaces and sessions from the shell with `vix ls [--json]`, stop the daemon with `vix kill-server [--force]` (or `:kill-server[!]`), or pass `--no-daemon` to run standalone in-process.

Layouts also persist automatically per workspace on disk under `$XDG_STATE_HOME/vix/layouts/<ws_id>.json` (default `~/.local/state/vix/layouts/<ws_id>.json`) across full daemon restarts and cold workspace switches — saving Task Tabs, custom tab names, Split Block ratios, zoom state, file cursors, and safe exited terminal/agent placeholders (resumable in their saved `cwd` via `R` in Agents/Terminals or `:TermRestart`). Launching `vix <file>` with a single file (or via `$EDITOR="vix"` for `COMMIT_EDITMSG` / `git-rebase-todo`) runs in-process in **Pure Editor mode** (`tabline = false` unless set in `~/.vixrc` or revealed via `:tabnew` / `:set tabline`), never spawns `vixd`, and never loads or overwrites the workspace's saved layout.

| Command/Key | Action |
|---|---|
| `vix` / `vix <dir>` / `vix file1 file2` | Auto-spawn and attach to persistent `vixd` workbench session |
| `vix <file>` | In-process zero-chrome Pure Editor fast path (never spawns `vixd` or overrides saved layout) |
| `vix --no-daemon [file ...]` | Run standalone in-process `WorkspaceHub` without `vixd` |
| `<leader>D` / `:detach` (`:det`) | Detach client from `vixd` while keeping all live sessions and buffers running |
| `vix attach [target]` (`vix a`) | Reattach to running `vixd` (optionally switching to workspace name, ID, or path) |
| `vix ls [--json]` | List running `vixd` workspaces, tab counts, dirty buffers, and live sessions |
| `vix kill-server [--force]` / `:kill-server[!]` | Gracefully stop `vixd` (refuses if dirty buffers or live sessions exist unless `--force` / `!`) |
| `<leader>c` / `:tabnew [path]` | Open a new Task Tab (`:tabe` / `:tabedit` aliases) |
| `<leader>T` / `:tabterm [cmd]` / `:tabagent [cmd]` | Open a new Task Tab running a terminal or AI agent |
| `<leader>h` / `<leader>l` / `gT` / `gt` / `]t` / `[t` | Previous / next Task Tab (`{count}gt`, `:tabp` / `:tabn`) |
| `<leader>1`–`<leader>9` / Row 0 click | Jump directly to Task Tab 1–9 (pressing `<leader>` reveals `1`–`9` badges) |
| `:tabc[!]` / `:tabo[!]` / `:tabr [name]` | Close tab, close other tabs, or set/clear custom tab name |
| `]b` / `[b` | Next / previous buffer inside the focused Split Block |
| `<leader>b` / `<leader>fb` | Open Buffers fuzzy picker (`Tab` cycles `All`/`Files`/`Agents`/`Terms`) |
| `Ctrl+^` / `Ctrl+6` / `:b#` | Toggle per-Block alternate buffer |
| `:e <file>` / `:e!` / `:b <n>` / `:bn` / `:bp` | Edit / Reload / Switch buffers |
| `:bd` / `:bd!` / `:ls` | Delete buffer (activates next buffer in order) / List active buffers |
| `:w` / `:wa` / `:q` / `:qa` / `:qa!` / `:wqa` / `:x` | Write / Quit / Write & Quit |
| `:sp [file]` / `<leader>s`, `:vsp [file]` / `<leader>v` | Split horizontally / vertically |
| `<leader>z` / `Ctrl+w z` | Toggle **Block Zoom** (maximize focused Split Block within Task Tab) |
| `Ctrl+w >` / `<` / `+` / `-` / `=` | Resize or equalize Split Blocks (accepts `[count]`; drag dividers with mouse) |
| `Ctrl+w T` | Break focused Split Block out into its own Task Tab |
| `Ctrl+w` + `h`/`j`/`k`/`l` / `w` | Focus Split Block (or `Ctrl+h`/`j`/`k`/`l`) |
| `Ctrl+w` + `v`/`s`/`q`/`c`/`o` | Manage Split Blocks (or `<leader>q`, `:only`) |

### Fuzzy Picker
| Key / Command | Action |
|---|---|
| `<leader>ff` | Fuzzy find files in project |
| `<leader>fb` | Fuzzy find active buffers (`Tab` cycles type filter: `All` → `Files` → `Agents` → `Terms`) |
| `:theme` / `:colo` | Interactive theme picker with live preview |
| `:lang` / `:ft` | Interactive syntax language picker for the current buffer |
| `Enter` | Open in current pane (Files/Buffers), apply theme (Themes), or apply language override (Languages) |
| `Ctrl+v` | Open in vertical split (Files/Buffers) |
| `Ctrl+s` | Open in horizontal split (Files/Buffers); save chosen theme to `~/.vixrc` (`:theme`/`:colo` picker) |
| `Ctrl+x` | Open in horizontal split (Files/Buffers) |
| `Up` / `Down` / `Ctrl+p` / `Ctrl+n` | Navigate results |
| `Esc` | Close picker (reverts live preview in Themes picker) |


### Terminal & Agent Buffers (`<leader>t`, `<leader>a`)

`vix` embeds first-class PTY-backed Terminal and AI Agent buffers powered by `alacritty_terminal` and `portable-pty`, with colored grid-native Vim Vi Copy Mode, SGR 1006 mouse forwarding, and rich OSC agent telemetry:

| Command / Key | Action |
|---|---|
| `<leader>t` / `:term [cmd]` | Open a live terminal buffer in the active pane (`:terminal` alias) |
| `:vterm [cmd]` / `:sterm [cmd]` | Open a live terminal buffer in a vertical / horizontal split |
| `:agent [cmd]` | Launch an AI agent buffer (`claude`, `agy`, `codex`, `aider`, `opencode` auto-promote) |
| `Ctrl+Space` or `Ctrl+\ Ctrl+n` | Toggle between live `Mode::Terminal` and colored grid-native **Terminal Vi Copy Mode** (`[COPY · i:live]`, full ANSI/RGB colors preserved) |
| Vi Copy Mode keys | `hjkl`, `w`/`b`/`e`, `{`/`}`, `0`/`$`/`^`, `gg`/`G`, `Ctrl+d`/`Ctrl+u`, `Ctrl+b`/`Ctrl+f`, `PageUp`/`PageDown`, `zz`/`zt`/`zb` (viewport align), `/` & `?` search (`n`/`N`, `:noh`), `v`/`V`/`Ctrl+v` visual selection + `y`/`"+y` yank, `]c`/`[c` (`OSC 133;A` prompt jump), `c` (inline review comment), `]m`/`[m` (jump terminal comments) |
| Terminal Comment Popup (`c` in Copy Mode / Visual) | `Enter` saves to `.git/vix-review.json` (in-memory outside git repos); `Ctrl+s` saves & pastes formatted quote+body into the live PTY via bracketed paste (without Enter so you can review/append); `Ctrl+r` toggles resolved; `Ctrl+d` deletes; `Esc` cancels |
| `Ctrl+Space` / `i` / `Enter` (in Vi Copy Mode) | Snap back to bottom and return to live `Mode::Terminal` |
| `R` / `:TermRestart` / `:TermResume` | Resume an exited terminal/agent in-place via signed `OSC 7577` metadata (or restart fresh), preserving tab slot & custom name (`:TermRestart!` forces a fresh restart) |
| `PageUp` / `PageDown` | Forwarded to PTY in live `Mode::Terminal`; use `Shift+PageUp` / `Shift+PageDown` on primary-screen terminals to scroll local scrollback |
| Mouse Wheel & Click (SGR 1006) | Forwards SGR 1006 wheel/click/drag events (`\x1b[<64;col;rowM` / `\x1b[<65;col;rowM`) to alt-screen agents (`π`, `claude`, `codex`, `htop`), translates Alternate Scroll (`?1007h`), scrolls primary-screen terminals, file panes, Git Diff, and sidebars, and focuses split panes on left-click |
| `<leader>a` / `:Agents` | 2-state toggle for the unified **Global Agent Inbox** sidebar (closes from anywhere if open, otherwise opens/switches to Inbox; Blocked-first urgency sorting across workspaces) |
| Sidebar keys (`AgentsSidebar`) | `j`/`k` navigate, `/` live filter (`Enter` locks, `Esc` clears), `Tab` toggle `all`/`current` workspace scope, `Enter` open, `n` new terminal, `a` new agent, `r` rename, `R` restart exited session, `x`/`d` kill, `f` filter (`All`/`Agents`/`Terms`), `Ctrl+l` focus editor, `q`/`Esc` close |
| `<leader>w` / `<leader>fw` / `:ws` | `<leader>w` toggles the **Workspaces** sidebar (`ws \| files \| git \| inbox`, keeping pinned-first registration order within the local projects list and within each parent repository's worktrees list); `<leader>fw` or bare `:ws` opens the workspace fuzzy picker (MRU order); commands: `:ws <name\|path>`, `:ws add <path>`, `:ws wt <branch> [base]`, `:ws next`, `:ws prev`, `:ws close[!]` (`]w`/`[w` cycle workspaces; rename `r`, pin `p`, remove `x` live in `<leader>w`; in New Worktree modal, `Tab` toggles `origin/main` when present) |
| Workspaces keys (`WorkspacesSidebar`) | `j`/`k` navigate, `/` live filter (`Enter` locks, `Esc` clears), `Enter` switch, `a` add folder, `w` new Git worktree (`Tab` toggles `HEAD` / `origin/main`, `Ctrl+a` spawns agent), `r` rename, `p` pin, `x`/`d` remove/delete, `q`/`Esc` close |
| Terminal File-Link Click & `gf` Preview | Click a file path (or press `gf` in copy mode) inside a terminal/agent buffer to open a transient right-side preview split (italic tab + `preview  q:close` header badge; press `q` to dismiss) |
| `:tabs all\|files\|agents\|terms` | Filter the top tabline by buffer kind with live Agent/Terminal status badges |
| `<leader>fb` + `Tab` | Cycle the Buffer Picker type filter (`All` → `Files` → `Agents` → `Terms`) |

**Supported OSC Escape Sequences:**
- **`OSC 0` / `OSC 2`**: Live session title updates
- **`OSC 7`**: Working directory (`CWD`) tracking
- **`OSC 9` / `OSC 99` / `OSC 777`**: Notifications & non-blocking top-right floating attention toast for background sessions (`⚠ <title>: <msg> · <leader>a`)
- **`OSC 9;4`**: Progress percentage indicator (displayed in the Agents sidebar for `Working` sessions)
- **`OSC 133`**: Semantic prompt zones (`]c` / `[c` navigation) and command exit codes
- **`OSC 7501`**: Structured agent status (`state=blocked|error|working|done|idle|clear`, `kind=permission|question|auth|notification`, `progress`, `title`, `msg`)
- **`OSC 7577`**: Signed Program Resume Protocol (`pid`, `time`, base64 `argv`/`cwd`, `clear=1`, `app`, `session`, `mac=SHA256(body + ":" + OSC7577_TOKEN)` with 60s replay window; direct `argv` exec without shell parsing)

**Agent Hook Helper (`vix hook`):**
`vix hook` translates Claude Code and Codex lifecycle hooks into `OSC 7501` status updates and signed `OSC 7577` resume metadata. Sequences are written directly to `/dev/tty` (never `stdout`, keeping agent JSON hook output clean), and outside `vix` (`VIX_TERMINAL != 1` and `OSC7577_TOKEN` unset) hooks exit `0` silently without emitting escape sequences:
- `vix hook claude [--stdout] [--force]`: Read Claude Code hook JSON from `stdin` and emit `OSC 7501` + signed `OSC 7577` (`claude --resume <session_id>`)
- `vix hook codex [--stdout] [--force]`: Read Codex hook JSON from `stdin` and emit `OSC 7501` + signed `OSC 7577` (`codex resume <session_id>`)
- `vix hook emit --state <working|blocked|done|error|idle|clear> [--kind <permission|input|notification|error>] [--msg <text>] [--progress <0-100>] [--app <name>] [--stdout] [--force]`: Generic `OSC 7501` emitter for custom scripts
- `vix hook print-config <claude|codex>`: Print copy-paste JSON (`~/.claude/settings.json`) or TOML (`~/.codex/config.toml`) hook snippets without modifying user dotfiles

### Git Paired Workbench & Inline Diff Review

Vix includes a built-in Git Paired Workbench for seamless version control and continuous diff review:
- **Git Sidebar (`<leader>g` or `:Git`)**: 2-state toggle (closes immediately from anywhere when Git is open, or opens/switches to Git from another sidebar). Browse modified files and hunks, press `/` to live-filter files or commits (`Enter` locks, `Esc` clears), or press `Tab` to toggle between **Changes** (working tree) and **Commits** (commit-by-commit review).
- **Continuous Diff**: Press `Enter` on any file or commit in the sidebar to open a continuous diff view showing all hunks. Use standard Vim motions to navigate and review.
- **Commits View (`Tab`)**: Switch between `Changes` and `Commits` from either the sidebar or the diff pane to inspect commit history with full inline review comment support.
- **Hunk Management**: Stage (`s`), unstage (`u`), or discard (`x`) individual hunks or whole files directly from the sidebar or the diff view (Changes view).
- **Commit Popup**: Press `c` to open a quick commit message popup.
- **Inline Diff Review Bubbles (`.git/vix-review.json`)**: In Continuous Diff mode (both Changes and Commits views), leave and navigate code review comments directly on diff hunks. Comments are persisted in `.git/vix-review.json` for human–AI paired workflows.
  - `m` / `i`: Add or edit review comment bubble under the cursor
  - `Enter`: Edit the comment when the cursor is on a comment row (or jump to the source file line on code rows)
  - `]m` / `[m`: Jump to the next / previous review comment bubble
  - `t` / `Space`: Toggle comment resolved / open status
  - `x` / `D`: Delete review comment bubble under the cursor

### `vix review` CLI for AI Agents

`vix review` provides a headless command-line interface allowing AI agents, scripts, and CI tools to query and manipulate `.git/vix-review.json`:
- `vix review list [--json] [--all] [--file <path>] [--kind <file|terminal>] [--session <name>]`: List file and/or terminal review comments (defaults to open comments; `--json` outputs machine-readable JSON array, `--all` includes resolved comments, `--kind` filters `file` vs `terminal`, `--session` filters by terminal/agent session title).
- `vix review add <file>:<line> <message...> [--side new|old] [--author <name>]`: Attach a review comment to a line (defaults to `--side new`, `--author agent`).
- `vix review resolve <id>`: Mark comment `#<id>` as resolved.
- `vix review reopen <id>`: Reopen comment `#<id>`.
- `vix review delete <id>`: Delete comment `#<id>`.
- `vix review clear [--resolved]`: Remove all comments (or only resolved comments).
- `vix review path`: Print the absolute path of the `.git/vix-review.json` store file.
- `vix --skill`: Print the bundled concise AI agent skill ([`skills/vix/SKILL.md`](skills/vix/SKILL.md)) to `stdout` for installing into Claude Code, Codex, or other agent skill directories (`vix --skill > ~/.claude/skills/vix/SKILL.md`).

### File Explorer Sidebar

`vix` includes a built-in file explorer sidebar docked to the left of the workspace with support for navigation, split-opening, and floating modal CRUD operations:

| Command / Key | Action |
|---|---|
| `vix <dir>` | Launch vix with file explorer opened and focused on `<dir>` |
| `<leader>e` | 2-state sidebar toggle: closes any open sidebar (`Files`, `Git`, or `Agents`) immediately from anywhere, or opens File Explorer if none is open |
| `:Ex` / `:Explorer` | Open or toggle file explorer sidebar |
| `Ctrl+h` / `Ctrl+l` | Switch focus between editor panes and file explorer |
| `j` / `k` (or arrows) | Move cursor down / up (supports `[count]j` / `[count]k`) |
| `gg` / `G` | Jump to top / bottom entry |
| `Ctrl+d` / `Ctrl+u` | Scroll half-page down / up |
| `Enter` / `l` / `Right` | Open file in active editor pane / expand or collapse directory |
| `h` / `Left` | Collapse directory or navigate to parent directory |
| `v` | Open selected file in a vertical split |
| `s` | Open selected file in a horizontal split |
| `.` | Toggle hidden files (dotfiles) |
| `R` | Refresh file tree (also auto-refreshes live on external/terminal filesystem changes) |
| `a` | Create new file or folder (floating prompt; append `/` for directory) |
| `r` | Rename selected file or folder (floating prompt) |
| `d` | Delete selected file or folder (floating confirmation prompt) |
| `y` / `x` / `p` | Copy / cut / paste selected file or directory (inline `[copy]` / `[cut]` badges; non-destructive copy naming) |
| `Y` | Copy workspace-relative path to unnamed register (and OSC 52 when enabled) |
| `/` | Live recursive filter across files/directories (`Enter` locks for navigation, `Esc` clears) |
| `q` / `Esc` | Close file explorer sidebar or return focus to editor |

Floating CRUD popups (`a` to create, `r` to rename, `d` to delete) appear centered over the workspace with interactive prompts, input handling, and validation.

## Not Yet Supported / Upcoming Roadmap

The following standard Vim features are **not** supported yet:
- In-buffer regex `/` search & `:s` substitute (project-wide regex is available via `<leader>fg` / `:Rg`)
- Macros (`q` / `@`), folding
- LSP autocomplete, rename, and code actions (deferred non-goals)
- External automation / MCP control plane (`vix ctl` / MCP; persistent local `vixd` TUI sessions are built-in via `vix attach`, `vix ls`, `vix kill-server`, and `<leader>D` / `:detach`)
