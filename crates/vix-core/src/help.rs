pub const HELP_TOPICS: &[&str] = &[
    "buffers",
    "colorscheme",
    "commands",
    "config",
    "editing",
    "explorer",
    "git",
    "modes",
    "motions",
    "options",
    "perf",
    "picker",
    "registers",
    "relativenumber",
    "rnu",
    "search",
    "splits",
    "substitute",
    "syntax",
    "telemetry",
    "theme",
    "visual",
    "vixrc",
    "windows",
    "wrap",
];

pub const HELP_TEXT: &str = r#"*vix-help*
Welcome to Vix!

*modes* *colorscheme* *theme*
Modes & Color Themes:
  :theme / :colorscheme / :colo          Open interactive theme picker (live preview)
    Enter: apply · Ctrl+s: save to ~/.vixrc · Esc: cancel
  :theme <name> / :colorscheme <name> / :colo <name>
    Apply theme directly (supports Tab completion)
  Built-in themes: default, catppuccin-mocha, catppuccin-latte, tokyo-night, gruvbox

*motions*
Navigation: h/j/k/l, w/b/e/ge, {}/H/M/L/g_, f/F/t/T/;/,, %, Jump List, Marks, :42
Visual line navigation: gj (down visual row), gk (up visual row)

*editing*
Insert + Auto-Indent, Operators, Text Objects, Quick Edits (~/r/J/D/C/Y/s/S/Ctrl+a/Ctrl+x/.), Undo/Redo

*visual*
Visual (v), V-Line (V), Visual-Block (Ctrl+v I/A/c/d/y/~/r, blockwise p/P), o, gv
Visual paste: p/P replaces the visual selection

*registers*
"", "a–"z, "A–"Z, "+ OSC 52 system clipboard

*search* *substitute*
/, ?, *, #, n/N, :noh, :s, :%s, :'<,'>s

*buffers*
:e, :bn, :bp, :b, :bd, :bd!, :ls, :w, :wa, :wq, :qa, :wqa, multi-file CLI

*splits* *windows*
:sp, :vsp, :only, :q, Ctrl+h/j/k/l, Ctrl+w ..., <leader>v/s/q

*explorer*
File Explorer:
  <leader>e             Toggle file explorer sidebar
  :Ex, :Explorer        Toggle or open file explorer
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
    R                   Refresh file tree
    a                   Add new file (end with / to create directory)
    r                   Rename selected file or directory
    d                   Delete selected file or directory (confirms)
    q                   Close explorer sidebar

*picker*
Fuzzy Picker:
  <leader>ff (Files), <leader>fb (Buffers), :theme / :colo (Themes)
  Navigation: Up/Down/Ctrl+p/Ctrl+n, Esc (cancel)
  Files/Buffers: Enter (open), Ctrl+v (vertical split), Ctrl+s / Ctrl+x (horizontal split)
  Themes: Enter (apply), Ctrl+s (save to ~/.vixrc), Esc (revert & close)

*options* *wrap* *rnu* *relativenumber* *config* *vixrc*
Options:
  :set wrap, :set nowrap, :set wrap!   Toggle soft line wrapping
  :set rnu, :set relativenumber, :set nornu, :set norelativenumber, :set rnu!
  :set tabline (:set tl), :set notabline (:set notl), :set tabline! (:set tl!)
                                       Toggle top buffer tabline (default: off)
  :source [file] (or :so [file], :reload) Reload ~/.vixrc configuration
  Configuration (~/.vixrc):
    leader = " "
    relative_number = true
    wrap = true
    tabline = false
    theme = "default"
    syntax = true
    icons = "nerd"
    log_path = "..."

*commands*
Full Ex Command & Prompt Editing/History/Autocomplete Reference:
  :w, :wa, :wq, :q, :qa, :qa!, :wqa, :x, :e, :e!, :b, :bn, :bp, :bd, :bd!, :ls
  :sp, :vsp, :only, :help (:h), :perf, :Ex (:Explorer)
  :theme (:colorscheme, :colo) [name], :source (:so), :reload
  :set wrap|nowrap|wrap!, :set rnu|relativenumber|nornu|norelativenumber|rnu!
  :set tabline|notabline|tabline! (or tl|notl|tl!)
  :syntax on|off|toggle, :set syntax|nosyntax
  Tab completion: file paths (:e/:w/:wq), help topics (:help/:h), theme names (:theme/:colorscheme/:colo)

