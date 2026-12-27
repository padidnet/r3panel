//! Hosting package definitions and per-user limit overrides.
//!
//! A package defines default limits (0 means unlimited); a user assigned to
//! the package inherits them, and `user_overrides` records explicit per-user
//! exceptions. Effective quota/inodes/PHP are materialized on the user row so
//! the privileged helper and existing APIs keep one source of truth for the
//! values they consume.

use std::fmt;

use crate::hosting;
use crate::quota;

/// Package name validation error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageError {
    /// Name does not match the lowercase package grammar.
    Name(String),
    /// A numeric limit exceeds the accepted range.
    Limit(&'static str),
    /// Default PHP version is not a valid version string.
    Php(String),
    /// PHP mode is not `shared` or `isolated`.
    PhpMode(String),
    /// Feature flags form an invalid combination.
    Feature(&'static str),
}

impl fmt::Display for PackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(value) => write!(
                f,
                "package name `{value}` must be 2-32 lowercase letters, digits, `_` or `-`"
            ),
            Self::Limit(field) => write!(f, "package limit `{field}` is too large"),
            Self::Php(value) => write!(f, "invalid package PHP version `{value}`"),
            Self::PhpMode(value) => write!(f, "package php_mode `{value}` must be shared or isolated"),
            Self::Feature(message) => write!(f, "invalid package feature combination: {message}"),
        }
    }
}

impl std::error::Error for PackageError {}

/// Maximum accepted count/bandwidth limit.
pub const MAX_LIMIT: u64 = 1_000_000_000;
/// Maximum CPU quota percentage (100 cores).
pub const MAX_CPU_QUOTA_PERCENT: u32 = 10_000;
/// Maximum systemd IO weight.
pub const MAX_IO_WEIGHT: u32 = 10_000;
/// Maximum HTTP rate cap in KiB/s.
pub const MAX_BANDWIDTH_RATE_KBPS: u32 = 1_000_000;

/// A hosting package definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    /// Immutable row id.
    pub id: i64,
    /// Unique lowercase package name.
    pub name: String,
    /// Disk quota in MiB (`0` unlimited).
    pub quota_mb: u64,
    /// Inode quota (`0` unlimited).
    pub quota_inodes: u64,
    /// Monthly bandwidth allowance in MiB (`0` unlimited).
    pub bandwidth_mb: u64,
    /// CPU quota in percent (`0` unlimited; 100 = one core).
    pub cpu_quota_percent: u32,
    /// Per-user slice memory limit in MiB (`0` unlimited).
    pub memory_limit_mb: u64,
    /// Per-user slice IO weight (`0` system default, otherwise 1-10000).
    pub io_weight: u32,
    /// Per-user slice process/task limit (`0` unlimited).
    pub max_processes: u32,
    /// HTTP response rate cap in KiB/s (`0` unlimited).
    pub bandwidth_rate_kbps: u32,
    /// Maximum domains (`0` unlimited).
    pub max_domains: u32,
    /// Maximum databases (`0` unlimited).
    pub max_databases: u32,
    /// Maximum SSH keys (`0` unlimited).
    pub max_ssh_keys: u32,
    /// Maximum cron jobs (`0` unlimited).
    pub max_cron_jobs: u32,
    /// Whether SFTP/SSH key access is enabled.
    pub sftp_enabled: bool,
    /// Whether Dufs/WebDAV file access is enabled.
    pub webdav_enabled: bool,
    /// Whether interactive SSH shell access is enabled (requires sftp_enabled).
    pub ssh_shell_enabled: bool,
    /// Whether PHP pools and PHP domains are enabled.
    pub php_enabled: bool,
    /// PHP execution mode: `shared` or `isolated`.
    pub php_mode: String,
    /// Maximum long-running apps (`0` disabled).
    pub max_apps: u32,
    /// Whether cron jobs are enabled.
    pub cron_enabled: bool,
    /// Default PHP version for users in this package.
    pub default_php: String,
    /// Creation timestamp.
    pub created_at: i64,
    /// Last update timestamp.
    pub updated_at: i64,
}

