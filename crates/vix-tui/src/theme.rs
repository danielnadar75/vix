use ratatui::style::{Color, Modifier, Style};
use vix_core::{HighlightKind, Mode, SyntaxKind};

#[derive(Debug, Clone)]
pub struct Theme {
    pub normal_accent: Color,
    pub command_accent: Color,
    pub insert_accent: Color,
    pub visual_accent: Color,
    pub gutter_fg: Color,
    pub error_fg: Color,
    pub selection_bg: Color,
    pub search_match_bg: Color,
    pub search_current_bg: Color,
    pub syntax_keyword: Color,
    pub syntax_type: Color,
    pub syntax_function: Color,
    pub syntax_string: Color,
    pub syntax_number: Color,
    pub syntax_comment: Color,
    pub syntax_operator: Color,
    pub syntax_property: Color,
    pub syntax_constant: Color,
    pub syntax_punctuation: Color,
    pub syntax_heading: Color,
    pub syntax_code: Color,
    pub syntax_link: Color,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            normal_accent: Color::Rgb(100, 200, 255),
            command_accent: Color::Rgb(255, 200, 0),
            insert_accent: Color::Rgb(255, 100, 100),
            visual_accent: Color::Rgb(100, 100, 255),
            gutter_fg: Color::DarkGray,
            error_fg: Color::Red,
            selection_bg: Color::Rgb(60, 60, 120),
            search_match_bg: Color::Rgb(100, 80, 0),
            search_current_bg: Color::Rgb(200, 150, 0),
            syntax_keyword: Color::Rgb(187, 154, 247),
            syntax_type: Color::Rgb(224, 175, 104),
            syntax_function: Color::Rgb(122, 162, 247),
            syntax_string: Color::Rgb(158, 206, 106),
            syntax_number: Color::Rgb(255, 158, 100),
            syntax_comment: Color::Rgb(110, 118, 145),
            syntax_operator: Color::Rgb(137, 221, 255),
            syntax_property: Color::Rgb(115, 218, 202),
            syntax_constant: Color::Rgb(255, 158, 100),
            syntax_punctuation: Color::Rgb(169, 177, 214),
            syntax_heading: Color::Rgb(122, 162, 247),
            syntax_code: Color::Rgb(158, 206, 106),
            syntax_link: Color::Rgb(125, 207, 255),
        }
    }
}

impl Theme {
    pub fn border_style(&self, mode: Mode) -> Style {
        match mode {
            Mode::Normal => Style::default().fg(self.normal_accent),
            Mode::Command => Style::default().fg(self.command_accent),
            Mode::Insert => Style::default().fg(self.insert_accent),
            Mode::Visual | Mode::VisualLine | Mode::VisualBlock => {
                Style::default().fg(self.visual_accent)
            }
            Mode::Search | Mode::Picker => Style::default().fg(self.command_accent),
        }
    }

    pub fn mode_pill_style(&self, mode: Mode) -> Style {
        match mode {
            Mode::Normal => Style::default().bg(self.normal_accent).fg(Color::Black),
            Mode::Command => Style::default().bg(self.command_accent).fg(Color::Black),
            Mode::Insert => Style::default().bg(self.insert_accent).fg(Color::Black),
            Mode::Visual | Mode::VisualLine | Mode::VisualBlock => {
                Style::default().bg(self.visual_accent).fg(Color::Black)
            }
            Mode::Search | Mode::Picker => {
                Style::default().bg(self.command_accent).fg(Color::Black)
            }
        }
    }

    pub fn highlight_style(&self, kind: HighlightKind) -> Style {
        match kind {
            HighlightKind::Selection => Style::default().bg(self.selection_bg),
            HighlightKind::SearchMatch => Style::default().bg(self.search_match_bg),
            HighlightKind::SearchCurrent => {
                Style::default().bg(self.search_current_bg).fg(Color::Black)
            }
        }
    }

    pub fn syntax_style(&self, kind: SyntaxKind) -> Style {
        match kind {
            SyntaxKind::Keyword => Style::default().fg(self.syntax_keyword),
            SyntaxKind::Type => Style::default().fg(self.syntax_type),
            SyntaxKind::Function => Style::default().fg(self.syntax_function),
            SyntaxKind::String => Style::default().fg(self.syntax_string),
            SyntaxKind::Number => Style::default().fg(self.syntax_number),
            SyntaxKind::Comment => Style::default()
                .fg(self.syntax_comment)
                .add_modifier(Modifier::ITALIC),
            SyntaxKind::Operator => Style::default().fg(self.syntax_operator),
            SyntaxKind::Property => Style::default().fg(self.syntax_property),
            SyntaxKind::Constant => Style::default().fg(self.syntax_constant),
            SyntaxKind::Punctuation => Style::default().fg(self.syntax_punctuation),
            SyntaxKind::Heading => Style::default()
                .fg(self.syntax_heading)
                .add_modifier(Modifier::BOLD),
            SyntaxKind::Code => Style::default().fg(self.syntax_code),
            SyntaxKind::Link => Style::default()
                .fg(self.syntax_link)
                .add_modifier(Modifier::UNDERLINED),
        }
    }

    pub fn segment_style(
        &self,
        syntax: Option<SyntaxKind>,
        highlight: Option<HighlightKind>,
    ) -> Style {
        let mut style = syntax.map(|k| self.syntax_style(k)).unwrap_or_default();
        match highlight {
            Some(HighlightKind::Selection) => {
                style = style.bg(self.selection_bg);
            }
            Some(HighlightKind::SearchMatch) => {
                style = style.bg(self.search_match_bg);
            }
            Some(HighlightKind::SearchCurrent) => {
                style = self.highlight_style(HighlightKind::SearchCurrent);
            }
            None => {}
        }
        style
    }
}
