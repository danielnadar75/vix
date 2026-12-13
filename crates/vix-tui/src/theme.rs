use ratatui::style::{Color, Style};
use vix_core::{HighlightKind, Mode};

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
}
