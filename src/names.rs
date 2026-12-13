//! Canonical names for every object r3panel creates.
//!
//! `r3` is the fixed namespace and the tenant slug is the only variable. The
//! separator follows the target grammar: `/` for paths, `_` for SQL and Unix
//! names, `-`/`@` for systemd. These functions are the single source of truth;
//! no other module may build a tenant name by hand.

use std::path::{Path, PathBuf};

/// Namespace prefix shared by every system object.
pub const NAMESPACE: &str = "r3";

/// Group that may connect to tenant FastCGI sockets.
pub const WEB_GROUP: &str = "r3web";

/// Tenant file tree: `<root>/<slug>`.
pub fn tree(root: &Path, slug: &str) -> PathBuf {
    root.join(slug)
}

/// Tenant runtime directory: `<run>/<slug>`.
pub fn run_dir(run: &Path, slug: &str) -> PathBuf {
    run.join(slug)
}

/// Tenant FastCGI socket: `<run>/<slug>/web.sock`.
pub fn socket(run: &Path, slug: &str) -> PathBuf {
    run_dir(run, slug).join("web.sock")
}

/// Unix user owning the tenant tree: `r3_<slug>`.
pub fn unix_user(slug: &str) -> String {
    format!("{NAMESPACE}_{slug}")
}

/// Tenant database: `r3_<slug>`.
pub fn database(slug: &str) -> String {
    format!("{NAMESPACE}_{slug}")
}

/// Tenant database user: `r3_<slug>`; identical to the Unix user so MariaDB
/// `unix_socket` authentication can map uid to account.
pub fn database_user(slug: &str) -> String {
    unix_user(slug)
}

/// Cron timer unit: `r3-cron@<slug>.timer`.
pub fn cron_timer(slug: &str) -> String {
    format!("{NAMESPACE}-cron@{slug}.timer")
}

/// Cron service unit: `r3-cron@<slug>.service`.
pub fn cron_service(slug: &str) -> String {
    format!("{NAMESPACE}-cron@{slug}.service")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_carry_the_slug_unchanged() {
        assert_eq!(
            tree(Path::new("/srv/r3"), "shop"),
            PathBuf::from("/srv/r3/shop")
        );
        assert_eq!(
            socket(Path::new("/run/r3"), "8090600505"),
            PathBuf::from("/run/r3/8090600505/web.sock")
        );
    }

    #[test]
    fn unix_and_database_users_are_identical() {
        assert_eq!(unix_user("shop"), "r3_shop");
        assert_eq!(database_user("shop"), unix_user("shop"));
    }

    #[test]
    fn units_follow_the_contract() {
        assert_eq!(database("shop"), "r3_shop");
        assert_eq!(cron_timer("shop"), "r3-cron@shop.timer");
        assert_eq!(cron_service("shop"), "r3-cron@shop.service");
    }
}
