use ratatui::style::{Color, Modifier, Style};
use vix_core::{HighlightKind, Mode, SyntaxKind};

#[derive(Debug, Clone)]
pub struct Theme {
    pub bg_crust: Color,
    pub bg_mantle: Color,
    pub bg_base: Color,
    pub bg_surface0: Color,
    pub bg_surface1: Color,
    pub bg_elevated: Color,
    pub cursorline_bg: Color,
    pub fg_primary: Color,
    pub fg_secondary: Color,
    pub fg_muted: Color,
    pub border_subtle: Color,
    pub border_focus: Color,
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
    /// *Vix Obsidian* — Zed + OpenCode neutral slate-obsidian default theme.
    fn default() -> Self {
        Self {
            bg_crust: Color::Rgb(11, 13, 17),
            bg_mantle: Color::Rgb(15, 17, 23),
            bg_base: Color::Rgb(20, 23, 30),
            bg_surface0: Color::Rgb(28, 32, 42),
            bg_surface1: Color::Rgb(38, 43, 56),
            bg_elevated: Color::Rgb(25, 29, 38),
            cursorline_bg: Color::Rgb(25, 29, 38),
            fg_primary: Color::Rgb(226, 232, 240),
            fg_secondary: Color::Rgb(148, 163, 184),
            fg_muted: Color::Rgb(92, 104, 126),
            border_subtle: Color::Rgb(34, 39, 51),
            border_focus: Color::Rgb(115, 185, 255),
            normal_accent: Color::Rgb(115, 185, 255),
            command_accent: Color::Rgb(255, 200, 0),
            insert_accent: Color::Rgb(255, 100, 100),
            visual_accent: Color::Rgb(100, 100, 255),
            terminal_accent: Color::Rgb(45, 212, 191),
            agents_accent: Color::Rgb(217, 119, 255),
            gutter_fg: Color::Rgb(92, 104, 126),
            error_fg: Color::Rgb(247, 118, 142),
            pill_fg: Color::Rgb(11, 13, 17),
            selection_bg: Color::Rgb(42, 52, 76),
            search_match_bg: Color::Rgb(100, 80, 0),
            search_current_bg: Color::Rgb(200, 150, 0),
            search_current_fg: Color::Rgb(11, 13, 17),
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
            diag_error_fg: Color::Rgb(247, 118, 142),
            diag_warn_fg: Color::Rgb(224, 175, 104),
            diag_info_fg: Color::Rgb(115, 185, 255),
            diag_hint_fg: Color::Rgb(45, 212, 191),
            hover_border_fg: Color::Rgb(56, 65, 84),
            hover_code_bg: Color::Rgb(15, 17, 23),
        }
    }
}

impl Theme {
    pub fn by_name(name: &str) -> Option<Self> {
        match name.trim().to_lowercase().as_str() {
            "default" => Some(Self::default()),
            "opencode" => Some(Self::opencode()),
            "catppuccin-mocha" => Some(Self::catppuccin_mocha()),
            "catppuccin-latte" => Some(Self::catppuccin_latte()),
            "tokyo-night" => Some(Self::tokyo_night()),
            "gruvbox" => Some(Self::gruvbox()),
            _ => None,
        }
    }

    pub fn with_transparency(mut self, transparent_bg: bool) -> Self {
        if transparent_bg {
            self.bg_crust = Color::Reset;
            self.bg_mantle = Color::Reset;
            self.bg_base = Color::Reset;
        }
        self
    }

