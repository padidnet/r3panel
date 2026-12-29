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

/// Database-level privileges granted to tenant accounts. The explicit list
/// scopes every privilege to one tenant database and omits global privileges,
/// so `CREATE DATABASE` remains denied while table create/alter/drop/truncate
/// work normally. Database creation and deletion are blocked by the Adminer
/// wrapper and panel lifecycle; the helper still deletes databases as root.
pub const DATABASE_PRIVILEGES: &str = "SELECT, INSERT, UPDATE, DELETE, CREATE, DROP, REFERENCES, \
INDEX, ALTER, CREATE TEMPORARY TABLES, LOCK TABLES, EXECUTE, CREATE VIEW, SHOW VIEW, \
CREATE ROUTINE, ALTER ROUTINE, EVENT, TRIGGER, DELETE HISTORY";

/// Privileges retained when database storage is over the account quota:
/// read/delete/drop only so the tenant can inspect and reduce usage.
pub const DATABASE_OVER_QUOTA_PRIVILEGES: &str = "SELECT, DELETE, DROP, SHOW VIEW, EXECUTE";

/// Rebuild database grants for a user and optional password accounts.
///
/// Used when a user crosses the combined account quota boundary (restricted
/// privileges) or returns below it (full privileges). Existing grants are
/// revoked for the base account and every active database's password account
/// before granting the chosen privilege set per database.
pub fn database_quota_grants_sql(
    username: &str,
    databases: &[(String, bool)],
    restricted: bool,
) -> String {
    let base = names::database_user(username);
    let privileges = if restricted {
        DATABASE_OVER_QUOTA_PRIVILEGES
    } else {
        DATABASE_PRIVILEGES
    };
    let mut out = format!("REVOKE ALL PRIVILEGES, GRANT OPTION FROM '{base}'@'localhost';\n");
    for (name, password_user) in databases {
        let account = names::database_password_user(name);
        if *password_user {
            let _ = writeln!(
                out,
                "REVOKE ALL PRIVILEGES, GRANT OPTION FROM '{account}'@'localhost';"
            );
        }
        let _ = writeln!(
            out,
            "GRANT {privileges} ON `{name}`.* TO '{base}'@'localhost';"
        );
        if *password_user {
            let _ = writeln!(
                out,
                "GRANT {privileges} ON `{name}`.* TO '{account}'@'localhost';"
            );
        }
    }
    out
}

