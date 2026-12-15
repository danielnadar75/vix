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
    Yaml,
    Toml,
    Bash,
    C,
    Python,
}

pub const ALL_LANGUAGE_NAMES: &[&str] = &[
    "rust",
    "typescript",
    "tsx",
    "javascript",
    "go",
    "json",
    "markdown",
    "yaml",
    "toml",
    "bash",
    "c",
    "python",
];

impl LanguageId {
    pub fn name(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::TypeScript => "typescript",
            Self::Tsx => "tsx",
            Self::JavaScript => "javascript",
            Self::Go => "go",
            Self::Json => "json",
            Self::Markdown => "markdown",
            Self::Yaml => "yaml",
            Self::Toml => "toml",
            Self::Bash => "bash",
            Self::C => "c",
            Self::Python => "python",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_lowercase().as_str() {
            "rust" | "rs" => Some(Self::Rust),
            "typescript" | "ts" => Some(Self::TypeScript),
            "tsx" => Some(Self::Tsx),
            "javascript" | "js" | "jsx" => Some(Self::JavaScript),
            "go" | "golang" => Some(Self::Go),
            "json" => Some(Self::Json),
            "markdown" | "md" => Some(Self::Markdown),
            "yaml" | "yml" => Some(Self::Yaml),
            "toml" => Some(Self::Toml),
            "bash" | "sh" | "shell" | "zsh" => Some(Self::Bash),
            "c" => Some(Self::C),
            "python" | "py" => Some(Self::Python),
            _ => None,
        }
    }

    pub fn from_path(path: &Path) -> Option<Self> {
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            let lang = match ext.to_lowercase().as_str() {
                "rs" => Some(Self::Rust),
                "ts" | "mts" | "cts" => Some(Self::TypeScript),
                "tsx" => Some(Self::Tsx),
                "js" | "jsx" | "mjs" | "cjs" => Some(Self::JavaScript),
                "go" => Some(Self::Go),
                "json" => Some(Self::Json),
                "md" | "markdown" => Some(Self::Markdown),
                "yml" | "yaml" => Some(Self::Yaml),
                "toml" => Some(Self::Toml),
                "sh" | "bash" | "zsh" | "ksh" => Some(Self::Bash),
                "c" | "h" => Some(Self::C),
                "py" | "pyi" | "pyw" => Some(Self::Python),
                _ => None,
            };
            if lang.is_some() {
                return lang;
            }
        }

        let file_name = path.file_name()?.to_str()?.to_lowercase();
        match file_name.as_str() {
            ".bashrc" | ".bash_profile" | ".bash_logout" | ".zshrc" | ".zshenv" | ".zprofile"
            | ".profile" | "bashrc" | "zshrc" => Some(Self::Bash),
            ".vixrc" | "vixrc.example" => Some(Self::Toml),
            _ => None,
        }
    }

    pub fn from_shebang(first_line: &str) -> Option<Self> {
        let rest = first_line.strip_prefix("#!")?.trim();
        let mut parts = rest.split_whitespace();
        let first = parts.next()?;
        let base = first.rsplit('/').next()?;

        let interp = if base == "env" {
            parts.find(|tok| !tok.starts_with('-') && !tok.contains('='))?
        } else {
            base
        };

        let interp_base = interp.rsplit('/').next()?.to_lowercase();
        match interp_base.as_str() {
            "sh" | "bash" | "zsh" | "dash" | "ksh" => Some(Self::Bash),
            s if s == "python"
                || s.strip_prefix("python").is_some_and(|suffix| {
                    suffix.starts_with(|c: char| c.is_ascii_digit())
                        && !suffix.ends_with('.')
                        && suffix.chars().all(|c| c.is_ascii_digit() || c == '.')
                }) =>
            {
                Some(Self::Python)
            }
            _ => None,
        }
    }

    pub fn from_path_and_first_line(path: Option<&Path>, first_line: Option<&str>) -> Option<Self> {
        path.and_then(Self::from_path)
            .or_else(|| first_line.and_then(Self::from_shebang))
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
    if name.starts_with("punctuation") || name == "delimiter" {
        return Some(SyntaxKind::Punctuation);
    }
    if name.starts_with("label") || name.starts_with("preproc") || name == "include" {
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
fn compiled_yaml() -> &'static CompiledLanguage {
    static CELL: OnceLock<CompiledLanguage> = OnceLock::new();
    CELL.get_or_init(|| {
        CompiledLanguage::new(
            tree_sitter_yaml::LANGUAGE.into(),
            tree_sitter_yaml::HIGHLIGHTS_QUERY,
        )
        .unwrap()
    })
}

#[cfg(feature = "syntax")]
const TOML_HIGHLIGHTS_QUERY: &str = r#"
[
  (table (bare_key) @type)
  (table (dotted_key) @type)
  (table (quoted_key) @type)
  (table_array_element (bare_key) @type)
  (table_array_element (dotted_key) @type)
  (table_array_element (quoted_key) @type)
]

(pair
  [
    (bare_key)
    (dotted_key)
    (quoted_key)
  ] @property)

(boolean) @boolean

(comment) @comment

(string) @string

[
  (integer)
  (float)
] @number

[
  (offset_date_time)
  (local_date_time)
  (local_date)
  (local_time)
] @string.special

[
  "."
  ","
] @punctuation.delimiter

"=" @operator

[
  "["
  "]"
  "[["
  "]]"
  "{"
  "}"
] @punctuation.bracket
"#;

#[cfg(feature = "syntax")]
fn compiled_toml() -> &'static CompiledLanguage {
    static CELL: OnceLock<CompiledLanguage> = OnceLock::new();
    CELL.get_or_init(|| {
        CompiledLanguage::new(tree_sitter_toml_ng::LANGUAGE.into(), TOML_HIGHLIGHTS_QUERY).unwrap()
    })
}

