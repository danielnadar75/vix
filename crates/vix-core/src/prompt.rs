use std::fs;
use std::path::Path;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone)]
pub struct PromptState {
    input: String,
    cursor: usize,
    history: Vec<String>,
    history_idx: usize,
    draft: String,
}

impl Default for PromptState {
    fn default() -> Self {
        Self::new()
    }
}

impl PromptState {
    pub fn new() -> Self {
        Self {
            input: String::new(),
            cursor: 0,
            history: Vec::new(),
            history_idx: 0,
            draft: String::new(),
        }
    }

    pub fn with_history(history: Vec<String>) -> Self {
        let len = history.len();
        Self {
            input: String::new(),
            cursor: 0,
            history,
            history_idx: len,
            draft: String::new(),
        }
    }

    pub fn history(&self) -> &[String] {
        &self.history
    }

    pub fn record_history_entry(&mut self, entry: &str) {
        if !entry.is_empty() && (self.history.is_empty() || self.history.last().unwrap() != entry) {
            self.history.push(entry.to_string());
            if self.history.len() > 100 {
                self.history.remove(0);
            }
        }
        self.history_idx = self.history.len();
    }

    pub fn open(&mut self, initial: &str) {
        self.input = initial.to_string();
        self.cursor = self.input.graphemes(true).count();
        self.history_idx = self.history.len();
        self.draft.clear();
    }

    pub fn input(&self) -> &str {
        &self.input
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn push_char(&mut self, c: char) {
        let grapheme_count = self.input.graphemes(true).count();
        let clamped_cursor = self.cursor.min(grapheme_count);
        let insert_byte = self
            .input
            .grapheme_indices(true)
            .nth(clamped_cursor)
            .map(|(byte_idx, _)| byte_idx)
            .unwrap_or(self.input.len());
        self.input.insert(insert_byte, c);
        let after_byte = insert_byte + c.len_utf8();
        let total_graphemes = self.input.graphemes(true).count();
        self.cursor = self.input[..after_byte]
            .graphemes(true)
            .count()
            .min(total_graphemes);
    }

    pub fn backspace(&mut self) -> bool {
        if self.input.is_empty() {
            return false;
        }
        if self.cursor == 0 {
            return true;
        }
        let mut graphemes: Vec<&str> = self.input.graphemes(true).collect();
        let idx = self.cursor.min(graphemes.len());
        if idx == 0 {
            self.cursor = 0;
            return true;
        }
        graphemes.remove(idx - 1);
        self.input = graphemes.join("");
        self.cursor = idx - 1;
        true
    }

    pub fn delete(&mut self) {
        let mut graphemes: Vec<&str> = self.input.graphemes(true).collect();
        if self.cursor < graphemes.len() {
            graphemes.remove(self.cursor);
            self.input = graphemes.join("");
        }
    }

    pub fn move_left(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
        }
    }

    pub fn move_right(&mut self) {
        let count = self.input.graphemes(true).count();
        if self.cursor < count {
            self.cursor += 1;
        }
    }

    pub fn move_home(&mut self) {
        self.cursor = 0;
    }

    pub fn move_end(&mut self) {
        self.cursor = self.input.graphemes(true).count();
    }

    pub fn set_input_end(&mut self, s: &str) {
        self.input = s.to_string();
        self.cursor = self.input.graphemes(true).count();
    }

    pub fn clear_input(&mut self) {
        self.input.clear();
        self.cursor = 0;
    }

    pub fn cursor_display_width(&self) -> usize {
        self.input
            .graphemes(true)
            .take(self.cursor)
            .map(|g| g.width())
            .sum()
    }

