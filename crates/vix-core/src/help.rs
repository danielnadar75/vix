pub const HELP_TOPICS: &[&str] = &[
    "buffers",
    "commands",
    "config",
    "editing",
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
    "visual",
    "vixrc",
    "windows",
];

pub const HELP_TEXT: &str = r#"*vix-help*
Welcome to Vix!

*modes*
Modes & Color Theme

*motions*
Navigation, {}/H/M/L/g_, f/F/t/T/;/,, %, Jump List, Marks, :42

*editing*
Insert + Auto-Indent, Operators, Text Objects, Quick Edits (~/r/J/D/C/Y/s/S/Ctrl+a/Ctrl+x/.), Undo/Redo

*visual*
Visual (v), V-Line (V), Visual-Block (Ctrl+v I/A/c/d/y/~/r, blockwise p/P), o, gv

*registers*
"", "a–"z, "A–"Z, "+ OSC 52

*search* *substitute*
/, ?, *, #, n/N, :noh, :s, :%s, :'<,'>s

*buffers*
:e, :bn, :bp, :b, :bd, :bd!, :ls, :w, :wa, :wq, :qa, :wqa, multi-file CLI

*splits* *windows*
:sp, :vsp, :only, :q, Ctrl+h/j/k/l, Ctrl+w ..., <leader>v/s/q

*picker*
<leader>ff, <leader>fb, Enter, Ctrl+v, Ctrl+s/Ctrl+x, Up/Down/Ctrl+p/Ctrl+n, Esc

*options* *rnu* *relativenumber* *config* *vixrc*
:set rnu, :set relativenumber, :set nornu, :set norelativenumber, :set rnu!, ~/.vixrc (leader, relative_number = true)

*commands*
Full Ex Command & Prompt Editing/History/Autocomplete Reference

*perf* *telemetry*
:perf (performance stats), --log <path> / VIX_LOG=<path> (Flight Recorder), >2s Hang Watchdog
*syntax*

Tree-sitter syntax highlighting is supported for:
Rust, TypeScript (TS/TSX), JavaScript (JS/JSX), Go, JSON, and Markdown.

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
        assert_eq!(HELP_TOPICS.len(), 20);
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
        ];
        for alias in aliases {
            assert!(
                find_help_topic_line(alias).is_some(),
                "Alias missing: {}",
                alias
            );
        }

        assert!(find_help_topic_line("indent").is_some());
        assert!(find_help_topic_line("perf").is_some());
        assert!(find_help_topic_line("telemetry").is_some());
        assert_eq!(find_help_topic_line(""), Some(0));
        assert_eq!(find_help_topic_line("zzz_nonexistent_topic"), None);
    }
}