    pub fn opencode() -> Self {
        Self {
            bg_crust: Color::Rgb(10, 10, 10),
            bg_mantle: Color::Rgb(17, 17, 19),
            bg_base: Color::Rgb(13, 13, 15),
            bg_surface0: Color::Rgb(26, 26, 30),
            bg_surface1: Color::Rgb(36, 36, 42),
            bg_elevated: Color::Rgb(22, 22, 26),
            cursorline_bg: Color::Rgb(20, 20, 24),
            fg_primary: Color::Rgb(238, 238, 238),
            fg_secondary: Color::Rgb(166, 166, 174),
            fg_muted: Color::Rgb(108, 108, 118),
            border_subtle: Color::Rgb(34, 34, 39),
            border_focus: Color::Rgb(250, 178, 131),
            normal_accent: Color::Rgb(250, 178, 131),
            command_accent: Color::Rgb(229, 192, 123),
            insert_accent: Color::Rgb(224, 108, 117),
            visual_accent: Color::Rgb(157, 124, 216),
            terminal_accent: Color::Rgb(86, 182, 194),
            agents_accent: Color::Rgb(198, 120, 221),
            gutter_fg: Color::Rgb(108, 108, 118),
            error_fg: Color::Rgb(224, 108, 117),
            pill_fg: Color::Rgb(10, 10, 10),
            selection_bg: Color::Rgb(42, 42, 50),
            search_match_bg: Color::Rgb(58, 52, 40),
            search_current_bg: Color::Rgb(250, 178, 131),
            search_current_fg: Color::Rgb(10, 10, 10),
            match_paren_bg: Color::Rgb(48, 44, 42),
            match_paren_fg: Color::Rgb(250, 178, 131),
            syntax_keyword: Color::Rgb(157, 124, 216),
            syntax_type: Color::Rgb(229, 192, 123),
            syntax_function: Color::Rgb(250, 178, 131),
            syntax_string: Color::Rgb(127, 216, 143),
            syntax_number: Color::Rgb(250, 178, 131),
            syntax_comment: Color::Rgb(108, 108, 118),
            syntax_operator: Color::Rgb(86, 182, 194),
            syntax_property: Color::Rgb(97, 175, 239),
            syntax_constant: Color::Rgb(250, 178, 131),
            syntax_punctuation: Color::Rgb(166, 166, 174),
            syntax_heading: Color::Rgb(250, 178, 131),
            syntax_code: Color::Rgb(127, 216, 143),
            syntax_link: Color::Rgb(86, 182, 194),
            diff_add_fg: Color::Rgb(127, 216, 143),
            diff_add_bg: Color::Rgb(20, 42, 26),
            diff_del_fg: Color::Rgb(224, 108, 117),
            diff_del_bg: Color::Rgb(46, 20, 24),
            diff_hunk_fg: Color::Rgb(250, 178, 131),
            diff_header_bg: Color::Rgb(36, 36, 42),
            comment_open_bg: Color::Rgb(26, 26, 30),
            comment_open_fg: Color::Rgb(250, 178, 131),
            comment_resolved_bg: Color::Rgb(26, 26, 30),
            comment_resolved_fg: Color::Rgb(127, 216, 143),
            diag_error_fg: Color::Rgb(224, 108, 117),
            diag_warn_fg: Color::Rgb(229, 192, 123),
            diag_info_fg: Color::Rgb(97, 175, 239),
            diag_hint_fg: Color::Rgb(86, 182, 194),
            hover_border_fg: Color::Rgb(56, 56, 64),
            hover_code_bg: Color::Rgb(17, 17, 19),
        }
    }