*perf* *telemetry*
:perf (performance stats), --log <path> / VIX_LOG=<path> (Flight Recorder), >2s Hang Watchdog

*syntax*
Tree-sitter syntax highlighting is supported for 11 built-in languages:
Rust, TypeScript (TS/TSX), JavaScript (JS/JSX), Go, JSON, Markdown, YAML,
TOML, Bash/Shell (including shebangs & shell dotfiles), C, and Python (including shebangs).

Commands:
  :syntax on        Enable syntax highlighting
  :syntax off       Disable syntax highlighting
  :syntax toggle    Toggle syntax highlighting
  :syntax!          Alias for :syntax toggle
  :set syntax       Alias for :syntax on
  :set nosyntax     Alias for :syntax off

Configuration (~/.vixrc):
  syntax = true     (default: true)
  log_path = "..."  Set a custom path for the debug log file (e.g. "~/.vix.log")

==============================================================================
*git*           Git Paired Workbench and Continuous Diff

Vix features a built-in Git Paired Workbench to manage version control directly
from your editor. It consists of the Git Sidebar for staging and committing,
and Continuous Diff mode for inline hunk-by-hunk review and editing.

Opening Git Mode:
    <leader>g     Open the Git Sidebar.
    :Git or :G    Open the Git Sidebar via ex command.

Git Sidebar Keybindings:
    j / k         Navigate up and down the file/hunk tree.
    s             Stage the selected file or hunk.
    u             Unstage the selected file or hunk.
    S             Stage all changes in the repository.
    U             Unstage all changes in the repository.
    x             Discard (revert) the selected file or hunk.
    c             Open the Commit popup to write a commit message.
    Enter         Open the selected file or hunk in Continuous Diff mode.
    Ctrl+l        Focus the editor (Continuous Diff) pane.
    R             Refresh Git status.
    q             Close the Git Sidebar and Continuous Diff pane.

Continuous Diff Vim Motions (Editor Pane):
    Normal Vim motions and operators work as usual, but the file is presented
    as a continuous stream of modified hunks. You can edit the working tree
    directly.

    ]h / [h       Jump to the next / previous hunk.
    ]f / [f       Jump to the next / previous file.
    s             Stage the current hunk.
    u             Unstage the current hunk.
    x             Discard (revert) the current hunk.
    c             Jump to the Commit popup.
    y             Yank the current hunk's text.
    Enter         Go to the corresponding line in the real file buffer.
    Ctrl+h        Focus the Git Sidebar pane.
    q             Close the Git Sidebar and Continuous Diff pane.

Inline Review Comments (Continuous Diff):
    m / i         Add or edit review comment bubble under cursor.
    ]m / [m       Jump to the next / previous review comment.
    t / Space     Toggle comment resolved / open status.
    x / D         Delete review comment under cursor.

Review CLI (`vix review`):
    vix review [subcommand] operates on `.git/vix-review.json` for AI agents.
    list [--json] [--all] [--file <path>]
                  List open (or all) review comments.
    add <file>:<line> <msg...> [--side new|old] [--author <name>]
                  Add review comment at line.
    resolve <id>  Mark comment #<id> as resolved.
    reopen <id>   Reopen comment #<id>.
    delete <id>   Delete comment #<id>.
    clear [--resolved]
                  Clear all (or only resolved) comments.
    path          Print path to .git/vix-review.json store.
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
        "colo" => "colorscheme",
        "nowrap" => "wrap",
        "tabline" | "tl" | "notabline" | "notl" => "options",
        "reload" | "so" => "config",
        "ex" | "filetree" => "explorer",
        "diff" | "g" | "review" => "git",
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
        assert_eq!(HELP_TOPICS.len(), 25);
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
            "colo",
            "nowrap",
            "reload",
            "so",
            "ex",
            "filetree",
            "diff",
            "g",
            "review",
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
        assert_eq!(find_help_topic_line(""), Some(0));
        assert_eq!(find_help_topic_line("zzz_nonexistent_topic"), None);
    }
}
