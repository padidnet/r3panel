//! The panel-to-helper queue contract.
//!
//! The unprivileged panel never calls the privileged helper. It writes one
//! small file per tenant into `<run_dir>/queue/` and systemd starts the helper.
//!
//! Contract:
//!
//! - file name: `<tenant id>.req`, decimal id inside the tenant range;
//! - content: the id and a newline, at most 64 bytes;
//! - the file is a regular file, never a symlink;
//! - it is written to a temporary name and renamed, so the helper never sees a
//!   partial request;
//! - it carries no command: the helper reads the desired state from SQLite.
//!
//! Duplicate requests coalesce: the same id is the same file name.
//!
//! The separate empty `update.req` marker only wakes the helper for a pending
//! row in SQLite; it carries no command, version or path payload.

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::hosting;

/// Request file suffix.
const SUFFIX: &str = ".req";
/// Empty update-job trigger marker file name.
pub const UPDATE_REQUEST: &str = "update.req";
/// Empty latest-version check trigger marker file name.
pub const UPDATE_CHECK_REQUEST: &str = "update-check.req";
/// Maximum accepted request file size.
const MAX_REQUEST_BYTES: u64 = 64;
/// Queue directory mode.
const QUEUE_MODE: u32 = 0o700;

/// Queue directory for a run directory.
pub fn dir(run_dir: &Path) -> PathBuf {
    run_dir.join("queue")
}

fn ensure_queue_dir(queue: &Path) -> io::Result<()> {
    match fs::create_dir(queue) {
        Ok(()) => fs::set_permissions(queue, fs::Permissions::from_mode(QUEUE_MODE)),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

/// Enqueue a tenant id, replacing any existing request for it.
pub fn enqueue(run_dir: &Path, id: i64) -> io::Result<PathBuf> {
    hosting::validate_id(id)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "tenant id"))?;
    let queue = dir(run_dir);
    ensure_queue_dir(&queue)?;

    let target = queue.join(format!("{id}{SUFFIX}"));
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = queue.join(format!(".{id}.{nonce}.tmp"));

    {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        writeln!(file, "{id}")?;
        file.sync_all()?;
    }
    fs::rename(&temp, &target)?;
    Ok(target)
}

fn write_marker(run_dir: &Path, name: &str, temp_prefix: &str) -> io::Result<()> {
    let queue = dir(run_dir);
    ensure_queue_dir(&queue)?;
    let target = queue.join(name);
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = queue.join(format!(".{temp_prefix}.{nonce}.tmp"));
    {
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        file.sync_all()?;
    }
    fs::rename(&temp, &target)?;
    Ok(())
}

fn marker_requested(run_dir: &Path, name: &str) -> io::Result<bool> {
    match fs::symlink_metadata(dir(run_dir).join(name)) {
        Ok(metadata) => Ok(!metadata.file_type().is_dir()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn remove_marker(run_dir: &Path, name: &str) -> io::Result<()> {
    let path = dir(run_dir).join(name);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_dir() => Ok(()),
        Ok(_) => match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Request helper update work by writing the empty trigger marker. The helper
/// reads the validated target version and state from SQLite.
pub fn request_update(run_dir: &Path) -> io::Result<()> {
    write_marker(run_dir, UPDATE_REQUEST, "update")
}

/// Whether the update marker exists (regular file or unexpected entry); the
/// helper only reads job state from SQLite and never follows the marker.
pub fn update_requested(run_dir: &Path) -> io::Result<bool> {
    marker_requested(run_dir, UPDATE_REQUEST)
}

/// Remove the update marker, ignoring a missing entry or a caller-created dir.
pub fn remove_update_request(run_dir: &Path) -> io::Result<()> {
    remove_marker(run_dir, UPDATE_REQUEST)
}

/// Request a helper-backed latest-version check via an empty marker.
pub fn request_update_check(run_dir: &Path) -> io::Result<()> {
    write_marker(run_dir, UPDATE_CHECK_REQUEST, "update-check")
}

/// Whether the latest-version check marker exists.
pub fn update_check_requested(run_dir: &Path) -> io::Result<bool> {
    marker_requested(run_dir, UPDATE_CHECK_REQUEST)
}

/// Remove the latest-version check marker.
pub fn remove_update_check_request(run_dir: &Path) -> io::Result<()> {
    remove_marker(run_dir, UPDATE_CHECK_REQUEST)
}

/// File-operation request suffix in the private queue directory.
pub const FILE_OPERATION_SUFFIX: &str = ".fop";
/// File-operation result suffix in the private queue directory.
pub const FILE_OPERATION_RESULT_SUFFIX: &str = ".fres";

/// Validate a file-operation id (random lowercase hex, bounded).
pub fn valid_file_operation_id(id: &str) -> bool {
    (16..=64).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Write one atomic file-operation request into the queue directory.
pub fn request_file_operation(run_dir: &Path, id: &str, payload: &str) -> io::Result<()> {
    if !valid_file_operation_id(id) || payload.len() > 4096 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "file operation request",
        ));
    }
    let queue = dir(run_dir);
    ensure_queue_dir(&queue)?;
    let target = queue.join(format!("{id}{FILE_OPERATION_SUFFIX}"));
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = queue.join(format!(".{id}.{nonce}.tmp"));
    {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        file.write_all(payload.as_bytes())?;
        file.sync_all()?;
    }
    fs::rename(&temp, &target)?;
    Ok(())
}

/// Read and remove a file-operation result, ignoring missing/non-regular files.
pub fn take_file_operation_result(run_dir: &Path, id: &str) -> io::Result<Option<String>> {
    if !valid_file_operation_id(id) {
        return Ok(None);
    }
    let queue = dir(run_dir);
    let path = queue.join(format!("{id}{FILE_OPERATION_RESULT_SUFFIX}"));
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !metadata.file_type().is_file() || metadata.len() > 4096 {
        let _ = fs::remove_file(&path);
        return Ok(None);
    }
    let bytes = fs::read(&path)?;
    let _ = fs::remove_file(&path);
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "file operation result"))
}

