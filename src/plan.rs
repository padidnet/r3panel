//! Pure generators for the privileged helper.
//!
//! These functions turn validated user state into text. They perform no I/O,
//! which keeps them cheap to review and test; the helper executes the result.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::names;
use crate::packages::EffectiveLimits;
use crate::quota::Quota;
use crate::store::User;

const ADMINER_DIR: &str = "/usr/share/r3panel";

/// SQL that converges a user's MariaDB unix_socket account (no default DB).
pub fn database_account_sql(username: &str) -> String {
    let user = names::database_user(username);
    format!(
        "CREATE USER IF NOT EXISTS '{user}'@'localhost' IDENTIFIED VIA unix_socket;\n\
         ALTER USER '{user}'@'localhost' IDENTIFIED VIA unix_socket;\n"
    )
}

/// Database-level privileges granted to tenant accounts. `DROP` is withheld so
/// tenants cannot drop their database, drop/truncate tables, or bypass the
/// panel's database lifecycle/audit/backup path; the panel helper deletes
/// databases as root. Existing `ALL PRIVILEGES` grants are tightened with an
/// idempotent `REVOKE DROP` after the explicit grant.
pub const DATABASE_PRIVILEGES: &str = "SELECT, INSERT, UPDATE, DELETE, CREATE, REFERENCES, INDEX, \
ALTER, CREATE TEMPORARY TABLES, LOCK TABLES, EXECUTE, CREATE VIEW, SHOW VIEW, \
CREATE ROUTINE, ALTER ROUTINE, EVENT, TRIGGER, DELETE HISTORY";

fn grant_database_sql(account: &str, name: &str) -> String {
    format!(
        "GRANT {DATABASE_PRIVILEGES} ON `{name}`.* TO '{account}'@'localhost';\n\
         REVOKE DROP ON `{name}`.* FROM '{account}'@'localhost';\n"
    )
}

/// SQL that creates one custom-named database and grants it to the user account.
pub fn database_create_sql(username: &str, name: &str, charset: &str, collation: &str) -> String {
    let user = names::database_user(username);
    format!(
        "CREATE DATABASE IF NOT EXISTS `{name}` CHARACTER SET {charset} COLLATE {collation};\n{}",
        grant_database_sql(&user, name)
    )
}

/// SQL that creates/updates a per-database password account and grants one DB.
pub fn database_password_upsert_sql(database_name: &str, password: &str) -> String {
    let account = names::database_password_user(database_name);
    let escaped = password.replace('\\', "\\\\").replace('\'', "''");
    format!(
        "CREATE USER IF NOT EXISTS '{account}'@'localhost' IDENTIFIED BY '{escaped}';\n\
         ALTER USER '{account}'@'localhost' IDENTIFIED BY '{escaped}';\n{}",
        grant_database_sql(&account, database_name)
    )
}

/// SQL that removes a per-database password account.
pub fn database_password_drop_sql(database_name: &str) -> String {
    let account = names::database_password_user(database_name);
    format!("DROP USER IF EXISTS '{account}'@'localhost';\n")
}

/// SQL that creates an empty database without grants.
pub fn database_create_empty_sql(name: &str, charset: &str, collation: &str) -> String {
    format!("CREATE DATABASE `{name}` CHARACTER SET {charset} COLLATE {collation};\n")
}

/// SQL that grants one database to an existing user account.
pub fn database_grant_sql(username: &str, name: &str) -> String {
    let user = names::database_user(username);
    grant_database_sql(&user, name)
}

/// SQL that drops one database.
pub fn database_drop_sql(name: &str) -> String {
    format!("DROP DATABASE IF EXISTS `{name}`;\n")
}

/// SQL that clears every database-level grant for a user account.
pub fn database_revoke_all_sql(username: &str) -> String {
    let user = names::database_user(username);
    format!("REVOKE ALL PRIVILEGES, GRANT OPTION FROM '{user}'@'localhost';\n")
}

/// SQL that removes a user's MariaDB account.
pub fn database_account_drop_sql(username: &str) -> String {
    let user = names::database_user(username);
    format!("DROP USER IF EXISTS '{user}'@'localhost';\n")
}

