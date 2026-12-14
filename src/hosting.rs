//! Hosting-user identity and naming rules.
//!
//! A hosting user has two identifiers with different jobs:
//!
//! - `id`: immutable, numeric, allocated once, also the Unix uid and gid.
//!   It is the key for every system object.
//! - `username`: changeable, human-readable login label.
//!   It never appears in a path, unit name or database name.
//!
//! Panel users follow the same split: immutable `id`, changeable `username`.

use std::fmt;

/// Lowest user id (also the lowest uid).
pub const ID_MIN: i64 = 20_000;
/// Highest user id (also the highest uid).
pub const ID_MAX: i64 = 59_999;
/// Largest quota the panel accepts, in MiB.
pub const MAX_QUOTA_MB: u64 = 1_000_000;
/// PHP versions the zone knows how to run.
pub const PHP_VERSIONS: [&str; 2] = ["8.2", "8.5"];
/// Shortest accepted username.
pub const NAME_MIN: usize = 2;
/// Longest accepted username.
pub const NAME_MAX: usize = 32;

/// Lifecycle state of a user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Provisioning started, not yet able to serve requests.
    Starting,
    /// Serving requests and allowed to run cron.
    Running,
    /// Shutting down; new requests must be refused.
    Stopping,
    /// Web requests stopped and cron disabled; file access remains available.
    Stopped,
    /// Deletion in progress.
    Deleting,
    /// Deleted; data retained for a grace period before purge.
    Deleted,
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
            Self::Deleting => "deleting",
            Self::Deleted => "deleted",
            Self::Error => "error",
        }
    }

    /// Parse the database representation.
    pub fn parse(value: &str) -> Result<Self, HostingError> {
        Ok(match value {
            "starting" => Self::Starting,
            "running" => Self::Running,
            "stopping" => Self::Stopping,
            "stopped" => Self::Stopped,
            "deleting" => Self::Deleting,
            "deleted" => Self::Deleted,
            "error" => Self::Error,
            other => return Err(HostingError::State(other.to_string())),
        })
    }
}

/// Hosting user validation error.
#[derive(Debug, PartialEq, Eq)]
pub enum HostingError {
    /// The id is outside the user range.
    Id,
    /// The username does not match the allowed grammar.
    Username,
    /// The PHP version is not supported.
    Php(String),
    /// The state name is unknown.
    State(String),
    /// The role is not `root` or `user`.
    Role(String),
}

impl fmt::Display for HostingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Id => write!(f, "user id must be between {ID_MIN} and {ID_MAX}"),
            Self::Username => write!(
                f,
                "username must be {NAME_MIN}-{NAME_MAX} characters of a-z, 0-9, `_` or `-`, \
                 starting with a letter or digit"
            ),
            Self::Php(v) => write!(f, "unsupported PHP version `{v}`"),
            Self::State(v) => write!(f, "unknown state `{v}`"),
            Self::Role(v) => write!(f, "role `{v}` must be root or user"),
        }
    }
}

impl std::error::Error for HostingError {}

/// Validate a hosting user id.
pub fn validate_id(id: i64) -> Result<(), HostingError> {
    if (ID_MIN..=ID_MAX).contains(&id) {
        Ok(())
    } else {
        Err(HostingError::Id)
    }
}

/// Validate a changeable username.
///
/// Usernames are display labels. The grammar is still conservative because a
/// username appears in logs, CLI output and the web UI; it never becomes a
/// path, database or unit name.
pub fn validate_username(value: &str) -> Result<(), HostingError> {
    let bytes = value.as_bytes();
    if bytes.len() < NAME_MIN || bytes.len() > NAME_MAX {
        return Err(HostingError::Username);
    }
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return Err(HostingError::Username);
    }
    let valid = bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-');
    if !valid {
        return Err(HostingError::Username);
    }
    Ok(())
}

/// Validate a PHP version against the supported set.
pub fn validate_php(value: &str) -> Result<(), HostingError> {
    if PHP_VERSIONS.contains(&value) {
        Ok(())
    } else {
        Err(HostingError::Php(value.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_usernames() {
        for name in ["shop", "my-shop", "shop_2", "8090600505", "a1"] {
            assert!(validate_username(name).is_ok(), "{name}");
        }
    }

    #[test]
    fn rejects_unsafe_usernames() {
        for name in [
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
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        ] {
            assert!(validate_username(name).is_err(), "{name}");
        }
    }

    #[test]
    fn ids_are_bounded() {
        assert!(validate_id(ID_MIN).is_ok());
        assert!(validate_id(ID_MAX).is_ok());
        assert!(validate_id(ID_MIN - 1).is_err());
        assert!(validate_id(ID_MAX + 1).is_err());
    }

    #[test]
    fn state_round_trip() {
        for state in [
            State::Starting,
            State::Running,
            State::Stopping,
            State::Stopped,
            State::Deleting,
            State::Deleted,
            State::Error,
        ] {
            assert_eq!(State::parse(state.as_str()), Ok(state));
        }
        assert!(State::parse("paused").is_err());
    }
}