/// Read a file-operation request name, returning validated ids.
pub fn file_operation_requests(run_dir: &Path) -> io::Result<Vec<String>> {
    let queue = dir(run_dir);
    let entries = match fs::read_dir(&queue) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut ids = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(id) = name.strip_suffix(FILE_OPERATION_SUFFIX) else {
            continue;
        };
        if valid_file_operation_id(id) {
            ids.push(id.to_string());
        }
    }
    ids.sort();
    Ok(ids)
}

/// Empty marker requesting a PHP-FPM config test and reload.
pub const PHP_RELOAD_REQUEST: &str = "php-reload.req";
/// Bounded result file written by the helper for a PHP-FPM reload request.
pub const PHP_RELOAD_RESULT: &str = "php-reload.result";

/// Request a helper-run PHP-FPM config test and reload.
pub fn request_php_reload(run_dir: &Path) -> io::Result<()> {
    write_marker(run_dir, PHP_RELOAD_REQUEST, "php-reload")
}

/// Whether a PHP-FPM reload marker is pending.
pub fn php_reload_requested(run_dir: &Path) -> io::Result<bool> {
    marker_requested(run_dir, PHP_RELOAD_REQUEST)
}

/// Remove the PHP-FPM reload marker.
pub fn remove_php_reload_request(run_dir: &Path) -> io::Result<()> {
    remove_marker(run_dir, PHP_RELOAD_REQUEST)
}

/// Read and remove the bounded PHP-FPM reload result, ignoring non-files.
pub fn take_php_reload_result(run_dir: &Path) -> io::Result<Option<String>> {
    let path = dir(run_dir).join(PHP_RELOAD_RESULT);
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !metadata.file_type().is_file() || metadata.len() > 4096 {
        let _ = fs::remove_file(&path);
        return Ok(None);
    }
    let bytes = fs::read(&path)?;
    let _ = fs::remove_file(&path);
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "php reload result"))
}

/// Parse a request file name, returning a validated tenant id.
///
/// This is the only place the file-name grammar lives, and it is fuzzed.
pub fn request_id(name: &str) -> Option<i64> {
    let stem = name.strip_suffix(SUFFIX)?;
    if stem.starts_with('.') {
        return None;
    }
    let id = stem.parse::<i64>().ok()?;
    hosting::validate_id(id).ok()?;
    Some(id)
}