/// Filename of the root-owned resource policy drop-in.
pub const RESOURCE_DROPIN: &str = "50-r3panel.conf";
/// Temporary path used while atomically replacing a resource drop-in.
pub const RESOURCE_DROPIN_TMP: &str = "50-r3panel.conf.tmp";

/// Drop-in directory for the standard systemd user slice of one uid.
pub fn slice_dropin_dir(uid: u32) -> String {
    format!("user-{uid}.slice.d")
}

/// Drop-in path for the standard systemd user slice of one uid.
pub fn slice_dropin_path(config: &Config, uid: u32) -> PathBuf {
    config
        .systemd_unit_dir
        .join(slice_dropin_dir(uid))
        .join(RESOURCE_DROPIN)
}

/// Drop-in directory for one per-user service unit.
pub fn unit_dropin_dir(unit: &str) -> String {
    format!("{unit}.d")
}

/// Drop-in path for one per-user service unit.
pub fn unit_dropin_path(config: &Config, unit: &str) -> PathBuf {
    config
        .systemd_unit_dir
        .join(unit_dropin_dir(unit))
        .join(RESOURCE_DROPIN)
}

/// Generated drop-in for the standard systemd `user-<uid>.slice`.
///
/// Returns `None` when every slice limit is zero so the helper removes any
/// stale generated drop-in instead of leaving an empty override behind.
pub fn slice_dropin(limits: &EffectiveLimits) -> Option<String> {
    if limits.cpu_quota_percent == 0
        && limits.memory_limit_mb == 0
        && limits.io_weight == 0
        && limits.max_processes == 0
    {
        return None;
    }
    let mut out = String::from("# generated by r3panel-helper; do not edit\n");
    out.push_str("[Slice]\n");
    if limits.cpu_quota_percent > 0 {
        let _ = writeln!(out, "CPUQuota={}%", limits.cpu_quota_percent);
    }
    if limits.memory_limit_mb > 0 {
        let _ = writeln!(out, "MemoryMax={}M", limits.memory_limit_mb);
        // MemoryMax only bounds RAM; prevent a tenant from bypassing it via swap.
        out.push_str("MemorySwapMax=0\n");
    }
    if limits.io_weight > 0 {
        let _ = writeln!(out, "IOWeight={}", limits.io_weight);
    }
    if limits.max_processes > 0 {
        let _ = writeln!(out, "TasksMax={}", limits.max_processes);
    }
    Some(out)
}

/// Generated service drop-in placing a per-user unit in its standard slice.
pub fn unit_slice_dropin(uid: u32) -> String {
    format!("# generated by r3panel-helper; do not edit\n[Service]\nSlice=user-{uid}.slice\n")
}

/// Absolute pool file path for a user.
pub fn pool_path(config: &Config, php: &str, username: &str) -> PathBuf {
    let directory = config.php_pool_dir.replace("{version}", php);
    PathBuf::from(directory).join(format!("{}.conf", names::unix_user(username)))
}

