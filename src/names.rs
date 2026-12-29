//! Canonical names for every object r3panel creates.
//!
//! The immutable username is the OS account key; numeric `users.id` remains an
//! internal UID/GID and relational key but never appears in a system name.
//! `src/names.rs` is the only place that builds a path, unit or socket name.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Namespace prefix shared by every service object.
pub const NAMESPACE: &str = "r3panel";

/// Over-limit marker file in a user's runtime directory.
pub const BANDWIDTH_LIMITED_FILE: &str = "bandwidth-limited";

/// Group that may connect to user FastCGI/file sockets.
pub const WEB_GROUP: &str = "r3panel-web";

/// Static sshd group for chrooted internal-sftp only accounts.
pub const SFTP_GROUP: &str = "r3panel-sftp";

/// Static sshd group for interactive shell accounts.
pub const SSH_GROUP: &str = "r3panel-ssh";

/// Directory holding named network namespaces.
pub const NETNS_DIR: &str = "/run/netns";

/// Directory holding shared/isolated php-fpm listening sockets.
pub const PHP_SOCKET_DIR: &str = "/run/php";

/// Lowest uid used by the deterministic veth subnet allocator.
const VETH_UID_MIN: u32 = 20_000;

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

/// Legacy per-user FastCGI socket path retained for compatibility only.
///
/// New shared and isolated pools bind the unified versioned path from
/// [`php_socket`]; nothing in the helper writes this legacy socket.
pub fn socket(run: &Path, username: &str) -> PathBuf {
    run_dir(run, username).join("web.sock")
}

/// Unified PHP-FPM socket used by both shared and isolated pools:
/// `/run/php/php<version>-fpm-<username>.sock`.
///
/// The `_run_dir` parameter is accepted for call-site compatibility; the path
/// is deliberately fixed so switching php_mode requires no nginx change.
pub fn php_socket(_run: &Path, username: &str, php: &str) -> PathBuf {
    PathBuf::from(PHP_SOCKET_DIR).join(format!("php{php}-fpm-{username}.sock"))
}

/// Socket selected for a domain's PHP version.
pub fn domain_socket(_run: &Path, username: &str, domain_php: &str, _user_php: &str) -> PathBuf {
    php_socket(Path::new(PHP_SOCKET_DIR), username, domain_php)
}

/// Network namespace name for a user: `r3panel-<username>`.
pub fn netns_name(username: &str) -> String {
    format!("{NAMESPACE}-{username}")
}

/// Named network namespace path: `/run/netns/r3panel-<username>`.
pub fn netns_path(username: &str) -> PathBuf {
    Path::new(NETNS_DIR).join(netns_name(username))
}

/// Host-side veth interface name (`r3h<uid>`, strictly <= 15 chars).
pub fn veth_host_name(uid: u32) -> String {
    format!("r3h{uid}")
}

/// Netns-side veth interface name (`r3n<uid>`, strictly <= 15 chars).
pub fn veth_ns_name(uid: u32) -> String {
    format!("r3n{uid}")
}

/// Deterministic per-uid `/30` address plan inside `10.200.0.0/16`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VethSubnet {
    /// Network address (`10.200.x.y`), the `/30` base.
    pub network: String,
    /// Host-side veth address (`.1`), also the user's default gateway.
    pub host_ip: String,
    /// Netns-side veth address (`.2`).
    pub user_ip: String,
    /// Prefix length (`30`).
    pub prefix: u8,
}

impl VethSubnet {
    /// Host veth address in CIDR notation.
    pub fn host_cidr(&self) -> String {
        format!("{}/{}", self.host_ip, self.prefix)
    }

    /// Netns veth address in CIDR notation.
    pub fn user_cidr(&self) -> String {
        format!("{}/{}", self.user_ip, self.prefix)
    }
}

/// Deterministic `/30` subnet for a uid inside `10.200.0.0/16`.
///
/// The `/16` contains 16,384 non-overlapping `/30` blocks; ids wrap modulo
/// that space so the mapping is pure and stable for the whole uid range.
pub fn veth_subnet(uid: u32) -> VethSubnet {
    let index = uid.saturating_sub(VETH_UID_MIN) % 16_384;
    let third = (index / 64) as u8;
    let fourth = ((index % 64) * 4) as u8;
    VethSubnet {
        network: format!("10.200.{third}.{fourth}"),
        host_ip: format!("10.200.{third}.{}", fourth + 1),
        user_ip: format!("10.200.{third}.{}", fourth + 2),
        prefix: 30,
    }
}

