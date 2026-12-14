use crate::theme::Theme;
use ratatui::style::Color;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct EntryIcon {
    pub glyph: &'static str,
    pub color: Color,
}

#[allow(clippy::collapsible_if)]
pub fn entry_icon(
    is_dir: bool,
    expanded: bool,
    name: &str,
    icon_style: &str,
    theme: &Theme,
) -> EntryIcon {
    if icon_style == "ascii" {
        if is_dir {
            return EntryIcon {
                glyph: if expanded { "▾ " } else { "▸ " },
                color: theme.normal_accent,
            };
        } else {
            return EntryIcon {
                glyph: "  • ",
                color: theme.gutter_fg,
            };
        }
    }

    if is_dir {
        return EntryIcon {
            glyph: if expanded {
                "▾ \u{f07c} "
            } else {
                "▸ \u{f07b} "
            },
            color: theme.normal_accent,
        };
    }

    let name = name.to_lowercase();
    match name.as_str() {
        "cargo.toml" | "cargo.lock" => {
            return EntryIcon {
                glyph: "  \u{e7a8} ",
                color: theme.syntax_number,
            };
        }
        "go.mod" | "go.sum" => {
            return EntryIcon {
                glyph: "  \u{e627} ",
                color: theme.syntax_operator,
            };
        }
        "dockerfile"
        | "docker-compose.yml"
        | "docker-compose.yaml"
        | "compose.yml"
        | "compose.yaml" => {
            return EntryIcon {
                glyph: "  \u{f308} ",
                color: theme.syntax_function,
            };
        }
        "makefile" | "cmakelists.txt" => {
            return EntryIcon {
                glyph: "  \u{e673} ",
                color: theme.syntax_type,
            };
        }
        ".gitignore" | ".gitmodules" | ".gitattributes" => {
            return EntryIcon {
                glyph: "  \u{e702} ",
                color: theme.insert_accent,
            };
        }
        "license" | "license.md" | "license.txt" => {
            return EntryIcon {
                glyph: "  \u{f2c2} ",
                color: theme.gutter_fg,
            };
        }
        "readme.md" | "readme" => {
            return EntryIcon {
                glyph: "  \u{e73e} ",
                color: theme.syntax_function,
            };
        }
        "package.json" | "package-lock.json" | "tsconfig.json" => {
            return EntryIcon {
                glyph: "  \u{e60b} ",
                color: theme.syntax_type,
            };
        }
        ".env" | ".env.local" | ".env.example" => {
            return EntryIcon {
                glyph: "  \u{f462} ",
                color: theme.command_accent,
            };
        }
        _ => {}
    }

    if let Some(ext) = name.rsplit('.').next() {
        if name != ext {
            #[allow(clippy::collapsible_if)]
            match ext {
                "rs" => {
                    return EntryIcon {
                        glyph: "  \u{e7a8} ",
                        color: theme.syntax_number,
                    };
                }
                "go" => {
                    return EntryIcon {
                        glyph: "  \u{e627} ",
                        color: theme.syntax_operator,
                    };
                }
                "ts" | "mts" | "cts" => {
                    return EntryIcon {
                        glyph: "  \u{e628} ",
                        color: theme.syntax_function,
                    };
                }
                "tsx" => {
                    return EntryIcon {
                        glyph: "  \u{e7ba} ",
                        color: theme.syntax_operator,
                    };
                }
                "js" | "mjs" | "cjs" => {
                    return EntryIcon {
                        glyph: "  \u{e74e} ",
                        color: theme.command_accent,
                    };
                }
                "jsx" => {
                    return EntryIcon {
                        glyph: "  \u{e7ba} ",
                        color: theme.syntax_operator,
                    };
                }
                "py" => {
                    return EntryIcon {
                        glyph: "  \u{e73c} ",
                        color: theme.syntax_type,
                    };
                }
                "json" | "jsonc" => {
                    return EntryIcon {
                        glyph: "  \u{e60b} ",
                        color: theme.syntax_type,
                    };
                }
                "yaml" | "yml" => {
                    return EntryIcon {
                        glyph: "  \u{e6a8} ",
                        color: theme.syntax_keyword,
                    };
                }
                "toml" => {
                    return EntryIcon {
                        glyph: "  \u{e6b2} ",
                        color: theme.syntax_number,
                    };
                }
                "md" | "markdown" => {
                    return EntryIcon {
                        glyph: "  \u{e73e} ",
                        color: theme.syntax_function,
                    };
                }
                "sh" | "bash" | "zsh" | "fish" => {
                    return EntryIcon {
                        glyph: "  \u{f489} ",
                        color: theme.syntax_string,
                    };
                }
                "html" | "htm" => {
                    return EntryIcon {
                        glyph: "  \u{e736} ",
                        color: theme.syntax_number,
                    };
                }
                "css" | "scss" | "sass" => {
                    return EntryIcon {
                        glyph: "  \u{e749} ",
                        color: theme.syntax_function,
                    };
                }
                "sql" => {
                    return EntryIcon {
                        glyph: "  \u{e706} ",
                        color: theme.syntax_type,
                    };
                }
                "c" | "h" => {
                    return EntryIcon {
                        glyph: "  \u{e61e} ",
                        color: theme.syntax_function,
                    };
                }
                "cpp" | "cc" | "cxx" | "hpp" => {
                    return EntryIcon {
                        glyph: "  \u{e61d} ",
                        color: theme.syntax_function,
                    };
                }
                "java" => {
                    return EntryIcon {
                        glyph: "  \u{e738} ",
                        color: theme.insert_accent,
                    };
                }
                "rb" => {
                    return EntryIcon {
                        glyph: "  \u{e791} ",
                        color: theme.insert_accent,
                    };
                }
                "lua" => {
                    return EntryIcon {
                        glyph: "  \u{e620} ",
                        color: theme.syntax_function,
                    };
                }
                "zig" => {
                    return EntryIcon {
                        glyph: "  \u{e6a9} ",
                        color: theme.syntax_type,
                    };
                }
                "lock" => {
                    return EntryIcon {
                        glyph: "  \u{f023} ",
                        color: theme.gutter_fg,
                    };
                }
                "log" | "txt" => {
                    return EntryIcon {
                        glyph: "  \u{f15c} ",
                        color: theme.gutter_fg,
                    };
                }
                "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "ico" => {
                    return EntryIcon {
                        glyph: "  \u{f1c5} ",
                        color: theme.syntax_keyword,
                    };
                }
                "zip" | "tar" | "gz" | "bz2" | "xz" | "zst" => {
                    return EntryIcon {
                        glyph: "  \u{f1c6} ",
                        color: theme.syntax_constant,
                    };
                }
                _ => {}
            }
        }
    }

    EntryIcon {
        glyph: "  \u{f15b} ",
        color: theme.syntax_punctuation,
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
