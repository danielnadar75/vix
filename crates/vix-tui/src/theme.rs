use ratatui::style::{Color, Modifier, Style};
use vix_core::{HighlightKind, Mode, SyntaxKind};

#[derive(Debug, Clone)]
pub struct Theme {
    pub normal_accent: Color,
    pub command_accent: Color,
    pub insert_accent: Color,
    pub visual_accent: Color,
    pub terminal_accent: Color,
    pub agents_accent: Color,
    pub gutter_fg: Color,
    pub error_fg: Color,
    pub pill_fg: Color,
    pub selection_bg: Color,
    pub search_match_bg: Color,
    pub search_current_bg: Color,
    pub search_current_fg: Color,
    pub match_paren_bg: Color,
    pub match_paren_fg: Color,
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
    pub diff_add_fg: Color,
    pub diff_add_bg: Color,
    pub diff_del_fg: Color,
    pub diff_del_bg: Color,
    pub diff_hunk_fg: Color,
    pub diff_header_bg: Color,
    pub comment_open_bg: Color,
    pub comment_open_fg: Color,
    pub comment_resolved_bg: Color,
    pub comment_resolved_fg: Color,
    pub diag_error_fg: Color,
    pub diag_warn_fg: Color,
    pub diag_info_fg: Color,
    pub diag_hint_fg: Color,
    pub hover_border_fg: Color,
    pub hover_code_bg: Color,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            normal_accent: Color::Rgb(100, 200, 255),
            command_accent: Color::Rgb(255, 200, 0),
            insert_accent: Color::Rgb(255, 100, 100),
            visual_accent: Color::Rgb(100, 100, 255),
            terminal_accent: Color::Rgb(45, 212, 191),
            agents_accent: Color::Rgb(217, 119, 255),
            gutter_fg: Color::DarkGray,
            error_fg: Color::Red,
            pill_fg: Color::Black,
            selection_bg: Color::Rgb(60, 60, 120),
            search_match_bg: Color::Rgb(100, 80, 0),
            search_current_bg: Color::Rgb(200, 150, 0),
            search_current_fg: Color::Black,
            match_paren_bg: Color::Rgb(45, 75, 105),
            match_paren_fg: Color::Rgb(160, 230, 255),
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
            diff_add_fg: Color::Rgb(158, 206, 106),
            diff_add_bg: Color::Rgb(25, 50, 35),
            diff_del_fg: Color::Rgb(247, 118, 142),
            diff_del_bg: Color::Rgb(55, 25, 30),
            diff_hunk_fg: Color::Rgb(122, 162, 247),
            diff_header_bg: Color::Rgb(40, 52, 87),
            comment_open_bg: Color::Rgb(30, 40, 70),
            comment_open_fg: Color::Rgb(150, 180, 255),
            comment_resolved_bg: Color::Rgb(20, 45, 30),
            comment_resolved_fg: Color::Rgb(140, 200, 140),
            diag_error_fg: Color::Red,
            diag_warn_fg: Color::Yellow,
            diag_info_fg: Color::Blue,
            diag_hint_fg: Color::Cyan,
            hover_border_fg: Color::Rgb(100, 100, 100),
            hover_code_bg: Color::Rgb(30, 30, 30),
        }
    }
}

impl Theme {
    pub fn by_name(name: &str) -> Option<Self> {
        match name.to_lowercase().as_str() {
            "default" => Some(Self::default()),
            "catppuccin-mocha" => Some(Self::catppuccin_mocha()),
            "catppuccin-latte" => Some(Self::catppuccin_latte()),
            "tokyo-night" => Some(Self::tokyo_night()),
            "gruvbox" => Some(Self::gruvbox()),
            _ => None,
        }
    }

