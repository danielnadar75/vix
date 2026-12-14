use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub leader: char,
    pub relative_number: bool,
    pub syntax: bool,
    pub log_path: Option<PathBuf>,
    pub wrap: bool,
    pub theme: String,
    pub icons: String,
}

pub const VALID_ICON_STYLES: &[&str] = &["nerd", "ascii"];

pub fn is_valid_icon_style(s: &str) -> bool {
    let s = s.trim();
    VALID_ICON_STYLES
        .iter()
        .any(|style| style.eq_ignore_ascii_case(s))
}

pub const VALID_THEMES: &[&str] = &[
    "default",
    "catppuccin-mocha",
    "catppuccin-latte",
    "tokyo-night",
    "gruvbox",
];

pub fn is_valid_theme(name: &str) -> bool {
    let name = name.trim();
    VALID_THEMES.iter().any(|t| t.eq_ignore_ascii_case(name))
}

impl Default for Config {
    fn default() -> Self {
        Self {
            leader: ' ',
            relative_number: false,
            syntax: true,
            log_path: None,
            wrap: true,
            theme: "default".to_string(),
            icons: "nerd".to_string(),
        }
    }
}

#[derive(serde::Deserialize)]
struct RawConfig {
    leader: Option<String>,
    relative_number: Option<bool>,
    syntax: Option<bool>,
    log_path: Option<String>,
    wrap: Option<bool>,
    theme: Option<String>,
    icons: Option<String>,
}

#[derive(Debug)]
pub enum ConfigError {
    Io(std::io::Error),
    Parse(String),
    InvalidLeader(String),
    InvalidTheme(String),
    InvalidIconStyle(String),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Io(err) => write!(f, "config I/O error: {err}"),
            ConfigError::Parse(msg) => write!(f, "config parse error: {msg}"),
            ConfigError::InvalidLeader(leader) => write!(f, "invalid leader key: {leader}"),
            ConfigError::InvalidIconStyle(style) => {
                write!(f, "invalid icon style '{style}' (available: nerd, ascii)")
            }
            ConfigError::InvalidTheme(theme) => write!(
                f,
                "invalid theme '{theme}' (available: default, catppuccin-mocha, catppuccin-latte, tokyo-night, gruvbox)"
            ),
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ConfigError::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for ConfigError {
    fn from(err: std::io::Error) -> Self {
        ConfigError::Io(err)
    }
}

impl Config {
    /// Parse configuration from a TOML string.
    ///
    /// Accepts a single character (e.g. `leader = ","`), named space (case-insensitive `"<space>"`),
    /// or empty input which defaults to `' '`.
    pub fn parse_toml(input: &str) -> Result<Self, ConfigError> {
        let raw: RawConfig =
            toml::from_str(input).map_err(|e| ConfigError::Parse(e.to_string()))?;

        let leader = match raw.leader {
            None => ' ',
            Some(s) => {
                if s.eq_ignore_ascii_case("<space>") {
                    ' '
                } else {
                    let mut chars = s.chars();
                    match (chars.next(), chars.next()) {
                        (Some(c), None) => c,
                        _ => return Err(ConfigError::InvalidLeader(s)),
                    }
                }
            }
        };

        let relative_number = raw.relative_number.unwrap_or(false);
        let syntax = raw.syntax.unwrap_or(true);
        let wrap = raw.wrap.unwrap_or(true);
        let theme = raw.theme.unwrap_or_else(|| "default".to_string());

        let theme_normalized = theme.trim().to_lowercase();
        if !is_valid_theme(&theme_normalized) {
            return Err(ConfigError::InvalidTheme(theme));
        }

        let icons = raw.icons.unwrap_or_else(|| "nerd".to_string());
        let icons_normalized = icons.trim().to_lowercase();
        if !is_valid_icon_style(&icons_normalized) {
            return Err(ConfigError::InvalidIconStyle(icons));
        }

        let log_path = raw.log_path.and_then(|s| {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                Some(crate::buffer::expand_tilde(Path::new(t)))
            }
        });

        Ok(Config {
            leader,
            relative_number,
            syntax,
            log_path,
            wrap,
            theme: theme_normalized,
            icons: icons_normalized,
        })
    }