/// Fields for creating or replacing a package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageFields {
    /// Package name.
    pub name: String,
    /// Disk quota MiB.
    pub quota_mb: u64,
    /// Inode quota.
    pub quota_inodes: u64,
    /// Monthly bandwidth MiB.
    pub bandwidth_mb: u64,
    /// CPU quota in percent (`0` unlimited).
    pub cpu_quota_percent: u32,
    /// Per-user slice memory limit in MiB (`0` unlimited).
    pub memory_limit_mb: u64,
    /// Per-user slice IO weight (`0` system default, otherwise 1-10000).
    pub io_weight: u32,
    /// Per-user slice process/task limit (`0` unlimited).
    pub max_processes: u32,
    /// HTTP response rate cap in KiB/s (`0` unlimited).
    pub bandwidth_rate_kbps: u32,
    /// Maximum domains.
    pub max_domains: u32,
    /// Maximum databases.
    pub max_databases: u32,
    /// Maximum SSH keys.
    pub max_ssh_keys: u32,
    /// Maximum cron jobs.
    pub max_cron_jobs: u32,
    /// Whether SFTP/SSH key access is enabled.
    pub sftp_enabled: bool,
    /// Whether Dufs/WebDAV file access is enabled.
    pub webdav_enabled: bool,
    /// Whether interactive SSH shell access is enabled.
    pub ssh_shell_enabled: bool,
    /// Whether PHP pools and PHP domains are enabled.
    pub php_enabled: bool,
    /// PHP execution mode.
    pub php_mode: String,
    /// Maximum apps (`0` disabled).
    pub max_apps: u32,
    /// Whether cron jobs are enabled.
    pub cron_enabled: bool,
    /// Default PHP version.
    pub default_php: String,
}

/// Optional per-user overrides (`None` inherits from the package).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserOverrides {
    /// Disk quota override.
    pub quota_mb: Option<u64>,
    /// Inode quota override.
    pub quota_inodes: Option<u64>,
    /// Monthly bandwidth override.
    pub bandwidth_mb: Option<u64>,
    /// CPU quota override.
    pub cpu_quota_percent: Option<u32>,
    /// Per-user slice memory override.
    pub memory_limit_mb: Option<u64>,
    /// Per-user slice IO weight override.
    pub io_weight: Option<u32>,
    /// Per-user slice process/task override.
    pub max_processes: Option<u32>,
    /// HTTP response rate cap override.
    pub bandwidth_rate_kbps: Option<u32>,
    /// Domain count override.
    pub max_domains: Option<u32>,
    /// Database count override.
    pub max_databases: Option<u32>,
    /// SSH key count override.
    pub max_ssh_keys: Option<u32>,
    /// Cron job count override.
    pub max_cron_jobs: Option<u32>,
    /// PHP version override.
    pub php: Option<String>,
    /// SFTP/SSH key access override.
    pub sftp_enabled: Option<bool>,
    /// Dufs/WebDAV file access override.
    pub webdav_enabled: Option<bool>,
    /// Interactive SSH shell override.
    pub ssh_shell_enabled: Option<bool>,
    /// PHP availability override.
    pub php_enabled: Option<bool>,
    /// PHP execution mode override.
    pub php_mode: Option<String>,
    /// App limit override.
    pub max_apps: Option<u32>,
    /// Cron availability override.
    pub cron_enabled: Option<bool>,
}

impl UserOverrides {
    /// Whether no explicit override is set.
    pub fn is_empty(&self) -> bool {
        self.quota_mb.is_none()
            && self.quota_inodes.is_none()
            && self.bandwidth_mb.is_none()
            && self.cpu_quota_percent.is_none()
            && self.memory_limit_mb.is_none()
            && self.io_weight.is_none()
            && self.max_processes.is_none()
            && self.bandwidth_rate_kbps.is_none()
            && self.max_domains.is_none()
            && self.max_databases.is_none()
            && self.max_ssh_keys.is_none()
            && self.max_cron_jobs.is_none()
            && self.php.is_none()
            && self.sftp_enabled.is_none()
            && self.webdav_enabled.is_none()
            && self.ssh_shell_enabled.is_none()
            && self.php_enabled.is_none()
            && self.php_mode.is_none()
            && self.max_apps.is_none()
            && self.cron_enabled.is_none()
    }
}

