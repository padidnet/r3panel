//! User database name policy.
//!
//! Database names are user-chosen labels in MariaDB, but they become SQL
//! identifiers in root helper commands. Only a conservative lowercase grammar
//! is accepted, reserved system schemas are refused, and the helper quotes the
//! identifier again before issuing SQL.

use std::fmt;

/// Maximum MariaDB database name length.
pub const MAX_NAME: usize = 64;

/// Database name validation error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatabaseError {
    /// Empty name.
    Empty,
    /// Name is too long.
    TooLong,
    /// Name contains characters outside `[a-z0-9_]`.
    Invalid,
    /// Name is reserved for the server or panel.
    Reserved,
    /// Backup label is empty, too long or contains control characters.
    BackupLabel,
    /// Backup checksum is not a lowercase SHA-256 hex digest.
    BackupChecksum,
    /// Backup status is not `recorded`, `verified` or `failed`.
    BackupStatus,
}

impl fmt::Display for DatabaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "database name must not be empty"),
            Self::TooLong => write!(f, "database name must be at most {MAX_NAME} bytes"),
            Self::Invalid => write!(
                f,
                "database name must use lowercase letters, digits and `_`, starting with a letter or digit"
            ),
            Self::Reserved => write!(f, "database name is reserved"),
            Self::BackupLabel => {
                write!(f, "backup label must be 1-64 printable characters")
            }
            Self::BackupChecksum => {
                write!(f, "backup checksum must be 64 lowercase hex characters")
            }
            Self::BackupStatus => {
                write!(f, "backup status must be recorded, verified or failed")
            }
        }
    }
}

impl std::error::Error for DatabaseError {}

/// Validate a cPanel-style database suffix and return the full prefixed name.
pub fn validate_name(username: &str, input: &str) -> Result<String, DatabaseError> {
    let suffix = input.trim();
    if suffix.is_empty() {
        return Err(DatabaseError::Empty);
    }
    if suffix.len() > MAX_NAME {
        return Err(DatabaseError::TooLong);
    }
    let bytes = suffix.as_bytes();
    if !bytes[0].is_ascii_alphanumeric()
        || !bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_')
    {
        return Err(DatabaseError::Invalid);
    }
    let full = format!("{username}_{suffix}");
    if full.len() > MAX_NAME {
        return Err(DatabaseError::TooLong);
    }
    if matches!(
        full.as_str(),
        "mysql" | "information_schema" | "performance_schema" | "sys"
    ) {
        return Err(DatabaseError::Reserved);
    }
    Ok(full)
}

/// Validate a stored cPanel-style full database name for a username.
pub fn validate_stored_name(username: &str, name: &str) -> Result<String, DatabaseError> {
    let prefix = format!("{username}_");
    let suffix = name.strip_prefix(&prefix).ok_or(DatabaseError::Invalid)?;
    validate_name(username, suffix)
}

/// Validate a recorded backup label.
pub fn validate_backup_label(value: &str) -> Result<String, DatabaseError> {
    let label = value.trim();
    if label.is_empty() || label.len() > 64 || label.bytes().any(|byte| byte < 0x20 || byte == 0x7f)
    {
        return Err(DatabaseError::BackupLabel);
    }
    Ok(label.to_string())
}

/// Validate an optional backup SHA-256 digest (`""` means unknown).
pub fn validate_backup_checksum(value: &str) -> Result<String, DatabaseError> {
    let checksum = value.trim().to_ascii_lowercase();
    if checksum.is_empty() {
        return Ok(checksum);
    }
    if checksum.len() != 64 || !checksum.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(DatabaseError::BackupChecksum);
    }
    Ok(checksum)
}

/// Validate a recorded backup status.
pub fn validate_backup_status(value: &str) -> Result<String, DatabaseError> {
    match value.trim() {
        "recorded" | "verified" | "failed" => Ok(value.trim().to_string()),
        _ => Err(DatabaseError::BackupStatus),
    }
}

/// Revealed password-user credentials, returned only to an authorized caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseCredentials {
    /// MariaDB password account name.
    pub username: String,
    /// Plaintext generated password.
    pub password: String,
    /// Secret version (increments on rotation).
    pub version: u32,
    /// When the secret was last generated or rotated.
    pub rotated_at: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_custom_lowercase_names() {
        for name in ["shop", "blog_db", "app2", "a"] {
            assert_eq!(validate_name("acct", name).unwrap(), format!("acct_{name}"));
        }
    }

    #[test]
    fn validates_backup_metadata_fields() {
        assert_eq!(validate_backup_label(" nightly ").unwrap(), "nightly");
        assert!(validate_backup_label("").is_err());
        assert!(validate_backup_label("bad\nlabel").is_err());
        assert!(validate_backup_label(&"x".repeat(65)).is_err());
        assert_eq!(validate_backup_checksum("").unwrap(), "");
        assert_eq!(
            validate_backup_checksum(&"A".repeat(64)).unwrap(),
            "a".repeat(64)
        );
        assert!(validate_backup_checksum("abc").is_err());
        assert_eq!(validate_backup_status("verified").unwrap(), "verified");
        assert!(validate_backup_status("running").is_err());
    }

    #[test]
    fn rejects_unsafe_or_reserved_names() {
        for name in ["", "Shop", "my-db", "my db", "a;DROP", &"a".repeat(65)] {
            assert!(validate_name("acct", name).is_err(), "{name}");
        }
        assert_eq!(
            validate_name("acct", "bad-name"),
            Err(DatabaseError::Invalid)
        );
        assert_eq!(
            validate_name(&"a".repeat(60), "suffix"),
            Err(DatabaseError::TooLong)
        );
    }
}
