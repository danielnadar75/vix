use crate::theme::Theme;
use ratatui::style::Color;
use vix_core::{IconColorRole, resolve_entry_icon};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct EntryIcon {
    pub glyph: &'static str,
    pub color: Color,
}

pub(crate) fn icon_role_color(role: IconColorRole, theme: &Theme) -> Color {
    match role {
        IconColorRole::NormalAccent => theme.normal_accent,
        IconColorRole::GutterFg => theme.gutter_fg,
        IconColorRole::SyntaxNumber => theme.syntax_number,
        IconColorRole::SyntaxOperator => theme.syntax_operator,
        IconColorRole::SyntaxFunction => theme.syntax_function,
        IconColorRole::SyntaxType => theme.syntax_type,
        IconColorRole::InsertAccent => theme.insert_accent,
        IconColorRole::CommandAccent => theme.command_accent,
        IconColorRole::SyntaxKeyword => theme.syntax_keyword,
        IconColorRole::SyntaxString => theme.syntax_string,
        IconColorRole::SyntaxConstant => theme.syntax_constant,
        IconColorRole::SyntaxPunctuation => theme.syntax_punctuation,
    }
}

pub fn entry_icon(
    is_dir: bool,
    expanded: bool,
    name: &str,
    icon_style: &str,
    theme: &Theme,
) -> EntryIcon {
    let (glyph, role) = resolve_entry_icon(is_dir, expanded, name, icon_style);
    EntryIcon {
        glyph,
        color: icon_role_color(role, theme),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_theme() -> Theme {
        Theme::default()
    }

    #[test]
    fn test_directory_icons() {
        let theme = test_theme();

        let nerd_collapsed = entry_icon(true, false, "dir", "nerd", &theme);
        assert_eq!(nerd_collapsed.glyph, "▸ \u{f07b} ");

        let nerd_expanded = entry_icon(true, true, "dir", "nerd", &theme);
        assert_eq!(nerd_expanded.glyph, "▾ \u{f07c} ");

        let ascii_collapsed = entry_icon(true, false, "dir", "ascii", &theme);
        assert_eq!(ascii_collapsed.glyph, "▸ ");

        let ascii_expanded = entry_icon(true, true, "dir", "ascii", &theme);
        assert_eq!(ascii_expanded.glyph, "▾ ");
    }

    #[test]
    fn test_file_icons_nerd() {
        let theme = test_theme();

        assert_eq!(
            entry_icon(false, false, "main.rs", "nerd", &theme).glyph,
            "  \u{e7a8} "
        );
        assert_eq!(
            entry_icon(false, false, "script.sh", "nerd", &theme).glyph,
            "  \u{f489} "
        );
        assert_eq!(
            entry_icon(false, false, "Cargo.toml", "nerd", &theme).glyph,
            "  \u{e7a8} "
        );
        assert_eq!(
            entry_icon(false, false, "unknown.ext", "nerd", &theme).glyph,
            "  \u{f15b} "
        );
    }

    #[test]
    fn test_file_icons_ascii() {
        let theme = test_theme();

        assert_eq!(
            entry_icon(false, false, "main.rs", "ascii", &theme).glyph,
            "  • "
        );
    }
}