/// List pending tenant ids in ascending order.
///
/// Anything that does not match the contract is ignored, including symlinks,
/// directories, oversized files and names outside the tenant id range.
pub fn pending(run_dir: &Path) -> io::Result<Vec<i64>> {
    let queue = dir(run_dir);
    let entries = match fs::read_dir(&queue) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut ids = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(stem) = name.strip_suffix(SUFFIX) else {
            continue;
        };
        if stem.starts_with('.') {
            continue;
        }
        let Ok(id) = stem.parse::<i64>() else {
            continue;
        };
        if hosting::validate_id(id).is_err() {
            continue;
        }
        let metadata = match fs::symlink_metadata(entry.path()) {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        if !metadata.file_type().is_file() || metadata.len() > MAX_REQUEST_BYTES {
            continue;
        }
        ids.push(id);
    }
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

/// Remove a request after it has been processed.
pub fn remove(run_dir: &Path, id: i64) -> io::Result<()> {
    match fs::remove_file(dir(run_dir).join(format!("{id}{SUFFIX}"))) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("r3panel-queue-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn enqueue_and_drain_round_trip() {
        let run = temp("round-trip");
        enqueue(&run, 30000).unwrap();
        enqueue(&run, 30001).unwrap();
        assert_eq!(pending(&run).unwrap(), vec![30000, 30001]);
        remove(&run, 30000).unwrap();
        assert_eq!(pending(&run).unwrap(), vec![30001]);
        remove(&run, 30001).unwrap();
        assert!(pending(&run).unwrap().is_empty());
    }

    #[test]
    fn duplicate_requests_coalesce() {
        let run = temp("coalesce");
        enqueue(&run, 30000).unwrap();
        enqueue(&run, 30000).unwrap();
        assert_eq!(pending(&run).unwrap(), vec![30000]);
        assert_eq!(fs::read_dir(dir(&run)).unwrap().count(), 1);
    }

    #[test]
    fn queue_is_private() {
        let run = temp("mode");
        enqueue(&run, 30000).unwrap();
        let mode = fs::metadata(dir(&run)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, QUEUE_MODE);
    }

    #[test]
    fn invalid_names_and_types_are_ignored() {
        let run = temp("invalid");
        enqueue(&run, 30000).unwrap();
        let queue = dir(&run);
        fs::write(queue.join("abc.req"), b"abc\n").unwrap();
        fs::write(queue.join("10000.req"), b"x\n").unwrap(); // outside the id range
        fs::write(queue.join("30002.req.bak"), b"x\n").unwrap();
        fs::create_dir(queue.join("30003.req")).unwrap();
        std::os::unix::fs::symlink(queue.join("30000.req"), queue.join("30004.req")).unwrap();
        assert_eq!(pending(&run).unwrap(), vec![30000]);
    }

    #[test]
    fn request_names_follow_the_contract() {
        assert_eq!(request_id("30000.req"), Some(30000));
        for name in [
            "30000",
            ".30000.req",
            "30000.req.tmp",
            "10000.req",
            "abc.req",
            "30000.req/",
            "",
        ] {
            assert_eq!(request_id(name), None, "{name}");
        }
    }

    #[test]
    fn update_request_marker_is_separate_from_tenant_queue() {
        let run = temp("update-marker");
        enqueue(&run, 30000).unwrap();
        assert!(!update_requested(&run).unwrap());
        request_update(&run).unwrap();
        assert!(update_requested(&run).unwrap());
        assert_eq!(pending(&run).unwrap(), vec![30000]);
        assert_eq!(
            fs::metadata(dir(&run).join(UPDATE_REQUEST)).unwrap().len(),
            0
        );
        remove_update_request(&run).unwrap();
        assert!(!update_requested(&run).unwrap());
        remove_update_request(&run).unwrap();
    }

    #[test]
    fn update_marker_rejects_symlinks_and_directories() {
        let run = temp("update-marker-invalid");
        let queue = dir(&run);
        fs::create_dir_all(&queue).unwrap();
        let target = queue.join("target");
        fs::write(&target, b"x").unwrap();
        std::os::unix::fs::symlink(&target, queue.join(UPDATE_REQUEST)).unwrap();
        assert!(update_requested(&run).unwrap());
        remove_update_request(&run).unwrap();
        assert!(!queue.join(UPDATE_REQUEST).exists());
        assert!(target.exists());
        fs::create_dir(queue.join(UPDATE_REQUEST)).unwrap();
        assert!(!update_requested(&run).unwrap());
        remove_update_request(&run).unwrap();
        assert!(queue.join(UPDATE_REQUEST).is_dir());
    }

    #[test]
    fn update_check_marker_is_separate_from_update_and_tenant_queues() {
        let run = temp("update-check-marker");
        enqueue(&run, 30000).unwrap();
        assert!(!update_check_requested(&run).unwrap());
        request_update_check(&run).unwrap();
        assert!(update_check_requested(&run).unwrap());
        assert!(!update_requested(&run).unwrap());
        assert_eq!(pending(&run).unwrap(), vec![30000]);
        assert_eq!(
            fs::metadata(dir(&run).join(UPDATE_CHECK_REQUEST))
                .unwrap()
                .len(),
            0
        );
        remove_update_check_request(&run).unwrap();
        assert!(!update_check_requested(&run).unwrap());
        remove_update_check_request(&run).unwrap();
    }

    #[test]
    fn missing_queue_is_empty() {
        let run = temp("missing");
        assert!(pending(&run).unwrap().is_empty());
    }
}
