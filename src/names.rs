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
pub fn tree(root: &Path, id: i64) -> PathBuf {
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

/// Cron timer unit: `r3panel-cron@<id>.timer`.
pub fn cron_timer(id: i64) -> String {
    format!("{NAMESPACE}-cron@{id}.timer")
}

/// Cron service unit: `r3panel-cron@<id>.service`.
pub fn cron_service(id: i64) -> String {
    format!("{NAMESPACE}-cron@{id}.service")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_carry_the_id_unchanged() {
        assert_eq!(
            tree(Path::new("/srv/r3panel"), 30000),
            PathBuf::from("/srv/r3panel/30000")
        );
        assert_eq!(
            socket(Path::new("/run/r3panel"), 30000),
            PathBuf::from("/run/r3panel/30000/web.sock")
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
        assert_eq!(cron_timer(30000), "r3panel-cron@30000.timer");
        assert_eq!(cron_service(30000), "r3panel-cron@30000.service");
    }
}