    pub fn catppuccin_mocha() -> Self {
        Self {
            normal_accent: Color::Rgb(180, 190, 254),      // Lavender
            command_accent: Color::Rgb(249, 226, 175),     // Yellow
            insert_accent: Color::Rgb(243, 139, 168),      // Red
            visual_accent: Color::Rgb(137, 180, 250),      // Blue
            terminal_accent: Color::Rgb(148, 226, 213),    // Teal
            agents_accent: Color::Rgb(203, 166, 247),      // Mauve
            gutter_fg: Color::Rgb(108, 112, 134),          // Overlay0
            error_fg: Color::Rgb(243, 139, 168),           // Red
            pill_fg: Color::Rgb(17, 17, 27),               // Crust
            selection_bg: Color::Rgb(69, 71, 90),          // Surface1
            search_match_bg: Color::Rgb(88, 91, 112),      // Surface2
            search_current_bg: Color::Rgb(249, 226, 175),  // Yellow
            search_current_fg: Color::Rgb(17, 17, 27),     // Crust
            match_paren_bg: Color::Rgb(70, 74, 102),       // Muted Surface
            match_paren_fg: Color::Rgb(250, 179, 135),     // Peach
            syntax_keyword: Color::Rgb(203, 166, 247),     // Mauve
            syntax_type: Color::Rgb(249, 226, 175),        // Yellow
            syntax_function: Color::Rgb(137, 180, 250),    // Blue
            syntax_string: Color::Rgb(166, 227, 161),      // Green
            syntax_number: Color::Rgb(250, 179, 135),      // Peach
            syntax_comment: Color::Rgb(147, 153, 178),     // Overlay2
            syntax_operator: Color::Rgb(137, 220, 235),    // Sky
            syntax_property: Color::Rgb(148, 226, 213),    // Teal
            syntax_constant: Color::Rgb(250, 179, 135),    // Peach
            syntax_punctuation: Color::Rgb(186, 194, 222), // Subtext1
            syntax_heading: Color::Rgb(137, 180, 250),     // Blue
            syntax_code: Color::Rgb(166, 227, 161),        // Green
            syntax_link: Color::Rgb(245, 224, 220),        // Rosewater
            diff_add_fg: Color::Rgb(166, 227, 161),
            diff_add_bg: Color::Rgb(25, 50, 35),
            diff_del_fg: Color::Rgb(243, 139, 168),
            diff_del_bg: Color::Rgb(55, 25, 30),
            diff_hunk_fg: Color::Rgb(137, 180, 250),
            diff_header_bg: Color::Rgb(69, 71, 90),
            comment_open_bg: Color::Rgb(49, 50, 68), // Surface0
            comment_open_fg: Color::Rgb(137, 180, 250), // Blue
            comment_resolved_bg: Color::Rgb(49, 50, 68), // Surface0
            comment_resolved_fg: Color::Rgb(166, 227, 161), // Green
            diag_error_fg: Color::Rgb(243, 139, 168),
            diag_warn_fg: Color::Rgb(249, 226, 175),
            diag_info_fg: Color::Rgb(137, 180, 250),
            diag_hint_fg: Color::Rgb(148, 226, 213),
            hover_border_fg: Color::Rgb(88, 91, 112),
            hover_code_bg: Color::Rgb(30, 30, 46),
        }
    }

    pub fn catppuccin_latte() -> Self {
        Self {
            normal_accent: Color::Rgb(114, 135, 253),    // Lavender
            command_accent: Color::Rgb(223, 142, 29),    // Yellow
            insert_accent: Color::Rgb(210, 15, 57),      // Red
            visual_accent: Color::Rgb(30, 102, 245),     // Blue
            terminal_accent: Color::Rgb(23, 146, 153),   // Teal
            agents_accent: Color::Rgb(136, 57, 239),     // Mauve
            gutter_fg: Color::Rgb(156, 160, 176),        // Overlay0
            error_fg: Color::Rgb(210, 15, 57),           // Red
            pill_fg: Color::Rgb(255, 255, 255), // Clean white for high contrast on dark/vibrant accents
            selection_bg: Color::Rgb(204, 208, 218), // Surface1
            search_match_bg: Color::Rgb(188, 192, 204), // Surface2
            search_current_bg: Color::Rgb(223, 142, 29), // Yellow
            search_current_fg: Color::Black,    // Black text on yellow background
            match_paren_bg: Color::Rgb(232, 218, 204), // Soft Peach Surface
            match_paren_fg: Color::Rgb(204, 72, 10), // Deep Peach
            syntax_keyword: Color::Rgb(136, 57, 239), // Mauve
            syntax_type: Color::Rgb(223, 142, 29), // Yellow
            syntax_function: Color::Rgb(30, 102, 245), // Blue
            syntax_string: Color::Rgb(64, 160, 43), // Green
            syntax_number: Color::Rgb(254, 100, 11), // Peach
            syntax_comment: Color::Rgb(124, 127, 147), // Overlay2
            syntax_operator: Color::Rgb(4, 165, 229), // Sky
            syntax_property: Color::Rgb(23, 146, 153), // Teal
            syntax_constant: Color::Rgb(254, 100, 11), // Peach
            syntax_punctuation: Color::Rgb(92, 95, 119), // Subtext1
            syntax_heading: Color::Rgb(30, 102, 245), // Blue
            syntax_code: Color::Rgb(64, 160, 43), // Green
            syntax_link: Color::Rgb(220, 138, 120), // Rosewater
            diff_add_fg: Color::Rgb(64, 160, 43),
            diff_add_bg: Color::Rgb(218, 240, 224),
            diff_del_fg: Color::Rgb(210, 15, 57),
            diff_del_bg: Color::Rgb(248, 220, 224),
            diff_hunk_fg: Color::Rgb(30, 102, 245),
            diff_header_bg: Color::Rgb(204, 208, 218),
            comment_open_bg: Color::Rgb(230, 233, 239), // Crust
            comment_open_fg: Color::Rgb(30, 102, 245),  // Blue
            comment_resolved_bg: Color::Rgb(230, 233, 239), // Crust
            comment_resolved_fg: Color::Rgb(64, 160, 43), // Green
            diag_error_fg: Color::Rgb(210, 15, 57),
            diag_warn_fg: Color::Rgb(223, 142, 29),
            diag_info_fg: Color::Rgb(30, 102, 245),
            diag_hint_fg: Color::Rgb(23, 146, 153),
            hover_border_fg: Color::Rgb(188, 192, 204),
            hover_code_bg: Color::Rgb(230, 233, 239),
        }
    }

