//! Configuration is one flat `key = value` file.
//!
//! There is deliberately no include mechanism, no environment override ladder
//! and no layered defaults: one file, parsed once, validated eagerly.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

/// Default configuration path.
pub const DEFAULT_PATH: &str = "/etc/r3panel/r3panel.conf";

/// Runtime configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Directory holding the panel database and certificates.
    pub state_dir: PathBuf,
    /// Parent directory of all tenant file trees.
    pub tenant_root: PathBuf,
    /// Directory holding runtime sockets and pid files.
    pub run_dir: PathBuf,
    /// nginx map include written by the panel. Data only, never directives.
    pub nginx_map: PathBuf,
    /// First tenant id; the id is also the Unix uid.
    pub id_base: i64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            state_dir: PathBuf::from("/var/lib/r3panel"),
            tenant_root: PathBuf::from("/srv/r3panel"),
            run_dir: PathBuf::from("/run/r3panel"),
            nginx_map: PathBuf::from("/etc/nginx/r3panel/tenants.map"),
            id_base: 30_000,
        }
    }
}

/// Configuration error.
#[derive(Debug)]
pub enum ConfigError {
    /// The file could not be read.
    Io(std::io::Error),
    /// A line was not `key = value`.
    Syntax {
        /// One-based line number.
        line: usize,
        /// Human readable reason.
        message: String,
    },
    /// An unknown key was present. Unknown keys are errors, not warnings.
    UnknownKey(String),
    /// A path value was empty or relative.
    RelativePath(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "config: {e}"),
            Self::Syntax { line, message } => write!(f, "config line {line}: {message}"),
            Self::UnknownKey(key) => write!(f, "config: unknown key `{key}`"),
            Self::RelativePath(key) => write!(f, "config: `{key}` must be an absolute path"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    /// Read and validate a configuration file.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = fs::read_to_string(path).map_err(ConfigError::Io)?;
        Self::parse(&text)
    }

    /// Parse configuration text.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let mut config = Self::default();
        for (index, raw) in text.lines().enumerate() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let (key, value) = line.split_once('=').ok_or_else(|| ConfigError::Syntax {
                line: index + 1,
                message: "expected `key = value`".to_string(),
            })?;
            let key = key.trim();
            let value = value.trim();
            match key {
                "state_dir" => config.state_dir = absolute(key, value)?,
                "tenant_root" => config.tenant_root = absolute(key, value)?,
                "run_dir" => config.run_dir = absolute(key, value)?,
                "nginx_map" => config.nginx_map = absolute(key, value)?,
                "id_base" => {
                    config.id_base = value.parse().map_err(|_| ConfigError::Syntax {
                        line: index + 1,
                        message: "id_base must be an integer".to_string(),
                    })?;
                }
                other => return Err(ConfigError::UnknownKey(other.to_string())),
            }
        }
        Ok(config)
    }
}

fn absolute(key: &str, value: &str) -> Result<PathBuf, ConfigError> {
    if value.is_empty() || !Path::new(value).is_absolute() {
        return Err(ConfigError::RelativePath(key.to_string()));
    }
    Ok(PathBuf::from(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_absolute() {
        let config = Config::default();
        assert!(config.state_dir.is_absolute());
        assert!(config.tenant_root.is_absolute());
    }

    #[test]
    fn comments_and_blank_lines_are_ignored() {
        let config = Config::parse("\n# comment\nid_base = 40000\n").unwrap();
        assert_eq!(config.id_base, 40_000);
    }

    #[test]
    fn unknown_keys_fail_closed() {
        let error = Config::parse("mystery = 1\n").unwrap_err();
        assert!(matches!(error, ConfigError::UnknownKey(_)));
    }

    #[test]
    fn relative_paths_are_rejected() {
        let error = Config::parse("state_dir = var/lib\n").unwrap_err();
        assert!(matches!(error, ConfigError::RelativePath(_)));
    }

    #[test]
    fn malformed_lines_are_rejected() {
        let error = Config::parse("state_dir\n").unwrap_err();
        assert!(matches!(error, ConfigError::Syntax { line: 1, .. }));
    }
}
