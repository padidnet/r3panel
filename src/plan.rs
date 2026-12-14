//! Pure generators for the privileged helper.
//!
//! These functions turn validated tenant state into text. They perform no I/O,
//! which keeps them cheap to review and test; the helper executes the result.

use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::names;
use crate::quota::Quota;
use crate::store::Tenant;

const ADMINER_DIR: &str = "/usr/share/r3panel";

/// SQL that converges the tenant database and account.
pub fn database_sql(id: i64, charset: &str, collation: &str) -> String {
    let database = names::database(id);
    let user = names::database_user(id);
    format!(
        "CREATE DATABASE IF NOT EXISTS `{database}` CHARACTER SET {charset} COLLATE {collation};\n\
         CREATE USER IF NOT EXISTS '{user}'@'localhost' IDENTIFIED VIA unix_socket;\n\
         ALTER USER '{user}'@'localhost' IDENTIFIED VIA unix_socket;\n\
         GRANT ALL PRIVILEGES ON `{database}`.* TO '{user}'@'localhost';\n"
    )
}

/// SQL that removes the tenant database and account.
pub fn database_drop_sql(id: i64) -> String {
    let database = names::database(id);
    let user = names::database_user(id);
    format!(
        "DROP DATABASE IF EXISTS `{database}`;\n\
         DROP USER IF EXISTS '{user}'@'localhost';\n"
    )
}

/// Absolute pool file path for a tenant.
pub fn pool_path(config: &Config, php: &str, id: i64) -> PathBuf {
    let directory = config.php_pool_dir.replace("{version}", php);
    PathBuf::from(directory).join(format!("{}.conf", names::unix_user(id)))
}

/// php-fpm pool configuration for a tenant.
pub fn pool_config(tenant: &Tenant, config: &Config) -> String {
    let user = names::unix_user(tenant.id);
    let socket = names::socket(&config.run_dir, tenant.id)
        .display()
        .to_string();
    let root = names::tree(&config.tenant_root, tenant.id)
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

/// Commands that apply a project quota to a tenant tree.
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

    fn tenant(id: i64) -> Tenant {
        Tenant {
            id,
            username: "shop".into(),
            root: format!("/srv/r3panel/{id}"),
            php: "8.2".into(),
            state: "starting".into(),
            quota_mb: 512,
            quota_inodes: 0,
            deleted_at: None,
        }
    }

    fn config() -> Config {
        Config {
            run_dir: PathBuf::from("/run/r3panel"),
            tenant_root: PathBuf::from("/srv/r3panel"),
            ..Config::default()
        }
    }

    #[test]
    fn sql_uses_the_uid_account_and_scoped_grant() {
        let sql = database_sql(30000, "utf8mb4", "utf8mb4_unicode_ci");
        assert!(sql.contains("CREATE DATABASE IF NOT EXISTS `r3panel_30000`"));
        assert!(sql.contains("'r3panel_30000'@'localhost' IDENTIFIED VIA unix_socket"));
        assert!(sql.contains("GRANT ALL PRIVILEGES ON `r3panel_30000`.*"));
        assert!(!sql.contains("ALL PRIVILEGES ON *.*"));
    }

    #[test]
    fn drop_sql_is_idempotent() {
        let sql = database_drop_sql(30000);
        assert!(sql.contains("DROP DATABASE IF EXISTS"));
        assert!(sql.contains("DROP USER IF EXISTS"));
    }

    #[test]
    fn pool_locks_security_sensitive_php_directives() {
        let pool = pool_config(&tenant(30_000), &config());
        assert!(pool.contains("php_admin_value[disable_functions] = exec,"));
        assert!(pool.contains("php_admin_value[auto_prepend_file] =\n"));
        assert!(!pool.contains("php_admin_value[extension_dir]"));
        let mut with_ext = config();
        with_ext.php_extension_dir = "/usr/lib/php/20220829".to_string();
        let pool = pool_config(&tenant(30_000), &with_ext);
        assert!(pool.contains("php_admin_value[extension_dir] = /usr/lib/php/20220829"));
    }

    #[test]
    fn pool_config_ignores_a_tampered_tenant_root() {
        let mut tenant = tenant(30_000);
        tenant.root = "/etc".to_string();
        let pool = pool_config(&tenant, &config());
        assert!(pool.contains("chdir = /srv/r3panel/30000"));
        assert!(pool.contains("open_basedir] = /srv/r3panel/30000:"));
        assert!(!pool.contains("chdir = /etc"));
    }

    #[test]
    fn pool_config_points_at_the_tenant_socket_and_root() {
        let pool = pool_config(&tenant(30000), &config());
        assert!(pool.contains("user = r3panel_30000"));
        assert!(pool.contains("listen = /run/r3panel/30000/web.sock"));
        assert!(pool.contains("listen.group = r3panel-web"));
        assert!(pool.contains("php_admin_value[open_basedir] = /srv/r3panel/30000"));
        assert!(pool.contains(":/usr/share/r3panel"));
    }

    #[test]
    fn pool_path_replaces_the_version() {
        let path = pool_path(&config(), "8.5", 30000);
        assert_eq!(
            path,
            PathBuf::from("/etc/php/8.5/fpm/pool.d/r3panel_30000.conf")
        );
    }

    #[test]
    fn quota_commands_differ_by_backend() {
        let quota = Quota {
            megabytes: 512,
            inodes: 0,
        };
        let xfs = quota_commands(
            QuotaBackend::Xfs,
            Path::new("/srv/r3panel"),
            Path::new("/srv/r3panel/30000"),
            30000,
            quota,
        );
        assert_eq!(xfs.len(), 2);
        assert!(xfs[0][3].contains("project -s -p /srv/r3panel/30000 30000"));

        let ext4 = quota_commands(
            QuotaBackend::Ext4,
            Path::new("/srv/r3panel"),
            Path::new("/srv/r3panel/30000"),
            30000,
            quota,
        );
        assert_eq!(ext4.len(), 3);
        assert_eq!(ext4[2][0], "setquota");
    }
}