fn grant_database_sql(account: &str, name: &str) -> String {
    format!("GRANT {DATABASE_PRIVILEGES} ON `{name}`.* TO '{account}'@'localhost';\n")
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

/// SQL that revokes every grant from a tenant account and all database
/// password accounts while the account is suspended.
pub fn database_suspend_sql(username: &str, databases: &[(String, bool)]) -> String {
    let mut out = database_revoke_all_sql(username);
    for (name, password_user) in databases {
        if *password_user {
            let account = names::database_password_user(name);
            let _ = writeln!(
                out,
                "REVOKE ALL PRIVILEGES, GRANT OPTION FROM '{account}'@'localhost';"
            );
        }
    }
    out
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

/// Static sshd include with two scalable group gates.
///
/// No per-user Match blocks are generated, so adding or removing users never
/// requires an sshd reload. Membership in `r3panel-sftp` or `r3panel-ssh` is
/// the only gate; users outside both groups are locked out by the helper.
pub fn sshd_config(config: &Config) -> Result<String, String> {
    let keys_dir = sshd_path(&config.authorized_keys_dir)?;
    let mut out = String::from("# generated by r3panel-helper; do not edit\n");
    out.push_str(&format!(
        "AuthorizedKeysFile .ssh/authorized_keys .ssh/authorized_keys2 {keys_dir}/%u\n"
    ));
    if config.ssh_password_auth {
        out.push_str("PasswordAuthentication yes\n");
        out.push_str("KbdInteractiveAuthentication no\n");
        out.push_str("PubkeyAuthentication yes\n");
    } else {
        out.push_str("PasswordAuthentication no\n");
        out.push_str("KbdInteractiveAuthentication no\n");
        out.push_str("PubkeyAuthentication yes\n");
        out.push_str("AuthenticationMethods publickey\n");
    }
    out.push_str("PermitUserRC no\n");
    out.push_str("\nMatch Group r3panel-sftp\n");
    out.push_str(&format!("    AuthorizedKeysFile {keys_dir}/%u\n"));
    out.push_str(&format!(
        "    ChrootDirectory {}\n",
        sshd_path(&config.user_root)?
    ));
    out.push_str("    ForceCommand internal-sftp -d /%u\n");
    out.push_str("    AllowAgentForwarding no\n");
    out.push_str("    AllowTcpForwarding no\n");
    out.push_str("    AllowStreamLocalForwarding no\n");
    out.push_str("    PermitTunnel no\n");
    out.push_str("    PermitTTY no\n");
    out.push_str("    X11Forwarding no\n");
    out.push_str("    DisableForwarding yes\n");
    out.push_str("    PermitUserRC no\n");
    out.push_str("\nMatch Group r3panel-ssh\n");
    out.push_str(&format!("    AuthorizedKeysFile {keys_dir}/%u\n"));
    out.push_str("    AllowAgentForwarding no\n");
    out.push_str("    AllowTcpForwarding no\n");
    out.push_str("    AllowStreamLocalForwarding no\n");
    out.push_str("    PermitTunnel no\n");
    out.push_str("    X11Forwarding no\n");
    out.push_str("    PermitTTY yes\n");
    out.push_str("    ForceCommand /usr/bin/systemd-run --user --pty --wait --collect --slice=app.slice /bin/bash --login\n");
    out.push_str("    PermitUserRC no\n");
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

/// Maximum FPM children bounded by the user's slice memory limit.
pub fn pool_max_children(limits: &EffectiveLimits) -> u32 {
    if limits.memory_limit_mb == 0 {
        4
    } else {
        u32::try_from((limits.memory_limit_mb / 64).clamp(1, 64)).unwrap_or(4)
    }
}

fn php_pool_section(
    account: &User,
    php: &str,
    config: &Config,
    limits: &EffectiveLimits,
) -> String {
    let user = names::unix_user(&account.username);
    let socket = names::php_socket(Path::new(names::PHP_SOCKET_DIR), &account.username, php)
        .display()
        .to_string();
    let root = names::home(&config.user_root, &account.username)
        .display()
        .to_string();
    let extension = if config.php_extension_dir.is_empty() {
        String::new()
    } else {
        format!(
            "php_admin_value[extension_dir] = {}\n",
            config.php_extension_dir
        )
    };
    let max_children = pool_max_children(limits);
    let run = names::run_dir(&config.run_dir, &account.username)
        .display()
        .to_string();
    let slowlog = format!("{run}/php-fpm-{php}-slow.log");
    let error_log = format!("{run}/php-fpm-{php}-error.log");
    let disable_functions = if config.php_shell_exec {
        "pcntl_exec,dl"
    } else {
        "exec,passthru,shell_exec,system,proc_open,popen,pcntl_exec,dl"
    };
    format!(
        "[{user}]\n\
         user = {user}\n\
         group = {user}\n\
         listen = {socket}\n\
         listen.owner = {user}\n\
         listen.group = {group}\n\
         listen.mode = 0660\n\
         pm = ondemand\n\
         pm.max_children = {max_children}\n\
         pm.process_idle_timeout = 10s\n\
         pm.max_requests = 500\n\
         request_slowlog_timeout = 5s\n\
         slowlog = {slowlog}\n\
         catch_workers_output = yes\n\
         decorate_workers_output = no\n\
         chdir = {root}\n\
         php_admin_value[open_basedir] = {root}:/tmp:/usr/share/zoneinfo:{ADMINER_DIR}\n\
         php_admin_value[disable_functions] = {disable_functions}\n\
         php_admin_value[auto_prepend_file] =\n\
         php_admin_value[error_log] = {error_log}\n\
         php_admin_flag[log_errors] = on\n\
         env[PATH] = /usr/local/bin:/usr/bin:/bin\n\
         {extension}php_admin_value[upload_tmp_dir] = {root}/tmp\n\
         php_admin_value[session.save_path] = {root}/tmp\n\
         php_value[memory_limit] = 256M\n\
         php_value[upload_max_filesize] = 64M\n\
         php_value[post_max_size] = 64M\n\
         php_value[max_execution_time] = 60\n",
        group = names::WEB_GROUP
    )
}

/// Shared php-fpm pool configuration for one PHP version of a user.
pub fn pool_config(account: &User, php: &str, config: &Config, limits: &EffectiveLimits) -> String {
    php_pool_section(account, php, config, limits)
}

/// Isolated per-user php-fpm master configuration.
pub fn isolated_php_fpm_config(
    account: &User,
    php: &str,
    config: &Config,
    limits: &EffectiveLimits,
) -> String {
    let run = names::run_dir(&config.run_dir, &account.username);
    let mut out = String::from("; generated by r3panel-helper; do not edit\n[global]\n");
    let _ = writeln!(
        out,
        "pid = {}",
        run.join(format!("php-fpm-{php}.pid")).display()
    );
    let _ = writeln!(
        out,
        "error_log = {}",
        run.join(format!("php-fpm-{php}.log")).display()
    );
    out.push_str("daemonize = no\n\n");
    out.push_str(&php_pool_section(account, php, config, limits));
    out
}

/// Isolated per-user PHP-FPM systemd service unit.
pub fn isolated_php_service_unit(
    account: &User,
    php: &str,
    config: &Config,
) -> Result<String, String> {
    let uid = u32::try_from(account.id).map_err(|_| {
        format!(
            "user {} id {} is not a valid uid",
            account.username, account.id
        )
    })?;
    let service_config = names::isolated_php_config_dir(&account.username, php)
        .join("php-fpm.conf")
        .display()
        .to_string();
    let scan_dir = names::isolated_php_conf_dir(&account.username, php)
        .display()
        .to_string();
    let binary = config.php_fpm_bin.replace("{version}", php);
    let home = names::home(&config.user_root, &account.username)
        .display()
        .to_string();
    let run = names::run_dir(&config.run_dir, &account.username)
        .display()
        .to_string();
    let netns = names::netns_path(&account.username).display().to_string();
    Ok(format!(
        "# generated by r3panel-helper; do not edit\n\
         [Unit]\n\
         Description=r3panel isolated PHP {php} for {username}\n\
         After=network.target r3panel-helper-boot.service\n\
         ConditionPathExists=/etc/r3panel/php/{username}-{php}/php-fpm.conf\n\
         \n\
         [Service]\n\
         Type=simple\n\
         ExecStart={binary} --nodaemonize --fpm-config {service_config}\n\
         Slice=user-{uid}.slice\n\
         NetworkNamespacePath={netns}\n\
         Environment=PHP_INI_SCAN_DIR={scan_dir}\n\
         Restart=on-failure\n\
         RestartSec=2s\n\
         NoNewPrivileges=yes\n\
         PrivateTmp=yes\n\
         ProtectSystem=strict\n\
         ProtectHome=tmpfs\n\
         BindPaths={home}\n\
         ReadWritePaths={home} {run} /run/php\n\
         ProtectKernelTunables=yes\n\
         ProtectKernelModules=yes\n\
         ProtectControlGroups=yes\n\
         RestrictNamespaces=yes\n\
         LockPersonality=yes\n\
         RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6\n\
         SystemCallFilter=@system-service\n\
         SystemCallErrorNumber=EPERM\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n",
        username = account.username
    ))
}

/// Isolated per-user extension scan file contents.
pub fn isolated_php_extensions_ini(extensions: &[String]) -> String {
    crate::php::render_extensions_ini(extensions)
}

/// One verified domain with an installed certificate pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsSite {
    /// Canonical hostname.
    pub host: String,
    /// Root-only certificate path.
    pub cert_path: PathBuf,
    /// Root-only private key path.
    pub key_path: PathBuf,
}

/// Render the generated per-domain HTTPS server include.
///
/// Unknown SNI names hit a rejecting default server so no tenant certificate
/// or site is exposed for an unbound host. Every active site reuses the shared
/// `locations.conf` dispatch and the map keyed by `$host`.
pub fn render_tls_conf(sites: &[TlsSite], config: &Config) -> Result<String, String> {
    let mut sites = sites.to_vec();
    sites.sort_by(|left, right| left.host.cmp(&right.host));
    sites.dedup_by(|left, right| left.host == right.host);
    if config.tls_port == 0 {
        return Err("tls: tls_port must be between 1 and 65535".to_string());
    }
    let mut out = String::from("# generated by r3panel-helper; do not edit\n");
    let _ = write!(
        out,
        "server {{\n\
         \x20   listen {} ssl default_server;\n\
         \x20   server_name _;\n\
         \x20   ssl_certificate /etc/r3panel/tls/panel.crt;\n\
         \x20   ssl_certificate_key /etc/r3panel/tls/panel.key;\n\
         \x20   ssl_protocols TLSv1.2 TLSv1.3;\n\
         \x20   ssl_prefer_server_ciphers off;\n\
         \x20   ssl_reject_handshake on;\n\
         }}\n",
        config.tls_port
    );
    for site in &sites {
        match crate::domains::normalize(&site.host) {
            Ok(host) if host == site.host && !crate::tls::is_wildcard(&host) => {}
            _ => return Err(format!("tls: invalid host `{}`", site.host)),
        }
        for (label, path) in [("certificate", &site.cert_path), ("key", &site.key_path)] {
            if !path.is_absolute() || !path.starts_with(&config.tls_domains_dir) {
                return Err(format!(
                    "tls: {label} path {} is outside tls_domains_dir",
                    path.display()
                ));
            }
            let text = path.to_string_lossy();
            if text
                .chars()
                .any(|ch| ch.is_control() || matches!(ch, ';' | '{' | '}' | '"' | '\''))
            {
                return Err(format!("tls: unsafe {label} path"));
            }
        }
        let cert = site.cert_path.display();
        let key = site.key_path.display();
        let _ = write!(
            out,
            "server {{\n\
             \x20   listen {port} ssl;\n\
             \x20   server_name {host};\n\
             \x20   ssl_certificate {cert};\n\
             \x20   ssl_certificate_key {key};\n\
             \x20   ssl_protocols TLSv1.2 TLSv1.3;\n\
             \x20   ssl_prefer_server_ciphers off;\n\
             \x20   access_log /var/log/nginx/r3panel-bandwidth.log r3panel_bandwidth;\n\
             \x20   root $r3panel_root;\n\
             \x20   index index.php index.html;\n\
             \x20   client_max_body_size 64m;\n\
             \x20   disable_symlinks on;\n\
             \x20   include /etc/nginx/r3panel/locations.conf;\n\
             }}\n",
            host = site.host,
            port = config.tls_port,
        );
    }
    Ok(out)
}

/// Long-running app systemd service unit.
pub fn app_unit(
    account: &User,
    app: &crate::store::App,
    config: &Config,
) -> Result<String, String> {
    let uid = u32::try_from(account.id).map_err(|_| {
        format!(
            "user {} id {} is not a valid uid",
            account.username, account.id
        )
    })?;
    let username = names::unix_user(&account.username);
    let home = names::home(&config.user_root, &account.username);
    let working_dir = if app.working_dir == "." {
        home.clone()
    } else {
        home.join(&app.working_dir)
    };
    let php_bin = if app.runtime == "php" {
        Some(crate::apps::php_cli_bin(config, &account.php).map_err(|error| error.to_string())?)
    } else {
        None
    };
    let argv = crate::apps::app_argv_for(
        &account.username,
        &config.user_root,
        &app.runtime,
        &app.command,
        php_bin.as_deref(),
    )
    .map_err(|error| error.to_string())?;
    let exec_start = crate::apps::systemd_exec_start(&argv);
    let env_file = names::app_env_file(&config.run_dir, &account.username, &app.name);
    let log_file = names::app_log_in(&config.app_log_dir, &account.username, &app.name);
    let netns = names::netns_path(&account.username).display().to_string();
    let home_text = home.display().to_string();
    Ok(format!(
        "# generated by r3panel-helper; do not edit\n\
         [Unit]\n\
         Description=r3panel app {username}/{app_name} ({runtime})\n\
         After=network.target r3panel-helper-boot.service\n\
         Wants=network.target\n\
         \n\
         [Service]\n\
         Type=simple\n\
         User={username}\n\
         Group={username}\n\
         WorkingDirectory={working}\n\
         Slice=user-{uid}.slice\n\
         NetworkNamespacePath={netns}\n\
         EnvironmentFile=-{env_file}\n\
         ExecStart={exec_start}\n\
         Restart={restart_policy}\n\
         RestartSec={restart_sec}\n\
         StandardOutput=append:{log_file}\n\
         StandardError=append:{log_file}\n\
         NoNewPrivileges=yes\n\
         PrivateTmp=yes\n\
         ProtectSystem=strict\n\
         ProtectHome=tmpfs\n\
         BindPaths={home_text}\n\
         BindReadOnlyPaths=/run/mysqld/mysqld.sock\n\
         ProtectKernelTunables=yes\n\
         ProtectKernelModules=yes\n\
         ProtectControlGroups=yes\n\
         RestrictNamespaces=yes\n\
         LockPersonality=yes\n\
         RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6\n\
         SystemCallFilter=@system-service\n\
         SystemCallErrorNumber=EPERM\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n",
        app_name = app.name,
        runtime = app.runtime,
        restart_policy = crate::apps::APP_RESTART_POLICY,
        restart_sec = crate::apps::APP_RESTART_SECONDS,
        working = working_dir.display(),
        env_file = env_file.display(),
        log_file = log_file.display(),
    ))
}

/// Netns table/chain names used by the helper's nftables rules.
pub const NFT_TABLE: &str = "r3panel-nat";

/// Host-wide prerequisite plan for per-user network namespaces: IPv4
/// forwarding and one nftables postrouting masquerade rule for the veth pool.
pub fn netns_host_commands() -> Vec<Vec<String>> {
    vec![
        vec!["sysctl".into(), "-w".into(), "net.ipv4.ip_forward=1".into()],
        vec![
            "nft".into(),
            "add".into(),
            "table".into(),
            "ip".into(),
            NFT_TABLE.into(),
        ],
        vec![
            "nft".into(),
            "add".into(),
            "chain".into(),
            "ip".into(),
            NFT_TABLE.into(),
            "postrouting".into(),
            "{ type nat hook postrouting priority 100; policy accept; }".into(),
        ],
        vec![
            "nft".into(),
            "add".into(),
            "rule".into(),
            "ip".into(),
            NFT_TABLE.into(),
            "postrouting".into(),
            "ip".into(),
            "saddr".into(),
            "10.200.0.0/16".into(),
            "masquerade".into(),
        ],
    ]
}

/// Pure `ip`/`nft`/`sysctl` command plan for one user's network namespace.
pub fn netns_setup_commands(uid: u32, username: &str) -> Vec<Vec<String>> {
    let netns = names::netns_name(username);
    let host_veth = names::veth_host_name(uid);
    let ns_veth = names::veth_ns_name(uid);
    let subnet = names::veth_subnet(uid);
    let host_cidr = subnet.host_cidr();
    let user_cidr = subnet.user_cidr();
    let host_ip = subnet.host_ip.clone();
    vec![
        vec!["ip".into(), "netns".into(), "add".into(), netns.clone()],
        vec![
            "ip".into(),
            "link".into(),
            "add".into(),
            host_veth.clone(),
            "type".into(),
            "veth".into(),
            "peer".into(),
            "name".into(),
            ns_veth.clone(),
        ],
        vec![
            "ip".into(),
            "link".into(),
            "set".into(),
            ns_veth.clone(),
            "netns".into(),
            netns.clone(),
        ],
        vec![
            "ip".into(),
            "addr".into(),
            "add".into(),
            host_cidr,
            "dev".into(),
            host_veth.clone(),
        ],
        vec![
            "ip".into(),
            "link".into(),
            "set".into(),
            host_veth.clone(),
            "up".into(),
        ],
        vec![
            "ip".into(),
            "netns".into(),
            "exec".into(),
            netns.clone(),
            "ip".into(),
            "addr".into(),
            "add".into(),
            user_cidr,
            "dev".into(),
            ns_veth.clone(),
        ],
        vec![
            "ip".into(),
            "netns".into(),
            "exec".into(),
            netns.clone(),
            "ip".into(),
            "link".into(),
            "set".into(),
            ns_veth,
            "up".into(),
        ],
        vec![
            "ip".into(),
            "netns".into(),
            "exec".into(),
            netns.clone(),
            "ip".into(),
            "link".into(),
            "set".into(),
            "lo".into(),
            "up".into(),
        ],
        vec![
            "ip".into(),
            "netns".into(),
            "exec".into(),
            netns.clone(),
            "ip".into(),
            "route".into(),
            "add".into(),
            "default".into(),
            "via".into(),
            host_ip.clone(),
        ],
        vec![
            "ip".into(),
            "netns".into(),
            "exec".into(),
            netns.clone(),
            "sysctl".into(),
            "-w".into(),
            "net.ipv4.conf.all.route_localnet=1".into(),
        ],
        vec![
            "ip".into(),
            "netns".into(),
            "exec".into(),
            netns.clone(),
            "nft".into(),
            "add".into(),
            "table".into(),
            "ip".into(),
            NFT_TABLE.into(),
        ],
        vec![
            "ip".into(),
            "netns".into(),
            "exec".into(),
            netns.clone(),
            "nft".into(),
            "add".into(),
            "chain".into(),
            "ip".into(),
            NFT_TABLE.into(),
            "output".into(),
            "{ type nat hook output priority -100; policy accept; }".into(),
        ],
        vec![
            "ip".into(),
            "netns".into(),
            "exec".into(),
            netns,
            "nft".into(),
            "add".into(),
            "rule".into(),
            "ip".into(),
            NFT_TABLE.into(),
            "output".into(),
            "ip".into(),
            "daddr".into(),
            "127.0.0.1".into(),
            "tcp".into(),
            "dport".into(),
            "3306".into(),
            "dnat".into(),
            "to".into(),
            format!("{host_ip}:3306"),
        ],
    ]
}

/// Pure cleanup command plan for a deleted user's network namespace.
pub fn netns_cleanup_commands(uid: u32, username: &str) -> Vec<Vec<String>> {
    let netns = names::netns_name(username);
    let host_veth = names::veth_host_name(uid);
    vec![
        vec!["ip".into(), "netns".into(), "del".into(), netns],
        vec!["ip".into(), "link".into(), "del".into(), host_veth],
    ]
}

/// MariaDB TCP listener configuration needed by per-user netns DNAT.
pub fn mariadb_netns_config() -> String {
    "# generated by r3panel; do not edit\n[mysqld]\nbind-address = 0.0.0.0\n".to_string()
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
            suspended_at: None,
            suspended_reason: String::new(),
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

    fn limits(memory_mb: u64) -> EffectiveLimits {
        EffectiveLimits {
            quota_mb: 0,
            quota_inodes: 0,
            bandwidth_mb: 0,
            cpu_quota_percent: 0,
            memory_limit_mb: memory_mb,
            io_weight: 0,
            max_processes: 0,
            bandwidth_rate_kbps: 0,
            max_domains: 1,
            max_databases: 1,
            max_ssh_keys: 0,
            max_cron_jobs: 0,
            php: "8.2".to_string(),
            sftp_enabled: true,
            webdav_enabled: true,
            ssh_shell_enabled: false,
            php_enabled: true,
            php_mode: "shared".to_string(),
            max_apps: 2,
            cron_enabled: true,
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
            "GRANT SELECT, INSERT, UPDATE, DELETE, CREATE, DROP, REFERENCES, INDEX, ALTER, \
             CREATE TEMPORARY TABLES, LOCK TABLES, EXECUTE, CREATE VIEW, SHOW VIEW, \
             CREATE ROUTINE, ALTER ROUTINE, EVENT, TRIGGER, DELETE HISTORY \
             ON `shop_db`.* TO 'shop'@'localhost';"
        ));
        assert!(!sql.contains("GRANT ALL PRIVILEGES"));
        assert!(!sql.contains("ALL PRIVILEGES ON *.*"));
    }

    #[test]
    fn password_user_sql_uses_prefixed_account_and_escapes_password() {
        let sql = database_password_upsert_sql("shop_db", "s3cr'et");
        assert!(sql.contains("CREATE USER IF NOT EXISTS 'r3panel_db_shop_db'@'localhost'"));
        assert!(sql.contains("IDENTIFIED BY 's3cr''et'"));
        assert!(sql.contains(
            "GRANT SELECT, INSERT, UPDATE, DELETE, CREATE, DROP, REFERENCES, INDEX, ALTER, \
             CREATE TEMPORARY TABLES, LOCK TABLES, EXECUTE, CREATE VIEW, SHOW VIEW, \
             CREATE ROUTINE, ALTER ROUTINE, EVENT, TRIGGER, DELETE HISTORY \
             ON `shop_db`.* TO 'r3panel_db_shop_db'@'localhost';"
        ));
        assert!(!sql.contains("GRANT ALL PRIVILEGES"));
        assert!(database_password_drop_sql("shop_db")
            .contains("DROP USER IF EXISTS 'r3panel_db_shop_db'@'localhost'"));
    }

    #[test]
    fn quota_grant_sql_switches_between_full_and_recovery_privileges() {
        let databases = vec![
            ("shop_one".to_string(), false),
            ("shop_two".to_string(), true),
        ];
        let restricted = database_quota_grants_sql("shop", &databases, true);
        assert!(restricted.contains(
            "GRANT SELECT, DELETE, DROP, SHOW VIEW, EXECUTE ON `shop_one`.* TO 'shop'@'localhost';"
        ));
        assert!(restricted.contains(
            "GRANT SELECT, DELETE, DROP, SHOW VIEW, EXECUTE ON `shop_two`.* TO 'r3panel_db_shop_two'@'localhost';"
        ));
        assert!(!restricted.contains("INSERT"));
        let full = database_quota_grants_sql("shop", &databases, false);
        assert!(full.contains("GRANT SELECT, INSERT, UPDATE, DELETE"));
        assert!(full.contains("REVOKE ALL PRIVILEGES, GRANT OPTION FROM 'shop'@'localhost';"));
    }

    #[test]
    fn drop_sql_is_idempotent() {
        let sql = database_drop_sql("shop_db");
        assert!(sql.contains("DROP DATABASE IF EXISTS `shop_db`"));
        let revoke = database_revoke_all_sql("shop");
        assert!(revoke.contains("REVOKE ALL PRIVILEGES, GRANT OPTION FROM 'shop'@'localhost'"));
        let account = database_account_drop_sql("shop");
        assert!(account.contains("DROP USER IF EXISTS 'shop'@'localhost'"));
        let suspended = database_suspend_sql(
            "shop",
            &[
                ("shop_one".to_string(), false),
                ("shop_two".to_string(), true),
            ],
        );
        assert!(suspended.contains("REVOKE ALL PRIVILEGES, GRANT OPTION FROM 'shop'@'localhost';"));
        assert!(suspended.contains(
            "REVOKE ALL PRIVILEGES, GRANT OPTION FROM 'r3panel_db_shop_two'@'localhost';"
        ));
        assert!(!suspended.contains("r3panel_db_shop_one"));
    }

    #[test]
    fn pool_locks_security_sensitive_php_directives() {
        let pool = pool_config(&tenant(30_000, "shop"), "8.2", &config(), &limits(512));
        assert!(pool.contains("php_admin_value[disable_functions] = exec,"));
        assert!(pool.contains("php_admin_value[auto_prepend_file] =\n"));
        assert!(!pool.contains("php_admin_value[extension_dir]"));
        let mut with_ext = config();
        with_ext.php_extension_dir = "/usr/lib/php/20220829".to_string();
        let pool = pool_config(&tenant(30_000, "shop"), "8.2", &with_ext, &limits(512));
        assert!(pool.contains("php_admin_value[extension_dir] = /usr/lib/php/20220829"));
    }

    #[test]
    fn pool_config_ignores_a_tampered_user_root() {
        let mut account = tenant(30_000, "shop");
        account.root = "/etc".to_string();
        let pool = pool_config(&account, "8.2", &config(), &limits(512));
        assert!(pool.contains("chdir = /home/shop"));
        assert!(pool.contains("open_basedir] = /home/shop:"));
        assert!(!pool.contains("chdir = /etc"));
    }

    #[test]
    fn pool_config_points_at_the_username_socket_and_home() {
        let pool = pool_config(&tenant(30000, "shop"), "8.2", &config(), &limits(512));
        assert!(pool.contains("user = shop"));
        assert!(pool.contains("pm = ondemand"));
        assert!(pool.contains("pm.process_idle_timeout = 10s"));
        assert!(pool.contains("pm.max_children = 8"));
        assert!(pool.contains("listen = /run/php/php8.2-fpm-shop.sock"));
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
    fn sshd_config_is_static_two_group_without_match_user_blocks() {
        let mut config = config();
        config.authorized_keys_dir = PathBuf::from("/etc/r3panel/ssh/authorized_keys");
        let rendered = sshd_config(&config).unwrap();
        assert!(rendered.starts_with("# generated by r3panel-helper; do not edit\n"));
        assert!(rendered.contains(
            "AuthorizedKeysFile .ssh/authorized_keys .ssh/authorized_keys2 /etc/r3panel/ssh/authorized_keys/%u\n"
        ));
        assert_eq!(rendered.matches("AuthorizedKeysFile").count(), 3);
        assert!(rendered.contains("    AuthorizedKeysFile /etc/r3panel/ssh/authorized_keys/%u\n"));
        assert!(!rendered.contains("Match User "));
        assert!(rendered.contains("Match Group r3panel-sftp\n"));
        assert!(rendered.contains("    ChrootDirectory /home\n"));
        assert!(rendered.contains("    ForceCommand internal-sftp -d /%u\n"));
        assert!(rendered.contains("    AllowTcpForwarding no\n"));
        assert!(rendered.contains("    X11Forwarding no\n"));
        assert!(rendered.contains("Match Group r3panel-ssh\n"));
        assert!(rendered.contains(
            "    ForceCommand /usr/bin/systemd-run --user --pty --wait --collect --slice=app.slice /bin/bash --login\n"
        ));
        assert!(rendered.contains("PasswordAuthentication yes\n"));
        assert!(rendered.contains("PubkeyAuthentication yes\n"));
        assert!(!rendered.contains("AuthenticationMethods"));
        assert!(rendered.trim_end().ends_with("Match all"));
    }

    #[test]
    fn sshd_config_can_stay_key_only() {
        let mut changed = config();
        changed.ssh_password_auth = false;
        let rendered = sshd_config(&changed).unwrap();
        assert!(rendered.contains("PasswordAuthentication no\n"));
        assert!(rendered.contains("AuthenticationMethods publickey\n"));
    }

    #[test]
    fn sshd_config_rejects_bad_paths() {
        let mut bad = config();
        bad.user_root = PathBuf::from("/home with space");
        assert!(sshd_config(&bad).is_err());
        bad.user_root = PathBuf::from("/home");
        bad.authorized_keys_dir = PathBuf::from("/etc/%u");
        assert!(sshd_config(&bad).is_err());
    }

    #[test]
    fn pool_config_uses_version_specific_socket_for_other_php() {
        let pool = pool_config(&tenant(30000, "shop"), "8.5", &config(), &limits(512));
        assert!(pool.contains("listen = /run/php/php8.5-fpm-shop.sock"));
        assert!(pool.contains("user = shop"));
        assert!(pool.contains("pm = ondemand"));
        assert!(pool.contains("pm.process_idle_timeout = 10s"));
        assert!(pool.contains("pm.max_children = 8"));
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
            max_domains: 1,
            max_databases: 1,
            max_ssh_keys: 0,
            max_cron_jobs: 0,
            php: "8.2".to_string(),
            sftp_enabled: true,
            webdav_enabled: true,
            ssh_shell_enabled: false,
            php_enabled: true,
            php_mode: "shared".to_string(),
            max_apps: 0,
            cron_enabled: true,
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
            max_domains: 1,
            max_databases: 1,
            max_ssh_keys: 0,
            max_cron_jobs: 0,
            php: "8.2".to_string(),
            sftp_enabled: true,
            webdav_enabled: true,
            ssh_shell_enabled: false,
            php_enabled: true,
            php_mode: "shared".to_string(),
            max_apps: 0,
            cron_enabled: true,
        };
        let dropin = slice_dropin(&limits).unwrap();
        assert!(!dropin.contains("CPUQuota="));
        assert!(!dropin.contains("MemoryMax="));
        assert!(!dropin.contains("MemorySwapMax="));
        assert!(!dropin.contains("IOWeight="));
        assert!(dropin.contains("TasksMax=64\n"));
    }

    #[test]
    fn isolated_php_and_app_units_use_slices_netns_and_php_scan_dir() {
        let mut cfg = config();
        cfg.php_fpm_bin = "/usr/sbin/php-fpm{version}".to_string();
        let user = tenant(30_000, "shop");
        let unit = isolated_php_service_unit(&user, "8.2", &cfg).unwrap();
        assert!(unit.contains("Slice=user-30000.slice"));
        assert!(unit.contains("NetworkNamespacePath=/run/netns/r3panel-shop"));
        assert!(unit.contains("Environment=PHP_INI_SCAN_DIR=/etc/r3panel/php/shop-8.2/conf.d"));
        let fpm = isolated_php_fpm_config(&user, "8.2", &cfg, &limits(512));
        assert!(fpm.starts_with("; generated by r3panel-helper; do not edit\n[global]\n"));
        assert!(fpm.contains("listen = /run/php/php8.2-fpm-shop.sock"));
        assert!(fpm.contains("pm = ondemand"));
        assert!(fpm.contains("pm.process_idle_timeout = 10s"));
        let app = crate::store::App {
            id: 1,
            user_id: 30_000,
            name: "bot".to_string(),
            runtime: "python".to_string(),
            working_dir: ".".to_string(),
            command: "python3 bot.py --name 'My Bot'".to_string(),
            env_json: "{}".to_string(),
            port: None,
            autostart: true,
            enabled: true,
            created_at: 1,
            updated_at: 1,
        };
        let app_unit = app_unit(&user, &app, &cfg).unwrap();
        assert!(
            app_unit.contains("ExecStart=\"/usr/bin/python3\" \"bot.py\" \"--name\" \"My Bot\"")
        );
        assert!(!app_unit.contains("/bin/sh -c"));
        assert!(app_unit.contains("Slice=user-30000.slice"));
        assert!(app_unit.contains("NetworkNamespacePath=/run/netns/r3panel-shop"));
        assert!(app_unit.contains("StandardOutput=append:/var/log/r3panel/apps/shop/bot.log"));
        assert!(app_unit.contains("BindReadOnlyPaths=/run/mysqld/mysqld.sock"));
        let php_app = crate::store::App {
            runtime: "php".to_string(),
            command: "php worker.php".to_string(),
            ..app
        };
        let php_unit = crate::plan::app_unit(&user, &php_app, &cfg).unwrap();
        assert!(php_unit.contains("ExecStart=\"/usr/bin/php8.2\" \"worker.php\""));
        assert!(php_unit.contains("Restart=always"));
        assert!(php_unit.contains("RestartSec=3"));
    }

    #[test]
    fn netns_commands_include_veth_nft_nat_and_dnat() {
        let commands = netns_setup_commands(30_000, "shop");
        let joined: Vec<String> = commands.iter().map(|c| c.join(" ")).collect();
        assert!(joined
            .iter()
            .any(|line| line == "ip netns add r3panel-shop"));
        assert!(joined
            .iter()
            .any(|line| line.contains("r3h30000") && line.contains("r3n30000")));
        assert!(joined.iter().any(|line| line.contains("10.200.156.65/30")));
        assert!(joined.iter().any(|line| line.contains("10.200.156.66/30")));
        assert!(joined
            .iter()
            .any(|line| line.contains("default via 10.200.156.65")));
        assert!(joined
            .iter()
            .any(|line| line.contains("127.0.0.1") && line.contains("dnat to 10.200.156.65:3306")));
        let host: Vec<String> = netns_host_commands().iter().map(|c| c.join(" ")).collect();
        assert!(host
            .iter()
            .any(|line| line == "sysctl -w net.ipv4.ip_forward=1"));
        assert!(host
            .iter()
            .any(|line| line == "nft add table ip r3panel-nat"));
        assert!(host
            .iter()
            .any(|line| line.contains("10.200.0.0/16 masquerade")));
        assert!(!joined
            .iter()
            .any(|line| line.contains("10.200.0.0/16 masquerade")));
        let cleanup = netns_cleanup_commands(30_000, "shop");
        assert!(cleanup
            .iter()
            .any(|c| c.join(" ") == "ip netns del r3panel-shop"));
    }
    #[test]
    fn tls_conf_renders_reject_default_and_site_blocks() {
        let config = Config::default();
        let id = crate::names::tls_domain_id("shop.example.com");
        let dir = config.tls_domains_dir.join(&id);
        let sites = vec![TlsSite {
            host: "shop.example.com".to_string(),
            cert_path: dir.join("cert.pem"),
            key_path: dir.join("key.pem"),
        }];
        let rendered = render_tls_conf(&sites, &config).unwrap();
        assert!(rendered.contains("listen 443 ssl default_server;"));
        assert!(rendered.contains("ssl_reject_handshake on;"));
        assert!(rendered.contains("server_name shop.example.com;"));
        assert!(rendered.contains("include /etc/nginx/r3panel/locations.conf;"));
        assert!(!rendered.contains("*."));
        let bad = vec![TlsSite {
            host: "*.example.com".to_string(),
            cert_path: dir.join("cert.pem"),
            key_path: dir.join("key.pem"),
        }];
        assert!(render_tls_conf(&bad, &config).is_err());
    }
}
