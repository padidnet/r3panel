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
    /// The identifier is not a plausible Telegram bot id.
    BotId,
    /// The PHP version is not supported.
    Php(String),
    /// The state name is unknown.
    State(String),
}

impl fmt::Display for TenantError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BotId => write!(
                f,
                "bot id must be 6-16 decimal digits without a leading zero"
            ),
            Self::Php(v) => write!(f, "unsupported PHP version `{v}`"),
            Self::State(v) => write!(f, "unknown state `{v}`"),
        }
    }
}

impl std::error::Error for TenantError {}

/// Validate a Telegram bot id used as a tenant key.
///
/// The value becomes a directory name, a database key and a systemd instance
/// name, so it is restricted to decimal digits.
pub fn validate_bot_id(value: &str) -> Result<(), TenantError> {
    let bytes = value.as_bytes();
    if bytes.len() < 6 || bytes.len() > 16 {
        return Err(TenantError::BotId);
    }
    if bytes[0] == b'0' || !bytes.iter().all(u8::is_ascii_digit) {
        return Err(TenantError::BotId);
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
    fn accepts_real_bot_ids() {
        for id in ["8090600505", "8520774219", "100000"] {
            assert!(validate_bot_id(id).is_ok(), "{id}");
        }
    }

    #[test]
    fn rejects_traversal_and_short_ids() {
        for id in ["../../etc", "80906005a", "0809060505", "12345", ""] {
            assert!(validate_bot_id(id).is_err(), "{id}");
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
