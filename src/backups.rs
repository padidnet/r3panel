//! Portable full-account backup archive policy.
//!
//! Archives are tar.gz files containing `manifest.json`, `home/...` and
//! `databases/<database>.sql`. The manifest identifies the owning username so
//! restores/imports are constrained to the same account identity.

use std::fmt;

use crate::hosting;

/// Archive layout version.
pub const ARCHIVE_VERSION: i64 = 1;
/// Format marker stored in `manifest.json`.
pub const ARCHIVE_FORMAT: &str = "r3panel-backup";
/// Directory under a user's home used for backup archives.
pub const BACKUP_DIR: &str = ".r3panel/backups";
/// Maximum archive path length relative to the user's home.
pub const MAX_ARCHIVE_PATH: usize = 512;
/// Maximum number of databases in one archive manifest.
pub const MAX_DATABASES: usize = 256;

/// Backup archive policy error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackupError {
    /// Relative archive path is unsafe or too long.
    Path,
    /// Job operation/status value is invalid.
    Operation,
    /// Manifest shape or ownership does not match the target account.
    Manifest,
    /// Archive member listing contains unsafe or unexpected entries.
    Listing,
}

impl fmt::Display for BackupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path => write!(
                f,
                "archive path must be a relative path under the user home using letters, digits, `.`, `_`, `-` and `/` without `.` or `..` components"
            ),
            Self::Operation => write!(f, "backup operation must be backup or restore"),
            Self::Manifest => write!(f, "backup manifest is invalid or belongs to another account"),
            Self::Listing => write!(f, "backup archive contains unsafe or unexpected members"),
        }
    }
}

impl std::error::Error for BackupError {}

/// Validate a relative path under a user's home (such as an uploaded archive).
pub fn normalize_relative_path(input: &str) -> Result<String, BackupError> {
    let path = input.trim();
    if path.is_empty() || path.len() > MAX_ARCHIVE_PATH || path.starts_with('/') {
        return Err(BackupError::Path);
    }
    if path.ends_with('/') || path.contains("//") || path.contains('\\') {
        return Err(BackupError::Path);
    }
    for component in path.split('/') {
        if component.is_empty()
            || component == "."
            || component == ".."
            || component.len() > 128
            || !component
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        {
            return Err(BackupError::Path);
        }
    }
    Ok(path.to_string())
}

/// Relative path for a completed backup job.
pub fn archive_path_for_job(id: i64, created_at: i64) -> String {
    format!("{BACKUP_DIR}/r3panel-backup-{id}-{created_at}.tar.gz")
}

/// Validate a database list and username manifest.
pub fn validate_manifest(
    manifest: &serde_json::Value,
    expected_username: &str,
) -> Result<Vec<String>, BackupError> {
    if manifest.get("format").and_then(serde_json::Value::as_str) != Some(ARCHIVE_FORMAT)
        || manifest.get("version").and_then(serde_json::Value::as_i64) != Some(ARCHIVE_VERSION)
        || manifest.get("username").and_then(serde_json::Value::as_str) != Some(expected_username)
        || manifest
            .get("created_at")
            .and_then(serde_json::Value::as_i64)
            .is_none()
    {
        return Err(BackupError::Manifest);
    }
    let databases = manifest
        .get("databases")
        .and_then(serde_json::Value::as_array)
        .ok_or(BackupError::Manifest)?;
    if databases.len() > MAX_DATABASES {
        return Err(BackupError::Manifest);
    }
    let mut names = Vec::new();
    for value in databases {
        let name = value.as_str().ok_or(BackupError::Manifest)?;
        if crate::databases::validate_stored_name(expected_username, name).is_err() {
            return Err(BackupError::Manifest);
        }
        if names.iter().any(|existing| existing == name) {
            return Err(BackupError::Manifest);
        }
        names.push(name.to_string());
    }
    names.sort();
    Ok(names)
}

