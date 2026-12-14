//! Fixed filesystem modes for panel-owned state.
//!
//! `init` and `doctor --fix` share these helpers so directory and database
//! normalization cannot drift apart.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// Panel database file mode.
pub const DATABASE_MODE: u32 = 0o600;

/// Format a mode as four octal digits.
pub fn octal(mode: u32) -> String {
    format!("{mode:04o}")
}

/// Apply `mode` to `path`, with a path-rich error.
pub fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(|error| {
        format!(
            "cannot set mode {} on {}: {error}",
            octal(mode),
            path.display()
        )
    })
}

fn normalize(path: &Path, mode: u32, expect_dir: bool) -> io::Result<bool> {
    let metadata = fs::metadata(path)?;
    let kind_ok = if expect_dir {
        metadata.is_dir()
    } else {
        metadata.is_file()
    };
    if !kind_ok {
        return Err(io::Error::other(format!(
            "{} is not a {}",
            path.display(),
            if expect_dir { "directory" } else { "file" }
        )));
    }
    if metadata.permissions().mode() & 0o777 == mode {
        return Ok(false);
    }
    set_mode(path, mode).map_err(io::Error::other)?;
    Ok(true)
}

/// Correct a directory's mode without requiring ownership when it already
/// matches; this keeps `init` working on a root-owned tenant root at `0755`.
/// Returns true when the mode was changed.
pub fn normalize_directory(path: &Path, mode: u32) -> io::Result<bool> {
    normalize(path, mode, true)
}

/// Correct a file's mode, skipping `chmod` when it already matches.
/// Returns true when the mode was changed.
pub fn normalize_file(path: &Path, mode: u32) -> io::Result<bool> {
    normalize(path, mode, false)
}

/// Create a panel directory if needed and normalize its mode.
/// Returns `(created, normalized)`.
pub fn create_directory(path: &Path, mode: u32) -> io::Result<(bool, bool)> {
    let existed = path.is_dir();
    fs::create_dir_all(path)?;
    let normalized = normalize_directory(path, mode)?;
    Ok((!existed, normalized))
}

/// A directory prepared by `init`, as reported by `init --json`.
pub struct DirectoryMode {
    /// Stable check name.
    pub name: &'static str,
    /// Directory path.
    pub path: PathBuf,
    /// Resulting mode.
    pub mode: u32,
    /// Whether this run created the directory.
    pub created: bool,
    /// Whether this run changed the mode.
    pub normalized: bool,
}

impl DirectoryMode {
    /// Build a report row.
    pub fn new(
        name: &'static str,
        path: &Path,
        mode: u32,
        created: bool,
        normalized: bool,
    ) -> Self {
        Self {
            name,
            path: path.to_path_buf(),
            mode,
            created,
            normalized,
        }
    }
}
