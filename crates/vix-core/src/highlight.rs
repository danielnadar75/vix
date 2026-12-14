#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum HighlightKind {
    Selection,
    SearchMatch,
    SearchCurrent,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum SyntaxKind {
    Keyword,
    Type,
    Function,
    String,
    Number,
    Comment,
    Operator,
    Property,
    Constant,
    Punctuation,
    Heading,
    Code,
    Link,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyledSegment {
    pub text: String,
    pub highlight: Option<HighlightKind>,
    pub syntax: Option<SyntaxKind>,
}
