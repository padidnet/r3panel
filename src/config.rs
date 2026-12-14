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
    /// php-fpm pool directory; `{version}` is replaced.
    pub php_pool_dir: String,
    /// Optional locked PHP `extension_dir`; empty leaves the host default.
    pub php_extension_dir: String,
    /// php-fpm binary; `{version}` is replaced.
    pub php_fpm_bin: String,
    /// PHP CLI binary; `{version}` is replaced.
    pub php_cli_bin: String,
    /// php-fpm service; `{version}` is replaced.
    pub php_fpm_service: String,
    /// nginx binary used for configuration tests.
    pub nginx_bin: String,
    /// nginx service used for reloads.
    pub nginx_service: String,
    /// MariaDB client binary used for provisioning.
    pub mysql_bin: String,
    /// Database charset.
    pub db_charset: String,
    /// Database collation.
    pub db_collation: String,
    /// Days a deleted tenant is retained before purge.
    pub retention_days: i64,
    /// Quota backend: `auto`, `xfs`, `ext4` or `none`.
    pub quota_backend: String,
    /// Root-only database of DNS-verified hostnames.
    pub verified_db: PathBuf,
    /// DNS TXT lookup binary (`dig` by default).
    pub dns_txt_bin: String,
    /// Minimum seconds between verification attempts for one host.
    pub domain_verify_interval: i64,
    /// Days between re-validation of an already verified host.
    pub domain_reverify_days: i64,
    /// Grace hours before a failed re-validation removes the host.
    pub domain_reverify_grace_hours: i64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            state_dir: PathBuf::from("/var/lib/r3panel"),
            tenant_root: PathBuf::from("/srv/r3panel"),
            run_dir: PathBuf::from("/run/r3panel"),
            nginx_map: PathBuf::from("/etc/nginx/r3panel/generated/tenants.map"),
            id_base: 30_000,
            php_pool_dir: "/etc/php/{version}/fpm/pool.d".to_string(),
            php_extension_dir: String::new(),
            php_fpm_bin: "php-fpm{version}".to_string(),
            php_cli_bin: "/usr/bin/php{version}".to_string(),
            php_fpm_service: "php{version}-fpm".to_string(),
            nginx_bin: "nginx".to_string(),
            nginx_service: "nginx".to_string(),
            mysql_bin: "mysql".to_string(),
            db_charset: "utf8mb4".to_string(),
            db_collation: "utf8mb4_unicode_ci".to_string(),
            retention_days: 7,
            quota_backend: "auto".to_string(),
            verified_db: PathBuf::from("/var/lib/r3panel-verified/verified.db"),
            dns_txt_bin: "dig".to_string(),
            domain_verify_interval: 300,
            domain_reverify_days: 30,
            domain_reverify_grace_hours: 24,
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
    /// Queue directory used by the panel and the helper.
    pub fn queue_dir(&self) -> PathBuf {
        crate::queue::dir(&self.run_dir)
    }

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
                "php_pool_dir" => {
                    config.php_pool_dir = absolute(key, value)?.to_string_lossy().into_owned()
                }
                "php_extension_dir" => {
                    config.php_extension_dir = if value.is_empty() {
                        String::new()
                    } else {
                        absolute(key, value)?.to_string_lossy().into_owned()
                    };
                }
                "php_fpm_bin" => config.php_fpm_bin = word(key, value)?,
                "php_cli_bin" => {
                    config.php_cli_bin = absolute(key, value)?.to_string_lossy().into_owned()
                }
                "php_fpm_service" => config.php_fpm_service = word(key, value)?,
                "nginx_bin" => config.nginx_bin = word(key, value)?,
                "nginx_service" => config.nginx_service = word(key, value)?,
                "mysql_bin" => config.mysql_bin = word(key, value)?,
                "db_charset" => config.db_charset = identifier(key, value)?,
                "db_collation" => config.db_collation = identifier(key, value)?,
                "retention_days" => {
                    config.retention_days = value.parse().map_err(|_| ConfigError::Syntax {
                        line: index + 1,
                        message: "retention_days must be an integer".to_string(),
                    })?;
                    if !(1..=3650).contains(&config.retention_days) {
                        return Err(ConfigError::Syntax {
                            line: index + 1,
                            message: "retention_days must be between 1 and 3650".to_string(),
                        });
                    }
                }
                "verified_db" => config.verified_db = absolute(key, value)?,
                "dns_txt_bin" => config.dns_txt_bin = word(key, value)?,
                "domain_verify_interval" => {
                    config.domain_verify_interval =
                        value.parse().map_err(|_| ConfigError::Syntax {
                            line: index + 1,
                            message: "domain_verify_interval must be an integer".to_string(),
                        })?;
                    if !(0..=86_400).contains(&config.domain_verify_interval) {
                        return Err(ConfigError::Syntax {
                            line: index + 1,
                            message: "domain_verify_interval must be between 0 and 86400"
                                .to_string(),
                        });
                    }
                }
                "domain_reverify_days" => {
                    config.domain_reverify_days =
                        value.parse().map_err(|_| ConfigError::Syntax {
                            line: index + 1,
                            message: "domain_reverify_days must be an integer".to_string(),
                        })?;
                    if !(0..=365).contains(&config.domain_reverify_days) {
                        return Err(ConfigError::Syntax {
                            line: index + 1,
                            message: "domain_reverify_days must be between 0 and 365".to_string(),
                        });
                    }
                }
                "domain_reverify_grace_hours" => {
                    config.domain_reverify_grace_hours =
                        value.parse().map_err(|_| ConfigError::Syntax {
                            line: index + 1,
                            message: "domain_reverify_grace_hours must be an integer".to_string(),
                        })?;
                    if !(0..=168).contains(&config.domain_reverify_grace_hours) {
                        return Err(ConfigError::Syntax {
                            line: index + 1,
                            message: "domain_reverify_grace_hours must be between 0 and 168"
                                .to_string(),
                        });
                    }
                }
                "quota_backend" => {
                    config.quota_backend = word(key, value)?;
                    if !["auto", "xfs", "ext4", "none"].contains(&config.quota_backend.as_str()) {
                        return Err(ConfigError::Syntax {
                            line: index + 1,
                            message: "quota_backend must be auto, xfs, ext4 or none".to_string(),
                        });
                    }
                }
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

