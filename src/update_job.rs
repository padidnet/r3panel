//! Validation and bounded strings for control-plane update jobs.

/// Maximum accepted version text length.
pub const MAX_VERSION_LEN: usize = 32;
/// Maximum progress stage length stored on a job.
pub const MAX_STAGE_LEN: usize = 64;
/// Maximum error detail length stored on a job.
pub const MAX_ERROR_LEN: usize = 512;
/// Maximum backup directory path length stored on a job.
pub const MAX_BACKUP_LEN: usize = 512;
/// Maximum terminal log message length stored on a job.
pub const MAX_LOG_LEN: usize = 400;
/// Maximum terminal log lines returned for a job.
pub const MAX_LOG_LINES: u32 = 200;

/// Validate a release version (`X.Y.Z`, numeric components only).
pub fn validate_version(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() || value.len() > MAX_VERSION_LEN {
        return Err("version must be X.Y.Z (for example 0.9.1)".to_string());
    }
    let mut parts = value.split('.');
    let (Some(major), Some(minor), Some(patch), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err("version must be X.Y.Z (for example 0.9.1)".to_string());
    };
    for part in [major, minor, patch] {
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("version must be X.Y.Z (for example 0.9.1)".to_string());
        }
    }
    Ok(value.to_string())
}

/// Parse a validated numeric release version.
pub fn parse_version(value: &str) -> Option<(u64, u64, u64)> {
    let mut parts = value.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Whether `candidate` is a strictly newer numeric version than `current`.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (
        parse_version(candidate.trim()),
        parse_version(current.trim()),
    ) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

/// Bound a single-line value by replacing control characters and truncating.
pub fn single_line(value: &str, max: usize) -> String {
    let mut bounded = String::new();
    for character in value.chars() {
        if bounded.len() + character.len_utf8() > max {
            break;
        }
        if character.is_control() {
            if !bounded.ends_with(' ') {
                bounded.push(' ');
            }
        } else {
            bounded.push(character);
        }
    }
    bounded.trim().to_string()
}

/// Validate a backup directory value: empty or an absolute non-control path.
pub fn validate_backup_dir(value: &str) -> Result<String, String> {
    if value.chars().any(char::is_control) {
        return Err("backup directory is invalid".to_string());
    }
    let value = value.trim();
    if value.is_empty() {
        return Ok(String::new());
    }
    if value.len() > MAX_BACKUP_LEN {
        return Err("backup directory is invalid".to_string());
    }
    if !value.starts_with('/') || value.split('/').any(|part| part == "..") {
        return Err("backup directory must be an absolute path".to_string());
    }
    Ok(value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_strict_numeric_versions() {
        assert_eq!(validate_version("0.9.1").unwrap(), "0.9.1");
        assert_eq!(validate_version("12.345.6").unwrap(), "12.345.6");
        for value in [
            "",
            "v0.9.1",
            "0.9",
            "0.9.1.2",
            "0.9.x",
            "0.9.1-rc1",
            " 0.9.1 x ",
        ] {
            assert!(validate_version(value).is_err(), "{value:?}");
        }
    }

    #[test]
    fn compares_numeric_versions() {
        assert!(is_newer("0.12.0", "0.11.0"));
        assert!(is_newer("0.11.10", "0.11.2"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(!is_newer("0.11.0", "0.11.0"));
        assert!(!is_newer("0.10.10", "0.11.0"));
        assert!(!is_newer("bad", "0.11.0"));
    }

    #[test]
    fn bounds_stage_error_and_backup_values() {
        let long = "x".repeat(MAX_ERROR_LEN + 100);
        assert_eq!(single_line(&long, MAX_ERROR_LEN).len(), MAX_ERROR_LEN);
        assert_eq!(single_line("a\nb\tc", 64), "a b c");
        assert_eq!(validate_backup_dir("").unwrap(), "");
        assert_eq!(
            validate_backup_dir("/var/backups/r3panel/updates/1").unwrap(),
            "/var/backups/r3panel/updates/1"
        );
        for value in ["relative/path", "/tmp/../etc", "/tmp/\n"] {
            assert!(validate_backup_dir(value).is_err(), "{value:?}");
        }
    }
}