/// Generated sshd include for all non-deleted users.
///
/// The global `AuthorizedKeysFile` keeps the normal per-user `.ssh` locations
/// so operator/root keys keep working, and also allows the root-owned managed
/// key directory. Each tenant Match overrides it to the managed directory only,
/// so tenant keys cannot bypass panel control; the Match block's `-d` starts
/// SFTP inside its own tree while the chroot stays the root-owned parent.
pub fn sshd_config(usernames: &[String], config: &Config) -> Result<String, String> {
    let keys_dir = sshd_path(&config.authorized_keys_dir)?;
    let user_root = sshd_path(&config.user_root)?;
    let mut usernames = usernames.to_vec();
    usernames.sort();
    usernames.dedup();
    let mut out = String::from("# generated by r3panel-helper; do not edit\n");
    out.push_str(&format!(
        "AuthorizedKeysFile .ssh/authorized_keys .ssh/authorized_keys2 {keys_dir}/%u\n"
    ));
    let password_auth = if config.ssh_password_auth {
        "PasswordAuthentication yes\n\
         \x20   KbdInteractiveAuthentication no\n\
         \x20   PubkeyAuthentication yes\n"
    } else {
        "PasswordAuthentication no\n\
         \x20   KbdInteractiveAuthentication no\n\
         \x20   PubkeyAuthentication yes\n\
         \x20   AuthenticationMethods publickey\n"
    };
    for username in usernames {
        crate::hosting::validate_username(&username).map_err(|error| error.to_string())?;
        out.push_str(&format!(
            "\nMatch User {}\n\
             \x20   ChrootDirectory {user_root}\n\
             \x20   ForceCommand internal-sftp -d /{username}\n\
             \x20   AllowAgentForwarding no\n\
             \x20   AllowTcpForwarding no\n\
             \x20   AllowStreamLocalForwarding no\n\
             \x20   PermitTunnel no\n\
             \x20   PermitTTY no\n\
             \x20   X11Forwarding no\n\
             \x20   AuthorizedKeysFile {keys_dir}/%u\n\
             {password_auth}\
             \x20   PermitUserRC no\n\
             \x20   DisableForwarding yes\n",
            username
        ));
    }
    out.push_str("\nMatch all\n");
    Ok(out)
}

fn sshd_path(path: &Path) -> Result<String, String> {
    let value = path
        .to_str()
        .ok_or_else(|| "sshd path is not UTF-8".to_string())?;
    if value.is_empty()
        || !path.is_absolute()
        || value
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '%')
    {
        return Err(format!(
            "sshd path {} must be absolute without whitespace, quotes or `%`",
            path.display()
        ));
    }
    Ok(value.to_string())
}

/// php-fpm pool configuration for one PHP version of a user.
pub fn pool_config(account: &User, php: &str, config: &Config) -> String {
    let user = names::unix_user(&account.username);
    let socket = names::domain_socket(&config.run_dir, &account.username, php, &account.php)
        .display()
        .to_string();
    let root = names::home(&config.user_root, &account.username)
        .display()
        .to_string();
    let extension = if config.php_extension_dir.is_empty() {
        String::new()
    } else {
        format!(
            "         php_admin_value[extension_dir] = {}\n",
            config.php_extension_dir
        )
    };
    format!(
        "[{user}]\n\
         user = {user}\n\
         group = {user}\n\
         listen = {socket}\n\
         listen.owner = {user}\n\
         listen.group = {group}\n\
         listen.mode = 0660\n\
         pm = dynamic\n\
         pm.max_children = 4\n\
         pm.start_servers = 1\n\
         pm.min_spare_servers = 1\n\
         pm.max_spare_servers = 2\n\
         pm.max_requests = 500\n\
         chdir = {root}\n\
         php_admin_value[open_basedir] = {root}:{root}/tmp:/usr/share/zoneinfo:{ADMINER_DIR}\n\
         php_admin_value[disable_functions] = exec,passthru,shell_exec,system,proc_open,popen,pcntl_exec,dl\n\
         php_admin_value[auto_prepend_file] =\n\
{extension}         php_admin_value[upload_tmp_dir] = {root}/tmp\n\
         php_admin_value[session.save_path] = {root}/tmp\n\
         php_value[memory_limit] = 256M\n\
         php_value[upload_max_filesize] = 64M\n\
         php_value[post_max_size] = 64M\n\
         php_value[max_execution_time] = 60\n",
        group = names::WEB_GROUP
    )
}

/// Quota backend selected for a filesystem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuotaBackend {
    /// XFS project quotas.
    Xfs,
    /// ext4 project quotas.
    Ext4,
}

