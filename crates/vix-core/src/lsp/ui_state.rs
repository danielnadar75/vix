use crate::global_search::PreviewLine;
use crate::lsp::protocol::DiagnosticSeverity;
use std::path::PathBuf;

pub fn sanitize_lsp_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '\x1b' => {
                if let Some(&next) = chars.peek() {
                    match next {
                        '[' => {
                            chars.next();
                            while let Some(&c) = chars.peek() {
                                chars.next();
                                if (0x40..=0x7E).contains(&(c as u32)) {
                                    break;
                                }
                            }
                        }
                        ']' => {
                            chars.next();
                            let mut in_esc = false;
                            while let Some(&c) = chars.peek() {
                                chars.next();
                                if c == '\x07' {
                                    break;
                                }
                                if c == '\x1b' {
                                    in_esc = true;
                                } else if in_esc && c == '\\' {
                                    break;
                                } else {
                                    in_esc = false;
                                }
                            }
                        }
                        _ => {
                            chars.next();
                        }
                    }
                }
            }
            '\r' => {}
            '\n' | '\t' => {
                out.push(c);
            }
            c if (0x00..=0x1F).contains(&(c as u32)) || c == '\x7F' => {}
            c if (0x80..=0x9F).contains(&(c as u32)) => {}
            c => {
                out.push(c);
            }
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoverPopupState {
    pub lines: Vec<String>,
    pub scroll: usize,
    pub focused: bool,
    pub anchor_line: usize,
    pub anchor_col: usize,
}

impl HoverPopupState {
    pub fn from_markdown(markdown: &str, anchor_line: usize, anchor_col: usize) -> Self {
        let sanitized = sanitize_lsp_text(markdown);
        let lines = sanitized.lines().map(|s| s.to_string()).collect();
        Self {
            lines,
            scroll: 0,
            focused: false,
            anchor_line,
            anchor_col,
        }
    }

    pub fn max_scroll(&self, viewport_h: usize) -> usize {
        self.lines.len().saturating_sub(viewport_h)
    }

    pub fn scroll_down(&mut self, n: usize, viewport_h: usize) {
        self.scroll = self
            .scroll
            .saturating_add(n)
            .min(self.max_scroll(viewport_h));
    }