/// Effective limits for a user after applying package and overrides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveLimits {
    /// Effective disk quota MiB.
    pub quota_mb: u64,
    /// Effective inode quota.
    pub quota_inodes: u64,
    /// Effective monthly bandwidth MiB.
    pub bandwidth_mb: u64,
    /// Effective CPU quota percent.
    pub cpu_quota_percent: u32,
    /// Effective memory limit MiB.
    pub memory_limit_mb: u64,
    /// Effective IO weight.
    pub io_weight: u32,
    /// Effective max processes.
    pub max_processes: u32,
    /// Effective HTTP response rate cap in KiB/s.
    pub bandwidth_rate_kbps: u32,
    /// Effective max domains.
    pub max_domains: u32,
    /// Effective max databases.
    pub max_databases: u32,
    /// Effective max SSH keys.
    pub max_ssh_keys: u32,
    /// Effective max cron jobs.
    pub max_cron_jobs: u32,
    /// Effective PHP version.
    pub php: String,
    /// Effective SFTP/SSH access flag.
    pub sftp_enabled: bool,
    /// Effective Dufs/WebDAV flag.
    pub webdav_enabled: bool,
    /// Effective interactive SSH shell flag.
    pub ssh_shell_enabled: bool,
    /// Effective PHP availability flag.
    pub php_enabled: bool,
    /// Effective PHP mode.
    pub php_mode: String,
    /// Effective app limit (`0` disabled).
    pub max_apps: u32,
    /// Effective cron availability flag.
    pub cron_enabled: bool,
}

/// Validate a package name.
pub fn validate_name(value: &str) -> Result<String, PackageError> {
    let name = value.trim();
    let bytes = name.as_bytes();
    if !(2..=32).contains(&name.len())
        || !bytes[0].is_ascii_lowercase()
        || !bytes.iter().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_' || *byte == b'-'
        })
        || matches!(name, "none" | "default")
    {
        return Err(PackageError::Name(name.to_string()));
    }
    Ok(name.to_string())
}

/// Validate a package limit (0 is allowed and means unlimited).
pub fn validate_limit(field: &'static str, value: u64) -> Result<u64, PackageError> {
    if value > MAX_LIMIT {
        return Err(PackageError::Limit(field));
    }
    Ok(value)
}

