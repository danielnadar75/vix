use crate::buffer::Buffer;
use crate::highlight::SyntaxKind;
use std::path::Path;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub enum LanguageId {
    Rust,
    TypeScript,
    Tsx,
    JavaScript,
    Go,
    Json,
    Markdown,
}

impl LanguageId {
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_lowercase();
        match ext.as_str() {
            "rs" => Some(Self::Rust),
            "ts" | "mts" | "cts" => Some(Self::TypeScript),
            "tsx" => Some(Self::Tsx),
            "js" | "jsx" | "mjs" | "cjs" => Some(Self::JavaScript),
            "go" => Some(Self::Go),
            "json" => Some(Self::Json),
            "md" | "markdown" => Some(Self::Markdown),
            _ => None,
        }
    }
}

#[cfg(not(feature = "syntax"))]
#[derive(Debug)]
pub struct SyntaxState {
    language: LanguageId,
}

#[cfg(not(feature = "syntax"))]
impl SyntaxState {
    pub fn new(language: LanguageId) -> Self {
        Self { language }
    }

    pub fn language(&self) -> LanguageId {
        self.language
    }

    pub fn ensure_parsed(&mut self, _buffer: &Buffer) {}

    pub fn line_syntax_cols(&self, _buffer: &Buffer, _line_idx: usize) -> Vec<Option<SyntaxKind>> {
        Vec::new()
    }
}

#[cfg(feature = "syntax")]
use std::sync::OnceLock;
#[cfg(feature = "syntax")]
use tree_sitter::{Language, Parser, Query, QueryCursor, StreamingIterator, TextProvider, Tree};

#[cfg(feature = "syntax")]
struct CompiledLanguage {
    language: Language,
    query: Query,
    capture_kinds: Vec<Option<SyntaxKind>>,
}

#[cfg(feature = "syntax")]
impl CompiledLanguage {
    fn new(language: Language, query_src: &str) -> Option<Self> {
        let query = Query::new(&language, query_src).ok()?;
        let mut capture_kinds = Vec::with_capacity(query.capture_names().len());
        for name in query.capture_names() {
            capture_kinds.push(capture_name_to_syntax_kind(name));
        }
        Some(Self {
            language,
            query,
            capture_kinds,
        })
    }
}

#[cfg(feature = "syntax")]
fn capture_name_to_syntax_kind(name: &str) -> Option<SyntaxKind> {
    if name.starts_with("keyword") {
        return Some(SyntaxKind::Keyword);
    }
    if name.starts_with("type") {
        return Some(SyntaxKind::Type);
    }
    if name.starts_with("constructor") {
        return Some(SyntaxKind::Type);
    }
    if name.starts_with("function") || name.starts_with("method") {
        return Some(SyntaxKind::Function);
    }
    if name.starts_with("string") || name.starts_with("character") || name.starts_with("escape") {
        return Some(SyntaxKind::String);
    }
    if name.starts_with("number") || name.starts_with("float") {
        return Some(SyntaxKind::Number);
    }
    if name.starts_with("comment") {
        return Some(SyntaxKind::Comment);
    }
    if name.starts_with("operator") {
        return Some(SyntaxKind::Operator);
    }
    if name.starts_with("property") || name.starts_with("attribute") || name.starts_with("field") {
        return Some(SyntaxKind::Property);
    }
    if name.starts_with("constant") || name.starts_with("boolean") {
        return Some(SyntaxKind::Constant);
    }
    if name.starts_with("punctuation") {
        return Some(SyntaxKind::Punctuation);
    }
    if name.starts_with("label") {
        return Some(SyntaxKind::Keyword);
    }
    if name == "text.title" || name.starts_with("markup.heading") {
        return Some(SyntaxKind::Heading);
    }
    if name == "text.literal" || name.starts_with("markup.raw") {
        return Some(SyntaxKind::Code);
    }
    if name == "text.uri" || name.starts_with("markup.link") {
        return Some(SyntaxKind::Link);
    }
    if name == "tag" {
        return Some(SyntaxKind::Keyword);
    }
    if name == "variable.builtin" {
        return Some(SyntaxKind::Constant);
    }
    None
}

#[cfg(feature = "syntax")]
fn compiled_rust() -> &'static CompiledLanguage {
    static CELL: OnceLock<CompiledLanguage> = OnceLock::new();
    CELL.get_or_init(|| {
        CompiledLanguage::new(
            tree_sitter_rust::LANGUAGE.into(),
            tree_sitter_rust::HIGHLIGHTS_QUERY,
        )
        .unwrap()
    })
}

