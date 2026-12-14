//! Canonical names for every object r3panel creates.
//!
//! `r3panel` is the fixed namespace and the immutable tenant id is the only
//! variable. Usernames are labels and never appear here. The separator follows
//! the target grammar: `/` for paths, `_` for SQL and Unix names, `-`/`@` for
//! systemd. These functions are the single source of truth; no other module may
//! build a tenant name by hand.

use std::path::{Path, PathBuf};

/// Namespace prefix shared by every system object.
pub const NAMESPACE: &str = "r3panel";

/// Group that may connect to tenant FastCGI sockets.
pub const WEB_GROUP: &str = "r3panel-web";

/// Tenant file tree: `<root>/<id>`.
pub fn home(root: &Path, id: i64) -> PathBuf {
    root.join(id.to_string())
}

/// Tenant runtime directory: `<run>/<id>`.
pub fn run_dir(run: &Path, id: i64) -> PathBuf {
    run.join(id.to_string())
}

/// Tenant readiness marker: `<run>/<id>/ready`.
pub fn ready(run: &Path, id: i64) -> PathBuf {
    run_dir(run, id).join("ready")
}

/// Tenant FastCGI socket: `<run>/<id>/web.sock`.
pub fn socket(run: &Path, id: i64) -> PathBuf {
    run_dir(run, id).join("web.sock")
}

/// Sockets for a PHP version: `web.sock` for the user's default PHP, else
/// `web-<version>.sock`.
pub fn php_socket(run: &Path, id: i64, php: &str) -> PathBuf {
    run_dir(run, id).join(format!("web-{php}.sock"))
}

/// Socket selected for a domain's PHP version relative to the user default.
pub fn domain_socket(run: &Path, id: i64, domain_php: &str, user_php: &str) -> PathBuf {
    if domain_php == user_php {
        socket(run, id)
    } else {
        php_socket(run, id, domain_php)
    }
}

/// Public file-access socket: `<run>/<id>/files.sock`.
pub fn files_socket(run: &Path, id: i64) -> PathBuf {
    run_dir(run, id).join("files.sock")
}

/// Tenant-private backend directory for Dufs: `<run>/<id>/dufs`.
pub fn files_backend_dir(run: &Path, id: i64) -> PathBuf {
    run_dir(run, id).join("dufs")
}

/// Dufs backend socket: `<run>/<id>/dufs/dufs.sock`.
pub fn files_backend_socket(run: &Path, id: i64) -> PathBuf {
    files_backend_dir(run, id).join("dufs.sock")
}

/// Root-owned per-tenant authorized_keys file name: `r3panel_<id>`.
pub fn authorized_keys_file(directory: &Path, id: i64) -> PathBuf {
    directory.join(unix_user(id))
}

/// Unix user owning the tenant tree: `r3panel_<id>`. The id is also the uid.
pub fn unix_user(id: i64) -> String {
    format!("{NAMESPACE}_{id}")
}

/// Tenant database: `r3panel_<id>`.
pub fn database(id: i64) -> String {
    format!("{NAMESPACE}_{id}")
}

/// Tenant database user: `r3panel_<id>`; identical to the Unix user so MariaDB
/// `unix_socket` authentication can map uid to account.
pub fn database_user(id: i64) -> String {
    unix_user(id)
}

/// Always-on Dufs service unit: `r3panel-dufs@<id>.service`.
pub fn dufs_service(id: i64) -> String {
    format!("{NAMESPACE}-dufs@{id}.service")
}

/// Socket-activated nginx-facing proxy socket: `r3panel-files@<id>.socket`.
pub fn files_socket_unit(id: i64) -> String {
    format!("{NAMESPACE}-files@{id}.socket")
}

/// Socket-activated nginx-facing proxy service: `r3panel-files@<id>.service`.
pub fn files_proxy_service(id: i64) -> String {
    format!("{NAMESPACE}-files@{id}.service")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_carry_the_id_unchanged() {
        assert_eq!(
            home(Path::new("/srv/r3panel"), 30000),
            PathBuf::from("/srv/r3panel/30000")
        );
        assert_eq!(
            socket(Path::new("/run/r3panel"), 30000),
            PathBuf::from("/run/r3panel/30000/web.sock")
        );
        assert_eq!(
            files_socket(Path::new("/run/r3panel"), 30000),
            PathBuf::from("/run/r3panel/30000/files.sock")
        );
        assert_eq!(
            php_socket(Path::new("/run/r3panel"), 30000, "8.5"),
            PathBuf::from("/run/r3panel/30000/web-8.5.sock")
        );
        assert_eq!(
            domain_socket(Path::new("/run/r3panel"), 30000, "8.2", "8.2"),
            PathBuf::from("/run/r3panel/30000/web.sock")
        );
        assert_eq!(
            domain_socket(Path::new("/run/r3panel"), 30000, "8.5", "8.2"),
            PathBuf::from("/run/r3panel/30000/web-8.5.sock")
        );
        assert_eq!(
            files_backend_socket(Path::new("/run/r3panel"), 30000),
            PathBuf::from("/run/r3panel/30000/dufs/dufs.sock")
        );
        assert_eq!(
            authorized_keys_file(Path::new("/etc/r3panel/authorized_keys"), 30000),
            PathBuf::from("/etc/r3panel/authorized_keys/r3panel_30000")
        );
    }

    #[test]
    fn unix_and_database_users_are_identical() {
        assert_eq!(unix_user(30000), "r3panel_30000");
        assert_eq!(database_user(30000), unix_user(30000));
    }

    #[test]
    fn units_follow_the_contract() {
        assert_eq!(database(30000), "r3panel_30000");
        assert_eq!(dufs_service(30000), "r3panel-dufs@30000.service");
        assert_eq!(files_socket_unit(30000), "r3panel-files@30000.socket");
        assert_eq!(files_proxy_service(30000), "r3panel-files@30000.service");
    }
}