/// Commands that apply a project quota to a user home tree.
pub fn quota_commands(
    backend: QuotaBackend,
    mount: &Path,
    tree: &Path,
    id: i64,
    quota: Quota,
) -> Vec<Vec<String>> {
    let blocks = quota.blocks().to_string();
    let mount = mount.display().to_string();
    let tree = tree.display().to_string();
    match backend {
        QuotaBackend::Xfs => vec![
            vec![
                "xfs_quota".into(),
                "-x".into(),
                "-c".into(),
                format!("project -s -p {tree} {id}"),
                mount.clone(),
            ],
            vec![
                "xfs_quota".into(),
                "-x".into(),
                "-c".into(),
                format!("limit -p bsoft={blocks} bhard={blocks} {id}"),
                mount,
            ],
        ],
        QuotaBackend::Ext4 => vec![
            vec!["chattr".into(), "-p".into(), id.to_string(), tree.clone()],
            vec!["chattr".into(), "+P".into(), tree],
            vec![
                "setquota".into(),
                "-P".into(),
                id.to_string(),
                blocks.clone(),
                blocks,
                "0".into(),
                "0".into(),
                mount,
            ],
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tenant(id: i64, username: &str) -> User {
        User {
            id,
            username: username.into(),
            display_name: String::new(),
            email: String::new(),
            root: format!("/home/{username}"),
            role: "user".into(),
            disabled: false,
            php: "8.2".into(),
            state: "starting".into(),
            quota_mb: 512,
            quota_inodes: 0,
            deleted_at: None,
            created_at: 1,
            package_id: None,
        }
    }

    fn config() -> Config {
        Config {
            run_dir: PathBuf::from("/run/r3panel"),
            user_root: PathBuf::from("/home"),
            ..Config::default()
        }
    }

    #[test]
    fn sql_uses_the_user_account_and_custom_database_grants() {
        let account = database_account_sql("shop");
        assert!(account.contains("'shop'@'localhost' IDENTIFIED VIA unix_socket"));
        assert!(!account.contains("CREATE DATABASE"));
        let sql = database_create_sql("shop", "shop_db", "utf8mb4", "utf8mb4_unicode_ci");
        assert!(sql.contains("CREATE DATABASE IF NOT EXISTS `shop_db`"));
        assert!(sql.contains(
            "GRANT SELECT, INSERT, UPDATE, DELETE, CREATE, REFERENCES, INDEX, ALTER, \
             CREATE TEMPORARY TABLES, LOCK TABLES, EXECUTE, CREATE VIEW, SHOW VIEW, \
             CREATE ROUTINE, ALTER ROUTINE, EVENT, TRIGGER, DELETE HISTORY \
             ON `shop_db`.* TO 'shop'@'localhost';"
        ));
        assert!(sql.contains("REVOKE DROP ON `shop_db`.* FROM 'shop'@'localhost';"));
        assert!(!sql.contains("GRANT ALL PRIVILEGES"));
        assert!(!sql.contains("ALL PRIVILEGES ON *.*"));
    }

    #[test]
    fn password_user_sql_uses_prefixed_account_and_escapes_password() {
        let sql = database_password_upsert_sql("shop_db", "s3cr'et");
        assert!(sql.contains("CREATE USER IF NOT EXISTS 'r3panel_db_shop_db'@'localhost'"));
        assert!(sql.contains("IDENTIFIED BY 's3cr''et'"));
        assert!(sql.contains(
            "GRANT SELECT, INSERT, UPDATE, DELETE, CREATE, REFERENCES, INDEX, ALTER, \
             CREATE TEMPORARY TABLES, LOCK TABLES, EXECUTE, CREATE VIEW, SHOW VIEW, \
             CREATE ROUTINE, ALTER ROUTINE, EVENT, TRIGGER, DELETE HISTORY \
             ON `shop_db`.* TO 'r3panel_db_shop_db'@'localhost';"
        ));
        assert!(sql.contains("REVOKE DROP ON `shop_db`.* FROM 'r3panel_db_shop_db'@'localhost';"));
        assert!(!sql.contains("GRANT ALL PRIVILEGES"));
        assert!(database_password_drop_sql("shop_db")
            .contains("DROP USER IF EXISTS 'r3panel_db_shop_db'@'localhost'"));
    }

    #[test]
    fn drop_sql_is_idempotent() {
        let sql = database_drop_sql("shop_db");
        assert!(sql.contains("DROP DATABASE IF EXISTS `shop_db`"));
        let revoke = database_revoke_all_sql("shop");
        assert!(revoke.contains("REVOKE ALL PRIVILEGES, GRANT OPTION FROM 'shop'@'localhost'"));
        let account = database_account_drop_sql("shop");
        assert!(account.contains("DROP USER IF EXISTS 'shop'@'localhost'"));
    }

    #[test]
    fn pool_locks_security_sensitive_php_directives() {
        let pool = pool_config(&tenant(30_000, "shop"), "8.2", &config());
        assert!(pool.contains("php_admin_value[disable_functions] = exec,"));
        assert!(pool.contains("php_admin_value[auto_prepend_file] =\n"));
        assert!(!pool.contains("php_admin_value[extension_dir]"));
        let mut with_ext = config();
        with_ext.php_extension_dir = "/usr/lib/php/20220829".to_string();
        let pool = pool_config(&tenant(30_000, "shop"), "8.2", &with_ext);
        assert!(pool.contains("php_admin_value[extension_dir] = /usr/lib/php/20220829"));
    }

    #[test]
    fn pool_config_ignores_a_tampered_user_root() {
        let mut account = tenant(30_000, "shop");
        account.root = "/etc".to_string();
        let pool = pool_config(&account, "8.2", &config());
        assert!(pool.contains("chdir = /home/shop"));
        assert!(pool.contains("open_basedir] = /home/shop:"));
        assert!(!pool.contains("chdir = /etc"));
    }

    #[test]
    fn pool_config_points_at_the_username_socket_and_home() {
        let pool = pool_config(&tenant(30000, "shop"), "8.2", &config());
        assert!(pool.contains("user = shop"));
        assert!(pool.contains("listen = /run/r3panel/shop/web.sock"));
        assert!(pool.contains("listen.group = r3panel-web"));
        assert!(pool.contains("php_admin_value[open_basedir] = /home/shop"));
        assert!(pool.contains(":/usr/share/r3panel"));
    }

    #[test]
    fn pool_path_replaces_the_version_and_uses_username() {
        let path = pool_path(&config(), "8.5", "shop");
        assert_eq!(path, PathBuf::from("/etc/php/8.5/fpm/pool.d/shop.conf"));
    }

    #[test]
    fn quota_commands_differ_by_backend() {
        let quota = Quota {
            megabytes: 512,
            inodes: 0,
        };
        let xfs = quota_commands(
            QuotaBackend::Xfs,
            Path::new("/home"),
            Path::new("/home/shop"),
            30000,
            quota,
        );
        assert_eq!(xfs.len(), 2);
        assert!(xfs[0][3].contains("project -s -p /home/shop 30000"));

        let ext4 = quota_commands(
            QuotaBackend::Ext4,
            Path::new("/home"),
            Path::new("/home/shop"),
            30000,
            quota,
        );
        assert_eq!(ext4.len(), 3);
        assert_eq!(ext4[2][0], "setquota");
    }

    #[test]
    fn sshd_config_uses_root_keys_parent_chroot_and_username_start_dir() {
        let rendered = sshd_config(&["blog".to_string(), "shop".to_string()], &config()).unwrap();
        assert!(rendered.starts_with("# generated by r3panel-helper; do not edit\n"));
        assert!(rendered.contains(
            "AuthorizedKeysFile .ssh/authorized_keys .ssh/authorized_keys2 /etc/r3panel/authorized_keys/%u\n"
        ));
        assert_eq!(rendered.matches("AuthorizedKeysFile").count(), 3);
        assert!(rendered.contains("    AuthorizedKeysFile /etc/r3panel/authorized_keys/%u\n"));
        assert!(!rendered.contains("Subsystem "));
        assert!(rendered.contains("Match User shop\n"));
        let blog = rendered.find("Match User blog").unwrap();
        let shop = rendered.find("Match User shop").unwrap();
        assert!(blog < shop, "blocks are sorted");
        assert_eq!(rendered.matches("ChrootDirectory /home").count(), 2);
        assert!(rendered.contains("ForceCommand internal-sftp -d /shop\n"));
        assert!(rendered.contains("DisableForwarding yes\n"));
        assert!(rendered.contains("PasswordAuthentication yes\n"));
        assert!(rendered.contains("PubkeyAuthentication yes\n"));
        assert!(!rendered.contains("AuthenticationMethods"));
        assert!(rendered.trim_end().ends_with("Match all"));
    }

    #[test]
    fn sshd_config_can_stay_key_only() {
        let mut changed = config();
        changed.ssh_password_auth = false;
        let rendered = sshd_config(&["shop".to_string()], &changed).unwrap();
        assert!(rendered.contains("PasswordAuthentication no\n"));
        assert!(rendered.contains("AuthenticationMethods publickey\n"));
    }

    #[test]
    fn sshd_config_rejects_bad_usernames_and_paths() {
        assert!(sshd_config(&["../bad".to_string()], &config()).is_err());
        let mut bad = config();
        bad.user_root = PathBuf::from("/home with space");
        assert!(sshd_config(&["shop".to_string()], &bad).is_err());
        bad.user_root = PathBuf::from("/home");
        bad.authorized_keys_dir = PathBuf::from("/etc/%u");
        assert!(sshd_config(&["shop".to_string()], &bad).is_err());
    }

    #[test]
    fn pool_config_uses_version_specific_socket_for_other_php() {
        let pool = pool_config(&tenant(30000, "shop"), "8.5", &config());
        assert!(pool.contains("listen = /run/r3panel/shop/web-8.5.sock"));
        assert!(pool.contains("user = shop"));
    }

    #[test]
    fn slice_dropin_renders_only_configured_cgroup_limits() {
        let limits = EffectiveLimits {
            quota_mb: 0,
            quota_inodes: 0,
            bandwidth_mb: 0,
            cpu_quota_percent: 75,
            memory_limit_mb: 512,
            io_weight: 200,
            max_processes: 64,
            bandwidth_rate_kbps: 256,
            max_domains: 0,
            max_databases: 0,
            max_ssh_keys: 0,
            max_cron_jobs: 0,
            php: "8.2".to_string(),
        };
        let dropin = slice_dropin(&limits).unwrap();
        assert_eq!(
            slice_dropin_path(&config(), 30_000),
            PathBuf::from("/etc/systemd/system/user-30000.slice.d/50-r3panel.conf")
        );
        assert_eq!(
            unit_dropin_path(&config(), "r3panel-dufs@shop.service"),
            PathBuf::from("/etc/systemd/system/r3panel-dufs@shop.service.d/50-r3panel.conf")
        );
        assert!(dropin.starts_with("# generated by r3panel-helper; do not edit\n[Slice]\n"));
        assert!(dropin.contains("CPUQuota=75%\n"));
        assert!(dropin.contains("MemoryMax=512M\n"));
        assert!(dropin.contains("MemorySwapMax=0\n"));
        assert!(dropin.contains("IOWeight=200\n"));
        assert!(dropin.contains("TasksMax=64\n"));
        assert_eq!(
            unit_slice_dropin(30_000),
            "# generated by r3panel-helper; do not edit\n[Service]\nSlice=user-30000.slice\n"
        );
        let empty = EffectiveLimits {
            cpu_quota_percent: 0,
            memory_limit_mb: 0,
            io_weight: 0,
            max_processes: 0,
            ..limits
        };
        assert!(slice_dropin(&empty).is_none());
    }

    #[test]
    fn slice_dropin_omits_unset_limits_and_swap_when_memory_unlimited() {
        let limits = EffectiveLimits {
            quota_mb: 0,
            quota_inodes: 0,
            bandwidth_mb: 0,
            cpu_quota_percent: 0,
            memory_limit_mb: 0,
            io_weight: 0,
            max_processes: 64,
            bandwidth_rate_kbps: 0,
            max_domains: 0,
            max_databases: 0,
            max_ssh_keys: 0,
            max_cron_jobs: 0,
            php: "8.2".to_string(),
        };
        let dropin = slice_dropin(&limits).unwrap();
        assert!(!dropin.contains("CPUQuota="));
        assert!(!dropin.contains("MemoryMax="));
        assert!(!dropin.contains("MemorySwapMax="));
        assert!(!dropin.contains("IOWeight="));
        assert!(dropin.contains("TasksMax=64\n"));
    }
}