#[cfg(feature = "syntax")]
fn compiled_ts() -> &'static CompiledLanguage {
    static CELL: OnceLock<CompiledLanguage> = OnceLock::new();
    CELL.get_or_init(|| {
        let q = format!(
            "{}\n{}",
            tree_sitter_javascript::HIGHLIGHT_QUERY,
            tree_sitter_typescript::HIGHLIGHTS_QUERY
        );
        CompiledLanguage::new(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(), &q).unwrap()
    })
}

#[cfg(feature = "syntax")]
fn compiled_tsx() -> &'static CompiledLanguage {
    static CELL: OnceLock<CompiledLanguage> = OnceLock::new();
    CELL.get_or_init(|| {
        let q = format!(
            "{}\n{}",
            tree_sitter_javascript::HIGHLIGHT_QUERY,
            tree_sitter_typescript::HIGHLIGHTS_QUERY
        );
        CompiledLanguage::new(tree_sitter_typescript::LANGUAGE_TSX.into(), &q).unwrap()
    })
}

#[cfg(feature = "syntax")]
fn compiled_js() -> &'static CompiledLanguage {
    static CELL: OnceLock<CompiledLanguage> = OnceLock::new();
    CELL.get_or_init(|| {
        CompiledLanguage::new(
            tree_sitter_javascript::LANGUAGE.into(),
            tree_sitter_javascript::HIGHLIGHT_QUERY,
        )
        .unwrap()
    })
}

#[cfg(feature = "syntax")]
fn compiled_go() -> &'static CompiledLanguage {
    static CELL: OnceLock<CompiledLanguage> = OnceLock::new();
    CELL.get_or_init(|| {
        CompiledLanguage::new(
            tree_sitter_go::LANGUAGE.into(),
            tree_sitter_go::HIGHLIGHTS_QUERY,
        )
        .unwrap()
    })
}

#[cfg(feature = "syntax")]
fn compiled_json() -> &'static CompiledLanguage {
    static CELL: OnceLock<CompiledLanguage> = OnceLock::new();
    CELL.get_or_init(|| {
        CompiledLanguage::new(
            tree_sitter_json::LANGUAGE.into(),
            tree_sitter_json::HIGHLIGHTS_QUERY,
        )
        .unwrap()
    })
}

#[cfg(feature = "syntax")]
fn compiled_md() -> &'static CompiledLanguage {
    static CELL: OnceLock<CompiledLanguage> = OnceLock::new();
    CELL.get_or_init(|| {
        CompiledLanguage::new(
            tree_sitter_md::LANGUAGE.into(),
            tree_sitter_md::HIGHLIGHT_QUERY_BLOCK,
        )
        .unwrap()
    })
}

#[cfg(feature = "syntax")]
impl LanguageId {
    fn compiled(&self) -> &'static CompiledLanguage {
        match self {
            Self::Rust => compiled_rust(),
            Self::TypeScript => compiled_ts(),
            Self::Tsx => compiled_tsx(),
            Self::JavaScript => compiled_js(),
            Self::Go => compiled_go(),
            Self::Json => compiled_json(),
            Self::Markdown => compiled_md(),
        }
    }
}

#[cfg(feature = "syntax")]
struct RopeTextProvider<'a>(&'a Buffer);

#[cfg(feature = "syntax")]
impl<'a> TextProvider<&'a [u8]> for RopeTextProvider<'a> {
    type I = std::iter::Map<ropey::iter::Chunks<'a>, fn(&str) -> &[u8]>;

    fn text(&mut self, node: tree_sitter::Node<'_>) -> Self::I {
        self.0
            .rope()
            .byte_slice(node.byte_range())
            .chunks()
            .map(|s| s.as_bytes())
    }
}

#[cfg(feature = "syntax")]
pub struct SyntaxState {
    language: LanguageId,
    tree: Option<Tree>,
    parsed_version: Option<u64>,
}

#[cfg(feature = "syntax")]
impl std::fmt::Debug for SyntaxState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyntaxState")
            .field("language", &self.language)
            .field("parsed_version", &self.parsed_version)
            .field("tree", &self.tree.is_some())
            .finish()
    }
}

#[cfg(feature = "syntax")]
impl SyntaxState {
    pub fn new(language: LanguageId) -> Self {
        Self {
            language,
            tree: None,
            parsed_version: None,
        }
    }

    pub fn language(&self) -> LanguageId {
        self.language
    }

