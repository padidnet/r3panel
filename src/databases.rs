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

/// Validate and normalize a custom database name.
pub fn validate_name(input: &str) -> Result<String, DatabaseError> {
    let name = input.trim();
    if name.is_empty() {
        return Err(DatabaseError::Empty);
    }
    if name.len() > MAX_NAME {
        return Err(DatabaseError::TooLong);
    }
    let bytes = name.as_bytes();
    if !bytes[0].is_ascii_alphanumeric()
        || !bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_')
    {
        return Err(DatabaseError::Invalid);
    }
    if matches!(
        name,
        "mysql" | "information_schema" | "performance_schema" | "sys"
    ) || name.starts_with("r3panel_")
        || name == "r3panel"
    {
        return Err(DatabaseError::Reserved);
    }
    Ok(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_custom_lowercase_names() {
        for name in ["shop", "blog_db", "app2", "a"] {
            assert_eq!(validate_name(name).unwrap(), name);
        }
    }

    #[test]
    fn rejects_unsafe_or_reserved_names() {
        for name in [
            "",
            "Shop",
            "my-db",
            "my db",
            "a;DROP",
            "r3panel_30000",
            "mysql",
            &"a".repeat(65),
        ] {
            assert!(validate_name(name).is_err(), "{name}");
        }
        assert_eq!(validate_name("mysql"), Err(DatabaseError::Reserved));
        assert_eq!(validate_name("bad-name"), Err(DatabaseError::Invalid));
    }
}
