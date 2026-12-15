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
