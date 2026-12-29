use std::borrow::Cow;
use std::fmt;
use std::path::{Path, PathBuf};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    Crlf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveInfo {
    pub path: PathBuf,
    pub lines: usize,
    pub bytes: usize,
}
pub fn expand_tilde(path: &Path) -> PathBuf {
    expand_tilde_with_home(path, std::env::var_os("HOME").as_deref())
}

pub fn expand_tilde_with_home(path: &Path, home: Option<&std::ffi::OsStr>) -> PathBuf {
    if let (Ok(rest), Some(home)) = (path.strip_prefix("~"), home) {
        return PathBuf::from(home).join(rest);
    }
    path.to_path_buf()
}
pub const TAB_WIDTH: usize = 4;

#[derive(Debug)]
pub enum BufferError {
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    IsDirectory(PathBuf),
    InvalidUtf8(PathBuf),
    NoFileName,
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
            BufferError::NoFileName => {
                write!(f, "E32: No file name")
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
    virtual_name: Option<String>,
    read_only: bool,
    line_ending: LineEnding,
    version: u64,
}

impl Default for Buffer {
    fn default() -> Self {
        Self::empty()
    }
}

impl Buffer {
    pub fn empty() -> Self {
        Self {
            rope: ropey::Rope::new(),
            path: None,
            virtual_name: None,
            read_only: false,
            line_ending: LineEnding::Lf,
            version: 0,
        }
    }

    pub(crate) fn grapheme_display_width(g: &str) -> usize {
        if g == "\t" {
            TAB_WIDTH
        } else {
            UnicodeWidthStr::width(g)
        }
    }

    pub fn from_text(text: &str, path: Option<PathBuf>) -> Self {
        let (line_ending, normalized) = if text.contains("\r\n") {
            (LineEnding::Crlf, text.replace("\r\n", "\n"))
        } else {
            (LineEnding::Lf, text.to_string())
        };

        Self {
            rope: ropey::Rope::from_str(&normalized),
            path,
            virtual_name: None,
            read_only: false,
            line_ending,
            version: 0,
        }
    }

    pub fn from_read_only_virtual(text: &str, name: impl Into<String>) -> Self {
        let mut buf = Self::from_text(text, None);
        buf.virtual_name = Some(name.into());
        buf.read_only = true;
        buf
    }

    pub fn set_virtual_name(&mut self, name: impl Into<String>) {
        self.virtual_name = Some(name.into());
    }

    pub fn is_virtual(&self) -> bool {
        self.virtual_name.is_some()
    }

