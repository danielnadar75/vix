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
    pub tabline: bool,
    pub clipboard: String,
}

pub const VALID_CLIPBOARD_MODES: &[&str] = &["", "unnamed", "unnamedplus"];

pub fn is_valid_clipboard(mode: &str) -> bool {
    let mode = mode.trim();
    VALID_CLIPBOARD_MODES
        .iter()
        .any(|m| m.eq_ignore_ascii_case(mode))
}

pub fn is_clipboard_sync_enabled(mode: &str) -> bool {
    mode.eq_ignore_ascii_case("unnamed") || mode.eq_ignore_ascii_case("unnamedplus")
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
            tabline: false,
            clipboard: String::new(),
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
    tabline: Option<bool>,
    clipboard: Option<String>,
}

#[derive(Debug)]
pub enum ConfigError {
    Io(std::io::Error),
    Parse(String),
    InvalidLeader(String),
    InvalidTheme(String),
    InvalidIconStyle(String),
    InvalidClipboard(String),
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
            ConfigError::InvalidClipboard(mode) => write!(
                f,
                "invalid clipboard '{mode}' (available: \"\", \"unnamed\", \"unnamedplus\")"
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

fn escape_toml_string(value: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            _ => out.push(c),
        }
    }
    out
}

fn is_toml_key_assignment(line: &str, key: &str) -> bool {
    let trimmed = line.trim_start();
    if let Some(rest) = trimmed.strip_prefix(key) {
        let rest = rest.trim_start_matches([' ', '\t']);
        rest.starts_with('=')
    } else {
        false
    }
}