    pub fn catppuccin_mocha() -> Self {
        Self {
            bg_crust: Color::Rgb(17, 17, 27),
            bg_mantle: Color::Rgb(24, 24, 37),
            bg_base: Color::Rgb(30, 30, 46),
            bg_surface0: Color::Rgb(42, 43, 60),
            bg_surface1: Color::Rgb(56, 58, 78),
            bg_elevated: Color::Rgb(36, 37, 54),
            cursorline_bg: Color::Rgb(36, 37, 54),
            fg_primary: Color::Rgb(205, 214, 244),
            fg_secondary: Color::Rgb(166, 173, 200),
            fg_muted: Color::Rgb(108, 112, 134),
            border_subtle: Color::Rgb(49, 50, 68),
            border_focus: Color::Rgb(180, 190, 254),
            normal_accent: Color::Rgb(180, 190, 254), // Lavender
            command_accent: Color::Rgb(249, 226, 175), // Yellow
            insert_accent: Color::Rgb(243, 139, 168), // Red
            visual_accent: Color::Rgb(137, 180, 250), // Blue
            terminal_accent: Color::Rgb(148, 226, 213), // Teal
            agents_accent: Color::Rgb(203, 166, 247), // Mauve
            gutter_fg: Color::Rgb(108, 112, 134),     // Overlay0
            error_fg: Color::Rgb(243, 139, 168),      // Red
            pill_fg: Color::Rgb(17, 17, 27),          // Crust
            selection_bg: Color::Rgb(69, 71, 90),     // Surface1
            search_match_bg: Color::Rgb(88, 91, 112), // Surface2
            search_current_bg: Color::Rgb(249, 226, 175), // Yellow
            search_current_fg: Color::Rgb(17, 17, 27), // Crust
            match_paren_bg: Color::Rgb(70, 74, 102),  // Muted Surface
            match_paren_fg: Color::Rgb(250, 179, 135), // Peach
            syntax_keyword: Color::Rgb(203, 166, 247), // Mauve
            syntax_type: Color::Rgb(249, 226, 175),   // Yellow
            syntax_function: Color::Rgb(137, 180, 250), // Blue
            syntax_string: Color::Rgb(166, 227, 161), // Green
            syntax_number: Color::Rgb(250, 179, 135), // Peach
            syntax_comment: Color::Rgb(147, 153, 178), // Overlay2
            syntax_operator: Color::Rgb(137, 220, 235), // Sky
            syntax_property: Color::Rgb(148, 226, 213), // Teal
            syntax_constant: Color::Rgb(250, 179, 135), // Peach
            syntax_punctuation: Color::Rgb(186, 194, 222), // Subtext1
            syntax_heading: Color::Rgb(137, 180, 250), // Blue
            syntax_code: Color::Rgb(166, 227, 161),   // Green
            syntax_link: Color::Rgb(245, 224, 220),   // Rosewater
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
            bg_crust: Color::Rgb(220, 224, 232),
            bg_mantle: Color::Rgb(230, 233, 239),
            bg_base: Color::Rgb(239, 241, 245),
            bg_surface0: Color::Rgb(214, 218, 228),
            bg_surface1: Color::Rgb(198, 203, 216),
            bg_elevated: Color::Rgb(255, 255, 255),
            cursorline_bg: Color::Rgb(231, 235, 242),
            fg_primary: Color::Rgb(44, 47, 69),
            fg_secondary: Color::Rgb(76, 79, 105),
            fg_muted: Color::Rgb(92, 95, 119),
            border_subtle: Color::Rgb(208, 212, 222),
            border_focus: Color::Rgb(30, 102, 245),
            normal_accent: Color::Rgb(30, 102, 245),   // Blue
            command_accent: Color::Rgb(223, 142, 29),  // Yellow
            insert_accent: Color::Rgb(210, 15, 57),    // Red
            visual_accent: Color::Rgb(30, 102, 245),   // Blue
            terminal_accent: Color::Rgb(23, 146, 153), // Teal
            agents_accent: Color::Rgb(136, 57, 239),   // Mauve
            gutter_fg: Color::Rgb(140, 143, 161),      // Muted
            error_fg: Color::Rgb(210, 15, 57),         // Red
            pill_fg: Color::Rgb(255, 255, 255),        // White on vibrant accents
            selection_bg: Color::Rgb(204, 208, 218),   // Surface1
            search_match_bg: Color::Rgb(188, 192, 204), // Surface2
            search_current_bg: Color::Rgb(223, 142, 29), // Yellow
            search_current_fg: Color::Rgb(30, 32, 48), // Deep slate on yellow
            match_paren_bg: Color::Rgb(232, 218, 204), // Soft Peach Surface
            match_paren_fg: Color::Rgb(204, 72, 10),   // Deep Peach
            syntax_keyword: Color::Rgb(136, 57, 239),  // Mauve (WCAG >= 4.5)
            syntax_type: Color::Rgb(150, 95, 20),      // Deep Amber (WCAG >= 4.5)
            syntax_function: Color::Rgb(19, 94, 245),  // Deep Blue (WCAG >= 4.5)
            syntax_string: Color::Rgb(49, 122, 33),    // Deep Green (WCAG >= 4.5)
            syntax_number: Color::Rgb(186, 69, 1),     // Deep Peach (WCAG >= 4.5)
            syntax_comment: Color::Rgb(103, 106, 126), // Deep Overlay2 (WCAG >= 4.5)
            syntax_operator: Color::Rgb(3, 114, 159),  // Deep Sky (WCAG >= 4.5)
            syntax_property: Color::Rgb(19, 118, 124), // Deep Teal (WCAG >= 4.5)
            syntax_constant: Color::Rgb(186, 69, 1),   // Deep Peach (WCAG >= 4.5)
            syntax_punctuation: Color::Rgb(92, 95, 119), // Subtext1 (WCAG >= 4.5)
            syntax_heading: Color::Rgb(19, 94, 245),   // Deep Blue (WCAG >= 4.5)
            syntax_code: Color::Rgb(49, 122, 33),      // Deep Green (WCAG >= 4.5)
            syntax_link: Color::Rgb(182, 71, 47),      // Deep Rosewater (WCAG >= 4.5)
            diff_add_fg: Color::Rgb(49, 122, 33),
            diff_add_bg: Color::Rgb(218, 240, 224),
            diff_del_fg: Color::Rgb(210, 15, 57),
            diff_del_bg: Color::Rgb(248, 220, 224),
            diff_hunk_fg: Color::Rgb(19, 94, 245),
            diff_header_bg: Color::Rgb(204, 208, 218),
            comment_open_bg: Color::Rgb(230, 233, 239), // Mantle
            comment_open_fg: Color::Rgb(19, 94, 245),   // Deep Blue
            comment_resolved_bg: Color::Rgb(230, 233, 239), // Mantle
            comment_resolved_fg: Color::Rgb(49, 122, 33), // Deep Green
            diag_error_fg: Color::Rgb(210, 15, 57),
            diag_warn_fg: Color::Rgb(150, 95, 20),
            diag_info_fg: Color::Rgb(19, 94, 245),
            diag_hint_fg: Color::Rgb(19, 118, 124),
            hover_border_fg: Color::Rgb(188, 192, 204),
            hover_code_bg: Color::Rgb(230, 233, 239),
        }
    }