/// Stable root-side certificate directory name for a canonical hostname.
pub fn tls_domain_id(host: &str) -> String {
    Sha256::digest(host.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Per-user isolated PHP-FPM service: `r3panel-php-<username>-<ver>.service`.
pub fn isolated_php_service(username: &str, php: &str) -> String {
    format!("{NAMESPACE}-php-{username}-{php}.service")
}

/// Per-user isolated PHP configuration directory:
/// `/etc/r3panel/php/<username>-<ver>`.
pub fn isolated_php_config_dir(username: &str, php: &str) -> PathBuf {
    PathBuf::from("/etc/r3panel/php").join(format!("{username}-{php}"))
}

/// Per-user isolated PHP extension scan directory:
/// `/etc/r3panel/php/<username>-<ver>/conf.d`.
pub fn isolated_php_conf_dir(username: &str, php: &str) -> PathBuf {
    isolated_php_config_dir(username, php).join("conf.d")
}

/// Per-user app service: `r3panel-app-<username>-<app>.service`.
pub fn app_service(username: &str, app: &str) -> String {
    format!("{NAMESPACE}-app-{username}-{app}.service")
}

/// Per-user app log directory: `<app_log_dir>/<username>`.
pub fn app_log_dir(log_root: &Path, username: &str) -> PathBuf {
    log_root.join(username)
}

/// Per-user app log path: `<app_log_dir>/<username>/<app>.log`.
pub fn app_log_in(log_root: &Path, username: &str, app: &str) -> PathBuf {
    app_log_dir(log_root, username).join(format!("{app}.log"))
}

/// Per-user environment-file directory under the runtime tree.
pub fn app_env_dir(run: &Path, username: &str) -> PathBuf {
    run_dir(run, username).join("env")
}

/// Per-user app environment file: `<run>/<username>/env/<app>.env`.
pub fn app_env_file(run: &Path, username: &str, app: &str) -> PathBuf {
    app_env_dir(run, username).join(format!("{app}.env"))
}

/// Per-user app restart/apply stamp file.
pub fn app_stamp(run: &Path, username: &str, app: &str) -> PathBuf {
    run_dir(run, username)
        .join("apps")
        .join(format!("{app}.stamp"))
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
            PathBuf::from("/run/php/php8.5-fpm-shop.sock")
        );
        assert_eq!(
            domain_socket(Path::new("/run/r3panel"), "shop", "8.2", "8.2"),
            PathBuf::from("/run/php/php8.2-fpm-shop.sock")
        );
        assert_eq!(
            domain_socket(Path::new("/run/r3panel"), "shop", "8.5", "8.2"),
            PathBuf::from("/run/php/php8.5-fpm-shop.sock")
        );
        assert_eq!(
            isolated_php_conf_dir("shop", "8.2"),
            PathBuf::from("/etc/r3panel/php/shop-8.2/conf.d")
        );
        assert_eq!(
            app_log_in(Path::new("/var/log/r3panel/apps"), "shop", "bot"),
            PathBuf::from("/var/log/r3panel/apps/shop/bot.log")
        );
        assert_eq!(
            app_env_file(Path::new("/run/r3panel"), "shop", "bot"),
            PathBuf::from("/run/r3panel/shop/env/bot.env")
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
        assert_eq!(
            isolated_php_service("shop", "8.2"),
            "r3panel-php-shop-8.2.service"
        );
        assert_eq!(app_service("shop", "bot"), "r3panel-app-shop-bot.service");
        assert_eq!(netns_name("shop"), "r3panel-shop");
        assert_eq!(netns_path("shop"), PathBuf::from("/run/netns/r3panel-shop"));
    }

    #[test]
    fn veth_names_and_subnets_are_deterministic_and_bounded() {
        let first = veth_subnet(30_000);
        let next = veth_subnet(30_001);
        assert_eq!(veth_host_name(30_000), "r3h30000");
        assert_eq!(veth_ns_name(30_000), "r3n30000");
        assert!(veth_host_name(59_999).len() <= 15);
        assert_eq!(first.network, "10.200.156.64");
        assert_eq!(first.host_ip, "10.200.156.65");
        assert_eq!(first.user_ip, "10.200.156.66");
        assert_eq!(first.host_cidr(), "10.200.156.65/30");
        assert_eq!(next.host_ip, "10.200.156.69");
        assert_eq!(veth_subnet(30_000), first);
        for uid in [20_000, 30_000, 59_999, 60_000] {
            let subnet = veth_subnet(uid);
            assert!(subnet.network.starts_with("10.200."));
            assert!(
                subnet.host_ip.ends_with(".1")
                    || subnet
                        .host_ip
                        .rsplit('.')
                        .next()
                        .unwrap()
                        .parse::<u8>()
                        .unwrap()
                        % 4
                        == 1
            );
        }
    }
}