/// Insert or replace a top-level TOML string key assignment while preserving comments,
/// blank lines, and all other keys.
pub fn upsert_toml_string_key(content: &str, key: &str, value: &str) -> String {
    let escaped = escape_toml_string(value);
    let assignment = format!("{key} = \"{escaped}\"");
    let mut out = String::with_capacity(content.len() + assignment.len() + 2);
    let mut replaced = false;

    for raw_line in content.split_inclusive('\n') {
        let (line, ending) = if let Some(stripped) = raw_line.strip_suffix("\r\n") {
            (stripped, "\r\n")
        } else if let Some(stripped) = raw_line.strip_suffix('\n') {
            (stripped, "\n")
        } else {
            (raw_line, "")
        };

        if !replaced && is_toml_key_assignment(line, key) {
            out.push_str(&assignment);
            out.push_str(ending);
            replaced = true;
        } else {
            out.push_str(raw_line);
        }
    }

    if !replaced {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&assignment);
        out.push('\n');
    }

    out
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
        let tabline = raw.tabline.unwrap_or(false);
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

        let clipboard = raw.clipboard.unwrap_or_default();
        let clipboard_normalized = clipboard.trim().to_lowercase();
        if !is_valid_clipboard(&clipboard_normalized) {
            return Err(ConfigError::InvalidClipboard(clipboard));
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
            tabline,
            clipboard: clipboard_normalized,
        })
    }

    pub fn clipboard_sync_enabled(&self) -> bool {
        matches!(self.clipboard.as_str(), "unnamed" | "unnamedplus")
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

    /// Return the default configuration file path (`$HOME/.vixrc`), if `$HOME` is set.
    pub fn default_config_path() -> Option<PathBuf> {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".vixrc"))
    }

    /// Upsert a string key in the TOML config file at `path`, preserving comments and other keys.
    ///
    /// Treats a missing file as empty and writes atomically via a temporary file in the parent
    /// directory with rename (falling back to direct write if rename fails).
    pub fn save_key_to_path(path: &Path, key: &str, value: &str) -> Result<(), ConfigError> {
        let existing = match std::fs::read_to_string(path) {
            Ok(content) => content,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(err) => return Err(ConfigError::Io(err)),
        };

        let updated = upsert_toml_string_key(&existing, key, value);

        let target_dir = path.parent().unwrap_or(Path::new(""));
        let target_dir = if target_dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            std::fs::create_dir_all(target_dir)?;
            target_dir
        };

        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let tmp_path = target_dir.join(format!(".vixrc-tmp-{}-{}", std::process::id(), id));

        let atomic_res =
            std::fs::write(&tmp_path, &updated).and_then(|_| std::fs::rename(&tmp_path, path));

        if atomic_res.is_err() {
            let _ = std::fs::remove_file(&tmp_path);
            std::fs::write(path, &updated)?;
        }

        Ok(())
    }

    /// Load configuration from `$HOME/.vixrc`.
    ///
    /// Returns `Ok(Config::default())` if `$HOME` is unset or if `$HOME/.vixrc` does not exist.
    pub fn load_default() -> Result<Self, ConfigError> {
        let Some(path) = Self::default_config_path() else {
            return Ok(Self::default());
        };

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

    #[test]
    fn test_config_tabline() {
        let cfg = Config::default();
        assert!(!cfg.tabline);

        let cfg_empty = Config::parse_toml("").unwrap();
        assert!(!cfg_empty.tabline);

        let cfg_true = Config::parse_toml("tabline = true").unwrap();
        assert!(cfg_true.tabline);

        let cfg_false = Config::parse_toml("tabline = false").unwrap();
        assert!(!cfg_false.tabline);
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
                tabline: false,
                clipboard: String::new(),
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

    #[test]
    fn upsert_toml_string_key_replaces_existing_preserving_comments_and_blanks() {
        let input = "\
# vix configuration
leader = \",\"

# theme = \"old-commented\"
theme_variant = \"dark\"
theme = \"default\" # inline comment

wrap = false
";
        let updated = upsert_toml_string_key(input, "theme", "tokyo-night");
        let expected = "\
# vix configuration
leader = \",\"

# theme = \"old-commented\"
theme_variant = \"dark\"
theme = \"tokyo-night\"

wrap = false
";
        assert_eq!(updated, expected);
    }

    #[test]
    fn upsert_toml_string_key_appends_when_missing() {
        let input = "# comment\nwrap = false\n";
        let updated = upsert_toml_string_key(input, "theme", "gruvbox");
        assert_eq!(updated, "# comment\nwrap = false\ntheme = \"gruvbox\"\n");
    }

    #[test]
    fn upsert_toml_string_key_empty_file() {
        let updated = upsert_toml_string_key("", "theme", "catppuccin-mocha");
        assert_eq!(updated, "theme = \"catppuccin-mocha\"\n");

        let escaped = upsert_toml_string_key("", "log_path", "a\\b\"c\x1b");
        assert_eq!(escaped, "log_path = \"a\\\\b\\\"c\\u001b\"\n");
    }

    #[test]
    fn upsert_toml_string_key_crlf_and_no_trailing_newline() {
        // Existing key with CRLF endings preserves CRLF
        let crlf_existing = "wrap = false\r\ntheme = \"default\"\r\nleader = \",\"\r\n";
        assert_eq!(
            upsert_toml_string_key(crlf_existing, "theme", "gruvbox"),
            "wrap = false\r\ntheme = \"gruvbox\"\r\nleader = \",\"\r\n"
        );

        // Missing key without trailing newline adds leading newline before appending
        let no_trailing = "wrap = false";
        assert_eq!(
            upsert_toml_string_key(no_trailing, "theme", "catppuccin-latte"),
            "wrap = false\ntheme = \"catppuccin-latte\"\n"
        );

        // Existing key without trailing newline
        let existing_no_trailing = "wrap = false\ntheme = \"default\"";
        assert_eq!(
            upsert_toml_string_key(existing_no_trailing, "theme", "tokyo-night"),
            "wrap = false\ntheme = \"tokyo-night\""
        );
    }

    #[test]
    fn save_key_to_path_creates_and_updates_in_temp_dir() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "vix_test_save_key_{}_{}",
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join(".vixrc");

        // Creating new file when missing
        Config::save_key_to_path(&cfg_path, "theme", "tokyo-night").unwrap();
        let loaded = Config::load_from_path(&cfg_path).unwrap().unwrap();
        assert_eq!(loaded.theme, "tokyo-night");

        // Updating existing file preserves comments and other settings
        std::fs::write(
            &cfg_path,
            "# my config\nleader = \",\"\nwrap = false\ntheme = \"tokyo-night\"\n",
        )
        .unwrap();
        Config::save_key_to_path(&cfg_path, "theme", "gruvbox").unwrap();
        let raw = std::fs::read_to_string(&cfg_path).unwrap();
        assert_eq!(
            raw,
            "# my config\nleader = \",\"\nwrap = false\ntheme = \"gruvbox\"\n"
        );
        let reloaded = Config::load_from_path(&cfg_path).unwrap().unwrap();
        assert_eq!(reloaded.theme, "gruvbox");
        assert_eq!(reloaded.leader, ',');
        assert!(!reloaded.wrap);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_config_clipboard() {
        let cfg = Config::default();
        assert_eq!(cfg.clipboard, "");
        assert!(!cfg.clipboard_sync_enabled());

        let cfg_empty = Config::parse_toml("").unwrap();
        assert_eq!(cfg_empty.clipboard, "");
        assert!(!cfg_empty.clipboard_sync_enabled());

        let cfg_explicit_empty = Config::parse_toml(r#"clipboard = """#).unwrap();
        assert_eq!(cfg_explicit_empty.clipboard, "");
        assert!(!cfg_explicit_empty.clipboard_sync_enabled());

        let cfg_plus = Config::parse_toml(r#"clipboard = "unnamedplus""#).unwrap();
        assert_eq!(cfg_plus.clipboard, "unnamedplus");
        assert!(cfg_plus.clipboard_sync_enabled());

        let cfg_unnamed = Config::parse_toml(r#"clipboard = " UNNAMED ""#).unwrap();
        assert_eq!(cfg_unnamed.clipboard, "unnamed");
        assert!(cfg_unnamed.clipboard_sync_enabled());

        let cfg_upper = Config::parse_toml(r#"clipboard = "UnnamedPlus""#).unwrap();
        assert_eq!(cfg_upper.clipboard, "unnamedplus");
        assert!(cfg_upper.clipboard_sync_enabled());

        let err = Config::parse_toml(r#"clipboard = "invalid""#).unwrap_err();
        assert!(matches!(err, ConfigError::InvalidClipboard(_)));
        assert!(err.to_string().contains("invalid clipboard"));
    }
}