/// Validate package PHP shape and quota limits.
pub fn validate_fields(fields: &PackageFields) -> Result<PackageFields, PackageError> {
    let name = validate_name(&fields.name)?;
    let quota_mb = quota::validate(fields.quota_mb)
        .map_err(|_| PackageError::Limit("quota_mb"))?
        .megabytes;
    let quota_inodes = validate_limit("quota_inodes", fields.quota_inodes)?;
    if fields.cpu_quota_percent > MAX_CPU_QUOTA_PERCENT {
        return Err(PackageError::Limit("cpu_quota_percent"));
    }
    if fields.io_weight > MAX_IO_WEIGHT {
        return Err(PackageError::Limit("io_weight"));
    }
    if fields.bandwidth_rate_kbps > MAX_BANDWIDTH_RATE_KBPS {
        return Err(PackageError::Limit("bandwidth_rate_kbps"));
    }
    hosting::validate_php(&fields.default_php)
        .map_err(|_| PackageError::Php(fields.default_php.clone()))?;
    let php_mode = crate::php::validate_mode(&fields.php_mode)
        .map_err(|_| PackageError::PhpMode(fields.php_mode.clone()))?;
    if fields.ssh_shell_enabled && !fields.sftp_enabled {
        return Err(PackageError::Feature(
            "ssh_shell_enabled requires sftp_enabled",
        ));
    }
    Ok(PackageFields {
        name,
        quota_mb,
        quota_inodes,
        bandwidth_mb: validate_limit("bandwidth_mb", fields.bandwidth_mb)?,
        cpu_quota_percent: fields.cpu_quota_percent,
        memory_limit_mb: validate_limit("memory_limit_mb", fields.memory_limit_mb)?,
        io_weight: fields.io_weight,
        max_processes: u32::try_from(validate_limit(
            "max_processes",
            u64::from(fields.max_processes),
        )?)
        .map_err(|_| PackageError::Limit("max_processes"))?,
        bandwidth_rate_kbps: fields.bandwidth_rate_kbps,
        max_domains: u32::try_from(validate_limit(
            "max_domains",
            u64::from(fields.max_domains),
        )?)
        .map_err(|_| PackageError::Limit("max_domains"))?,
        max_databases: u32::try_from(validate_limit(
            "max_databases",
            u64::from(fields.max_databases),
        )?)
        .map_err(|_| PackageError::Limit("max_databases"))?,
        max_ssh_keys: u32::try_from(validate_limit(
            "max_ssh_keys",
            u64::from(fields.max_ssh_keys),
        )?)
        .map_err(|_| PackageError::Limit("max_ssh_keys"))?,
        max_cron_jobs: u32::try_from(validate_limit(
            "max_cron_jobs",
            u64::from(fields.max_cron_jobs),
        )?)
        .map_err(|_| PackageError::Limit("max_cron_jobs"))?,
        sftp_enabled: fields.sftp_enabled,
        webdav_enabled: fields.webdav_enabled,
        ssh_shell_enabled: fields.ssh_shell_enabled,
        php_enabled: fields.php_enabled,
        php_mode,
        max_apps: u32::try_from(validate_limit(
            "max_apps",
            u64::from(fields.max_apps),
        )?)
        .map_err(|_| PackageError::Limit("max_apps"))?,
        cron_enabled: fields.cron_enabled,
        default_php: fields.default_php.trim().to_string(),
    })
}

/// Validate per-user overrides.
pub fn validate_overrides(overrides: &mut UserOverrides) -> Result<(), PackageError> {
    if let Some(value) = overrides.quota_mb {
        overrides.quota_mb = Some(
            quota::validate(value)
                .map_err(|_| PackageError::Limit("quota_mb"))?
                .megabytes,
        );
    }
    if let Some(value) = overrides.quota_inodes {
        overrides.quota_inodes = Some(validate_limit("quota_inodes", value)?);
    }
    if let Some(value) = overrides.bandwidth_mb {
        overrides.bandwidth_mb = Some(validate_limit("bandwidth_mb", value)?);
    }
    if let Some(value) = overrides.cpu_quota_percent {
        if value > MAX_CPU_QUOTA_PERCENT {
            return Err(PackageError::Limit("cpu_quota_percent"));
        }
    }
    if let Some(value) = overrides.memory_limit_mb {
        overrides.memory_limit_mb = Some(validate_limit("memory_limit_mb", value)?);
    }
    if let Some(value) = overrides.io_weight {
        if value > MAX_IO_WEIGHT {
            return Err(PackageError::Limit("io_weight"));
        }
    }
    if let Some(value) = overrides.max_processes {
        validate_limit("max_processes", u64::from(value))?;
    }
    if let Some(value) = overrides.bandwidth_rate_kbps {
        if value > MAX_BANDWIDTH_RATE_KBPS {
            return Err(PackageError::Limit("bandwidth_rate_kbps"));
        }
    }
    for (field, value) in [
        ("max_domains", &mut overrides.max_domains),
        ("max_databases", &mut overrides.max_databases),
        ("max_ssh_keys", &mut overrides.max_ssh_keys),
        ("max_cron_jobs", &mut overrides.max_cron_jobs),
    ] {
        if let Some(limit) = value {
            validate_limit(field, u64::from(*limit))?;
        }
    }
    if let Some(php) = &overrides.php {
        hosting::validate_php(php).map_err(|_| PackageError::Php(php.clone()))?;
    }
    if let Some(mode) = overrides.php_mode.clone() {
        let normalized = crate::php::validate_mode(&mode)
            .map_err(|_| PackageError::PhpMode(mode.clone()))?;
        overrides.php_mode = Some(normalized);
    }
    if let Some(apps) = overrides.max_apps {
        validate_limit("max_apps", u64::from(apps))?;
    }
    if overrides.ssh_shell_enabled == Some(true) && overrides.sftp_enabled == Some(false) {
        return Err(PackageError::Feature(
            "ssh_shell_enabled requires sftp_enabled",
        ));
    }
    Ok(())
}


