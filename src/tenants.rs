//! Tenant identity and state rules.
//!
//! Everything that decides whether a tenant identifier or a quota value is
//! acceptable lives here, so the rules have exactly one home.

use std::fmt;

/// Lowest uid handed to a tenant.
pub const UID_MIN: u32 = 20_000;
/// Highest uid handed to a tenant.
pub const UID_MAX: u32 = 59_999;
/// Largest quota the panel accepts, in MiB.
pub const MAX_QUOTA_MB: u64 = 1_000_000;
/// PHP versions the zone knows how to run.
pub const PHP_VERSIONS: [&str; 2] = ["8.2", "8.5"];
/// Shortest accepted tenant slug.
pub const SLUG_MIN: usize = 2;
/// Longest accepted tenant slug. Keeps `r3_<slug>` within MySQL's 32-byte
/// user name limit on older servers.
pub const SLUG_MAX: usize = 28;

/// Lifecycle state of a tenant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Provisioning started, not yet able to serve requests.
    Starting,
    /// Serving requests and allowed to run cron.
    Running,
    /// Shutting down; new requests must be refused.
    Stopping,
    /// Fully stopped; no requests, no cron.
    Stopped,
    /// Provisioning or runtime failed; requires operator action.
    Error,
}

impl State {
    /// Stable database representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Stopping => "stopping",
            Self::Stopped => "stopped",
            Self::Error => "error",
        }
    }

    /// Parse the database representation.
    pub fn parse(value: &str) -> Result<Self, TenantError> {
        Ok(match value {
            "starting" => Self::Starting,
            "running" => Self::Running,
            "stopping" => Self::Stopping,
            "stopped" => Self::Stopped,
            "error" => Self::Error,
            other => return Err(TenantError::State(other.to_string())),
        })
    }
}

/// Tenant validation error.
#[derive(Debug, PartialEq, Eq)]
pub enum TenantError {
    /// The slug does not match the allowed grammar.
    Slug,
    /// The PHP version is not supported.
    Php(String),
    /// The state name is unknown.
    State(String),
}

impl fmt::Display for TenantError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Slug => write!(
                f,
                "tenant slug must be {SLUG_MIN}-{SLUG_MAX} characters of a-z, 0-9, `_` or `-`, \
                 starting with a letter or digit"
            ),
            Self::Php(v) => write!(f, "unsupported PHP version `{v}`"),
            Self::State(v) => write!(f, "unknown state `{v}`"),
        }
    }
}

impl std::error::Error for TenantError {}

/// Validate a tenant slug.
///
/// The slug becomes a directory name, a database name, a Unix user name and a
/// systemd instance name, so it is restricted to a conservative grammar. It may
/// start with a digit; every derived name is prefixed with `r3`.
pub fn validate_slug(value: &str) -> Result<(), TenantError> {
    let bytes = value.as_bytes();
    if bytes.len() < SLUG_MIN || bytes.len() > SLUG_MAX {
        return Err(TenantError::Slug);
    }
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return Err(TenantError::Slug);
    }
    let valid = bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-');
    if !valid {
        return Err(TenantError::Slug);
    }
    Ok(())
}

/// Validate a PHP version against the supported set.
pub fn validate_php(value: &str) -> Result<(), TenantError> {
    if PHP_VERSIONS.contains(&value) {
        Ok(())
    } else {
        Err(TenantError::Php(value.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_names_and_numeric_ids() {
        for slug in ["shop", "my-shop", "shop_2", "8090600505", "a1"] {
            assert!(validate_slug(slug).is_ok(), "{slug}");
        }
    }

    #[test]
    fn rejects_unsafe_slugs() {
        for slug in [
            "",
            "a",
            "Shop",
            "../etc",
            "a/b",
            "-shop",
            "_shop",
            "a.b",
            "a b",
            "shop!",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        ] {
            assert!(validate_slug(slug).is_err(), "{slug}");
        }
    }

    #[test]
    fn state_round_trip() {
        for state in [
            State::Starting,
            State::Running,
            State::Stopping,
            State::Stopped,
            State::Error,
        ] {
            assert_eq!(State::parse(state.as_str()), Ok(state));
        }
        assert!(State::parse("paused").is_err());
    }
}
