//! Path policy for the panel's own file operations.
//!
//! The panel never accepts an absolute path from a caller and never joins a
//! caller-supplied string onto a root without passing it through
//! [`validate_relative`]. Tenant roots themselves are derived from the tenant slug.

use std::fmt;
use std::path::{Component, Path};

/// Maximum accepted path length, in bytes.
pub const MAX_PATH: usize = 4096;

/// Path validation error.
#[derive(Debug, PartialEq, Eq)]
pub enum FileError {
    /// The path is empty.
    Empty,
    /// The path is too long.
    TooLong,
    /// The path is absolute; callers must pass a relative path.
    Absolute,
    /// The path contains `.` or `..`.
    Traversal,
    /// The path contains a control character.
    Control,
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "path is empty"),
            Self::TooLong => write!(f, "path exceeds {MAX_PATH} bytes"),
            Self::Absolute => write!(f, "path must be relative"),
            Self::Traversal => write!(f, "path contains `.` or `..`"),
            Self::Control => write!(f, "path contains a control character"),
        }
    }
}

impl std::error::Error for FileError {}

/// Validate a relative path that will be resolved inside a tenant root.
pub fn validate_relative(value: &str) -> Result<(), FileError> {
    if value.is_empty() {
        return Err(FileError::Empty);
    }
    if value.len() > MAX_PATH {
        return Err(FileError::TooLong);
    }
    if value.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(FileError::Control);
    }
    if value.starts_with('/') {
        return Err(FileError::Absolute);
    }
    if value.split('/').any(|part| part.is_empty()) {
        return Err(FileError::Traversal);
    }
    for component in Path::new(value).components() {
        match component {
            Component::Normal(_) => {}
            Component::CurDir
            | Component::ParentDir
            | Component::RootDir
            | Component::Prefix(_) => {
                return Err(FileError::Traversal);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_plain_relative_paths() {
        for path in ["index.php", "storage/app.log", "a/b/c.txt"] {
            assert!(validate_relative(path).is_ok(), "{path}");
        }
    }

    #[test]
    fn rejects_traversal() {
        for path in [
            "../etc/passwd",
            "a/../../b",
            "./a",
            "/etc/passwd",
            "a//b",
            "a/",
        ] {
            assert!(validate_relative(path).is_err(), "{path}");
        }
    }

    #[test]
    fn rejects_control_characters() {
        assert_eq!(validate_relative("a\nb"), Err(FileError::Control));
        assert_eq!(validate_relative("a\0b"), Err(FileError::Control));
    }

    #[test]
    fn rejects_long_paths() {
        assert_eq!(
            validate_relative(&"a".repeat(MAX_PATH + 1)),
            Err(FileError::TooLong)
        );
    }
}
