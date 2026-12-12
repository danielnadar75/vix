use std::borrow::Cow;
use std::fmt;
use std::path::{Path, PathBuf};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub const TAB_WIDTH: usize = 4;

#[derive(Debug)]
pub enum BufferError {
    Io { path: PathBuf, source: std::io::Error },
    IsDirectory(PathBuf),
    InvalidUtf8(PathBuf),
}

impl fmt::Display for BufferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BufferError::Io { path, source } => {
                write!(f, "IO error on {}: {}", path.display(), source)
            }
            BufferError::IsDirectory(path) => {
                write!(f, "Path is a directory: {}", path.display())
            }
            BufferError::InvalidUtf8(path) => {
                write!(f, "File is not valid UTF-8: {}", path.display())
            }
        }
    }
}

impl std::error::Error for BufferError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            BufferError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub struct Buffer {
    rope: ropey::Rope,
    path: Option<PathBuf>,
}

impl Buffer {
    pub fn empty() -> Self {
        Self {
            rope: ropey::Rope::new(),
            path: None,
        }
    }

    pub fn from_text(text: &str, path: Option<PathBuf>) -> Self {
        Self {
            rope: ropey::Rope::from_str(text),
            path,
        }
    }

    pub fn from_file(path: &Path) -> Result<Self, BufferError> {
        if path.is_dir() {
            return Err(BufferError::IsDirectory(path.to_path_buf()));
        }

        let bytes = std::fs::read(path).map_err(|source| BufferError::Io {
            path: path.to_path_buf(),
            source,
        })?;

        let text = String::from_utf8(bytes)
            .map_err(|_| BufferError::InvalidUtf8(path.to_path_buf()))?;

        Ok(Self::from_text(&text, Some(path.to_path_buf())))
    }

    pub fn line_count(&self) -> usize {
        let lines = self.rope.len_lines();
        let bytes = self.rope.len_bytes();
        if bytes > 0 && self.rope.byte(bytes - 1) == b'\n' {
            (lines.saturating_sub(1)).max(1)
        } else {
            lines.max(1)
        }
    }