    pub fn scroll_up(&mut self, n: usize) {
        self.scroll = self.scroll.saturating_sub(n);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiagnosticScope {
    Buffer,
    Workspace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LspPickerKind {
    Locations { title: String },
    Diagnostics { scope: DiagnosticScope },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LspPickerItem {
    pub path: PathBuf,
    pub line: usize,
    pub col: usize,
    pub label: String,
    pub detail: String,
    pub severity: Option<DiagnosticSeverity>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LspPickerState {
    pub kind: LspPickerKind,
    pub items: Vec<LspPickerItem>,
    pub selected: usize,
    pub preview_lines: Vec<PreviewLine>,
    pub preview_target_line: Option<usize>,
}

impl LspPickerState {
    pub const MAX_LSP_PICKER_ITEMS: usize = 2_000;

    pub fn new(kind: LspPickerKind, mut items: Vec<LspPickerItem>) -> Self {
        if items.len() > Self::MAX_LSP_PICKER_ITEMS {
            items.truncate(Self::MAX_LSP_PICKER_ITEMS);
        }
        let mut state = Self {
            kind,
            items,
            selected: 0,
            preview_lines: Vec::new(),
            preview_target_line: None,
        };
        state.refresh_preview();
        state
    }

    pub fn move_up(&mut self) {
        if self.items.is_empty() {
            return;
        }
        if self.selected == 0 {
            self.selected = self.items.len() - 1;
        } else {
            self.selected -= 1;
        }
        self.refresh_preview();
    }

    pub fn move_down(&mut self) {
        if self.items.is_empty() {
            return;
        }
        if self.selected + 1 >= self.items.len() {
            self.selected = 0;
        } else {
            self.selected += 1;
        }
        self.refresh_preview();
    }

    pub fn selected_item(&self) -> Option<&LspPickerItem> {
        self.items.get(self.selected)
    }

    pub fn refresh_preview(&mut self) {
        self.preview_lines.clear();
        self.preview_target_line = None;

        let (item_path, item_line) = match self.selected_item() {
            Some(item) => (item.path.clone(), item.line),
            None => return,
        };

        self.preview_target_line = Some(item_line);

        use std::fs::File;

        if !std::fs::metadata(&item_path).is_ok_and(|m| m.is_file()) {
            return;
        }

        let file = match File::open(&item_path) {
            Ok(f) => f,
            Err(_) => return,
        };

        let mut buf = Vec::new();
        let _ = std::io::Read::read_to_end(&mut std::io::Read::take(file, 256 * 1024), &mut buf);

        let text = String::from_utf8_lossy(&buf);
        let sanitized = sanitize_lsp_text(&text);
        let all_lines: Vec<&str> = sanitized.lines().collect();

        let target_idx = item_line.saturating_sub(1);
        let start_idx = target_idx.saturating_sub(30);
        let end_idx = (target_idx + 30).min(all_lines.len());

        if start_idx < all_lines.len() {
            for (i, line) in all_lines.iter().enumerate().take(end_idx).skip(start_idx) {
                self.preview_lines.push(PreviewLine {
                    line_num: i + 1,
                    text: line.to_string(),
                    is_match: i == target_idx,
                    match_byte_range: None,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn sanitize_lsp_text_strips_ansi_osc_and_control_chars() {
        let raw = "\x1b[31merr\x1b[0m\x1b]7;file:///evil\x07\x00ok\nline2";
        let clean = sanitize_lsp_text(raw);
        assert_eq!(clean, "errok\nline2");
    }

    #[test]
    fn hover_popup_scroll_clamps_safely() {
        let mut hover = HoverPopupState {
            lines: vec!["1".into(), "2".into(), "3".into()],
            scroll: 0,
            focused: true,
            anchor_line: 0,
            anchor_col: 0,
        };

        hover.scroll_down(5, 2);
        assert_eq!(hover.scroll, 1);

        hover.scroll_down(5, 0);
        assert_eq!(hover.scroll, 3);

        hover.scroll_up(10);
        assert_eq!(hover.scroll, 0);

        let mut empty_hover = HoverPopupState {
            lines: vec![],
            scroll: 0,
            focused: true,
            anchor_line: 0,
            anchor_col: 0,
        };
        empty_hover.scroll_down(5, 10);
        assert_eq!(empty_hover.scroll, 0);
        empty_hover.scroll_down(5, 0);
        assert_eq!(empty_hover.scroll, 0);
        empty_hover.scroll_up(5);
        assert_eq!(empty_hover.scroll, 0);
    }

    #[test]
    fn picker_caps_at_2000_and_loads_live_preview_around_target_line() {
        let path = std::env::temp_dir().join(format!("vix_test_lsp_picker_{}", std::process::id()));
        let mut temp_file = std::fs::File::create(&path).unwrap();
        for i in 1..=100 {
            writeln!(temp_file, "Line {}", i).unwrap();
        }

        let mut items = Vec::new();
        for i in 0..2500 {
            items.push(LspPickerItem {
                path: path.clone(),
                line: 50,
                col: 0,
                label: format!("Item {}", i),
                detail: "".into(),
                severity: None,
            });
        }

        let mut picker = LspPickerState::new(
            LspPickerKind::Locations {
                title: "Test".into(),
            },
            items,
        );
        assert_eq!(picker.items.len(), 2000);

        picker.move_up();
        assert_eq!(picker.selected, 1999);

        picker.move_down();
        assert_eq!(picker.selected, 0);

        assert_eq!(picker.preview_target_line, Some(50));
        let match_line = picker.preview_lines.iter().find(|l| l.is_match).unwrap();
        assert_eq!(match_line.line_num, 50);
        assert_eq!(match_line.text, "Line 50");
        let _ = std::fs::remove_file(path);
    }
}