    /// Return a horizontally scrolled slice of `self.input` and the cursor's display-column
    /// offset within `0..max_width` so the cursor stays visible in single-line input popups.
    ///
    /// Respects Unicode grapheme cluster widths (CJK wide chars, ZWJ emoji, combining marks)
    /// and never panics for any `max_width` (including `0`, `1`, `2`).
    pub fn horizontal_window(&self, max_width: usize) -> (&str, usize) {
        if max_width == 0 {
            return ("", 0);
        }

        let items: Vec<(usize, usize, usize)> = self
            .input
            .grapheme_indices(true)
            .map(|(start, g)| (start, start + g.len(), g.width()))
            .collect();
        let cursor_idx = self.cursor.min(items.len());
        let cursor_col: usize = items[..cursor_idx].iter().map(|&(_, _, w)| w).sum();
        let total_w: usize = items.iter().map(|&(_, _, w)| w).sum();

        if total_w < max_width {
            return (&self.input, cursor_col);
        }

        let cursor_need = items
            .get(cursor_idx)
            .map_or(1, |&(_, _, w)| w.max(1))
            .min(max_width);
        let min_start_col = cursor_col.saturating_sub(max_width.saturating_sub(cursor_need));

        let mut start_idx = 0usize;
        let mut start_col = 0usize;
        while start_idx < cursor_idx && start_col < min_start_col {
            start_col += items[start_idx].2;
            start_idx += 1;
        }

        let mut end_idx = start_idx;
        let mut acc_w = 0usize;
        while end_idx < items.len() {
            let w = items[end_idx].2;
            if acc_w + w > max_width {
                break;
            }
            acc_w += w;
            end_idx += 1;
        }

        let slice = if start_idx < end_idx {
            &self.input[items[start_idx].0..items[end_idx - 1].1]
        } else {
            ""
        };
        let cursor_x = cursor_col.saturating_sub(start_col).min(max_width - 1);
        (slice, cursor_x)
    }

    pub fn history_prev(&mut self) {
        if self.history.is_empty() {
            return;
        }
        if self.history_idx == self.history.len() {
            self.draft = self.input.clone();
        }
        if self.history_idx > 0 {
            self.history_idx -= 1;
            self.set_input_end(&self.history[self.history_idx].clone());
        }
    }

    pub fn history_next(&mut self) {
        if self.history_idx < self.history.len() {
            self.history_idx += 1;
            if self.history_idx == self.history.len() {
                self.set_input_end(&self.draft.clone());
            } else {
                self.set_input_end(&self.history[self.history_idx].clone());
            }
        }
    }

    pub fn submit(&mut self) -> String {
        let res = self.input.clone();
        if !res.is_empty() && (self.history.is_empty() || self.history.last().unwrap() != &res) {
            self.history.push(res.clone());
            if self.history.len() > 100 {
                self.history.remove(0);
            }
        }
        self.clear_input();
        self.history_idx = self.history.len();
        self.draft.clear();
        res
    }
}

/// Live `/` search/filter state shared across docked sidebars.
#[derive(Debug, Clone, Default)]
pub struct SidebarFilterState {
    pub active: bool,
    pub editing: bool,
    pub prompt: PromptState,
}

impl SidebarFilterState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start_editing(&mut self) {
        self.active = true;
        self.editing = true;
    }

    pub fn confirm_nav(&mut self) {
        self.editing = false;
        self.active = !self.prompt.input().is_empty();
    }

    pub fn clear(&mut self) {
        self.active = false;
        self.editing = false;
        self.prompt.clear_input();
    }

    pub fn query(&self) -> &str {
        self.prompt.input()
    }

    pub fn has_query(&self) -> bool {
        !self.prompt.input().is_empty()
    }

    /// Smart-case substring match: case-sensitive when `query` contains any uppercase
    /// character, otherwise case-insensitive substring match. Empty query matches all.
    pub fn matches(&self, candidate: &str) -> bool {
        let q = self.prompt.input();
        if q.is_empty() {
            return true;
        }
        if q.chars().any(|c| c.is_uppercase()) {
            candidate.contains(q)
        } else {
            candidate.to_lowercase().contains(&q.to_lowercase())
        }
    }
}

const SET_OPTIONS: &[&str] = &[
    "rnu",
    "nornu",
    "rnu!",
    "relativenumber",
    "norelativenumber",
    "syntax",
    "nosyntax",
    "syntax!",
    "wrap",
    "nowrap",
    "wrap!",
    "tabline",
    "notabline",
    "tabline!",
    "transparent_bg",
    "notransparent_bg",
    "transparent_bg!",
    "clipboard=unnamedplus",
    "clipboard=unnamed",
    "clipboard=",
];

