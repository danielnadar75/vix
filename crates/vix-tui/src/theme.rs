use ratatui::style::{Color, Style};
use vix_core::Mode;

#[derive(Debug, Clone)]
pub struct Theme {
    pub normal_accent: Color,
    pub command_accent: Color,
    pub insert_accent: Color,
    pub visual_accent: Color,
    pub gutter_fg: Color,
    pub error_fg: Color,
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
        }
    }
}

impl Theme {
    pub fn border_style(&self, mode: Mode) -> Style {
        match mode {
            Mode::Normal => Style::default().fg(self.normal_accent),
            Mode::Command => Style::default().fg(self.command_accent),
            Mode::Insert => Style::default().fg(self.insert_accent),
            Mode::Visual | Mode::VisualLine => Style::default().fg(self.normal_accent),
            Mode::Search => Style::default().fg(self.command_accent),
        }
    }

    pub fn mode_pill_style(&self, mode: Mode) -> Style {
        match mode {
            Mode::Normal => Style::default().bg(self.normal_accent).fg(Color::Black),
            Mode::Command => Style::default().bg(self.command_accent).fg(Color::Black),
            Mode::Insert => Style::default().bg(self.insert_accent).fg(Color::Black),
            Mode::Visual | Mode::VisualLine => {
                Style::default().bg(self.normal_accent).fg(Color::Black)
            }
            Mode::Search => Style::default().bg(self.command_accent).fg(Color::Black),
        }
    }
}