    /// Load configuration from a specified file path.
    ///
    /// Returns `Ok(None)` if the file does not exist, `Ok(Some(config))` on successful read & parse,
    /// or `Err(ConfigError)` if reading fails (other than `NotFound`) or parsing fails.
    pub fn load_from_path(path: &Path) -> Result<Option<Self>, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(content) => Ok(Some(Self::parse_toml(&content)?)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(ConfigError::Io(err)),
        }
    }

    /// Load configuration from `$HOME/.vixrc`.
    ///
    /// Returns `Ok(Config::default())` if `$HOME` is unset or if `$HOME/.vixrc` does not exist.
    pub fn load_default() -> Result<Self, ConfigError> {
        let Some(home) = std::env::var_os("HOME") else {
            return Ok(Self::default());
        };

        let path = PathBuf::from(home).join(".vixrc");
        match Self::load_from_path(&path)? {
            Some(cfg) => Ok(cfg),
            None => Ok(Self::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_config_wrap_and_theme() {
        let cfg = Config::default();
        assert!(cfg.wrap);
        assert_eq!(cfg.theme, "default");

        let cfg_parsed = Config::parse_toml(
            r#"wrap = false
theme = " catppuccin-mocha ""#,
        )
        .unwrap();
        assert!(!cfg_parsed.wrap);
        assert_eq!(cfg_parsed.theme, "catppuccin-mocha");

        let cfg_parsed2 = Config::parse_toml(r#"theme = "TOKYO-NIGHT""#).unwrap();
        assert_eq!(cfg_parsed2.theme, "tokyo-night");

        let err = Config::parse_toml(r#"theme = "invalid-theme""#).unwrap_err();
        assert!(matches!(err, ConfigError::InvalidTheme(_)));
    }

    #[test]
    fn test_config_syntax_and_log_path() {
        let cfg = Config::default();
        assert!(cfg.syntax);
        assert_eq!(cfg.log_path, None);

        let cfg_parsed = Config::parse_toml(
            r#"syntax = false
log_path = " ~/.vix.log ""#,
        )
        .unwrap();
        assert!(!cfg_parsed.syntax);
        assert_eq!(
            cfg_parsed.log_path,
            Some(crate::buffer::expand_tilde(std::path::Path::new(
                "~/.vix.log"
            )))
        );

        let cfg_parsed2 = Config::parse_toml(r#"log_path = " ""#).unwrap();
        assert_eq!(cfg_parsed2.log_path, None);
    }

    #[test]
    fn test_config_icons() {
        let cfg = Config::default();
        assert_eq!(cfg.icons, "nerd");

        let cfg_parsed = Config::parse_toml(r#"icons = "ascii""#).unwrap();
        assert_eq!(cfg_parsed.icons, "ascii");

        let cfg_parsed2 = Config::parse_toml(r#"icons = "NERD""#).unwrap();
        assert_eq!(cfg_parsed2.icons, "nerd");

        let err = Config::parse_toml(r#"icons = "invalid-icon""#).unwrap_err();
        assert!(matches!(err, ConfigError::InvalidIconStyle(_)));
    }

    use super::*;

    #[test]
    fn default_leader_is_space() {
        assert_eq!(Config::default().leader, ' ');
    }

    #[test]
    fn parse_toml_accepts_single_char_and_named_space() {
        assert_eq!(Config::parse_toml(r#"leader = ",""#).unwrap().leader, ',');
        assert_eq!(Config::parse_toml(r#"leader = " ""#).unwrap().leader, ' ');
        assert_eq!(
            Config::parse_toml(r#"leader = "<Space>""#).unwrap().leader,
            ' '
        );
        assert_eq!(
            Config::parse_toml(r#"leader = "<space>""#).unwrap().leader,
            ' '
        );
        assert_eq!(Config::parse_toml("").unwrap().leader, ' ');
    }

    #[test]
    fn parse_toml_rejects_empty_multi_char_and_malformed_toml() {
        assert!(matches!(
            Config::parse_toml(r#"leader = """#),
            Err(ConfigError::InvalidLeader(_))
        ));
        assert!(matches!(
            Config::parse_toml(r#"leader = "ab""#),
            Err(ConfigError::InvalidLeader(_))
        ));
        assert!(matches!(
            Config::parse_toml("leader = [1, 2]"),
            Err(ConfigError::Parse(_))
        ));
    }

    #[test]
    fn parse_toml_accepts_relative_number() {
        let config = Config::parse_toml(r#"relative_number = true"#).unwrap();
        assert!(config.relative_number);
        assert_eq!(config.leader, ' ');

        let config2 = Config::parse_toml(r#"relative_number = false"#).unwrap();
        assert!(!config2.relative_number);

        let config3 = Config::parse_toml(
            r#"leader = ","
relative_number = true"#,
        )
        .unwrap();
        assert!(config3.relative_number);
        assert_eq!(config3.leader, ',');
    }

    #[test]
    fn load_from_path_returns_none_when_missing_and_some_when_present() {
        let missing_path = std::env::temp_dir().join("nonexistent-vix-config-file.toml");
        let missing = missing_path.as_path();
        assert_eq!(Config::load_from_path(missing).unwrap(), None);

        let temp_dir = std::env::temp_dir();
        let config_path = temp_dir.join(format!("vix_test_config_{}.toml", std::process::id()));
        std::fs::write(&config_path, r#"leader = ";""#).unwrap();

        let loaded = Config::load_from_path(&config_path).unwrap();
        let _ = std::fs::remove_file(&config_path);

        assert_eq!(
            loaded,
            Some(Config {
                leader: ';',
                relative_number: false,
                syntax: true,
                log_path: None,
                wrap: true,
                theme: "default".to_string(),
                icons: "nerd".to_string(),
            })
        );
    }

    #[test]
    fn load_from_path_propagates_parse_error() {
        let temp_dir = std::env::temp_dir();
        let config_path = temp_dir.join(format!(
            "vix_test_invalid_config_{}.toml",
            std::process::id()
        ));
        std::fs::write(&config_path, r#"leader = "invalid""#).unwrap();

        let result = Config::load_from_path(&config_path);
        let _ = std::fs::remove_file(&config_path);

        assert!(matches!(result, Err(ConfigError::InvalidLeader(_))));
    }

    #[test]
    fn load_default_loads_without_error() {
        // The host machine might have a real ~/.vixrc, so we can't strictly assert
        // it equals Config::default(). We just ensure it loads successfully.
        let config = Config::load_default();
        assert!(config.is_ok());
    }

    #[test]
    fn config_error_display_and_source() {
        let err_io = ConfigError::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "denied",
        ));
        assert!(err_io.to_string().contains("denied"));
        use std::error::Error;
        assert!(err_io.source().is_some());

        let err_parse = ConfigError::Parse("bad toml".to_string());
        assert_eq!(err_parse.to_string(), "config parse error: bad toml");
        assert!(err_parse.source().is_none());

        let err_leader = ConfigError::InvalidLeader("xyz".to_string());
        assert_eq!(err_leader.to_string(), "invalid leader key: xyz");
        assert!(err_leader.source().is_none());
    }
}