fn complete_from_list(input: &str, candidates: &[&str]) -> Vec<String> {
    let (cmd, _rest) = input.split_once(' ').unwrap();
    let spaces: String = input[cmd.len()..]
        .chars()
        .take_while(|c| *c == ' ')
        .collect();
    let cmd_prefix = format!("{}{}", cmd, spaces);
    let arg_prefix = input[cmd_prefix.len()..].to_lowercase();

    candidates
        .iter()
        .filter(|item| item.starts_with(&arg_prefix))
        .map(|item| format!("{}{}", cmd_prefix, item))
        .collect()
}

const EX_SEARCH_COMMANDS: &[&str] = &[
    "Rg",
    "rg",
    "Grep",
    "grep",
    "Format",
    "format",
    "Fmt",
    "fmt",
    "Diagnostics",
    "LspInfo",
    "LspRestart",
    "LspStop",
    "ws",
    "workspace",
    "tabnew",
    "tabedit",
    "tabterm",
    "tabagent",
    "tabclose",
    "tabonly",
    "tabnext",
    "tabprev",
    "tabrename",
];

pub fn complete_ex_command(input: &str) -> Option<Vec<String>> {
    complete_ex_command_in(input, Path::new("."))
}

pub fn complete_ex_command_in(input: &str, base_dir: &Path) -> Option<Vec<String>> {
    if !input.is_empty() && !input.contains(' ') {
        let matches: Vec<String> = EX_SEARCH_COMMANDS
            .iter()
            .filter(|cmd| cmd.starts_with(input))
            .map(|cmd| (*cmd).to_string())
            .collect();
        if !matches.is_empty() {
            return Some(matches);
        }
    }
    let lower_input = input.to_lowercase();
    if lower_input.starts_with("h ") || lower_input.starts_with("help ") {
        return Some(complete_from_list(input, crate::help::HELP_TOPICS));
    }
    if lower_input.starts_with("theme ")
        || lower_input.starts_with("colo ")
        || lower_input.starts_with("colorscheme ")
    {
        return Some(complete_from_list(input, crate::config::VALID_THEMES));
    }
    if lower_input.starts_with("tabs ") {
        return Some(complete_from_list(
            input,
            &["all", "files", "agents", "terms"],
        ));
    }
    if lower_input.starts_with("lang ")
        || lower_input.starts_with("ft ")
        || lower_input.starts_with("filetype ")
    {
        let mut candidates: Vec<&str> =
            Vec::with_capacity(crate::syntax::ALL_LANGUAGE_NAMES.len() + 2);
        candidates.extend_from_slice(crate::syntax::ALL_LANGUAGE_NAMES);
        candidates.push("none");
        candidates.push("auto");
        return Some(complete_from_list(input, &candidates));
    }
    if lower_input.starts_with("set ") {
        return Some(complete_from_list(input, SET_OPTIONS));
    }
    complete_ex_path_in(input, base_dir)
}

pub fn complete_ex_path(input: &str) -> Option<Vec<String>> {
    complete_ex_path_in(input, Path::new("."))
}