/// Validate an effective feature resolution (after package + overrides).
pub fn validate_effective(effective: &EffectiveLimits) -> Result<(), PackageError> {
    if effective.ssh_shell_enabled && !effective.sftp_enabled {
        return Err(PackageError::Feature(
            "ssh_shell_enabled requires sftp_enabled",
        ));
    }
    crate::php::validate_mode(&effective.php_mode)
        .map_err(|_| PackageError::PhpMode(effective.php_mode.clone()))?;
    Ok(())
}

/// Resolve effective limits from current effective values, package and overrides.
pub fn resolve(
    current_quota_mb: u64,
    current_quota_inodes: u64,
    current_php: &str,
    package: Option<&Package>,
    overrides: &UserOverrides,
) -> EffectiveLimits {
    EffectiveLimits {
        quota_mb: overrides
            .quota_mb
            .or_else(|| package.map(|package| package.quota_mb))
            .unwrap_or(current_quota_mb),
        quota_inodes: overrides
            .quota_inodes
            .or_else(|| package.map(|package| package.quota_inodes))
            .unwrap_or(current_quota_inodes),
        bandwidth_mb: overrides
            .bandwidth_mb
            .or_else(|| package.map(|package| package.bandwidth_mb))
            .unwrap_or(0),
        cpu_quota_percent: overrides
            .cpu_quota_percent
            .or_else(|| package.map(|package| package.cpu_quota_percent))
            .unwrap_or(0),
        memory_limit_mb: overrides
            .memory_limit_mb
            .or_else(|| package.map(|package| package.memory_limit_mb))
            .unwrap_or(0),
        io_weight: overrides
            .io_weight
            .or_else(|| package.map(|package| package.io_weight))
            .unwrap_or(0),
        max_processes: overrides
            .max_processes
            .or_else(|| package.map(|package| package.max_processes))
            .unwrap_or(0),
        bandwidth_rate_kbps: overrides
            .bandwidth_rate_kbps
            .or_else(|| package.map(|package| package.bandwidth_rate_kbps))
            .unwrap_or(0),
        max_domains: overrides
            .max_domains
            .or_else(|| package.map(|package| package.max_domains))
            .unwrap_or(1),
        max_databases: overrides
            .max_databases
            .or_else(|| package.map(|package| package.max_databases))
            .unwrap_or(1),
        max_ssh_keys: overrides
            .max_ssh_keys
            .or_else(|| package.map(|package| package.max_ssh_keys))
            .unwrap_or(0),
        max_cron_jobs: overrides
            .max_cron_jobs
            .or_else(|| package.map(|package| package.max_cron_jobs))
            .unwrap_or(0),
        php: overrides
            .php
            .clone()
            .or_else(|| package.map(|package| package.default_php.clone()))
            .unwrap_or_else(|| current_php.to_string()),
        sftp_enabled: overrides
            .sftp_enabled
            .or_else(|| package.map(|package| package.sftp_enabled))
            .unwrap_or(true),
        webdav_enabled: overrides
            .webdav_enabled
            .or_else(|| package.map(|package| package.webdav_enabled))
            .unwrap_or(true),
        ssh_shell_enabled: overrides
            .ssh_shell_enabled
            .or_else(|| package.map(|package| package.ssh_shell_enabled))
            .unwrap_or(false),
        php_enabled: overrides
            .php_enabled
            .or_else(|| package.map(|package| package.php_enabled))
            .unwrap_or(true),
        php_mode: overrides
            .php_mode
            .clone()
            .or_else(|| package.map(|package| package.php_mode.clone()))
            .unwrap_or_else(|| "shared".to_string()),
        max_apps: overrides
            .max_apps
            .or_else(|| package.map(|package| package.max_apps))
            .unwrap_or(0),
        cron_enabled: overrides
            .cron_enabled
            .or_else(|| package.map(|package| package.cron_enabled))
            .unwrap_or(true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package() -> Package {
        Package {
            id: 1,
            name: "starter".to_string(),
            quota_mb: 2048,
            quota_inodes: 100_000,
            bandwidth_mb: 50_000,
            cpu_quota_percent: 100,
            memory_limit_mb: 512,
            io_weight: 100,
            max_processes: 64,
            bandwidth_rate_kbps: 0,
            max_domains: 5,
            max_databases: 5,
            max_ssh_keys: 5,
            max_cron_jobs: 10,
            sftp_enabled: true,
            webdav_enabled: true,
            ssh_shell_enabled: false,
            php_enabled: true,
            php_mode: "shared".to_string(),
            max_apps: 0,
            cron_enabled: true,
            default_php: "8.2".to_string(),
            created_at: 1,
            updated_at: 1,
        }
    }

    #[test]
    fn names_and_limits_are_validated() {
        assert_eq!(validate_name("starter-plus").unwrap(), "starter-plus");
        assert!(validate_name("Bad").is_err());
        assert!(validate_name("none").is_err());
        assert!(validate_limit("x", MAX_LIMIT + 1).is_err());
        let fields = PackageFields {
            name: "starter".into(),
            quota_mb: 1024,
            quota_inodes: 0,
            bandwidth_mb: 0,
            cpu_quota_percent: 50,
            memory_limit_mb: 256,
            io_weight: 100,
            max_processes: 32,
            bandwidth_rate_kbps: 1024,
            max_domains: 1,
            max_databases: 2,
            max_ssh_keys: 3,
            max_cron_jobs: 4,
            sftp_enabled: true,
            webdav_enabled: true,
            ssh_shell_enabled: false,
            php_enabled: true,
            php_mode: "shared".into(),
            max_apps: 0,
            cron_enabled: true,
            default_php: "8.3".into(),
        };
        assert!(validate_fields(&fields).is_ok());
        let mut bad = fields.clone();
        bad.default_php = "latest".into();
        assert!(validate_fields(&bad).is_err());
    }

    #[test]
    fn effective_limits_prefer_overrides_then_package_then_user() {
        let package = package();
        let overrides = UserOverrides::default();
        let limits = resolve(512, 10, "8.3", Some(&package), &overrides);
        assert_eq!(limits.quota_mb, 2048);
        assert_eq!(limits.max_domains, 5);
        assert_eq!(limits.php, "8.2");
        assert_eq!(limits.cpu_quota_percent, 100);
        assert_eq!(limits.memory_limit_mb, 512);
        assert_eq!(limits.io_weight, 100);
        assert_eq!(limits.max_processes, 64);
        assert_eq!(limits.bandwidth_rate_kbps, 0);
        let overrides = UserOverrides {
            quota_mb: Some(4096),
            max_domains: Some(20),
            php: Some("8.4".into()),
            ..UserOverrides::default()
        };
        let limits = resolve(512, 10, "8.3", Some(&package), &overrides);
        assert_eq!(limits.quota_mb, 4096);
        assert_eq!(limits.quota_inodes, 100_000);
        assert_eq!(limits.max_domains, 20);
        assert_eq!(limits.php, "8.4");
        let limits = resolve(512, 10, "8.3", None, &overrides);
        assert_eq!(limits.quota_mb, 4096);
        assert_eq!(limits.quota_inodes, 10);
        assert_eq!(limits.max_domains, 20);
        assert_eq!(limits.max_databases, 1);
        assert!(limits.sftp_enabled && limits.webdav_enabled && limits.php_enabled);
        assert_eq!(limits.php_mode, "shared");
        assert!(limits.cron_enabled);
        assert!(!limits.ssh_shell_enabled);
        let mut invalid = limits.clone();
        invalid.ssh_shell_enabled = true;
        invalid.sftp_enabled = false;
        assert!(validate_effective(&invalid).is_err());
    }
}
