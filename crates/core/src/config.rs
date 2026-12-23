//! Runtime configuration for the AISO core service.

use std::path::PathBuf;

use serde::Deserialize;

/// Smallest accepted sampling interval, in seconds.
///
/// The observer is meant to stay lightweight; sub-second polling of the whole
/// system would violate the overhead targets in the design document.
pub const MIN_SAMPLING_INTERVAL_SECS: u64 = 1;

/// Default sampling interval, in seconds (see the performance requirements).
pub const DEFAULT_SAMPLING_INTERVAL_SECS: u64 = 5;

/// Per-user directory for AISO data (database, logs, exports).
///
/// Uses `%LOCALAPPDATA%\AISO` on Windows and the system temp directory when no
/// local data directory is available.
pub fn default_data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("AISO")
}

/// Default SQLite database location shared by the service and the UI.
pub fn default_db_path() -> PathBuf {
    default_data_dir().join("aiso.db")
}

/// Runtime configuration for the AISO core service.
///
/// Unknown keys are rejected on purpose: a typo in a safety-relevant setting
/// must fail loudly instead of silently falling back to a default.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    /// How often the system observer samples metrics.
    pub sampling_interval_secs: u64,
    /// How long telemetry and memory records are retained.
    pub retention_days: u32,
    /// Location of the local SQLite database.
    pub db_path: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            sampling_interval_secs: DEFAULT_SAMPLING_INTERVAL_SECS,
            retention_days: 30,
            db_path: default_db_path(),
        }
    }
}

/// Errors produced while loading or validating [`Config`].
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The TOML document could not be parsed.
    #[error("failed to parse configuration: {0}")]
    Parse(#[from] toml::de::Error),
    /// The sampling interval is zero or below the supported minimum.
    #[error("sampling_interval_secs must be >= {MIN_SAMPLING_INTERVAL_SECS}, got {0}")]
    SamplingIntervalTooSmall(u64),
    /// Retention must keep at least one day of data.
    #[error("retention_days must be >= 1, got {0}")]
    RetentionTooShort(u32),
    /// The database path must point at a file.
    #[error("db_path must not be empty")]
    EmptyDbPath,
}

impl Config {
    /// Parses and validates a TOML configuration document.
    ///
    /// Missing keys fall back to [`Config::default`].
    pub fn from_toml_str(raw: &str) -> Result<Self, ConfigError> {
        let config: Config = toml::from_str(raw)?;
        config.validate()?;
        Ok(config)
    }

    /// Loads configuration from a TOML file, recovering from missing or broken files.
    ///
    /// - missing file: defaults, no warning
    /// - unreadable or invalid file: defaults plus a warning; the broken file
    ///   is left untouched so the user can inspect it
    pub fn load_or_default(path: impl AsRef<std::path::Path>) -> (Config, Option<String>) {
        let path = path.as_ref();
        match std::fs::read_to_string(path) {
            Ok(raw) => match Config::from_toml_str(&raw) {
                Ok(config) => (config, None),
                Err(err) => (
                    Config::default(),
                    Some(format!(
                        "ignoring invalid configuration at {}: {err}",
                        path.display()
                    )),
                ),
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => (Config::default(), None),
            Err(err) => (
                Config::default(),
                Some(format!(
                    "could not read configuration at {}: {err}",
                    path.display()
                )),
            ),
        }
    }

    /// Checks that the configuration is within supported bounds.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.sampling_interval_secs < MIN_SAMPLING_INTERVAL_SECS {
            return Err(ConfigError::SamplingIntervalTooSmall(
                self.sampling_interval_secs,
            ));
        }
        if self.retention_days == 0 {
            return Err(ConfigError::RetentionTooShort(self.retention_days));
        }
        if self.db_path.as_os_str().is_empty() {
            return Err(ConfigError::EmptyDbPath);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_design_document() {
        let config = Config::default();
        assert_eq!(config.sampling_interval_secs, 5);
        assert_eq!(config.retention_days, 30);
        assert_eq!(config.db_path, default_db_path());
        config.validate().expect("defaults must be valid");
    }

    #[test]
    fn default_db_path_is_under_aiso_data_dir() {
        assert!(default_db_path().starts_with(default_data_dir()));
        assert_eq!(default_db_path().file_name().unwrap(), "aiso.db");
    }

    #[test]
    fn partial_toml_keeps_defaults() {
        let config = Config::from_toml_str("sampling_interval_secs = 10").expect("valid config");
        assert_eq!(config.sampling_interval_secs, 10);
        assert_eq!(config.retention_days, 30);
    }

    #[test]
    fn rejects_zero_interval() {
        let err = Config::from_toml_str("sampling_interval_secs = 0").expect_err("must reject");
        assert!(matches!(err, ConfigError::SamplingIntervalTooSmall(0)));
    }

    #[test]
    fn rejects_zero_retention() {
        let err = Config::from_toml_str("retention_days = 0").expect_err("must reject");
        assert!(matches!(err, ConfigError::RetentionTooShort(0)));
    }

    #[test]
    fn rejects_unknown_keys() {
        let err = Config::from_toml_str("sampling_interval_ms = 500").expect_err("must reject");
        assert!(matches!(err, ConfigError::Parse(_)));
    }

    #[test]
    fn rejects_empty_db_path() {
        let err = Config::from_toml_str("db_path = \"\"").expect_err("must reject");
        assert!(matches!(err, ConfigError::EmptyDbPath));
    }

    #[test]
    fn missing_config_file_uses_defaults_silently() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (config, warning) = Config::load_or_default(dir.path().join("absent.toml"));
        assert_eq!(config, Config::default());
        assert_eq!(warning, None);
    }

    #[test]
    fn valid_config_file_is_loaded() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("aiso.toml");
        std::fs::write(&path, "sampling_interval_secs = 15\nretention_days = 7\n").expect("write");

        let (config, warning) = Config::load_or_default(&path);

        assert_eq!(config.sampling_interval_secs, 15);
        assert_eq!(config.retention_days, 7);
        assert_eq!(warning, None);
    }

    #[test]
    fn corrupt_config_file_recovers_and_is_preserved() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("aiso.toml");
        let broken = "sampling_interval_secs = \"soon\"\n";
        std::fs::write(&path, broken).expect("write");

        let (config, warning) = Config::load_or_default(&path);

        assert_eq!(config, Config::default(), "must fall back to defaults");
        assert!(warning.expect("warning").contains("invalid configuration"));
        assert_eq!(
            std::fs::read_to_string(&path).expect("read"),
            broken,
            "the broken file must not be overwritten"
        );
    }
}