    pub fn tokyo_night() -> Self {
        Self {
            normal_accent: Color::Rgb(122, 162, 247),      // Blue
            command_accent: Color::Rgb(224, 175, 104),     // Yellow
            insert_accent: Color::Rgb(247, 118, 142),      // Red
            visual_accent: Color::Rgb(187, 154, 247),      // Purple
            terminal_accent: Color::Rgb(42, 195, 222),     // Cyan
            agents_accent: Color::Rgb(255, 158, 100),      // Orange
            gutter_fg: Color::Rgb(59, 66, 82),             // Comment bg
            error_fg: Color::Rgb(219, 75, 75),             // Error red
            pill_fg: Color::Rgb(26, 27, 38),               // Background
            selection_bg: Color::Rgb(40, 52, 87),          // Selection
            search_match_bg: Color::Rgb(61, 89, 161),      // Search
            search_current_bg: Color::Rgb(255, 158, 100),  // Orange
            search_current_fg: Color::Rgb(26, 27, 38),     // Background
            match_paren_bg: Color::Rgb(54, 65, 98),        // MatchParen bg
            match_paren_fg: Color::Rgb(255, 158, 100),     // Orange
            syntax_keyword: Color::Rgb(187, 154, 247),     // Purple
            syntax_type: Color::Rgb(42, 203, 213),         // Cyan
            syntax_function: Color::Rgb(122, 162, 247),    // Blue
            syntax_string: Color::Rgb(158, 206, 106),      // Green
            syntax_number: Color::Rgb(255, 158, 100),      // Orange
            syntax_comment: Color::Rgb(86, 95, 137),       // Comment
            syntax_operator: Color::Rgb(137, 221, 255),    // Cyan
            syntax_property: Color::Rgb(115, 218, 202),    // Teal
            syntax_constant: Color::Rgb(255, 158, 100),    // Orange
            syntax_punctuation: Color::Rgb(169, 177, 214), // Fg
            syntax_heading: Color::Rgb(122, 162, 247),     // Blue
            syntax_code: Color::Rgb(158, 206, 106),        // Green
            syntax_link: Color::Rgb(115, 218, 202),        // Teal
            diff_add_fg: Color::Rgb(158, 206, 106),
            diff_add_bg: Color::Rgb(25, 50, 35),
            diff_del_fg: Color::Rgb(219, 75, 75),
            diff_del_bg: Color::Rgb(55, 25, 30),
            diff_hunk_fg: Color::Rgb(122, 162, 247),
            diff_header_bg: Color::Rgb(40, 52, 87),
            comment_open_bg: Color::Rgb(22, 22, 30),
            comment_open_fg: Color::Rgb(122, 162, 247), // Blue
            comment_resolved_bg: Color::Rgb(22, 22, 30),
            comment_resolved_fg: Color::Rgb(158, 206, 106), // Green
            diag_error_fg: Color::Rgb(219, 75, 75),
            diag_warn_fg: Color::Rgb(224, 175, 104),
            diag_info_fg: Color::Rgb(10, 175, 230),
            diag_hint_fg: Color::Rgb(26, 188, 156),
            hover_border_fg: Color::Rgb(86, 95, 137),
            hover_code_bg: Color::Rgb(22, 22, 30),
        }
    }

