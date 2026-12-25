//! Canonical names for every object r3panel creates.
//!
//! The immutable username is the OS account key; numeric `users.id` remains an
//! internal UID/GID and relational key but never appears in a system name.
//! `src/names.rs` is the only place that builds a path, unit or socket name.

use std::path::{Path, PathBuf};

/// Namespace prefix shared by every service object.
pub const NAMESPACE: &str = "r3panel";

/// Over-limit marker file in a user's runtime directory.
pub const BANDWIDTH_LIMITED_FILE: &str = "bandwidth-limited";

/// Group that may connect to user FastCGI/file sockets.
pub const WEB_GROUP: &str = "r3panel-web";

/// User home: `<root>/<username>`.
pub fn home(root: &Path, username: &str) -> PathBuf {
    root.join(username)
}

/// User runtime directory: `<run>/<username>`.
pub fn run_dir(run: &Path, username: &str) -> PathBuf {
    run.join(username)
}

/// User readiness marker: `<run>/<username>/ready`.
pub fn ready(run: &Path, username: &str) -> PathBuf {
    run_dir(run, username).join("ready")
}

/// Per-user HTTP-only over-limit marker.
pub fn bandwidth_limited(run: &Path, username: &str) -> PathBuf {
    run_dir(run, username).join(BANDWIDTH_LIMITED_FILE)
}

/// Default FastCGI socket: `<run>/<username>/web.sock`.
pub fn socket(run: &Path, username: &str) -> PathBuf {
    run_dir(run, username).join("web.sock")
}

/// Sockets for a non-default PHP version: `<run>/<username>/web-<version>.sock`.
pub fn php_socket(run: &Path, username: &str, php: &str) -> PathBuf {
    run_dir(run, username).join(format!("web-{php}.sock"))
}

/// Socket selected for a domain's PHP version relative to the user default.
pub fn domain_socket(run: &Path, username: &str, domain_php: &str, user_php: &str) -> PathBuf {
    if domain_php == user_php {
        socket(run, username)
    } else {
        php_socket(run, username, domain_php)
    }
}

/// Public file-access socket: `<run>/<username>/files.sock`.
pub fn files_socket(run: &Path, username: &str) -> PathBuf {
    run_dir(run, username).join("files.sock")
}

/// User-private backend directory for Dufs: `<run>/<username>/dufs`.
pub fn files_backend_dir(run: &Path, username: &str) -> PathBuf {
    run_dir(run, username).join("dufs")
}

/// Dufs backend socket: `<run>/<username>/dufs/dufs.sock`.
pub fn files_backend_socket(run: &Path, username: &str) -> PathBuf {
    files_backend_dir(run, username).join("dufs.sock")
}

/// Root-owned per-user authorized_keys file name: `<username>`.
pub fn authorized_keys_file(directory: &Path, username: &str) -> PathBuf {
    directory.join(username)
}

/// Unix user owning the user tree; this is the immutable username itself.
pub fn unix_user(username: &str) -> String {
    username.to_string()
}

/// MariaDB unix_socket account; identical to the Unix username.
pub fn database_user(username: &str) -> String {
    username.to_string()
}

/// Optional per-database password account derived from the full database name.
///
/// The `r3panel_db_` prefix cannot collide with a hosting username because
/// usernames starting with `r3panel_` are reserved. MariaDB identifiers allow
/// up to 80 characters: 11 + 64 = 75.
pub fn database_password_user(database_name: &str) -> String {
    format!("r3panel_db_{database_name}")
}

/// Always-on Dufs service unit: `r3panel-dufs@<username>.service`.
pub fn dufs_service(username: &str) -> String {
    format!("{NAMESPACE}-dufs@{username}.service")
}

/// Socket-activated nginx-facing proxy socket: `r3panel-files@<username>.socket`.
pub fn files_socket_unit(username: &str) -> String {
    format!("{NAMESPACE}-files@{username}.socket")
}

/// Socket-activated nginx-facing proxy service: `r3panel-files@<username>.service`.
pub fn files_proxy_service(username: &str) -> String {
    format!("{NAMESPACE}-files@{username}.service")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_carry_the_username_unchanged() {
        assert_eq!(
            home(Path::new("/home"), "shop"),
            PathBuf::from("/home/shop")
        );
        assert_eq!(
            socket(Path::new("/run/r3panel"), "shop"),
            PathBuf::from("/run/r3panel/shop/web.sock")
        );
        assert_eq!(
            files_socket(Path::new("/run/r3panel"), "shop"),
            PathBuf::from("/run/r3panel/shop/files.sock")
        );
        assert_eq!(
            bandwidth_limited(Path::new("/run/r3panel"), "shop"),
            PathBuf::from("/run/r3panel/shop/bandwidth-limited")
        );
        assert_eq!(
            files_backend_socket(Path::new("/run/r3panel"), "shop"),
            PathBuf::from("/run/r3panel/shop/dufs/dufs.sock")
        );
        assert_eq!(
            authorized_keys_file(Path::new("/etc/r3panel/authorized_keys"), "shop"),
            PathBuf::from("/etc/r3panel/authorized_keys/shop")
        );
        assert_eq!(
            php_socket(Path::new("/run/r3panel"), "shop", "8.5"),
            PathBuf::from("/run/r3panel/shop/web-8.5.sock")
        );
        assert_eq!(
            domain_socket(Path::new("/run/r3panel"), "shop", "8.2", "8.2"),
            PathBuf::from("/run/r3panel/shop/web.sock")
        );
        assert_eq!(
            domain_socket(Path::new("/run/r3panel"), "shop", "8.5", "8.2"),
            PathBuf::from("/run/r3panel/shop/web-8.5.sock")
        );
    }

    #[test]
    fn unix_and_database_users_are_the_username() {
        assert_eq!(unix_user("shop"), "shop");
        assert_eq!(database_user("shop"), "shop");
        assert_eq!(database_password_user("shop_db"), "r3panel_db_shop_db");
        assert!(database_password_user(&format!("shop_{}", "a".repeat(59))).len() <= 80);
    }

    #[test]
    fn units_follow_the_contract() {
        assert_eq!(dufs_service("shop"), "r3panel-dufs@shop.service");
        assert_eq!(files_socket_unit("shop"), "r3panel-files@shop.socket");
        assert_eq!(files_proxy_service("shop"), "r3panel-files@shop.service");
    }
}