    pub fn tokyo_night() -> Self {
        Self {
            bg_crust: Color::Rgb(19, 20, 28),
            bg_mantle: Color::Rgb(22, 22, 30),
            bg_base: Color::Rgb(26, 27, 38),
            bg_surface0: Color::Rgb(36, 40, 59),
            bg_surface1: Color::Rgb(47, 53, 73),
            bg_elevated: Color::Rgb(31, 35, 53),
            cursorline_bg: Color::Rgb(32, 36, 52),
            fg_primary: Color::Rgb(192, 202, 245),
            fg_secondary: Color::Rgb(154, 165, 206),
            fg_muted: Color::Rgb(86, 95, 137),
            border_subtle: Color::Rgb(39, 44, 63),
            border_focus: Color::Rgb(122, 162, 247),
            normal_accent: Color::Rgb(122, 162, 247), // Blue
            command_accent: Color::Rgb(224, 175, 104), // Yellow
            insert_accent: Color::Rgb(247, 118, 142), // Red
            visual_accent: Color::Rgb(187, 154, 247), // Purple
            terminal_accent: Color::Rgb(42, 195, 222), // Cyan
            agents_accent: Color::Rgb(255, 158, 100), // Orange
            gutter_fg: Color::Rgb(86, 95, 137),       // Muted comment
            error_fg: Color::Rgb(219, 75, 75),        // Error red
            pill_fg: Color::Rgb(26, 27, 38),          // Background
            selection_bg: Color::Rgb(40, 52, 87),     // Selection
            search_match_bg: Color::Rgb(61, 89, 161), // Search
            search_current_bg: Color::Rgb(255, 158, 100), // Orange
            search_current_fg: Color::Rgb(26, 27, 38), // Background
            match_paren_bg: Color::Rgb(54, 65, 98),   // MatchParen bg
            match_paren_fg: Color::Rgb(255, 158, 100), // Orange
            syntax_keyword: Color::Rgb(187, 154, 247), // Purple
            syntax_type: Color::Rgb(42, 203, 213),    // Cyan
            syntax_function: Color::Rgb(122, 162, 247), // Blue
            syntax_string: Color::Rgb(158, 206, 106), // Green
            syntax_number: Color::Rgb(255, 158, 100), // Orange
            syntax_comment: Color::Rgb(86, 95, 137),  // Comment
            syntax_operator: Color::Rgb(137, 221, 255), // Cyan
            syntax_property: Color::Rgb(115, 218, 202), // Teal
            syntax_constant: Color::Rgb(255, 158, 100), // Orange
            syntax_punctuation: Color::Rgb(169, 177, 214), // Fg
            syntax_heading: Color::Rgb(122, 162, 247), // Blue
            syntax_code: Color::Rgb(158, 206, 106),   // Green
            syntax_link: Color::Rgb(115, 218, 202),   // Teal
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
            bg_crust: Color::Rgb(22, 24, 25),
            bg_mantle: Color::Rgb(29, 32, 33),
            bg_base: Color::Rgb(36, 36, 36),
            bg_surface0: Color::Rgb(50, 48, 47),
            bg_surface1: Color::Rgb(64, 59, 57),
            bg_elevated: Color::Rgb(44, 42, 40),
            cursorline_bg: Color::Rgb(44, 42, 40),
            fg_primary: Color::Rgb(235, 219, 178),
            fg_secondary: Color::Rgb(189, 174, 147),
            fg_muted: Color::Rgb(124, 111, 100),
            border_subtle: Color::Rgb(56, 52, 50),
            border_focus: Color::Rgb(131, 165, 152),
            normal_accent: Color::Rgb(131, 165, 152), // bright blue
            command_accent: Color::Rgb(215, 153, 33), // yellow
            insert_accent: Color::Rgb(204, 36, 29),   // red
            visual_accent: Color::Rgb(69, 133, 136),  // blue
            terminal_accent: Color::Rgb(104, 157, 106), // aqua
            agents_accent: Color::Rgb(214, 93, 14),   // orange
            gutter_fg: Color::Rgb(124, 111, 100),     // gray
            error_fg: Color::Rgb(204, 36, 29),        // red
            pill_fg: Color::Rgb(40, 40, 40),          // bg
            selection_bg: Color::Rgb(80, 73, 69),     // bg2
            search_match_bg: Color::Rgb(102, 92, 84), // bg3
            search_current_bg: Color::Rgb(250, 189, 47), // bright yellow
            search_current_fg: Color::Rgb(40, 40, 40), // bg
            match_paren_bg: Color::Rgb(92, 83, 74),   // bg3/4 warm surface
            match_paren_fg: Color::Rgb(254, 128, 25), // bright orange
            syntax_keyword: Color::Rgb(251, 73, 52),  // bright red
            syntax_type: Color::Rgb(250, 189, 47),    // bright yellow
            syntax_function: Color::Rgb(184, 187, 38), // bright green
            syntax_string: Color::Rgb(184, 187, 38),  // bright green
            syntax_number: Color::Rgb(211, 134, 155), // bright purple
            syntax_comment: Color::Rgb(146, 131, 116), // gray
            syntax_operator: Color::Rgb(142, 192, 124), // aqua
            syntax_property: Color::Rgb(131, 165, 152), // bright blue
            syntax_constant: Color::Rgb(211, 134, 155), // bright purple
            syntax_punctuation: Color::Rgb(235, 219, 178), // fg
            syntax_heading: Color::Rgb(250, 189, 47), // bright yellow
            syntax_code: Color::Rgb(184, 187, 38),    // bright green
            syntax_link: Color::Rgb(131, 165, 152),   // bright blue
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

    pub fn mode_accent(&self, mode: Mode) -> Color {
        match mode {
            Mode::Normal | Mode::LspPicker => self.normal_accent,
            Mode::Command | Mode::Search | Mode::Picker | Mode::GlobalSearch => self.command_accent,
            Mode::Insert => self.insert_accent,
            Mode::Visual | Mode::VisualLine | Mode::VisualBlock => self.visual_accent,
            Mode::Explorer | Mode::GitDiff => self.syntax_property,
            Mode::GitSidebar => self.syntax_keyword,
            Mode::AgentsSidebar | Mode::WorkspacesSidebar => self.agents_accent,
            Mode::Terminal => self.terminal_accent,
        }
    }

    pub fn border_style(&self, mode: Mode) -> Style {
        Style::default().fg(self.mode_accent(mode))
    }

    pub fn mode_pill_style(&self, mode: Mode) -> Style {
        Style::default().bg(self.mode_accent(mode)).fg(self.pill_fg)
    }

    pub fn mode_label_style(&self, mode: Mode) -> Style {
        Style::default()
            .fg(self.mode_accent(mode))
            .bg(self.bg_mantle)
            .add_modifier(Modifier::BOLD)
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
        assert_eq!(vix_core::config::VALID_THEMES.len(), 6);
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

    fn relative_luminance(color: Color) -> f64 {
        let Color::Rgb(r, g, b) = color else {
            panic!("expected concrete Color::Rgb, got {color:?}");
        };
        fn linearize(channel: u8) -> f64 {
            let s = f64::from(channel) / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linearize(r) + 0.7152 * linearize(g) + 0.0722 * linearize(b)
    }

    fn wcag_contrast_ratio(fg: Color, bg: Color) -> f64 {
        let l1 = relative_luminance(fg);
        let l2 = relative_luminance(bg);
        let (lighter, darker) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (lighter + 0.05) / (darker + 0.05)
    }

    #[test]
    fn every_valid_theme_resolves_in_by_name() {
        assert_eq!(vix_core::config::VALID_THEMES.len(), 6);
        for name in vix_core::config::VALID_THEMES {
            assert!(
                Theme::by_name(name).is_some(),
                "Theme::by_name({name:?}) returned None"
            );
        }
    }

    #[test]
    fn wcag_contrast_all_six_themes_primary_and_secondary_text() {
        for name in vix_core::config::VALID_THEMES {
            let theme = Theme::by_name(name).expect("valid theme");
            for (fg_name, fg) in [
                ("fg_primary", theme.fg_primary),
                ("fg_secondary", theme.fg_secondary),
            ] {
                for (bg_name, bg) in [
                    ("bg_base", theme.bg_base),
                    ("bg_mantle", theme.bg_mantle),
                    ("bg_elevated", theme.bg_elevated),
                ] {
                    let ratio = wcag_contrast_ratio(fg, bg);
                    assert!(
                        ratio >= 4.5,
                        "theme {name}: {fg_name} ({fg:?}) on {bg_name} ({bg:?}) contrast {ratio:.3} < 4.5"
                    );
                }
            }
        }

        let latte = Theme::catppuccin_latte();
        for (bg_name, bg) in [
            ("bg_crust", latte.bg_crust),
            ("bg_mantle", latte.bg_mantle),
            ("bg_base", latte.bg_base),
            ("bg_elevated", latte.bg_elevated),
        ] {
            let ratio = wcag_contrast_ratio(latte.fg_muted, bg);
            assert!(
                ratio >= 4.5,
                "catppuccin-latte: fg_muted ({:?}) on {bg_name} ({bg:?}) contrast {ratio:.3} < 4.5",
                latte.fg_muted
            );
        }
        for (syn_name, syn) in [
            ("syntax_keyword", latte.syntax_keyword),
            ("syntax_type", latte.syntax_type),
            ("syntax_function", latte.syntax_function),
            ("syntax_string", latte.syntax_string),
            ("syntax_number", latte.syntax_number),
            ("syntax_comment", latte.syntax_comment),
            ("syntax_operator", latte.syntax_operator),
            ("syntax_property", latte.syntax_property),
            ("syntax_constant", latte.syntax_constant),
            ("syntax_punctuation", latte.syntax_punctuation),
            ("syntax_heading", latte.syntax_heading),
            ("syntax_code", latte.syntax_code),
            ("syntax_link", latte.syntax_link),
        ] {
            for (bg_name, bg) in [
                ("bg_base", latte.bg_base),
                ("bg_elevated", latte.bg_elevated),
            ] {
                let ratio = wcag_contrast_ratio(syn, bg);
                assert!(
                    ratio >= 4.5,
                    "catppuccin-latte: {syn_name} ({syn:?}) on {bg_name} ({bg:?}) contrast {ratio:.3} < 4.5"
                );
            }
        }
    }

    #[test]
    fn with_transparency_resets_base_layers_only() {
        assert_eq!(vix_core::config::VALID_THEMES.len(), 6);
        for name in vix_core::config::VALID_THEMES {
            let base = Theme::by_name(name).expect("valid theme");
            let opaque = base.clone().with_transparency(false);
            assert!(
                matches!(opaque.bg_crust, Color::Rgb(..)),
                "theme {name} opaque bg_crust"
            );
            assert!(
                matches!(opaque.bg_mantle, Color::Rgb(..)),
                "theme {name} opaque bg_mantle"
            );
            assert!(
                matches!(opaque.bg_base, Color::Rgb(..)),
                "theme {name} opaque bg_base"
            );

            let transparent = base.with_transparency(true);
            assert_eq!(
                transparent.bg_crust,
                Color::Reset,
                "theme {name} transparent bg_crust"
            );
            assert_eq!(
                transparent.bg_mantle,
                Color::Reset,
                "theme {name} transparent bg_mantle"
            );
            assert_eq!(
                transparent.bg_base,
                Color::Reset,
                "theme {name} transparent bg_base"
            );
            assert!(
                matches!(transparent.bg_surface0, Color::Rgb(..)),
                "theme {name} transparent bg_surface0"
            );
            assert!(
                matches!(transparent.bg_surface1, Color::Rgb(..)),
                "theme {name} transparent bg_surface1"
            );
            assert!(
                matches!(transparent.bg_elevated, Color::Rgb(..)),
                "theme {name} transparent bg_elevated"
            );
            assert!(
                matches!(transparent.cursorline_bg, Color::Rgb(..)),
                "theme {name} transparent cursorline_bg"
            );
            assert!(
                matches!(transparent.selection_bg, Color::Rgb(..)),
                "theme {name} transparent selection_bg"
            );
        }
    }

    #[test]
    fn mode_label_style_uses_bold_accent_on_mantle_and_respects_transparency() {
        for name in vix_core::config::VALID_THEMES {
            let theme = Theme::by_name(name).expect("valid theme");
            let normal = theme.mode_label_style(Mode::Normal);
            assert_eq!(normal.fg, Some(theme.normal_accent));
            assert_eq!(normal.bg, Some(theme.bg_mantle));
            assert!(normal.add_modifier.contains(Modifier::BOLD));

            let insert = theme.mode_label_style(Mode::Insert);
            assert_eq!(insert.fg, Some(theme.insert_accent));
            assert_eq!(insert.bg, Some(theme.bg_mantle));
            assert!(insert.add_modifier.contains(Modifier::BOLD));

            let transparent = theme.with_transparency(true);
            assert_eq!(
                transparent.mode_label_style(Mode::Normal).bg,
                Some(Color::Reset)
            );
        }
    }
}