    pub fn gruvbox() -> Self {
        Self {
            normal_accent: Color::Rgb(168, 153, 132),      // fg4
            command_accent: Color::Rgb(215, 153, 33),      // yellow
            insert_accent: Color::Rgb(204, 36, 29),        // red
            visual_accent: Color::Rgb(69, 133, 136),       // blue
            terminal_accent: Color::Rgb(104, 157, 106),    // aqua
            agents_accent: Color::Rgb(214, 93, 14),        // orange
            gutter_fg: Color::Rgb(146, 131, 116),          // gray
            error_fg: Color::Rgb(204, 36, 29),             // red
            pill_fg: Color::Rgb(40, 40, 40),               // bg
            selection_bg: Color::Rgb(80, 73, 69),          // bg2
            search_match_bg: Color::Rgb(102, 92, 84),      // bg3
            search_current_bg: Color::Rgb(250, 189, 47),   // bright yellow
            search_current_fg: Color::Rgb(40, 40, 40),     // bg
            match_paren_bg: Color::Rgb(92, 83, 74),        // bg3/4 warm surface
            match_paren_fg: Color::Rgb(254, 128, 25),      // bright orange
            syntax_keyword: Color::Rgb(251, 73, 52),       // bright red
            syntax_type: Color::Rgb(250, 189, 47),         // bright yellow
            syntax_function: Color::Rgb(184, 187, 38),     // bright green
            syntax_string: Color::Rgb(184, 187, 38),       // bright green
            syntax_number: Color::Rgb(211, 134, 155),      // bright purple
            syntax_comment: Color::Rgb(146, 131, 116),     // gray
            syntax_operator: Color::Rgb(142, 192, 124),    // aqua
            syntax_property: Color::Rgb(131, 165, 152),    // bright blue
            syntax_constant: Color::Rgb(211, 134, 155),    // bright purple
            syntax_punctuation: Color::Rgb(235, 219, 178), // fg
            syntax_heading: Color::Rgb(250, 189, 47),      // bright yellow
            syntax_code: Color::Rgb(184, 187, 38),         // bright green
            syntax_link: Color::Rgb(131, 165, 152),        // bright blue
            diff_add_fg: Color::Rgb(184, 187, 38),
            diff_add_bg: Color::Rgb(25, 50, 35),
            diff_del_fg: Color::Rgb(204, 36, 29),
            diff_del_bg: Color::Rgb(55, 25, 30),
            diff_hunk_fg: Color::Rgb(131, 165, 152),
            diff_header_bg: Color::Rgb(80, 73, 69),
            comment_open_bg: Color::Rgb(60, 56, 54),    // bg1
            comment_open_fg: Color::Rgb(131, 165, 152), // blue
            comment_resolved_bg: Color::Rgb(60, 56, 54), // bg1
            comment_resolved_fg: Color::Rgb(184, 187, 38), // green
            diag_error_fg: Color::Rgb(204, 36, 29),
            diag_warn_fg: Color::Rgb(215, 153, 33),
            diag_info_fg: Color::Rgb(69, 133, 136),
            diag_hint_fg: Color::Rgb(104, 157, 106),
            hover_border_fg: Color::Rgb(168, 153, 132),
            hover_code_bg: Color::Rgb(40, 40, 40),
        }
    }
    pub fn border_style(&self, mode: Mode) -> Style {
        match mode {
            Mode::Normal => Style::default().fg(self.normal_accent),
            Mode::Command => Style::default().fg(self.command_accent),
            Mode::Insert => Style::default().fg(self.insert_accent),
            Mode::Visual | Mode::VisualLine | Mode::VisualBlock => {
                Style::default().fg(self.visual_accent)
            }
            Mode::Search | Mode::Picker | Mode::GlobalSearch => {
                Style::default().fg(self.command_accent)
            }
            Mode::Explorer => Style::default().fg(self.syntax_property),
            Mode::GitSidebar => Style::default().fg(self.syntax_keyword),
            Mode::GitDiff => Style::default().fg(self.syntax_property),
            Mode::AgentsSidebar => Style::default().fg(self.agents_accent),
            Mode::Terminal => Style::default().fg(self.terminal_accent),
            Mode::LspPicker => Style::default().fg(self.normal_accent),
        }
    }

