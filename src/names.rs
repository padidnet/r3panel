//! Canonical names for every object r3panel creates.
//!
//! `r3` is the fixed namespace and the bot id is the only variable. The
//! separator follows the target grammar: `/` for paths, `_` for SQL
//! identifiers, `-`/`@` for systemd. These functions are the single source of
//! truth; no other module may build a tenant name by hand.

use std::path::{Path, PathBuf};

/// Namespace prefix shared by every system object.
pub const NAMESPACE: &str = "r3";

/// Group that may connect to tenant FastCGI sockets.
pub const WEB_GROUP: &str = "r3web";

/// Tenant file tree: `<root>/<bot_id>`.
pub fn tree(root: &Path, bot_id: &str) -> PathBuf {
    root.join(bot_id)
}

/// Tenant runtime directory: `<run>/<bot_id>`.
pub fn run_dir(run: &Path, bot_id: &str) -> PathBuf {
    run.join(bot_id)
}

/// Tenant FastCGI socket: `<run>/<bot_id>/web.sock`.
pub fn socket(run: &Path, bot_id: &str) -> PathBuf {
    run_dir(run, bot_id).join("web.sock")
}

/// Tenant database: `r3_<bot_id>`.
pub fn database(bot_id: &str) -> String {
    format!("{NAMESPACE}_{bot_id}")
}

/// Tenant database user: `r3_<bot_id>`.
pub fn database_user(bot_id: &str) -> String {
    database(bot_id)
}

/// Cron timer unit: `r3-cron@<bot_id>.timer`.
pub fn cron_timer(bot_id: &str) -> String {
    format!("{NAMESPACE}-cron@{bot_id}.timer")
}

/// Cron service unit: `r3-cron@<bot_id>.service`.
pub fn cron_service(bot_id: &str) -> String {
    format!("{NAMESPACE}-cron@{bot_id}.service")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_carry_the_bot_id_unchanged() {
        assert_eq!(
            tree(Path::new("/srv/r3"), "8090600505"),
            PathBuf::from("/srv/r3/8090600505")
        );
        assert_eq!(
            socket(Path::new("/run/r3"), "8090600505"),
            PathBuf::from("/run/r3/8090600505/web.sock")
        );
    }

    #[test]
    fn database_and_units_follow_the_contract() {
        assert_eq!(database("8090600505"), "r3_8090600505");
        assert_eq!(cron_timer("8090600505"), "r3-cron@8090600505.timer");
        assert_eq!(cron_service("8090600505"), "r3-cron@8090600505.service");
    }
}