    pub fn from_file(path: &Path) -> Result<Self, BufferError> {
        if path.is_dir() {
            return Err(BufferError::IsDirectory(path.to_path_buf()));
        }

        let bytes = std::fs::read(path).map_err(|source| BufferError::Io {
            path: path.to_path_buf(),
            source,
        })?;

        let text =
            String::from_utf8(bytes).map_err(|_| BufferError::InvalidUtf8(path.to_path_buf()))?;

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

    pub fn len_bytes(&self) -> usize {
        self.rope.len_bytes()
    }

    pub fn is_empty(&self) -> bool {
        self.rope.len_bytes() == 0
    }

    pub fn line_grapheme_count(&self, line_idx: usize) -> usize {
        let line = self.line_str(line_idx);
        line.graphemes(true).count()
    }

    pub fn grapheme_width_at(&self, line_idx: usize, grapheme_idx: usize) -> usize {
        let line = self.line_str(line_idx);
        if let Some(g) = line.graphemes(true).nth(grapheme_idx) {
            Self::grapheme_display_width(g)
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
            col += Self::grapheme_display_width(g);
        }
        col
    }

    pub fn grapheme_for_display_col(&self, line_idx: usize, target_display_col: usize) -> usize {
        let line = self.line_str(line_idx);
        if line.is_empty() {
            return 0;
        }

        let mut current_col = 0;
        let mut last_idx = 0;

        for (idx, g) in line.graphemes(true).enumerate() {
            last_idx = idx;
            let next_col = current_col + Self::grapheme_display_width(g);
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
            let w = Self::grapheme_display_width(g);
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

    pub fn set_path(&mut self, path: Option<std::path::PathBuf>) {
        self.path = path;
    }

    pub fn display_name(&self) -> String {
        if let Some(ref name) = self.virtual_name {
            return name.clone();
        }
        match &self.path {
            Some(p) => p.display().to_string(),
            None => "[No Name]".to_string(),
        }
    }
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    pub fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    pub fn open_or_new(path: &Path) -> Result<(Self, bool), BufferError> {
        let expanded = expand_tilde(path);
        match Self::from_file(&expanded) {
            Ok(buf) => Ok((buf, false)),
            Err(BufferError::Io { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                let mut buf = Self::empty();
                buf.path = Some(expanded);
                Ok((buf, true))
            }
            Err(e) => Err(e),
        }
    }

    pub fn save(&mut self, path_override: Option<&Path>) -> Result<SaveInfo, BufferError> {
        let target_path = match path_override {
            Some(p) => expand_tilde(p),
            None => self.path.clone().ok_or(BufferError::NoFileName)?,
        };

        let content = if self.rope.len_bytes() == 0 {
            String::new()
        } else {
            let s = self.rope.to_string();
            let s = if !s.ends_with('\n') {
                format!("{}\n", s)
            } else {
                s
            };
            if self.line_ending == LineEnding::Crlf {
                s.replace('\n', "\r\n")
            } else {
                s
            }
        };

        let target_dir = target_path.parent().unwrap_or(Path::new(""));
        let target_dir = if target_dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            target_dir
        };

        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let tmp_name = format!(".vix-tmp-{}-{}", std::process::id(), id);
        let tmp_path = target_dir.join(tmp_name);

        let written_bytes = content.len();

        let success = std::fs::write(&tmp_path, &content)
            .and_then(|_| std::fs::rename(&tmp_path, &target_path));

        if success.is_err() {
            let _ = std::fs::remove_file(&tmp_path);
            std::fs::write(&target_path, &content).map_err(|source| BufferError::Io {
                path: target_path.clone(),
                source,
            })?;
        }

        self.path = Some(target_path.clone());

        Ok(SaveInfo {
            path: target_path,
            lines: self.line_count(),
            bytes: written_bytes,
        })
    }

    pub fn char_idx_at(&self, line_idx: usize, grapheme_idx: usize) -> usize {
        let line_char_start = self.rope.line_to_char(line_idx);
        let line_str = self.line_str(line_idx);
        let mut char_offset = 0;

        for (i, g) in line_str.graphemes(true).enumerate() {
            if i == grapheme_idx {
                return line_char_start + char_offset;
            }
            char_offset += g.chars().count();
        }

        if grapheme_idx >= line_str.graphemes(true).count() {
            return line_char_start + char_offset;
        }

        line_char_start + char_offset
    }

    pub fn grapheme_char_range(
        &self,
        line_idx: usize,
        grapheme_idx: usize,
    ) -> Option<(usize, usize)> {
        let line_char_start = self.rope.line_to_char(line_idx);
        let line_str = self.line_str(line_idx);
        let mut char_offset = 0;

        for (i, g) in line_str.graphemes(true).enumerate() {
            let count = g.chars().count();
            if i == grapheme_idx {
                return Some((
                    line_char_start + char_offset,
                    line_char_start + char_offset + count,
                ));
            }
            char_offset += count;
        }
        None
    }

    pub fn line_char_range_with_newline(&self, line_idx: usize) -> (usize, usize) {
        let start = self.rope.line_to_char(line_idx);
        let end = if line_idx + 1 < self.rope.len_lines() {
            self.rope.line_to_char(line_idx + 1)
        } else {
            self.rope.len_chars()
        };
        (start, end)
    }

    pub fn line_first_non_blank_col(&self, line_idx: usize) -> usize {
        let line_str = self.line_str(line_idx);
        let mut count = 0;
        for (idx, g) in line_str.graphemes(true).enumerate() {
            count = idx + 1;
            if !g.chars().all(|c| c.is_whitespace() && c != '\n') {
                return idx;
            }
        }
        count.saturating_sub(1)
    }

    pub fn len_chars(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn ends_with_newline(&self) -> bool {
        let len = self.rope.len_bytes();
        if len == 0 {
            false
        } else {
            self.rope.byte(len - 1) == b'\n'
        }
    }

    pub fn slice_chars(&self, start_char: usize, end_char: usize) -> String {
        let start = start_char.min(self.rope.len_chars());
        let end = end_char.min(self.rope.len_chars()).max(start);
        self.rope.slice(start..end).to_string()
    }

    pub fn insert_chars(&mut self, char_idx: usize, text: &str) {
        self.version = self.version.wrapping_add(1);

        let char_idx = char_idx.min(self.rope.len_chars());
        self.rope.insert(char_idx, text);
    }

    pub fn remove_chars(&mut self, start_char: usize, end_char: usize) {
        self.version = self.version.wrapping_add(1);

        let start = start_char.min(self.rope.len_chars());
        let end = end_char.min(self.rope.len_chars()).max(start);
        self.rope.remove(start..end);
    }

    pub fn apply_edit(&mut self, op: &crate::history::EditOp) {
        match op {
            crate::history::EditOp::Insert { char_idx, text } => {
                self.insert_chars(*char_idx, text);
            }
            crate::history::EditOp::Delete { char_idx, text } => {
                let end = char_idx.saturating_add(text.chars().count());
                self.remove_chars(*char_idx, end);
            }
        }
    }
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn chunk_at_byte(&self, byte_idx: usize) -> &[u8] {
        if byte_idx >= self.rope.len_bytes() {
            return &[];
        }
        let (chunk, chunk_byte_idx, _, _) = self.rope.chunk_at_byte(byte_idx);
        &chunk.as_bytes()[byte_idx - chunk_byte_idx..]
    }

    pub fn line_byte_range(&self, line_idx: usize) -> (usize, usize) {
        if line_idx >= self.line_count() {
            let len = self.rope.len_bytes();
            return (len, len);
        }
        let start_byte = self.rope.line_to_byte(line_idx);
        let end_byte = if line_idx + 1 < self.line_count() {
            self.rope.line_to_byte(line_idx + 1)
        } else {
            self.rope.len_bytes()
        };
        let mut end = end_byte;
        while end > start_byte {
            let b = self.rope.byte(end - 1);
            if b == b'\n' || b == b'\r' {
                end -= 1;
            } else {
                break;
            }
        }
        (start_byte, end)
    }

    pub fn byte_slice(&self, start_byte: usize, end_byte: usize) -> std::borrow::Cow<'_, str> {
        let len = self.rope.len_bytes();
        let s = start_byte.min(len);
        let e = end_byte.max(s).min(len);
        let slice = self.rope.byte_slice(s..e);
        if let Some(s_str) = slice.as_str() {
            std::borrow::Cow::Borrowed(s_str)
        } else {
            std::borrow::Cow::Owned(slice.to_string())
        }
    }

    pub fn rope(&self) -> &ropey::Rope {
        &self.rope
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_buffer_version_bump() {
        let mut buf = Buffer::from_text("hello", None);
        let v1 = buf.version();
        buf.insert_chars(0, "a");
        let v2 = buf.version();
        assert_eq!(v2, v1.wrapping_add(1));
        buf.remove_chars(0, 1);
        let v3 = buf.version();
        assert_eq!(v3, v2.wrapping_add(1));
        buf.apply_edit(&crate::history::EditOp::Insert {
            char_idx: 0,
            text: "b".to_string(),
        });
        let v4 = buf.version();
        assert_eq!(v4, v3.wrapping_add(1));
    }

    #[test]
    fn test_buffer_byte_helpers() {
        let mut buf = Buffer::from_text("hello\nworld\r\n!", None);
        let initial_v = buf.version();
        buf.apply_edit(&crate::history::EditOp::Insert {
            char_idx: 0,
            text: "world".to_string(),
        });
        assert_eq!(buf.version(), initial_v.wrapping_add(1));

        assert_eq!(buf.chunk_at_byte(0), b"worldhello\nworld\n!");
        assert_eq!(buf.chunk_at_byte(100), b"");

        assert_eq!(buf.line_byte_range(0), (0, 10));
        assert_eq!(buf.line_byte_range(1), (11, 16));
        assert_eq!(buf.line_byte_range(2), (17, 18));
        assert_eq!(buf.line_byte_range(100), (18, 18));

        assert_eq!(buf.byte_slice(0, 5), "world");
        assert_eq!(buf.byte_slice(0, 100), "worldhello\nworld\n!");
        assert_eq!(buf.byte_slice(100, 100), "");
        assert_eq!(buf.byte_slice(100, 50), "");
    }

    use super::*;

    #[test]
    fn empty_buffer_has_one_empty_line_and_no_name() {
        let buf = Buffer::empty();
        assert_eq!(buf.line_count(), 1);
        assert_eq!(buf.line_str(0), "");
        assert_eq!(buf.line_grapheme_count(0), 0);
        assert_eq!(buf.display_name(), "[No Name]");
        assert!(!buf.is_read_only());
    }

    #[test]
    fn expand_tilde_expands_home_and_leaves_other_paths_alone() {
        let home = std::ffi::OsStr::new("/home/alice");
        assert_eq!(
            expand_tilde_with_home(Path::new("~"), Some(home)),
            PathBuf::from("/home/alice")
        );
        assert_eq!(
            expand_tilde_with_home(Path::new("~/notes/a.md"), Some(home)),
            PathBuf::from("/home/alice/notes/a.md")
        );
        assert_eq!(
            expand_tilde_with_home(Path::new("~bob/a.md"), Some(home)),
            PathBuf::from("~bob/a.md")
        );
        assert_eq!(
            expand_tilde_with_home(Path::new("~/a.md"), None),
            PathBuf::from("~/a.md")
        );
        assert_eq!(
            expand_tilde_with_home(Path::new("rel/file.rs"), Some(home)),
            PathBuf::from("rel/file.rs")
        );
    }

    #[test]
    fn open_or_new_creates_new_buffer_for_missing_file_and_detects_crlf() {
        let tmp = std::env::temp_dir();
        let missing = tmp.join(format!("vix_missing_{}", std::process::id()));

        // Missing path -> Ok((buf, true)), buf.line_count() == 1, buf.line_ending() == LineEnding::Lf, buf.path() == Some(&missing)
        let (buf, is_new) = Buffer::open_or_new(&missing).unwrap();
        assert!(is_new);
        assert_eq!(buf.line_count(), 1);
        assert_eq!(buf.line_ending(), LineEnding::Lf);
        assert_eq!(buf.path(), Some(missing.as_path()));

        // Existing CRLF file "hi\r\nbye\r\n" -> Ok((buf, false)), buf.line_ending() == LineEnding::Crlf, buf.line_str(0) == "hi"
        let crlf_file = tmp.join(format!("vix_crlf_{}", std::process::id()));
        std::fs::write(&crlf_file, b"hi\r\nbye\r\n").unwrap();
        let (buf, is_new) = Buffer::open_or_new(&crlf_file).unwrap();
        assert!(!is_new);
        assert_eq!(buf.line_ending(), LineEnding::Crlf);
        assert_eq!(buf.line_str(0), "hi");
        assert_eq!(buf.line_str(1), "bye");

        // Directory
        match Buffer::open_or_new(&tmp) {
            Err(BufferError::IsDirectory(_)) => {}
            other => panic!("expected IsDirectory, got {:?}", other),
        }

        std::fs::remove_file(&crlf_file).unwrap();
    }

    #[test]
    fn save_writes_atomically_preserves_crlf_and_errors_without_filename() {
        let mut buf = Buffer::empty();

        // Unnamed buffer save(None) -> Err(BufferError::NoFileName) with Display == "E32: No file name"
        match buf.save(None) {
            Err(BufferError::NoFileName) => {
                assert_eq!(format!("{}", BufferError::NoFileName), "E32: No file name");
            }
            other => panic!("expected NoFileName, got {:?}", other),
        }

        let tmp: PathBuf = std::env::temp_dir();
        let empty_file = tmp.join(format!("vix_empty_{}", std::process::id()));

        // Empty buffer save(Some(&p)) -> writes 0 bytes
        let info = buf.save(Some(&empty_file)).unwrap();
        assert_eq!(info.bytes, 0);
        assert_eq!(info.lines, 1);
        assert_eq!(info.path, empty_file);
        assert_eq!(std::fs::read(&empty_file).unwrap().len(), 0);

        // LF buffer "hello\nworld" save -> disk bytes == b"hello\nworld\n"
        let mut buf = Buffer::from_text("hello\nworld", Some(empty_file.clone()));
        let info = buf.save(None).unwrap();
        assert_eq!(info.lines, 2);
        assert_eq!(info.bytes, 12);
        assert_eq!(std::fs::read(&empty_file).unwrap(), b"hello\nworld\n");

        // CRLF buffer loaded from "a\r\nb\r\n" -> save -> disk bytes == b"a\r\nb\r\n"
        let crlf_file = tmp.join(format!("vix_crlf_save_{}", std::process::id()));
        std::fs::write(&crlf_file, b"a\r\nb\r\n").unwrap();
        let (mut buf, _) = Buffer::open_or_new(&crlf_file).unwrap();
        buf.save(None).unwrap();
        assert_eq!(std::fs::read(&crlf_file).unwrap(), b"a\r\nb\r\n");

        // Save with path_override updates buf.path()
        let new_file = tmp.join(format!("vix_new_{}", std::process::id()));
        buf.save(Some(&new_file)).unwrap();
        assert_eq!(buf.path(), Some(new_file.as_path()));

        std::fs::remove_file(&empty_file).unwrap();
        std::fs::remove_file(&crlf_file).unwrap();
        std::fs::remove_file(&new_file).unwrap();
    }

    #[test]
    fn char_offset_and_rope_mutation_helpers_handle_unicode_and_eol() {
        let mut buf = Buffer::from_text("a界👍\n  hi", None);

        assert_eq!(buf.char_idx_at(0, 0), 0);
        assert_eq!(buf.char_idx_at(0, 1), 1);
        assert_eq!(buf.char_idx_at(0, 2), 2);
        assert_eq!(buf.char_idx_at(0, 3), 3); // EOL
        assert_eq!(buf.char_idx_at(1, 0), 4);

        assert_eq!(buf.grapheme_char_range(0, 1), Some((1, 2))); // '界'
        assert_eq!(buf.grapheme_char_range(0, 3), None); // Out of grapheme bounds on that line

        assert_eq!(buf.line_first_non_blank_col(1), 2);
        let tab_buf = Buffer::from_text("\t\tfoo\n    \n\n", None);
        assert_eq!(tab_buf.line_first_non_blank_col(0), 2);
        assert_eq!(tab_buf.line_first_non_blank_col(1), 3);
        assert_eq!(tab_buf.line_first_non_blank_col(2), 0);

        buf.insert_chars(2, "X");
        assert_eq!(buf.line_str(0), "a界X👍");

        buf.remove_chars(2, 3);
        assert_eq!(buf.line_str(0), "a界👍");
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

#[cfg(test)]
mod virtual_tests {
    use super::*;

    #[test]
    fn test_virtual_buffer() {
        let mut buf = Buffer::from_read_only_virtual("hello", "virt_name");
        assert!(buf.is_virtual());
        assert!(buf.is_read_only());
        assert_eq!(buf.display_name(), "virt_name");
        assert!(matches!(buf.save(None), Err(BufferError::NoFileName)));
    }
}
