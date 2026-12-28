//! Hosting-user identity and naming rules.
//!
//! A hosting user has two identifiers with different jobs:
//!
//! - `username`: immutable login and OS identity used in paths, units and
//!   database prefixes.
//! - `id`: immutable, numeric, allocated once, also the Unix uid and gid and
//!   the relational key.
//!
//! An optional `display_name` is the only human-facing label that can change.

use std::fmt;

/// Lowest user id (also the lowest uid).
pub const ID_MIN: i64 = 20_000;
/// Highest user id (also the highest uid).
pub const ID_MAX: i64 = 59_999;
/// Largest quota the panel accepts, in MiB.
pub const MAX_QUOTA_MB: u64 = 1_000_000;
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
    /// Account suspended: web, files, databases, cron and panel login blocked.
    Suspended,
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
            Self::Suspended => "suspended",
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
            "suspended" => Self::Suspended,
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
    /// The username collides with a reserved system name.
    Reserved(String),
    /// The optional display name is invalid.
    DisplayName,
    /// The optional email address is invalid.
    Email,
}

impl fmt::Display for HostingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Id => write!(f, "user id must be between {ID_MIN} and {ID_MAX}"),
            Self::Username => write!(
                f,
                "username must be {NAME_MIN}-{NAME_MAX} lowercase letters, digits or `_`, starting with a letter"
            ),
            Self::Php(v) => write!(f, "unsupported PHP version `{v}`"),
            Self::State(v) => write!(f, "unknown state `{v}`"),
            Self::Role(v) => write!(f, "role `{v}` must be root or user"),
            Self::Reserved(v) => write!(
                f,
                "username `{v}` is reserved; choose a non-system name (use --role root for an administrator)"
            ),
            Self::DisplayName => write!(f, "display name must be at most 64 printable characters"),
            Self::Email => write!(f, "email must be a valid address of at most 254 characters"),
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

/// Validate an immutable username / OS account name.
pub fn validate_username(value: &str) -> Result<String, HostingError> {
    let name = value.trim();
    if name.len() < NAME_MIN || name.len() > NAME_MAX {
        return Err(HostingError::Username);
    }
    let bytes = name.as_bytes();
    if !bytes[0].is_ascii_lowercase()
        || !bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_')
    {
        return Err(HostingError::Username);
    }
    if matches!(
        name,
        "root"
            | "daemon"
            | "bin"
            | "sys"
            | "sync"
            | "games"
            | "man"
            | "lp"
            | "mail"
            | "news"
            | "uucp"
            | "proxy"
            | "www-data"
            | "backup"
            | "list"
            | "irc"
            | "gnats"
            | "nobody"
            | "mysql"
            | "mariadb"
            | "postgres"
            | "sshd"
            | "nginx"
            | "php-fpm"
            | "cron"
            | "admin"
            | "adm"
            | "sudo"
            | "users"
            | "staff"
            | "wheel"
            | "r3panel"
    ) || name.starts_with("r3panel_")
        || name.starts_with("r3panel-")
    {
        return Err(HostingError::Reserved(name.to_string()));
    }
    Ok(name.to_string())
}

/// Validate an optional human display label.
pub fn validate_display_name(value: &str) -> Result<(), HostingError> {
    if value.len() > 64 || value.bytes().any(|byte| byte < 0x20 || byte == 0x7f) {
        return Err(HostingError::DisplayName);
    }
    Ok(())
}

/// Validate and normalize an optional email address. Empty clears it.
pub fn validate_email(value: &str) -> Result<String, HostingError> {
    let email = value.trim().to_ascii_lowercase();
    if email.is_empty() {
        return Ok(email);
    }
    if email.len() > 254
        || email
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err(HostingError::Email);
    }
    let Some((local, domain)) = email.split_once('@') else {
        return Err(HostingError::Email);
    };
    if local.is_empty()
        || local.len() > 64
        || domain.is_empty()
        || domain.len() > 253
        || !domain.contains('.')
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
        || !local.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'.' | b'!'
                        | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'/'
                        | b'='
                        | b'?'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'{'
                        | b'|'
                        | b'}'
                        | b'~'
                )
        })
    {
        return Err(HostingError::Email);
    }
    for label in domain.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err(HostingError::Email);
        }
    }
    Ok(email)
}

/// Validate the shape of a PHP version string.
pub fn validate_php(value: &str) -> Result<(), HostingError> {
    if value.is_empty() || value.len() > 16 {
        return Err(HostingError::Php(value.to_string()));
    }
    let Some((major, minor)) = value.split_once('.') else {
        return Err(HostingError::Php(value.to_string()));
    };
    if major.is_empty()
        || minor.is_empty()
        || !major.bytes().all(|byte| byte.is_ascii_digit())
        || !minor.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(HostingError::Php(value.to_string()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usernames_follow_the_os_grammar_and_reserved_list() {
        assert_eq!(validate_username("shop").unwrap(), "shop");
        assert_eq!(validate_username("shop_2").unwrap(), "shop_2");
        for bad in [
            "a",
            "Shop",
            "shop-2",
            "2shop",
            "shop.x",
            "root",
            "admin",
            "r3panel_x",
        ] {
            assert!(validate_username(bad).is_err(), "{bad}");
        }
        assert_eq!(
            validate_username("admin"),
            Err(HostingError::Reserved("admin".to_string()))
        );
        assert_eq!(
            validate_username("root"),
            Err(HostingError::Reserved("root".to_string()))
        );
        assert_eq!(
            validate_username(&"a".repeat(33)),
            Err(HostingError::Username)
        );
    }

    #[test]
    fn display_names_are_optional_bounded_labels() {
        assert!(validate_display_name("").is_ok());
        assert!(validate_display_name("Shop Inc.").is_ok());
        assert!(validate_display_name(&"x".repeat(65)).is_err());
        assert!(validate_display_name("bad\nline").is_err());
        assert!(validate_display_name("bad\0byte").is_err());
    }

    #[test]
    fn emails_are_optional_and_normalized() {
        assert_eq!(validate_email("").unwrap(), "");
        assert_eq!(validate_email("  ").unwrap(), "");
        assert_eq!(
            validate_email(" Shop@Example.COM ").unwrap(),
            "shop@example.com"
        );
        assert_eq!(
            validate_email("first.last+tag@sub.example.co").unwrap(),
            "first.last+tag@sub.example.co"
        );
        for bad in [
            "plainaddress",
            "@example.com",
            "shop@",
            "shop@example",
            "shop@@example.com",
            ".shop@example.com",
            "shop..x@example.com",
            "shop@-example.com",
            "shop@example-.com",
            "bad\nemail@example.com",
            "bad email@example.com",
        ] {
            assert!(validate_email(bad).is_err(), "{bad}");
        }
        assert!(validate_email(&format!("{}@example.com", "x".repeat(65))).is_err());
    }

    #[test]
    fn php_versions_have_a_numeric_shape() {
        assert!(validate_php("8.2").is_ok());
        assert!(validate_php("8.12").is_ok());
        for bad in ["", "8", "8.x", "8.2.1", ".2", "8."] {
            assert!(validate_php(bad).is_err(), "{bad}");
        }
    }
}