fn word(key: &str, value: &str) -> Result<String, ConfigError> {
    if value.is_empty() || value.chars().any(char::is_whitespace) {
        return Err(ConfigError::Syntax {
            line: 0,
            message: format!("`{key}` must be a single word"),
        });
    }
    Ok(value.to_string())
}

fn identifier(key: &str, value: &str) -> Result<String, ConfigError> {
    if value.is_empty() || !value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(ConfigError::Syntax {
            line: 0,
            message: format!("`{key}` must be an identifier"),
        });
    }
    Ok(value.to_string())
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
    fn revalidation_keys_are_bounded() {
        let config =
            Config::parse("domain_reverify_days = 7\ndomain_reverify_grace_hours = 12\n").unwrap();
        assert_eq!(config.domain_reverify_days, 7);
        assert_eq!(config.domain_reverify_grace_hours, 12);
        assert!(Config::parse("domain_reverify_days = 366\n").is_err());
        assert!(Config::parse("domain_reverify_grace_hours = 169\n").is_err());
    }

    #[test]
    fn php_extension_dir_is_optional_and_absolute() {
        assert_eq!(
            Config::parse("php_extension_dir =\n")
                .unwrap()
                .php_extension_dir,
            ""
        );
        assert_eq!(
            Config::parse("php_extension_dir = /usr/lib/php/20220829\n")
                .unwrap()
                .php_extension_dir,
            "/usr/lib/php/20220829"
        );
        assert!(Config::parse("php_extension_dir = /usr/lib/php/relative\n").is_ok());
        assert!(Config::parse("php_extension_dir = relative\n").is_err());
    }

    #[test]
    fn malformed_lines_are_rejected() {
        let error = Config::parse("state_dir\n").unwrap_err();
        assert!(matches!(error, ConfigError::Syntax { line: 1, .. }));
    }
}
