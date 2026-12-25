//! One-time OS shadow password handoff from the panel to the root helper.
//!
//! The panel stores only argon2id hashes in SQLite. When a panel password is
//! created or changed and password SSH/SFTP is enabled, the plaintext is
//! written to a root-helper-consumed file under `<run_dir>/os-passwords/`
//! (directory `0700`, file `0600`, named by numeric user id). The root helper
//! feeds it to `chpasswd` over stdin and deletes the file; plaintext is never
//! persisted in SQLite, logged, or left behind after successful convergence.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::{auth, hosting};

/// Directory under `run_dir` holding pending OS password secrets.
pub const DIR: &str = "os-passwords";

/// OS password staging failure. Messages never contain secret material.
#[derive(Debug)]
pub enum OsPasswordError {
    /// Filesystem error.
    Io(std::io::Error),
    /// The staging directory or file has unsafe type/permissions.
    Insecure,
    /// User id or password is invalid for OS handoff.
    Invalid,
}

impl fmt::Display for OsPasswordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "os password: {error}"),
            Self::Insecure => write!(f, "os password staging path is unsafe"),
            Self::Invalid => write!(f, "os password value or user id is invalid"),
        }
    }
}

impl std::error::Error for OsPasswordError {}

impl From<std::io::Error> for OsPasswordError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// Staging directory for one run directory.
pub fn dir(run_dir: &Path) -> PathBuf {
    run_dir.join(DIR)
}

fn ensure_dir(run_dir: &Path) -> Result<PathBuf, OsPasswordError> {
    let dir = run_dir.join(DIR);
    match fs::symlink_metadata(&dir) {
        Ok(metadata) => {
            if !metadata.is_dir() || metadata.file_type().is_symlink() {
                return Err(OsPasswordError::Insecure);
            }
            if metadata.permissions().mode() & 0o777 != 0o700 {
                fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(&dir)?;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        }
        Err(error) => return Err(OsPasswordError::Io(error)),
    }
    Ok(dir)
}

/// Stage one OS password secret for `user_id` for the next helper reconcile.
pub fn stage(run_dir: &Path, user_id: i64, password: &str) -> Result<(), OsPasswordError> {
    hosting::validate_id(user_id).map_err(|_| OsPasswordError::Invalid)?;
    if password.is_empty()
        || password.len() > auth::MAX_PASSWORD
        || password
            .bytes()
            .any(|byte| byte == 0 || byte == b'\n' || byte == b'\r')
    {
        return Err(OsPasswordError::Invalid);
    }
    let dir = ensure_dir(run_dir)?;
    let name = user_id.to_string();
    let temporary = format!(".{name}.tmp");
    for _ in 0..2 {
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(dir.join(&temporary))
        {
            Ok(mut file) => {
                file.write_all(password.as_bytes())?;
                file.sync_all()?;
                fs::rename(dir.join(&temporary), dir.join(&name))?;
                return Ok(());
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                fs::remove_file(dir.join(&temporary))?;
            }
            Err(error) => return Err(OsPasswordError::Io(error)),
        }
    }
    Err(OsPasswordError::Invalid)
}

/// Remove a staged secret (used when the panel-side update fails).
pub fn clear(run_dir: &Path, user_id: i64) {
    let _ = fs::remove_file(dir(run_dir).join(user_id.to_string()));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_run(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("r3panel-ospw-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn stage_creates_private_file_and_overwrites_atomically() {
        let run = temp_run("stage");
        stage(&run, 30_000, "first secret value").unwrap();
        let path = dir(&run).join("30000");
        assert_eq!(fs::read(&path).unwrap(), b"first secret value");
        let metadata = fs::metadata(&path).unwrap();
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        let dir_metadata = fs::metadata(dir(&run)).unwrap();
        assert_eq!(dir_metadata.permissions().mode() & 0o777, 0o700);
        stage(&run, 30_000, "second secret value").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second secret value");
        clear(&run, 30_000);
        assert!(!path.exists());
    }

    #[test]
    fn stage_rejects_bad_ids_and_line_breaking_passwords() {
        let run = temp_run("invalid");
        assert!(matches!(
            stage(&run, 1, "long enough secret"),
            Err(OsPasswordError::Invalid)
        ));
        assert!(matches!(
            stage(&run, 30_000, "line\nbreak"),
            Err(OsPasswordError::Invalid)
        ));
        assert!(matches!(
            stage(&run, 30_000, "line\rbreak"),
            Err(OsPasswordError::Invalid)
        ));
    }
}
