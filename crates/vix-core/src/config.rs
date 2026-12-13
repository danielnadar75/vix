use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub leader: char,
    pub relative_number: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            leader: ' ',
            relative_number: false,
        }
    }
}

#[derive(serde::Deserialize)]
struct RawConfig {
    leader: Option<String>,
    relative_number: Option<bool>,
}

#[derive(Debug)]
pub enum ConfigError {
    Io(std::io::Error),
    Parse(String),
    InvalidLeader(String),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Io(err) => write!(f, "config I/O error: {err}"),
            ConfigError::Parse(msg) => write!(f, "config parse error: {msg}"),
            ConfigError::InvalidLeader(leader) => write!(f, "invalid leader key: {leader}"),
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

        Ok(Config {
            leader,
            relative_number,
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
                relative_number: false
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
