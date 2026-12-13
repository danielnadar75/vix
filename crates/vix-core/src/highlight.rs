#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum HighlightKind {
    Selection,
    SearchMatch,
    SearchCurrent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyledSegment {
    pub text: String,
    pub highlight: Option<HighlightKind>,
}