    pub fn ensure_parsed(&mut self, buffer: &Buffer) {
        if self.parsed_version == Some(buffer.version()) && self.tree.is_some() {
            return;
        }

        let compiled = self.language.compiled();
        let mut parser = Parser::new();
        parser.set_language(&compiled.language).unwrap();

        let tree = parser.parse_with_options(
            &mut |byte_idx, _| buffer.chunk_at_byte(byte_idx),
            None,
            None,
        );

        self.tree = tree;
        self.parsed_version = Some(buffer.version());
    }

    pub fn line_syntax_cols(&self, buffer: &Buffer, line_idx: usize) -> Vec<Option<SyntaxKind>> {
        use unicode_segmentation::UnicodeSegmentation;

        if line_idx >= buffer.line_count() {
            return Vec::new();
        }

        let tree = match &self.tree {
            Some(t) => t,
            None => return Vec::new(),
        };

        let line_len_chars = buffer.rope().line(line_idx).len_chars();
        if line_len_chars == 0 {
            return Vec::new();
        }

        let (line_start, line_end) = buffer.line_byte_range(line_idx);
        let line_str = buffer.rope().line(line_idx).to_string();

        let mut byte_to_grapheme = vec![0; line_end - line_start + 1];
        let mut grapheme_count = 0;

        for (byte_offset, str_slice) in line_str.grapheme_indices(true) {
            for i in 0..str_slice.len() {
                if byte_offset + i < byte_to_grapheme.len() {
                    byte_to_grapheme[byte_offset + i] = grapheme_count;
                }
            }
            grapheme_count += 1;
        }
        if let Some(last) = byte_to_grapheme.last_mut() {
            *last = grapheme_count; // For exactly line_end
        }

        let mut cols = vec![None; grapheme_count];
        let compiled = self.language.compiled();

        let mut cursor = QueryCursor::new();
        cursor.set_byte_range(line_start..line_end);

        let mut captures =
            cursor.captures(&compiled.query, tree.root_node(), RopeTextProvider(buffer));

        while let Some((m, _)) = captures.next() {
            for cap in m.captures {
                if let Some(kind) = compiled.capture_kinds[cap.index as usize] {
                    let s_byte = cap.node.start_byte().clamp(line_start, line_end);
                    let e_byte = cap.node.end_byte().clamp(line_start, line_end);

                    if s_byte < e_byte {
                        let s_rel = s_byte - line_start;
                        let e_rel = e_byte - line_start;

                        let g_start = byte_to_grapheme[s_rel];
                        let g_end = byte_to_grapheme[e_rel];

                        for i in g_start..g_end {
                            if i < cols.len() {
                                cols[i] = Some(kind);
                            }
                        }
                    }
                }
            }
        }

        cols
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_language_id_from_path() {
        assert_eq!(
            LanguageId::from_path(Path::new("main.rs")),
            Some(LanguageId::Rust)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("MAIN.RS")),
            Some(LanguageId::Rust)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("app.ts")),
            Some(LanguageId::TypeScript)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("app.mts")),
            Some(LanguageId::TypeScript)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("app.tsx")),
            Some(LanguageId::Tsx)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("index.js")),
            Some(LanguageId::JavaScript)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("server.go")),
            Some(LanguageId::Go)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("config.json")),
            Some(LanguageId::Json)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("README.md")),
            Some(LanguageId::Markdown)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("README.markdown")),
            Some(LanguageId::Markdown)
        );
        assert_eq!(LanguageId::from_path(Path::new("no_ext")), None);
        assert_eq!(LanguageId::from_path(Path::new("text.txt")), None);
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn test_syntax_rust() {
        let buffer = Buffer::from_text("fn main() { let s = \"hi\"; // comment\n }", None);
        let mut state = SyntaxState::new(LanguageId::Rust);
        state.ensure_parsed(&buffer);
        let cols = state.line_syntax_cols(&buffer, 0);
        assert!(!cols.is_empty());
        assert!(cols.contains(&Some(SyntaxKind::Keyword)));
        assert!(cols.contains(&Some(SyntaxKind::Function)));
        assert!(cols.contains(&Some(SyntaxKind::String)));
        assert!(cols.contains(&Some(SyntaxKind::Comment)));
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn test_syntax_typescript() {
        let buffer = Buffer::from_text("const x: number = 42;", None);
        let mut state = SyntaxState::new(LanguageId::TypeScript);
        state.ensure_parsed(&buffer);
        let cols = state.line_syntax_cols(&buffer, 0);
        assert!(cols.contains(&Some(SyntaxKind::Keyword)));
        assert!(cols.contains(&Some(SyntaxKind::Type)));
        assert!(cols.contains(&Some(SyntaxKind::Number)));
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn test_syntax_tsx() {
        let buffer = Buffer::from_text("const el = <div className=\"a\" />;", None);
        let mut state = SyntaxState::new(LanguageId::Tsx);
        state.ensure_parsed(&buffer);
        let cols = state.line_syntax_cols(&buffer, 0);
        assert!(cols.contains(&Some(SyntaxKind::Keyword)));
        assert!(cols.contains(&Some(SyntaxKind::String)));
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn test_syntax_javascript() {
        let buffer = Buffer::from_text(
            "function greet() { return \"hello\"; }\nconst jsx = <span />;",
            None,
        );
        let mut state = SyntaxState::new(LanguageId::JavaScript);
        state.ensure_parsed(&buffer);
        let cols = state.line_syntax_cols(&buffer, 0);
        assert!(cols.contains(&Some(SyntaxKind::Keyword)));
        assert!(cols.contains(&Some(SyntaxKind::Function)));
        assert!(cols.contains(&Some(SyntaxKind::String)));

        let cols_jsx = state.line_syntax_cols(&buffer, 1);
        assert!(cols_jsx.contains(&Some(SyntaxKind::Keyword)));
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn test_syntax_oob_lines() {
        let buffer = Buffer::empty();
        let mut state = SyntaxState::new(LanguageId::Rust);
        state.ensure_parsed(&buffer);
        assert!(state.line_syntax_cols(&buffer, 0).is_empty());
        assert!(state.line_syntax_cols(&buffer, 1).is_empty());
        assert!(state.line_syntax_cols(&buffer, 999).is_empty());

        let buffer2 = Buffer::from_text("fn main() {}", None);
        let mut state2 = SyntaxState::new(LanguageId::Rust);
        state2.ensure_parsed(&buffer2);
        assert!(!state2.line_syntax_cols(&buffer2, 0).is_empty());
        assert!(state2.line_syntax_cols(&buffer2, 1).is_empty());
        assert!(state2.line_syntax_cols(&buffer2, 999).is_empty());
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn test_syntax_go() {
        let buffer = Buffer::from_text("package main\nfunc main() { x := 10 }", None);
        let mut state = SyntaxState::new(LanguageId::Go);
        state.ensure_parsed(&buffer);
        let cols = state.line_syntax_cols(&buffer, 1);
        assert!(cols.contains(&Some(SyntaxKind::Keyword)));
        assert!(cols.contains(&Some(SyntaxKind::Function)));
        assert!(cols.contains(&Some(SyntaxKind::Number)));
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn test_syntax_json() {
        let buffer = Buffer::from_text("{\"key\": \"val\", \"num\": 123, \"ok\": true}", None);
        let mut state = SyntaxState::new(LanguageId::Json);
        state.ensure_parsed(&buffer);
        let cols = state.line_syntax_cols(&buffer, 0);
        assert!(
            cols.contains(&Some(SyntaxKind::Property)) || cols.contains(&Some(SyntaxKind::String))
        );
        assert!(cols.contains(&Some(SyntaxKind::Number)));
        assert!(
            cols.contains(&Some(SyntaxKind::Constant)) || cols.contains(&Some(SyntaxKind::Keyword))
        );
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn test_syntax_markdown() {
        let buffer =
            Buffer::from_text("# Title\nSome `code` and [link](https://example.com)", None);
        let mut state = SyntaxState::new(LanguageId::Markdown);
        state.ensure_parsed(&buffer);
        let cols = state.line_syntax_cols(&buffer, 0);
        assert!(cols.contains(&Some(SyntaxKind::Heading)));
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn test_syntax_unicode_safe() {
        let buffer = Buffer::from_text("let s = \"界🚀\"; // テスト", None);
        let mut state = SyntaxState::new(LanguageId::Rust);
        state.ensure_parsed(&buffer);
        let cols = state.line_syntax_cols(&buffer, 0);
        use unicode_segmentation::UnicodeSegmentation;
        let graphemes = "let s = \"界🚀\"; // テスト".graphemes(true).count();
        assert_eq!(cols.len(), graphemes);
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn test_syntax_cache_invalidation() {
        let mut buffer = Buffer::from_text("fn main() {}", None);
        let mut state = SyntaxState::new(LanguageId::Rust);
        state.ensure_parsed(&buffer);
        assert!(
            state
                .line_syntax_cols(&buffer, 0)
                .contains(&Some(SyntaxKind::Keyword))
        );

        buffer.insert_chars(0, "// ");
        state.ensure_parsed(&buffer);
        let cols = state.line_syntax_cols(&buffer, 0);
        assert!(cols.contains(&Some(SyntaxKind::Comment)));
    }
}
