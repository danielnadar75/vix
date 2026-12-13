pub const HELP_TOPICS: &[&str] = &[
    "buffers", "commands", "config", "editing", "modes", "motions", "options", "picker",
    "registers", "relativenumber", "rnu", "search", "splits", "substitute", "visual", "vixrc",
    "windows",
];

pub const HELP_TEXT: &str = r#"
*vix-help*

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
        assert_eq!(HELP_TOPICS.len(), 17);
        assert_eq!(HELP_TOPICS[0], "buffers");
    }

    #[test]
    fn test_find_help_topic_line() {
        assert!(find_help_topic_line("options").is_some());
        assert!(find_help_topic_line("xyz_nonexistent").is_none());
        assert!(find_help_topic_line("set").is_some());
        assert!(find_help_topic_line("vsp").is_some());
    }
}