#[cfg(feature = "syntax")]
fn compiled_bash() -> &'static CompiledLanguage {
    static CELL: OnceLock<CompiledLanguage> = OnceLock::new();
    CELL.get_or_init(|| {
        CompiledLanguage::new(
            tree_sitter_bash::LANGUAGE.into(),
            tree_sitter_bash::HIGHLIGHT_QUERY,
        )
        .unwrap()
    })
}

#[cfg(feature = "syntax")]
fn compiled_c() -> &'static CompiledLanguage {
    static CELL: OnceLock<CompiledLanguage> = OnceLock::new();
    CELL.get_or_init(|| {
        CompiledLanguage::new(
            tree_sitter_c::LANGUAGE.into(),
            tree_sitter_c::HIGHLIGHT_QUERY,
        )
        .unwrap()
    })
}

#[cfg(feature = "syntax")]
fn compiled_python() -> &'static CompiledLanguage {
    static CELL: OnceLock<CompiledLanguage> = OnceLock::new();
    CELL.get_or_init(|| {
        CompiledLanguage::new(
            tree_sitter_python::LANGUAGE.into(),
            tree_sitter_python::HIGHLIGHTS_QUERY,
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
            Self::Yaml => compiled_yaml(),
            Self::Toml => compiled_toml(),
            Self::Bash => compiled_bash(),
            Self::C => compiled_c(),
            Self::Python => compiled_python(),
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
            for cap in m.captures() {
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
        assert_eq!(
            LanguageId::from_path(Path::new("config.yml")),
            Some(LanguageId::Yaml)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("deploy.yaml")),
            Some(LanguageId::Yaml)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("Cargo.toml")),
            Some(LanguageId::Toml)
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

    #[test]
    fn test_language_id_yaml_and_toml() {
        assert_eq!(
            LanguageId::from_path(Path::new("config.yml")),
            Some(LanguageId::Yaml)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("deploy.yaml")),
            Some(LanguageId::Yaml)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("CONFIG.YML")),
            Some(LanguageId::Yaml)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("DEPLOY.YAML")),
            Some(LanguageId::Yaml)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("Cargo.toml")),
            Some(LanguageId::Toml)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("CONFIG.TOML")),
            Some(LanguageId::Toml)
        );
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn test_syntax_yaml() {
        let yaml_src = "name: \"vix\"\nport: 8080\nenabled: true\n# comment\nitems:\n  - hello";
        let buffer = Buffer::from_text(yaml_src, None);
        let mut state = SyntaxState::new(LanguageId::Yaml);
        state.ensure_parsed(&buffer);

        // Line 0: name: "vix"
        let cols0 = state.line_syntax_cols(&buffer, 0);
        assert_eq!(cols0[0], Some(SyntaxKind::Property)); // 'n'
        assert_eq!(cols0[3], Some(SyntaxKind::Property)); // 'e'
        assert_eq!(cols0[4], Some(SyntaxKind::Punctuation)); // ':'
        assert_eq!(cols0[5], None); // ' '
        assert_eq!(cols0[6], Some(SyntaxKind::String)); // '"'
        assert_eq!(cols0[10], Some(SyntaxKind::String)); // '"'

        // Line 1: port: 8080
        let cols1 = state.line_syntax_cols(&buffer, 1);
        assert_eq!(cols1[0], Some(SyntaxKind::Property)); // 'p'
        assert_eq!(cols1[4], Some(SyntaxKind::Punctuation)); // ':'
        assert_eq!(cols1[5], None); // ' '
        assert_eq!(cols1[6], Some(SyntaxKind::Number)); // '8'

        // Line 2: enabled: true
        let cols2 = state.line_syntax_cols(&buffer, 2);
        assert_eq!(cols2[0], Some(SyntaxKind::Property)); // 'e'
        assert_eq!(cols2[7], Some(SyntaxKind::Punctuation)); // ':'
        assert_eq!(cols2[8], None); // ' '
        assert_eq!(cols2[9], Some(SyntaxKind::Constant)); // 't'

        // Line 3: # comment
        let cols3 = state.line_syntax_cols(&buffer, 3);
        assert_eq!(cols3[0], Some(SyntaxKind::Comment)); // '#'

        // Line 4: items:
        let cols4 = state.line_syntax_cols(&buffer, 4);
        assert_eq!(cols4[0], Some(SyntaxKind::Property)); // 'i'
        assert_eq!(cols4[5], Some(SyntaxKind::Punctuation)); // ':'

        // Line 5:   - hello
        let cols5 = state.line_syntax_cols(&buffer, 5);
        assert_eq!(cols5[0], None); // ' '
        assert_eq!(cols5[2], Some(SyntaxKind::Punctuation)); // '-'
        assert_eq!(cols5[3], None); // ' '
        assert_eq!(cols5[4], Some(SyntaxKind::String)); // 'h'
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn test_syntax_toml() {
        let toml_src = "[package]\nname = \"vix\"\ncount = 42\nenabled = true # note";
        let buffer = Buffer::from_text(toml_src, None);
        let mut state = SyntaxState::new(LanguageId::Toml);
        state.ensure_parsed(&buffer);

        // Line 0: [package]
        let cols0 = state.line_syntax_cols(&buffer, 0);
        assert_eq!(cols0[0], Some(SyntaxKind::Punctuation)); // '['
        assert_eq!(cols0[1], Some(SyntaxKind::Type)); // 'p'
        assert_eq!(cols0[7], Some(SyntaxKind::Type)); // 'e'
        assert_eq!(cols0[8], Some(SyntaxKind::Punctuation)); // ']'

        // Line 1: name = "vix"
        let cols1 = state.line_syntax_cols(&buffer, 1);
        assert_eq!(cols1[0], Some(SyntaxKind::Property)); // 'n'
        assert_eq!(cols1[3], Some(SyntaxKind::Property)); // 'e'
        assert_eq!(cols1[4], None); // ' '
        assert_eq!(cols1[5], Some(SyntaxKind::Operator)); // '='
        assert_eq!(cols1[6], None); // ' '
        assert_eq!(cols1[7], Some(SyntaxKind::String)); // '"'
        assert_eq!(cols1[11], Some(SyntaxKind::String)); // '"'

        // Line 2: count = 42
        let cols2 = state.line_syntax_cols(&buffer, 2);
        assert_eq!(cols2[0], Some(SyntaxKind::Property)); // 'c'
        assert_eq!(cols2[4], Some(SyntaxKind::Property)); // 't'
        assert_eq!(cols2[5], None); // ' '
        assert_eq!(cols2[6], Some(SyntaxKind::Operator)); // '='
        assert_eq!(cols2[7], None); // ' '
        assert_eq!(cols2[8], Some(SyntaxKind::Number)); // '4'
        assert_eq!(cols2[9], Some(SyntaxKind::Number)); // '2'

        // Line 3: enabled = true # note
        let cols3 = state.line_syntax_cols(&buffer, 3);
        assert_eq!(cols3[0], Some(SyntaxKind::Property)); // 'e'
        assert_eq!(cols3[6], Some(SyntaxKind::Property)); // 'd'
        assert_eq!(cols3[7], None); // ' '
        assert_eq!(cols3[8], Some(SyntaxKind::Operator)); // '='
        assert_eq!(cols3[9], None); // ' '
        assert_eq!(cols3[10], Some(SyntaxKind::Constant)); // 't'
        assert_eq!(cols3[13], Some(SyntaxKind::Constant)); // 'e'
        assert_eq!(cols3[14], None); // ' '
        assert_eq!(cols3[15], Some(SyntaxKind::Comment)); // '#'
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn test_syntax_yaml_toml_unicode() {
        use unicode_segmentation::UnicodeSegmentation;

        // TOML with unicode quoted key and string value
        let toml_line = "\"名前\" = \"ヴィックス\"";
        let toml_buffer = Buffer::from_text(toml_line, None);
        let mut toml_state = SyntaxState::new(LanguageId::Toml);
        toml_state.ensure_parsed(&toml_buffer);
        let toml_cols = toml_state.line_syntax_cols(&toml_buffer, 0);
        assert_eq!(toml_cols.len(), toml_line.graphemes(true).count());
        // "名前" is property
        assert_eq!(toml_cols[0], Some(SyntaxKind::Property)); // '"'
        assert_eq!(toml_cols[1], Some(SyntaxKind::Property)); // '名'
        assert_eq!(toml_cols[2], Some(SyntaxKind::Property)); // '前'
        assert_eq!(toml_cols[3], Some(SyntaxKind::Property)); // '"'
        assert_eq!(toml_cols[4], None); // ' '
        assert_eq!(toml_cols[5], Some(SyntaxKind::Operator)); // '='
        assert_eq!(toml_cols[6], None); // ' '
        // "ヴィックス" is string
        assert_eq!(toml_cols[7], Some(SyntaxKind::String)); // '"'
        assert_eq!(toml_cols[8], Some(SyntaxKind::String)); // 'ヴ'

        // YAML with unicode key and string value
        let yaml_line = "名前: \"ヴィックス\"";
        let yaml_buffer = Buffer::from_text(yaml_line, None);
        let mut yaml_state = SyntaxState::new(LanguageId::Yaml);
        yaml_state.ensure_parsed(&yaml_buffer);
        let yaml_cols = yaml_state.line_syntax_cols(&yaml_buffer, 0);
        assert_eq!(yaml_cols.len(), yaml_line.graphemes(true).count());
        assert_eq!(yaml_cols[0], Some(SyntaxKind::Property)); // '名'
        assert_eq!(yaml_cols[1], Some(SyntaxKind::Property)); // '前'
        assert_eq!(yaml_cols[2], Some(SyntaxKind::Punctuation)); // ':'
        assert_eq!(yaml_cols[3], None); // ' '
        assert_eq!(yaml_cols[4], Some(SyntaxKind::String)); // '"'
        assert_eq!(yaml_cols[5], Some(SyntaxKind::String)); // 'ヴ'
    }

    #[test]
    fn test_language_id_bash_c_python_from_path() {
        // Bash extensions
        assert_eq!(
            LanguageId::from_path(Path::new("deploy.sh")),
            Some(LanguageId::Bash)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("DEPLOY.SH")),
            Some(LanguageId::Bash)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("script.bash")),
            Some(LanguageId::Bash)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("SCRIPT.BASH")),
            Some(LanguageId::Bash)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("prompt.zsh")),
            Some(LanguageId::Bash)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("PROMPT.ZSH")),
            Some(LanguageId::Bash)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("old.ksh")),
            Some(LanguageId::Bash)
        );

        // Bash dotfiles & shell rc names
        for name in [
            ".bashrc",
            ".BASHRC",
            "/home/user/.bashrc",
            ".bash_profile",
            ".bash_logout",
            ".zshrc",
            ".ZSHRC",
            ".zshenv",
            ".zprofile",
            ".profile",
            "bashrc",
            "zshrc",
        ] {
            assert_eq!(
                LanguageId::from_path(Path::new(name)),
                Some(LanguageId::Bash),
                "expected Bash for {name}"
            );
        }

        // C extensions
        assert_eq!(
            LanguageId::from_path(Path::new("main.c")),
            Some(LanguageId::C)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("MAIN.C")),
            Some(LanguageId::C)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("types.h")),
            Some(LanguageId::C)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("TYPES.H")),
            Some(LanguageId::C)
        );

        // Python extensions
        assert_eq!(
            LanguageId::from_path(Path::new("app.py")),
            Some(LanguageId::Python)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("APP.PY")),
            Some(LanguageId::Python)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("stubs.pyi")),
            Some(LanguageId::Python)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("STUBS.PYI")),
            Some(LanguageId::Python)
        );
        assert_eq!(
            LanguageId::from_path(Path::new("gui.pyw")),
            Some(LanguageId::Python)
        );
    }

    #[test]
    fn test_language_id_from_shebang_and_precedence() {
        // Bash shebangs
        for line in [
            "#!/bin/sh",
            "#!/bin/bash",
            "#!/bin/bash -euo pipefail",
            "#!/bin/zsh",
            "#!/bin/dash",
            "#!/bin/ksh",
            "#! /bin/sh",
            "#!/usr/bin/env sh",
            "#!/usr/bin/env bash",
            "#!/usr/bin/env zsh",
            "#!/usr/bin/env -S bash",
            "#!/usr/bin/env -S bash -e",
            "#!/usr/bin/env -S FOO=1 bash",
        ] {
            assert_eq!(
                LanguageId::from_shebang(line),
                Some(LanguageId::Bash),
                "expected Bash for shebang: {line}"
            );
        }

        // Python shebangs
        for line in [
            "#!/usr/bin/python",
            "#!/usr/bin/python3",
            "#!/usr/bin/python3.11",
            "#!/usr/local/bin/python3.12 -u",
            "#!/usr/bin/env python",
            "#!/usr/bin/env python3",
            "#!/usr/bin/env python3.11",
            "#!/usr/bin/env -S python3",
            "#!/usr/bin/env -S FOO=1 python3.11 -u",
        ] {
            assert_eq!(
                LanguageId::from_shebang(line),
                Some(LanguageId::Python),
                "expected Python for shebang: {line}"
            );
        }

        // Non-shebang or unsupported interpreters
        for line in [
            "",
            "# just a comment",
            "echo hello",
            "#!",
            "#!   ",
            "#!/usr/bin/env",
            "#!/usr/bin/env -S",
            "#!/usr/bin/perl",
            "#!/usr/bin/env ruby",
            "#!/usr/bin/pythonic",
            "#!/usr/bin/python3.",
        ] {
            assert_eq!(
                LanguageId::from_shebang(line),
                None,
                "expected None for line: {line}"
            );
        }

        // from_path_and_first_line: fallback to shebang for extensionless or unsaved buffers
        assert_eq!(
            LanguageId::from_path_and_first_line(
                Some(Path::new("deploy")),
                Some("#!/usr/bin/env bash"),
            ),
            Some(LanguageId::Bash)
        );
        assert_eq!(
            LanguageId::from_path_and_first_line(None, Some("#!/usr/bin/env python3")),
            Some(LanguageId::Python)
        );
        assert_eq!(
            LanguageId::from_path_and_first_line(Some(Path::new("README")), Some("plain text")),
            None
        );

        // Extension takes precedence over shebang
        assert_eq!(
            LanguageId::from_path_and_first_line(Some(Path::new("script.py")), Some("#!/bin/bash"),),
            Some(LanguageId::Python)
        );
        assert_eq!(
            LanguageId::from_path_and_first_line(
                Some(Path::new("main.rs")),
                Some("#!/usr/bin/env python3"),
            ),
            Some(LanguageId::Rust)
        );
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn test_syntax_bash() {
        use unicode_segmentation::UnicodeSegmentation;

        let src = "#!/usr/bin/env bash\n\
                   # greet user\n\
                   function greet() {\n\
                     if [ -n \"$1\" ]; then\n\
                       echo \"hello\" 2>&1\n\
                     fi\n\
                   }\n\
                   echo \"界🚀\" # テスト";
        let buffer = Buffer::from_text(src, None);
        let mut state = SyntaxState::new(LanguageId::Bash);
        state.ensure_parsed(&buffer);

        // Line 0 & 1: shebang and comment
        assert!(
            state
                .line_syntax_cols(&buffer, 0)
                .contains(&Some(SyntaxKind::Comment))
        );
        assert!(
            state
                .line_syntax_cols(&buffer, 1)
                .contains(&Some(SyntaxKind::Comment))
        );

        // Line 2: function greet() {
        let cols2 = state.line_syntax_cols(&buffer, 2);
        assert!(cols2.contains(&Some(SyntaxKind::Keyword)));
        assert!(cols2.contains(&Some(SyntaxKind::Function)));

        // Line 3: if [ -n "$1" ]; then
        let cols3 = state.line_syntax_cols(&buffer, 3);
        assert!(cols3.contains(&Some(SyntaxKind::Keyword)));
        assert!(cols3.contains(&Some(SyntaxKind::String)));

        // Line 4: echo "hello" 2>&1
        let cols4 = state.line_syntax_cols(&buffer, 4);
        assert!(cols4.contains(&Some(SyntaxKind::Function)));
        assert!(cols4.contains(&Some(SyntaxKind::String)));
        assert!(cols4.contains(&Some(SyntaxKind::Number)));

        // Line 7: Unicode grapheme safety
        let unicode_line = "echo \"界🚀\" # テスト";
        let cols7 = state.line_syntax_cols(&buffer, 7);
        assert_eq!(cols7.len(), unicode_line.graphemes(true).count());
        assert!(cols7.contains(&Some(SyntaxKind::Function)));
        assert!(cols7.contains(&Some(SyntaxKind::String)));
        assert!(cols7.contains(&Some(SyntaxKind::Comment)));
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn test_syntax_c() {
        use unicode_segmentation::UnicodeSegmentation;

        let src = "#include <stdio.h>\n\
                   // entry point\n\
                   int main(void) {\n\
                     const char *msg = \"hello\";\n\
                     int count = 42;\n\
                     printf(\"%s %d\\n\", msg, count);\n\
                     return 0;\n\
                   }\n\
                   const char *u = \"界🚀\"; // テスト";
        let buffer = Buffer::from_text(src, None);
        let mut state = SyntaxState::new(LanguageId::C);
        state.ensure_parsed(&buffer);

        // Line 0: #include <stdio.h>
        let cols0 = state.line_syntax_cols(&buffer, 0);
        assert!(cols0.contains(&Some(SyntaxKind::Keyword)));
        assert!(cols0.contains(&Some(SyntaxKind::String)));

        // Line 1: // entry point
        assert!(
            state
                .line_syntax_cols(&buffer, 1)
                .contains(&Some(SyntaxKind::Comment))
        );

        // Line 2: int main(void) {
        let cols2 = state.line_syntax_cols(&buffer, 2);
        assert!(cols2.contains(&Some(SyntaxKind::Type)));
        assert!(cols2.contains(&Some(SyntaxKind::Function)));

        // Line 3: const char *msg = "hello";
        let cols3 = state.line_syntax_cols(&buffer, 3);
        assert!(cols3.contains(&Some(SyntaxKind::Keyword)));
        assert!(cols3.contains(&Some(SyntaxKind::Type)));
        assert!(cols3.contains(&Some(SyntaxKind::String)));
        assert!(cols3.contains(&Some(SyntaxKind::Punctuation)));

        // Line 4: int count = 42;
        let cols4 = state.line_syntax_cols(&buffer, 4);
        assert!(cols4.contains(&Some(SyntaxKind::Number)));

        // Line 5: printf(...)
        let cols5 = state.line_syntax_cols(&buffer, 5);
        assert!(cols5.contains(&Some(SyntaxKind::Function)));
        assert!(cols5.contains(&Some(SyntaxKind::String)));

        // Line 6: return 0;
        let cols6 = state.line_syntax_cols(&buffer, 6);
        assert!(cols6.contains(&Some(SyntaxKind::Keyword)));
        assert!(cols6.contains(&Some(SyntaxKind::Number)));

        // Line 8: Unicode grapheme safety
        let unicode_line = "const char *u = \"界🚀\"; // テスト";
        let cols8 = state.line_syntax_cols(&buffer, 8);
        assert_eq!(cols8.len(), unicode_line.graphemes(true).count());
        assert!(cols8.contains(&Some(SyntaxKind::String)));
        assert!(cols8.contains(&Some(SyntaxKind::Comment)));
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn test_syntax_python() {
        use unicode_segmentation::UnicodeSegmentation;

        let src = "#!/usr/bin/env python3\n\
                   # compute greeting\n\
                   def greet(name: str) -> str:\n\
                       count = 42\n\
                       ok = True\n\
                       print(\"hello\", count)\n\
                       return \"world\"\n\
                   msg = \"界🚀\"  # テスト";
        let buffer = Buffer::from_text(src, None);
        let mut state = SyntaxState::new(LanguageId::Python);
        state.ensure_parsed(&buffer);

        // Line 0 & 1: shebang & comment
        assert!(
            state
                .line_syntax_cols(&buffer, 0)
                .contains(&Some(SyntaxKind::Comment))
        );
        assert!(
            state
                .line_syntax_cols(&buffer, 1)
                .contains(&Some(SyntaxKind::Comment))
        );

        // Line 2: def greet(name: str) -> str:
        let cols2 = state.line_syntax_cols(&buffer, 2);
        assert!(cols2.contains(&Some(SyntaxKind::Keyword)));
        assert!(cols2.contains(&Some(SyntaxKind::Function)));
        assert!(cols2.contains(&Some(SyntaxKind::Type)));

        // Line 3: count = 42
        let cols3 = state.line_syntax_cols(&buffer, 3);
        assert!(cols3.contains(&Some(SyntaxKind::Number)));

        // Line 4: ok = True
        let cols4 = state.line_syntax_cols(&buffer, 4);
        assert!(cols4.contains(&Some(SyntaxKind::Constant)));

        // Line 5: print("hello", count)
        let cols5 = state.line_syntax_cols(&buffer, 5);
        assert!(cols5.contains(&Some(SyntaxKind::Function)));
        assert!(cols5.contains(&Some(SyntaxKind::String)));

        // Line 6: return "world"
        let cols6 = state.line_syntax_cols(&buffer, 6);
        assert!(cols6.contains(&Some(SyntaxKind::Keyword)));
        assert!(cols6.contains(&Some(SyntaxKind::String)));

        // Line 7: Unicode grapheme safety
        let unicode_line = "msg = \"界🚀\"  # テスト";
        let cols7 = state.line_syntax_cols(&buffer, 7);
        assert_eq!(cols7.len(), unicode_line.graphemes(true).count());
        assert!(cols7.contains(&Some(SyntaxKind::String)));
        assert!(cols7.contains(&Some(SyntaxKind::Comment)));
    }

    #[test]
    fn test_vixrc_from_path_and_language_lookup_helpers() {
        for path in [
            ".vixrc",
            ".VIXRC",
            "/home/user/.vixrc",
            "vixrc.example",
            "VIXRC.EXAMPLE",
            "docs/vixrc.example",
        ] {
            assert_eq!(
                LanguageId::from_path(Path::new(path)),
                Some(LanguageId::Toml),
                "expected Toml for {path}"
            );
        }

        // ALL_LANGUAGE_NAMES round-trips cleanly with from_name / name
        assert_eq!(ALL_LANGUAGE_NAMES.len(), 12);
        for &canonical in ALL_LANGUAGE_NAMES {
            let lang = LanguageId::from_name(canonical)
                .unwrap_or_else(|| panic!("expected valid LanguageId for {canonical}"));
            assert_eq!(lang.name(), canonical);
        }

        // Aliases, whitespace, and case-insensitivity
        assert_eq!(LanguageId::from_name("RS"), Some(LanguageId::Rust));
        assert_eq!(LanguageId::from_name(" ts "), Some(LanguageId::TypeScript));
        assert_eq!(LanguageId::from_name("TSX"), Some(LanguageId::Tsx));
        assert_eq!(LanguageId::from_name("js"), Some(LanguageId::JavaScript));
        assert_eq!(LanguageId::from_name("jsx"), Some(LanguageId::JavaScript));
        assert_eq!(LanguageId::from_name("golang"), Some(LanguageId::Go));
        assert_eq!(LanguageId::from_name("JSON"), Some(LanguageId::Json));
        assert_eq!(LanguageId::from_name("md"), Some(LanguageId::Markdown));
        assert_eq!(LanguageId::from_name("yml"), Some(LanguageId::Yaml));
        assert_eq!(LanguageId::from_name("TOML"), Some(LanguageId::Toml));
        assert_eq!(LanguageId::from_name("sh"), Some(LanguageId::Bash));
        assert_eq!(LanguageId::from_name("shell"), Some(LanguageId::Bash));
        assert_eq!(LanguageId::from_name("zsh"), Some(LanguageId::Bash));
        assert_eq!(LanguageId::from_name("C"), Some(LanguageId::C));
        assert_eq!(LanguageId::from_name("py"), Some(LanguageId::Python));

        // Unknown / empty names
        assert_eq!(LanguageId::from_name(""), None);
        assert_eq!(LanguageId::from_name("   "), None);
        assert_eq!(LanguageId::from_name("none"), None);
        assert_eq!(LanguageId::from_name("auto"), None);
        assert_eq!(LanguageId::from_name("haskell"), None);
    }
}