    pub fn line_str(&self, line_idx: usize) -> Cow<'_, str> {
        if line_idx >= self.line_count() {
            return Cow::Borrowed("");
        }
        let line_slice = self.rope.line(line_idx);
        match line_slice.as_str() {
            Some(s) => {
                let trimmed = s.strip_suffix('\n').unwrap_or(s);
                let trimmed = trimmed.strip_suffix('\r').unwrap_or(trimmed);
                Cow::Borrowed(trimmed)
            }
            None => {
                let mut s = line_slice.to_string();
                if s.ends_with('\n') {
                    s.pop();
                    if s.ends_with('\r') {
                        s.pop();
                    }
                } else if s.ends_with('\r') {
                    s.pop();
                }
                Cow::Owned(s)
            }
        }
    }

    pub fn line_grapheme_count(&self, line_idx: usize) -> usize {
        let line = self.line_str(line_idx);
        line.graphemes(true).count()
    }

    pub fn grapheme_width_at(&self, line_idx: usize, grapheme_idx: usize) -> usize {
        let line = self.line_str(line_idx);
        if let Some(g) = line.graphemes(true).nth(grapheme_idx) {
            if g == "\t" {
                TAB_WIDTH
            } else {
                UnicodeWidthStr::width(g)
            }
        } else {
            0
        }
    }

    pub fn display_col_for_grapheme(&self, line_idx: usize, grapheme_idx: usize) -> usize {
        let line = self.line_str(line_idx);
        let mut col = 0;
        for (i, g) in line.graphemes(true).enumerate() {
            if i == grapheme_idx {
                return col;
            }
            let w = if g == "\t" {
                TAB_WIDTH
            } else {
                UnicodeWidthStr::width(g)
            };
            col += w;
        }
        col
    }

    pub fn grapheme_for_display_col(&self, line_idx: usize, target_display_col: usize) -> usize {
        let line = self.line_str(line_idx);
        let count = line.graphemes(true).count();
        if count == 0 {
            return 0;
        }

        let mut current_col = 0;
        let mut last_idx = 0;

        for (idx, g) in line.graphemes(true).enumerate() {
            last_idx = idx;
            let w = if g == "\t" {
                TAB_WIDTH
            } else {
                UnicodeWidthStr::width(g)
            };
            let next_col = current_col + w;
            if target_display_col < next_col {
                return idx;
            }
            current_col = next_col;
        }

        last_idx
    }

    pub fn render_line_slice(&self, line_idx: usize, left_col: usize, width: usize) -> String {
        if width == 0 {
            return String::new();
        }
        let right_col = left_col + width;
        let line = self.line_str(line_idx);

        let mut out = String::new();
        let mut current_col = 0;

        for g in line.graphemes(true) {
            let w = if g == "\t" {
                TAB_WIDTH
            } else {
                UnicodeWidthStr::width(g)
            };
            let start = current_col;
            let end = current_col + w;
            current_col = end;

            // Check overlap with [left_col, right_col)
            if end <= left_col {
                continue;
            }
            if start >= right_col {
                break;
            }

            if g == "\t" {
                for col in start..end {
                    if col >= left_col && col < right_col {
                        out.push(' ');
                    }
                }
            } else if w == 2 {
                // Wide character
                let fully_visible = start >= left_col && end <= right_col;
                if fully_visible {
                    out.push_str(g);
                } else {
                    // Partially clipped by left_col or right_col
                    // Emits spaces for visible cells
                    for col in start..end {
                        if col >= left_col && col < right_col {
                            out.push(' ');
                        }
                    }
                }
            } else if w == 1 {
                if start >= left_col && end <= right_col {
                    out.push_str(g);
                }
            } else {
                // Zero-width grapheme: if start == left_col or inside range
                if start >= left_col && start < right_col {
                    out.push_str(g);
                }
            }
        }

        out
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn display_name(&self) -> String {
        match &self.path {
            Some(p) => p.display().to_string(),
            None => "[No Name]".to_string(),
        }
    }

    pub fn is_read_only(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_buffer_has_one_empty_line_and_no_name() {
        let buf = Buffer::empty();
        assert_eq!(buf.line_count(), 1);
        assert_eq!(buf.line_str(0), "");
        assert_eq!(buf.line_grapheme_count(0), 0);
        assert_eq!(buf.display_name(), "[No Name]");
        assert!(buf.is_read_only());
    }

    #[test]
    fn trailing_newline_does_not_create_phantom_line() {
        assert_eq!(Buffer::from_text("a\nb\n", None).line_count(), 2);
        assert_eq!(Buffer::from_text("a\nb", None).line_count(), 2);
        assert_eq!(Buffer::from_text("\n", None).line_count(), 1);
        assert_eq!(Buffer::from_text("a\n\n", None).line_count(), 2);
        assert_eq!(Buffer::from_text("a\n\n", None).line_str(1), "");
    }

    #[test]
    fn crlf_line_endings_are_stripped_from_logical_lines() {
        let buf = Buffer::from_text("hello\r\nworld\r\n", None);
        assert_eq!(buf.line_count(), 2);
        assert_eq!(buf.line_str(0), "hello");
        assert_eq!(buf.line_str(1), "world");
    }

    #[test]
    fn unicode_graphemes_wide_chars_and_tabs_compute_display_columns() {
        // '\t' (width 4) + 'a' (1) + '界' (2) + '👍' (2)
        let buf = Buffer::from_text("\ta界👍", None);
        assert_eq!(buf.line_grapheme_count(0), 4);
        assert_eq!(buf.display_col_for_grapheme(0, 0), 0);
        assert_eq!(buf.display_col_for_grapheme(0, 1), 4);
        assert_eq!(buf.display_col_for_grapheme(0, 2), 5);
        assert_eq!(buf.display_col_for_grapheme(0, 3), 7);
        assert_eq!(buf.grapheme_width_at(0, 0), 4);
        assert_eq!(buf.grapheme_width_at(0, 2), 2);
        assert_eq!(buf.grapheme_for_display_col(0, 6), 2); // middle of '界' stays on '界'
        assert_eq!(buf.grapheme_for_display_col(0, 99), 3); // clamped to last grapheme
        // Slicing from col 6 (second half of '界') for width 2 yields " " + clipped '👍' -> "  "
        assert_eq!(buf.render_line_slice(0, 6, 2), "  ");
        assert_eq!(buf.render_line_slice(0, 5, 4), "界👍");
    }

    #[test]
    fn from_file_loads_utf8_and_rejects_missing_dir_and_invalid_utf8() {
        let tmp = std::env::temp_dir();
        let test_dir = tmp.join(format!("vix_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&test_dir);

        // 1. Valid UTF-8 file -> Ok with path() == Some(path) and display_name() == path string
        let valid_file = test_dir.join("valid.txt");
        std::fs::write(&valid_file, "valid utf8 content\n").unwrap();
        let buf = Buffer::from_file(&valid_file).unwrap();
        assert_eq!(buf.path(), Some(valid_file.as_path()));
        assert_eq!(buf.display_name(), valid_file.display().to_string());
        assert_eq!(buf.line_str(0), "valid utf8 content");

        // 2. Missing path -> Err(BufferError::Io { .. })
        let missing_file = test_dir.join("does_not_exist.txt");
        match Buffer::from_file(&missing_file) {
            Err(BufferError::Io { path, .. }) => assert_eq!(path, missing_file),
            other => panic!("expected BufferError::Io, got {:?}", other),
        }

        // 3. Directory path -> Err(BufferError::IsDirectory(_))
        match Buffer::from_file(&test_dir) {
            Err(BufferError::IsDirectory(path)) => assert_eq!(path, test_dir),
            other => panic!("expected BufferError::IsDirectory, got {:?}", other),
        }

        // 4. Invalid UTF-8 bytes ([0xff, 0xfe]) -> Err(BufferError::InvalidUtf8(_))
        let invalid_file = test_dir.join("invalid.txt");
        std::fs::write(&invalid_file, [0xff, 0xfe]).unwrap();
        match Buffer::from_file(&invalid_file) {
            Err(BufferError::InvalidUtf8(path)) => assert_eq!(path, invalid_file),
            other => panic!("expected BufferError::InvalidUtf8, got {:?}", other),
        }

        let _ = std::fs::remove_dir_all(&test_dir);
    }
}