pub fn complete_ex_path_in(input: &str, base_dir: &Path) -> Option<Vec<String>> {
    let mut parts = input.splitn(2, ' ');
    let cmd = parts.next()?;

    let is_ws_cmd = matches!(cmd, "ws" | "workspace");
    let is_valid_cmd = is_ws_cmd
        || matches!(
            cmd,
            "e" | "e!"
                | "edit"
                | "edit!"
                | "w"
                | "write"
                | "wq"
                | "sp"
                | "split"
                | "vsp"
                | "vsplit"
                | "tabnew"
                | "tabe"
                | "tabedit"
        );

    if !is_valid_cmd || input.len() == cmd.len() {
        return None;
    }

    let space_len = input[cmd.len()..].chars().take_while(|c| *c == ' ').count();
    let mut prefix_len = cmd.len() + space_len;
    if space_len == 0 {
        return None;
    }

    if is_ws_cmd && input[prefix_len..].starts_with("add ") {
        let after_add = &input[prefix_len + 3..];
        let add_spaces = after_add.chars().take_while(|c| *c == ' ').count();
        prefix_len += 3 + add_spaces;
    }

    let cmd_prefix = &input[..prefix_len];
    let path_fragment = &input[prefix_len..];

    let dir_to_scan: std::path::PathBuf;
    let file_prefix;
    let display_prefix;

    if path_fragment == "~" {
        let home = std::env::var("HOME").unwrap_or_default();
        dir_to_scan = if home.is_empty() {
            base_dir.to_path_buf()
        } else {
            std::path::PathBuf::from(home)
        };
        file_prefix = String::new();
        display_prefix = "~/".to_string();
    } else if let Some(stripped) = path_fragment.strip_prefix("~/") {
        let home = std::env::var("HOME").unwrap_or_default();
        if let Some(last_slash) = stripped.rfind('/') {
            let dir_part = &stripped[..last_slash];
            let rel_dir = dir_part.trim_start_matches('/');
            dir_to_scan = if home.is_empty() {
                base_dir.join(rel_dir)
            } else {
                std::path::PathBuf::from(home).join(rel_dir)
            };
            file_prefix = stripped[last_slash + 1..].to_string();
            display_prefix = format!("~/{}/", dir_part);
        } else {
            dir_to_scan = if home.is_empty() {
                base_dir.to_path_buf()
            } else {
                std::path::PathBuf::from(home)
            };
            file_prefix = stripped.to_string();
            display_prefix = "~/".to_string();
        }
    } else if let Some(last_slash) = path_fragment.rfind('/') {
        let dir_part = &path_fragment[..last_slash];
        dir_to_scan = if dir_part.is_empty() {
            std::path::PathBuf::from("/")
        } else {
            let part_path = Path::new(dir_part);
            if part_path.is_absolute() {
                part_path.to_path_buf()
            } else {
                base_dir.join(part_path)
            }
        };
        file_prefix = path_fragment[last_slash + 1..].to_string();
        display_prefix = format!("{}/", dir_part);
    } else {
        dir_to_scan = base_dir.to_path_buf();
        file_prefix = path_fragment.to_string();
        display_prefix = "".to_string();
    }

    let mut candidates = Vec::new();
    if let Ok(entries) = fs::read_dir(&dir_to_scan) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') && !file_prefix.starts_with('.') {
                continue;
            }
            if name.starts_with(&file_prefix) {
                let is_dir = entry.path().is_dir();
                if is_ws_cmd && !is_dir {
                    continue;
                }
                let suffix = if is_dir { "/" } else { "" };
                candidates.push(format!(
                    "{}{}{}{}",
                    cmd_prefix, display_prefix, name, suffix
                ));
            }
        }
    }

    candidates.sort();
    Some(candidates)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_prompt_state_basic() {
        let mut state = PromptState::new();
        state.open("hello");
        assert_eq!(state.input(), "hello");
        assert_eq!(state.cursor(), 5);

        state.move_left();
        assert_eq!(state.cursor(), 4);
        state.push_char('a');
        assert_eq!(state.input(), "hellao");
        assert_eq!(state.cursor(), 5);

        assert!(state.backspace());
        assert_eq!(state.input(), "hello");
        assert_eq!(state.cursor(), 4);

        state.delete();
        assert_eq!(state.input(), "hell");
        assert_eq!(state.cursor(), 4);

        state.move_home();
        assert_eq!(state.cursor(), 0);
        state.delete();
        assert_eq!(state.input(), "ell");
    }

    #[test]
    fn test_prompt_state_unicode() {
        let mut state = PromptState::new();
        state.open("a界👍b");
        assert_eq!(state.cursor(), 4);
        assert_eq!(state.cursor_display_width(), 1 + 2 + 2 + 1); // a=1, 界=2, 👍=2, b=1

        state.move_left();
        assert_eq!(state.cursor(), 3);
        assert_eq!(state.cursor_display_width(), 5);
        state.delete();
        assert_eq!(state.input(), "a界👍");

        state.move_left();
        assert_eq!(state.cursor(), 2);
        assert!(state.backspace());
        assert_eq!(state.input(), "a👍");
        assert_eq!(state.cursor(), 1);
    }

    #[test]
    fn test_prompt_state_combining_diacritics_no_panic() {
        let mut state = PromptState::new();
        state.push_char('e');
        assert_eq!(state.cursor(), 1);
        // Combining acute accent merges into existing grapheme "e\u{0301}" -> cursor stays 1!
        state.push_char('\u{0301}');
        assert_eq!(state.input(), "e\u{0301}");
        assert_eq!(state.cursor(), 1);
        // Pushing another char after combining mark must NOT panic
        state.push_char('x');
        assert_eq!(state.input(), "e\u{0301}x");
        assert_eq!(state.cursor(), 2);

        // Backspace removes 'x', then removes whole combining cluster "e\u{0301}"
        assert!(state.backspace());
        assert_eq!(state.input(), "e\u{0301}");
        assert_eq!(state.cursor(), 1);
        assert!(state.backspace());
        assert_eq!(state.input(), "");
        assert_eq!(state.cursor(), 0);

        // Mid-string combining diacritic insertion
        state.open("ab");
        state.move_left(); // cursor between 'a' and 'b' (index 1)
        state.push_char('\u{0301}');
        assert_eq!(state.input(), "a\u{0301}b");
        assert_eq!(state.cursor(), 1);
        state.push_char('z');
        assert_eq!(state.input(), "a\u{0301}zb");
        assert_eq!(state.cursor(), 2);
    }

    #[test]
    fn test_prompt_state_history() {
        let mut state = PromptState::new();
        state.open("a");
        state.submit();
        state.open("b");
        state.submit();

        state.open("draft");
        state.history_prev();
        assert_eq!(state.input(), "b");
        state.history_prev();
        assert_eq!(state.input(), "a");
        state.history_prev(); // doesn't go before 0
        assert_eq!(state.input(), "a");

        state.history_next();
        assert_eq!(state.input(), "b");
        state.history_next();
        assert_eq!(state.input(), "draft");
        state.history_next(); // doesn't go past draft
        assert_eq!(state.input(), "draft");
    }

    #[test]
    fn test_prompt_state_empty_backspace() {
        let mut state = PromptState::new();
        assert!(!state.backspace()); // empty -> false
        state.push_char('a');
        state.move_left();
        assert!(state.backspace()); // no-op but true
        assert_eq!(state.input(), "a");
    }

    #[test]
    fn test_complete_ex_command_help() {
        let c = complete_ex_command("h rn").unwrap();
        assert_eq!(c, vec!["h rnu"]);

        let c = complete_ex_command("help   o").unwrap();
        assert_eq!(c, vec!["help   options"]);
    }

    #[test]
    fn test_complete_ex_command_theme_and_set() {
        let all_themes = complete_ex_command("theme ").unwrap();
        assert_eq!(all_themes.len(), crate::config::VALID_THEMES.len());
        assert!(all_themes.contains(&"theme gruvbox".to_string()));
        assert!(all_themes.contains(&"theme opencode".to_string()));
        assert!(all_themes.contains(&"theme tokyo-night".to_string()));

        assert_eq!(
            complete_ex_command("theme cat").unwrap(),
            vec!["theme catppuccin-mocha", "theme catppuccin-latte"]
        );
        assert_eq!(
            complete_ex_command("colo  g").unwrap(),
            vec!["colo  gruvbox"]
        );
        assert_eq!(
            complete_ex_command("ColorScheme T").unwrap(),
            vec!["ColorScheme tokyo-night"]
        );

        assert_eq!(
            complete_ex_command("set rn").unwrap(),
            vec!["set rnu", "set rnu!"]
        );
        assert_eq!(
            complete_ex_command("SET   w").unwrap(),
            vec!["SET   wrap", "SET   wrap!"]
        );
        assert_eq!(
            complete_ex_command("set tab").unwrap(),
            vec!["set tabline", "set tabline!"]
        );
        assert_eq!(
            complete_ex_command("set syn").unwrap(),
            vec!["set syntax", "set syntax!"]
        );
        assert_eq!(
            complete_ex_command("set trans").unwrap(),
            vec!["set transparent_bg", "set transparent_bg!"]
        );
        assert_eq!(
            complete_ex_command("set no").unwrap(),
            vec![
                "set nornu",
                "set norelativenumber",
                "set nosyntax",
                "set nowrap",
                "set notabline",
                "set notransparent_bg",
            ]
        );
    }

    #[test]
    fn test_complete_ex_command_language() {
        let all = complete_ex_command("lang ").unwrap();
        for &lang in crate::syntax::ALL_LANGUAGE_NAMES {
            assert!(
                all.contains(&format!("lang {lang}")),
                "expected completion for {lang}"
            );
        }
        assert!(all.contains(&"lang none".to_string()));
        assert!(all.contains(&"lang auto".to_string()));

        assert_eq!(
            complete_ex_command("lang t").unwrap(),
            vec!["lang typescript", "lang tsx", "lang toml"]
        );
        assert_eq!(complete_ex_command("ft  p").unwrap(), vec!["ft  python"]);
        assert_eq!(
            complete_ex_command("FileType R").unwrap(),
            vec!["FileType rust"]
        );
        assert_eq!(complete_ex_command("lang n").unwrap(), vec!["lang none"]);
        assert_eq!(complete_ex_command("ft a").unwrap(), vec!["ft auto"]);
    }

    #[test]
    fn test_complete_ex_command_tabs_case_insensitive() {
        assert_eq!(
            complete_ex_command("tabs ").unwrap(),
            vec!["tabs all", "tabs files", "tabs agents", "tabs terms"]
        );
        assert_eq!(
            complete_ex_command("TABS ").unwrap(),
            vec!["TABS all", "TABS files", "TABS agents", "TABS terms"]
        );
        assert_eq!(
            complete_ex_command("Tabs a").unwrap(),
            vec!["Tabs all", "Tabs agents"]
        );
        assert_eq!(complete_ex_command("TABS  F").unwrap(), vec!["TABS  files"]);
    }

    #[test]
    fn test_complete_ex_command_global_search() {
        assert_eq!(complete_ex_command("R").unwrap(), vec!["Rg"]);
        assert_eq!(complete_ex_command("r").unwrap(), vec!["rg"]);
        assert_eq!(complete_ex_command("Gr").unwrap(), vec!["Grep"]);
        assert_eq!(complete_ex_command("gr").unwrap(), vec!["grep"]);
    }

    #[test]
    fn test_prompt_state_horizontal_window_ascii_and_unicode() {
        let mut state = PromptState::new();
        state.open("claude --resume 1234567890abcdef --model sonnet");
        // Fits completely when viewport is wide enough
        let (vis, cx) = state.horizontal_window(80);
        assert_eq!(vis, state.input());
        assert_eq!(cx, state.input().len());

        // Narrow viewport (10 cols) with cursor at end keeps tail + cursor inside 0..10
        let (vis_end, cx_end) = state.horizontal_window(10);
        assert_eq!(vis_end, "el sonnet");
        assert_eq!(cx_end, 9);

        // Moving cursor to Home scrolls viewport back to start
        state.move_home();
        let (vis_home, cx_home) = state.horizontal_window(10);
        assert_eq!(vis_home, "claude --r");
        assert_eq!(cx_home, 0);

        // Wide CJK + combining diacritic + ZWJ emoji never splits clusters or overflows
        state.open("a界e\u{0301}👨‍👩‍👧‍👦z");
        let (vis_u, cx_u) = state.horizontal_window(5);
        assert!(vis_u.width() <= 5, "vis_u={vis_u:?}");
        assert!(cx_u < 5, "cx_u={cx_u}");
        assert!(vis_u.ends_with('z'), "expected tail 'z' visible: {vis_u:?}");

        // Tiny / zero widths must never panic
        assert_eq!(state.horizontal_window(0), ("", 0));
        let (vis_1, cx_1) = state.horizontal_window(1);
        assert!(vis_1.width() <= 1);
        assert_eq!(cx_1, 0);
        let (vis_2, cx_2) = state.horizontal_window(2);
        assert!(vis_2.width() <= 2);
        assert!(cx_2 < 2);
    }

    #[test]
    fn test_complete_ex_path() {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_micros();
        let path = std::env::temp_dir().join(format!("vix_test_complete_{}", timestamp));
        fs::create_dir_all(&path).unwrap();

        fs::File::create(path.join("file1.txt")).unwrap();
        fs::File::create(path.join("file2.rs")).unwrap();
        fs::create_dir(path.join("src")).unwrap();
        fs::File::create(path.join(".hidden")).unwrap();

        let c = complete_ex_path_in("e f", &path).unwrap();
        assert_eq!(c, vec!["e file1.txt", "e file2.rs"]);

        let c = complete_ex_path_in("edit  f", &path).unwrap();
        assert_eq!(c, vec!["edit  file1.txt", "edit  file2.rs"]);

        let c = complete_ex_path_in("e s", &path).unwrap();
        assert_eq!(c, vec!["e src/"]);

        let c = complete_ex_path_in("e .", &path).unwrap();
        assert!(c.contains(&"e .hidden".to_string()));

        let c = complete_ex_path_in("vsp f", &path).unwrap();
        assert_eq!(c, vec!["vsp file1.txt", "vsp file2.rs"]);

        let c = complete_ex_path_in("sp s", &path).unwrap();
        assert_eq!(c, vec!["sp src/"]);

        let c = complete_ex_path_in("set f", &path);
        assert_eq!(c, None);

        fs::remove_dir_all(&path).unwrap();
    }

    #[test]
    fn test_complete_set_clipboard() {
        let exact = complete_ex_command("set clipboard=").unwrap();
        assert_eq!(
            exact,
            vec![
                "set clipboard=unnamedplus".to_string(),
                "set clipboard=unnamed".to_string(),
                "set clipboard=".to_string(),
            ]
        );
        let prefix = complete_ex_command("set clip").unwrap();
        assert_eq!(prefix, exact);
        let plus = complete_ex_command("set clipboard=unnamedp").unwrap();
        assert_eq!(plus, vec!["set clipboard=unnamedplus".to_string()]);
    }

    #[test]
    fn test_complete_ex_path_repeated_slash_after_tilde_stays_in_home() {
        let home = std::env::var("HOME").unwrap_or_default();
        if home.is_empty() {
            return;
        }
        // ~//tmp/... must resolve relative to HOME (i.e. $HOME/tmp), never replace HOME with /tmp.
        let home_tmp = std::path::PathBuf::from(&home).join("tmp");
        let root_tmp = std::path::PathBuf::from("/tmp");
        if home_tmp.is_dir() || !root_tmp.is_dir() {
            return;
        }
        let c = complete_ex_path_in("e ~//tmp/", &root_tmp);
        assert!(
            c.is_none() || c.as_ref().is_some_and(|v| v.is_empty()),
            "~//tmp/ must not leak root /tmp entries when $HOME/tmp does not exist, got: {c:?}"
        );
    }
}

#[cfg(test)]
mod lsp_prompt_tests {
    use super::*;

    #[test]
    fn completes_lsp_ex_commands() {
        let lsp_completions = complete_ex_command("Lsp").unwrap();
        assert!(lsp_completions.contains(&"LspInfo".to_string()));
        assert!(lsp_completions.contains(&"LspRestart".to_string()));
        assert!(lsp_completions.contains(&"LspStop".to_string()));

        let for_completions = complete_ex_command("For").unwrap();
        assert!(for_completions.contains(&"Format".to_string()));

        let diag_completions = complete_ex_command("Diag").unwrap();
        assert!(diag_completions.contains(&"Diagnostics".to_string()));
    }
}