    pub fn mode_pill_style(&self, mode: Mode) -> Style {
        match mode {
            Mode::Normal => Style::default().bg(self.normal_accent).fg(self.pill_fg),
            Mode::Command => Style::default().bg(self.command_accent).fg(self.pill_fg),
            Mode::Insert => Style::default().bg(self.insert_accent).fg(self.pill_fg),
            Mode::Visual | Mode::VisualLine | Mode::VisualBlock => {
                Style::default().bg(self.visual_accent).fg(self.pill_fg)
            }
            Mode::Search | Mode::Picker | Mode::GlobalSearch => {
                Style::default().bg(self.command_accent).fg(self.pill_fg)
            }
            Mode::Explorer => Style::default().bg(self.syntax_property).fg(self.pill_fg),
            Mode::GitSidebar => Style::default().bg(self.syntax_keyword).fg(self.pill_fg),
            Mode::GitDiff => Style::default().bg(self.syntax_property).fg(self.pill_fg),
            Mode::AgentsSidebar => Style::default().bg(self.agents_accent).fg(self.pill_fg),
            Mode::Terminal => Style::default().bg(self.terminal_accent).fg(self.pill_fg),
            Mode::LspPicker => Style::default().bg(self.normal_accent).fg(self.pill_fg),
        }
    }

    pub fn highlight_style(&self, kind: HighlightKind) -> Style {
        match kind {
            HighlightKind::Selection => Style::default().bg(self.selection_bg),
            HighlightKind::SearchMatch => Style::default().bg(self.search_match_bg),
            HighlightKind::SearchCurrent => Style::default()
                .bg(self.search_current_bg)
                .fg(self.search_current_fg),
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

    pub fn match_paren_style(&self) -> Style {
        Style::default()
            .fg(self.match_paren_fg)
            .bg(self.match_paren_bg)
            .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_valid_themes() {
        for theme in vix_core::config::VALID_THEMES {
            assert!(Theme::by_name(theme).is_some());
        }
    }

    #[test]
    fn test_invalid_theme() {
        assert!(Theme::by_name("unknown").is_none());
    }

    #[test]
    fn test_terminal_and_agents_accents_across_all_themes() {
        for name in vix_core::config::VALID_THEMES {
            let theme = Theme::by_name(name).expect("valid theme");
            assert_eq!(
                theme.border_style(Mode::Terminal).fg,
                Some(theme.terminal_accent),
                "theme {name} Mode::Terminal border"
            );
            assert_eq!(
                theme.mode_pill_style(Mode::Terminal).bg,
                Some(theme.terminal_accent),
                "theme {name} Mode::Terminal pill"
            );
            assert_eq!(
                theme.border_style(Mode::AgentsSidebar).fg,
                Some(theme.agents_accent),
                "theme {name} Mode::AgentsSidebar border"
            );
            assert_eq!(
                theme.mode_pill_style(Mode::AgentsSidebar).bg,
                Some(theme.agents_accent),
                "theme {name} Mode::AgentsSidebar pill"
            );
            assert_ne!(
                theme.terminal_accent, theme.insert_accent,
                "theme {name} terminal accent should be distinct from insert accent"
            );
        }
    }

    #[test]
    fn test_global_search_styling_across_all_themes() {
        assert_eq!(vix_core::config::VALID_THEMES.len(), 5);
        for name in vix_core::config::VALID_THEMES {
            let theme = Theme::by_name(name).expect("valid theme");
            assert_eq!(
                theme.border_style(Mode::GlobalSearch).fg,
                Some(theme.command_accent),
                "theme {name} Mode::GlobalSearch border should use command_accent"
            );
            let pill = theme.mode_pill_style(Mode::GlobalSearch);
            assert_eq!(
                pill.bg,
                Some(theme.command_accent),
                "theme {name} Mode::GlobalSearch pill bg"
            );
            assert_eq!(
                pill.fg,
                Some(theme.pill_fg),
                "theme {name} Mode::GlobalSearch pill fg"
            );
            assert_ne!(
                pill.bg, pill.fg,
                "theme {name} Mode::GlobalSearch pill must have contrasting fg/bg"
            );
            assert_ne!(
                theme.search_current_bg, theme.search_current_fg,
                "theme {name} search match highlight must have contrasting fg/bg"
            );
            assert_ne!(
                theme.agents_accent, theme.terminal_accent,
                "theme {name} agent and terminal source badges should be distinct"
            );
            assert_ne!(
                theme.error_fg, theme.gutter_fg,
                "theme {name} error banner should stand out from muted gutter"
            );
        }
    }

    #[test]
    fn lsp_diagnostic_and_hover_tokens_populated_for_all_themes() {
        for name in vix_core::config::VALID_THEMES {
            let theme = Theme::by_name(name).expect("valid theme");
            assert_ne!(theme.diag_error_fg, theme.diag_warn_fg);
            assert_ne!(theme.diag_info_fg, theme.diag_hint_fg);
            assert_ne!(theme.hover_border_fg, theme.hover_code_bg);
        }
    }
}