/// Validate `tar -tzf` member names and return the database SQL members.
pub fn validate_archive_listing(listing: &str) -> Result<Vec<String>, BackupError> {
    let mut has_manifest = false;
    let mut databases = Vec::new();
    for raw in listing.lines() {
        if raw == "./" || raw == "." {
            continue;
        }
        let name = raw.trim_end_matches('/');
        if name.is_empty() || name.starts_with('/') || name.contains('\\') {
            return Err(BackupError::Listing);
        }
        let components: Vec<&str> = name.split('/').collect();
        if components.iter().any(|component| {
            component.is_empty()
                || *component == "."
                || *component == ".."
                || component.bytes().any(|byte| byte.is_ascii_control())
        }) {
            return Err(BackupError::Listing);
        }
        if name == "manifest.json" {
            if raw.ends_with('/') {
                return Err(BackupError::Listing);
            }
            has_manifest = true;
            continue;
        }
        if name == "databases" || name == "home" {
            if !raw.ends_with('/') {
                // GNU tar omits the trailing slash on directory entries in
                // some listings; allow the exact directory name.
                continue;
            }
            continue;
        }
        if components[0] == "home" && components.len() >= 2 {
            continue;
        }
        if components[0] == "databases" && components.len() == 2 {
            if raw.ends_with('/') {
                continue;
            }
            let filename = components[1];
            let Some(db) = filename.strip_suffix(".sql") else {
                return Err(BackupError::Listing);
            };
            if crate::databases::validate_stored_name("x", db).is_err() {
                // Full validation against the account happens after manifest
                // parsing; here only enforce the conservative identifier grammar.
                if db.is_empty()
                    || db.len() > crate::databases::MAX_NAME
                    || !db.bytes().all(|byte| {
                        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'
                    })
                {
                    return Err(BackupError::Listing);
                }
            }
            databases.push(format!("{db}.sql"));
            continue;
        }
        return Err(BackupError::Listing);
    }
    if !has_manifest {
        return Err(BackupError::Listing);
    }
    databases.sort();
    databases.dedup();
    Ok(databases)
}

/// Validate that a database name belongs to a username (helper-side check).
pub fn validate_account_database(username: &str, name: &str) -> Result<(), BackupError> {
    crate::databases::validate_stored_name(username, name)
        .map(|_| ())
        .map_err(|_| BackupError::Manifest)
}

/// Validate an explicit backup archive path under a user's home.
pub fn normalize_archive_path(input: &str) -> Result<String, BackupError> {
    let path = normalize_relative_path(input)?;
    if path == BACKUP_DIR || path.starts_with(&format!("{BACKUP_DIR}/")) {
        return Ok(path);
    }
    // Imports may be uploaded anywhere under the home, but keep the filename
    // conservative and reject reserved/hidden `.r3panel` metadata paths.
    if path.starts_with(".r3panel/") {
        return Err(BackupError::Path);
    }
    Ok(path)
}

/// Format the deterministic manifest document for a backup job.
pub fn manifest_json(
    username: &str,
    created_at: i64,
    databases: &[String],
) -> Result<String, BackupError> {
    hosting::validate_username(username).map_err(|_| BackupError::Manifest)?;
    let mut sorted: Vec<String> = databases.to_vec();
    sorted.sort();
    sorted.dedup();
    for db in &sorted {
        validate_account_database(username, db)?;
    }
    serde_json::to_string_pretty(&serde_json::json!({
        "format": ARCHIVE_FORMAT,
        "version": ARCHIVE_VERSION,
        "username": username,
        "created_at": created_at,
        "databases": sorted,
    }))
    .map(|mut text| {
        text.push('\n');
        text
    })
    .map_err(|_| BackupError::Manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_are_strict() {
        assert_eq!(
            normalize_relative_path("backups/export.tar.gz").unwrap(),
            "backups/export.tar.gz"
        );
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "a/../b",
            "a//b",
            "a/",
            "a b.tar.gz",
            "a\\b",
            "a\nb",
        ] {
            assert!(normalize_relative_path(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn manifests_and_listings_are_validated() {
        let manifest = manifest_json("shop", 10, &["shop_db".to_string()]).unwrap();
        let value: serde_json::Value = serde_json::from_str(&manifest).unwrap();
        assert_eq!(
            validate_manifest(&value, "shop").unwrap(),
            vec!["shop_db".to_string()]
        );
        assert!(validate_manifest(&value, "other").is_err());
        let listing =
            "manifest.json\ndatabases/\ndatabases/shop_db.sql\nhome/\n./\nhome/public_html/index.php\n";
        assert_eq!(
            validate_archive_listing(listing).unwrap(),
            vec!["shop_db.sql".to_string()]
        );
        assert!(validate_archive_listing("manifest.json\n../evil\n").is_err());
        assert!(validate_archive_listing("manifest.json\n/etc/passwd\n").is_err());
        assert!(validate_archive_listing("home/index.php\n").is_err());
    }

    #[test]
    fn archive_paths_are_derived_under_the_backup_dir() {
        let path = archive_path_for_job(7, 100);
        assert!(path.starts_with(".r3panel/backups/"));
        assert!(normalize_archive_path(&path).is_ok());
        assert!(normalize_archive_path(".r3panel/other").is_err());
    }
}
